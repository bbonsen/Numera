//! 2-D geometry for the finite-element solver: shapes (rectangles, polygons, circles,
//! ellipses), MATLAB's `decsg` set formulas over them, and the decomposed geometry (edges
//! with the faces on their left and right) that `geometryFromEdges` and the mesh generator
//! use.
//!
//! Shapes may be nested or apart but their boundaries must not cross: every minimal region
//! is then one shape minus the shapes directly inside it, and a set formula such as
//! `R1 - C1 + C2` picks regions by which shapes contain them.

use crate::error::{Error, Result};
use std::f64::consts::PI;

pub type Pt = (f64, f64);

/// One edge of the decomposed geometry: a line segment or an arc of an ellipse (a circle
/// when `a == b`), with the faces on its left and right (0 is outside).
#[derive(Clone, Debug, PartialEq)]
pub struct Edge {
    pub kind: EdgeKind,
    pub left: usize,
    pub right: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub enum EdgeKind {
    Line(Pt, Pt),
    /// centre, semi-axes, rotation, parameter from t0 to t1 (counter-clockwise when t1 > t0)
    Arc { c: Pt, a: f64, b: f64, rot: f64, t0: f64, t1: f64 },
}

impl Edge {
    /// The point at s ∈ [0, 1] along the edge.
    pub fn at(&self, s: f64) -> Pt {
        match &self.kind {
            EdgeKind::Line(p, q) => (p.0 + s * (q.0 - p.0), p.1 + s * (q.1 - p.1)),
            EdgeKind::Arc { c, a, b, rot, t0, t1 } => {
                let t = t0 + s * (t1 - t0);
                let (x, y) = (a * t.cos(), b * t.sin());
                let (cr, sr) = (rot.cos(), rot.sin());
                (c.0 + cr * x - sr * y, c.1 + sr * x + cr * y)
            }
        }
    }
    /// Approximate length (exact for lines).
    pub fn length(&self) -> f64 {
        match &self.kind {
            EdgeKind::Line(p, q) => (q.0 - p.0).hypot(q.1 - p.1),
            EdgeKind::Arc { .. } => {
                let n = 64;
                (0..n).map(|k| {
                    let (p, q) = (self.at(k as f64 / n as f64), self.at((k + 1) as f64 / n as f64));
                    (q.0 - p.0).hypot(q.1 - p.1)
                })
                .sum()
            }
        }
    }
    /// The outward normal for the face on the left: the right-hand normal of the direction.
    pub fn normal_right(&self, s: f64) -> Pt {
        let h = 1e-6;
        let (p, q) = (self.at((s - h).max(0.0)), self.at((s + h).min(1.0)));
        let (dx, dy) = (q.0 - p.0, q.1 - p.1);
        let l = dx.hypot(dy).max(1e-300);
        (dy / l, -dx / l)
    }
}

/// The decomposed geometry: edges and the number of faces.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Geometry {
    pub edges: Vec<Edge>,
    pub faces: usize,
}

/// A shape of `decsg`'s geometry description matrix.
#[derive(Clone, Debug)]
pub enum Shape {
    Polygon(Vec<Pt>),
    Ellipse { c: Pt, a: f64, b: f64, rot: f64 },
}

impl Shape {
    /// From a column of the geometry description matrix: [1 xc yc r], [2 n x… y…],
    /// [3 4 x1..x4 y1..y4], [4 xc yc a b phi].
    pub fn from_column(col: &[f64]) -> Result<Shape> {
        let kind = col.first().copied().unwrap_or(0.0) as i64;
        let need = |n: usize| -> Result<()> {
            if col.len() < n {
                Err(Error::msg(format!("decsg: a shape column of type {kind} needs {n} rows, got {}", col.len())))
            } else {
                Ok(())
            }
        };
        Ok(match kind {
            1 => {
                need(4)?;
                if col[3] <= 0.0 {
                    return Err(Error::msg("decsg: a circle needs a positive radius"));
                }
                Shape::Ellipse { c: (col[1], col[2]), a: col[3], b: col[3], rot: 0.0 }
            }
            4 => {
                need(6)?;
                if col[3] <= 0.0 || col[4] <= 0.0 {
                    return Err(Error::msg("decsg: an ellipse needs positive semi-axes"));
                }
                Shape::Ellipse { c: (col[1], col[2]), a: col[3], b: col[4], rot: col[5] }
            }
            2 | 3 => {
                need(2)?;
                let n = col[1] as usize;
                if n < 3 {
                    return Err(Error::msg("decsg: a polygon needs at least 3 corners"));
                }
                need(2 + 2 * n)?;
                let mut pts: Vec<Pt> = (0..n).map(|i| (col[2 + i], col[2 + n + i])).collect();
                pts.dedup();
                if pts.len() > 1 && pts.first() == pts.last() {
                    pts.pop();
                }
                if signed_area(&pts) < 0.0 {
                    pts.reverse();
                }
                if signed_area(&pts).abs() < 1e-300 {
                    return Err(Error::msg("decsg: a polygon has zero area"));
                }
                Shape::Polygon(pts)
            }
            _ => return Err(Error::msg(format!("decsg: unknown shape type {kind}")).hint("1 circle, 2 polygon, 3 rectangle, 4 ellipse")),
        })
    }

    pub fn contains(&self, p: Pt) -> bool {
        match self {
            Shape::Polygon(v) => point_in_polygon(v, p),
            Shape::Ellipse { c, a, b, rot } => {
                let (dx, dy) = (p.0 - c.0, p.1 - c.1);
                let (cr, sr) = (rot.cos(), rot.sin());
                let (x, y) = (cr * dx + sr * dy, -sr * dx + cr * dy);
                (x / a).powi(2) + (y / b).powi(2) < 1.0
            }
        }
    }

    /// Edges of the boundary, counter-clockwise: one per polygon side, four arcs for an
    /// ellipse.
    fn edges(&self) -> Vec<EdgeKind> {
        match self {
            Shape::Polygon(v) => (0..v.len()).map(|i| EdgeKind::Line(v[i], v[(i + 1) % v.len()])).collect(),
            Shape::Ellipse { c, a, b, rot } => (0..4).map(|k| EdgeKind::Arc { c: *c, a: *a, b: *b, rot: *rot, t0: k as f64 * PI / 2.0, t1: (k + 1) as f64 * PI / 2.0 }).collect(),
        }
    }

    /// Points along the boundary (for intersection and containment tests).
    fn outline(&self) -> Vec<Pt> {
        match self {
            Shape::Polygon(v) => v.clone(),
            Shape::Ellipse { .. } => {
                let e = Edge { kind: self.edges()[0].clone(), left: 0, right: 0 };
                let mut out = Vec::new();
                for k in 0..4 {
                    let e = Edge { kind: self.edges()[k].clone(), ..e.clone() };
                    for j in 0..64 {
                        out.push(e.at(j as f64 / 64.0));
                    }
                }
                out
            }
        }
    }
}

pub fn signed_area(v: &[Pt]) -> f64 {
    let n = v.len();
    (0..n).map(|i| v[i].0 * v[(i + 1) % n].1 - v[(i + 1) % n].0 * v[i].1).sum::<f64>() / 2.0
}

pub fn point_in_polygon(v: &[Pt], p: Pt) -> bool {
    let mut inside = false;
    let n = v.len();
    let mut j = n - 1;
    for i in 0..n {
        let (a, b) = (v[i], v[j]);
        if (a.1 > p.1) != (b.1 > p.1) && p.0 < (b.0 - a.0) * (p.1 - a.1) / (b.1 - a.1) + a.0 {
            inside = !inside;
        }
        j = i;
    }
    inside
}

fn segments_cross(p1: Pt, p2: Pt, q1: Pt, q2: Pt) -> bool {
    let o = |a: Pt, b: Pt, c: Pt| (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
    let (d1, d2, d3, d4) = (o(q1, q2, p1), o(q1, q2, p2), o(p1, p2, q1), o(p1, p2, q2));
    ((d1 > 0.0) != (d2 > 0.0)) && ((d3 > 0.0) != (d4 > 0.0)) && d1 != 0.0 && d2 != 0.0 && d3 != 0.0 && d4 != 0.0
}

fn outlines_cross(a: &[Pt], b: &[Pt]) -> bool {
    let (na, nb) = (a.len(), b.len());
    for i in 0..na {
        for j in 0..nb {
            if segments_cross(a[i], a[(i + 1) % na], b[j], b[(j + 1) % nb]) {
                return true;
            }
        }
    }
    false
}

// ---------------------------------------------------------------- set formulas

#[derive(Debug)]
enum Formula {
    Shape(usize),
    Union(Box<Formula>, Box<Formula>),
    Diff(Box<Formula>, Box<Formula>),
    Inter(Box<Formula>, Box<Formula>),
}

impl Formula {
    fn eval(&self, inside: &[bool]) -> bool {
        match self {
            Formula::Shape(i) => inside[*i],
            Formula::Union(a, b) => a.eval(inside) || b.eval(inside),
            Formula::Diff(a, b) => a.eval(inside) && !b.eval(inside),
            Formula::Inter(a, b) => a.eval(inside) && b.eval(inside),
        }
    }
}

struct Parser<'a> {
    s: Vec<char>,
    i: usize,
    names: &'a [String],
}

impl Parser<'_> {
    fn ws(&mut self) {
        while self.i < self.s.len() && self.s[self.i].is_whitespace() {
            self.i += 1;
        }
    }
    fn expr(&mut self) -> Result<Formula> {
        let mut f = self.term()?;
        loop {
            self.ws();
            match self.s.get(self.i) {
                Some('+') => {
                    self.i += 1;
                    f = Formula::Union(Box::new(f), Box::new(self.term()?));
                }
                Some('-') => {
                    self.i += 1;
                    f = Formula::Diff(Box::new(f), Box::new(self.term()?));
                }
                _ => return Ok(f),
            }
        }
    }
    fn term(&mut self) -> Result<Formula> {
        let mut f = self.atom()?;
        loop {
            self.ws();
            if self.s.get(self.i) == Some(&'*') {
                self.i += 1;
                f = Formula::Inter(Box::new(f), Box::new(self.atom()?));
            } else {
                return Ok(f);
            }
        }
    }
    fn atom(&mut self) -> Result<Formula> {
        self.ws();
        if self.s.get(self.i) == Some(&'(') {
            self.i += 1;
            let f = self.expr()?;
            self.ws();
            if self.s.get(self.i) != Some(&')') {
                return Err(Error::msg("decsg: missing ) in the set formula"));
            }
            self.i += 1;
            return Ok(f);
        }
        let start = self.i;
        while self.i < self.s.len() && (self.s[self.i].is_alphanumeric() || self.s[self.i] == '_') {
            self.i += 1;
        }
        let name: String = self.s[start..self.i].iter().collect();
        if name.is_empty() {
            return Err(Error::msg("decsg: expected a shape name in the set formula"));
        }
        self.names.iter().position(|n| *n == name).map(Formula::Shape).ok_or_else(|| Error::msg(format!("decsg: the set formula names \"{name}\", which is not in the name-space matrix")))
    }
}

/// MATLAB's `decsg(gd, sf, ns)`: the decomposed geometry of the shapes in `shapes` combined
/// by the set formula `sf` (`+` union, `-` difference, `*` intersection, parentheses) over
/// the names `names`; without a formula, the union of all shapes, keeping the borders
/// between nested shapes as edges between faces.
pub fn decsg(shapes: &[Shape], sf: Option<&str>, names: &[String]) -> Result<Geometry> {
    let n = shapes.len();
    if n == 0 {
        return Err(Error::msg("decsg needs at least one shape"));
    }
    let outlines: Vec<Vec<Pt>> = shapes.iter().map(|s| s.outline()).collect();
    for i in 0..n {
        for j in i + 1..n {
            if outlines_cross(&outlines[i], &outlines[j]) {
                return Err(Error::msg(format!("decsg: the boundaries of shapes {} and {} cross; only nested or separate shapes are supported", i + 1, j + 1))
                    .hint("split the shapes so that one lies inside the other or they do not touch"));
            }
        }
    }
    // contains[i][j]: shape i contains shape j
    let probe = |j: usize| outlines[j][0];
    let contains = |i: usize, j: usize| i != j && shapes[i].contains(probe(j)) && !shapes[j].contains(probe(i));
    // the parent of each shape: the smallest shape containing it
    let area = |i: usize| match &shapes[i] {
        Shape::Polygon(v) => signed_area(v).abs(),
        Shape::Ellipse { a, b, .. } => PI * a * b,
    };
    let parent: Vec<Option<usize>> = (0..n).map(|j| (0..n).filter(|&i| contains(i, j)).min_by(|&a, &b| area(a).total_cmp(&area(b)))).collect();
    // ancestors-or-self of each shape: the shapes containing its own region
    let inside_of = |r: usize| -> Vec<bool> {
        let mut v = vec![false; n];
        let mut k = Some(r);
        while let Some(i) = k {
            v[i] = true;
            k = parent[i];
        }
        v
    };
    let formula = match sf {
        Some(text) if !text.trim().is_empty() => {
            let mut p = Parser { s: text.chars().collect(), i: 0, names };
            let f = p.expr()?;
            p.ws();
            if p.i != p.s.len() {
                return Err(Error::msg(format!("decsg: cannot read the set formula \"{text}\" after position {}", p.i + 1)));
            }
            Some(f)
        }
        _ => None,
    };
    let selected: Vec<bool> = (0..n).map(|r| formula.as_ref().is_none_or(|f| f.eval(&inside_of(r)))).collect();
    // faces: the selected regions, numbered in shape order
    let mut face = vec![0usize; n];
    let mut faces = 0;
    for r in 0..n {
        if selected[r] {
            faces += 1;
            face[r] = faces;
        }
    }
    if faces == 0 {
        return Err(Error::msg("decsg: the set formula leaves an empty region"));
    }
    let mut edges = Vec::new();
    for (i, s) in shapes.iter().enumerate() {
        let left = face[i];
        let right = parent[i].map_or(0, |p| face[p]);
        if left == right {
            continue; // both sides in the same face, or both outside
        }
        if left == 0 && right == 0 {
            continue;
        }
        for k in s.edges() {
            edges.push(Edge { kind: k, left, right });
        }
    }
    Ok(Geometry { edges, faces })
}

impl Geometry {
    /// The decomposed geometry matrix of MATLAB (7 rows for lines, 12 for ellipse arcs:
    /// type, x start/end, y start/end, left and right face, then centre, semi-axes, rotation).
    pub fn to_dl(&self) -> (usize, usize, Vec<f64>) {
        let rows = if self.edges.iter().any(|e| matches!(e.kind, EdgeKind::Arc { .. })) { 12 } else { 7 };
        let mut data = Vec::with_capacity(rows * self.edges.len());
        for e in &self.edges {
            let (p, q) = (e.at(0.0), e.at(1.0));
            let mut col = vec![0.0; rows];
            col[1] = p.0;
            col[2] = q.0;
            col[3] = p.1;
            col[4] = q.1;
            col[5] = e.left as f64;
            col[6] = e.right as f64;
            match &e.kind {
                EdgeKind::Line(..) => col[0] = 2.0,
                EdgeKind::Arc { c, a, b, rot, .. } => {
                    let circle = (a - b).abs() <= 1e-14 * a.abs() && *rot == 0.0;
                    col[0] = if circle { 1.0 } else { 4.0 };
                    col[7] = c.0;
                    col[8] = c.1;
                    col[9] = *a;
                    col[10] = *b;
                    col[11] = *rot;
                }
            }
            data.extend(col);
        }
        (rows, self.edges.len(), data)
    }

    /// From a decomposed geometry matrix (columns as [`Geometry::to_dl`], or MATLAB's 10-row
    /// form for circles: centre in rows 8–9, radius in row 10).
    pub fn from_dl(rows: usize, cols: usize, data: &[f64]) -> Result<Geometry> {
        if rows < 7 {
            return Err(Error::msg(format!("geometryFromEdges: a decomposed geometry matrix has at least 7 rows, got {rows}")).hint("make one with decsg"));
        }
        let mut edges = Vec::with_capacity(cols);
        let mut faces = 0;
        for c in 0..cols {
            let col = &data[c * rows..(c + 1) * rows];
            let (p, q) = ((col[1], col[3]), (col[2], col[4]));
            let (left, right) = (col[5] as usize, col[6] as usize);
            faces = faces.max(left).max(right);
            let kind = match col[0] as i64 {
                2 => EdgeKind::Line(p, q),
                1 | 4 => {
                    if rows < 10 {
                        return Err(Error::msg("geometryFromEdges: an arc needs rows 8–10 (centre and radius)"));
                    }
                    let cen = (col[7], col[8]);
                    let (a, b, rot) = if col[0] as i64 == 4 && rows >= 12 { (col[9], col[10], col[11]) } else { (col[9], col[9], 0.0) };
                    let ang = |pt: Pt| {
                        let (dx, dy) = (pt.0 - cen.0, pt.1 - cen.1);
                        let (cr, sr) = (rot.cos(), rot.sin());
                        let (x, y) = (cr * dx + sr * dy, -sr * dx + cr * dy);
                        (y / b).atan2(x / a)
                    };
                    let t0 = ang(p);
                    let mut t1 = ang(q);
                    while t1 <= t0 + 1e-12 {
                        t1 += 2.0 * PI; // arcs run counter-clockwise from start to end
                    }
                    EdgeKind::Arc { c: cen, a, b, rot, t0, t1 }
                }
                k => return Err(Error::msg(format!("geometryFromEdges: unknown edge type {k} in column {}", c + 1))),
            };
            edges.push(Edge { kind, left, right });
        }
        if faces == 0 {
            return Err(Error::msg("geometryFromEdges: no edge has a face on either side"));
        }
        Ok(Geometry { edges, faces })
    }

    /// The face containing p (0 when outside), by the winding of the edges around each face.
    pub fn face_of(&self, p: Pt, lines: &[Vec<Pt>]) -> usize {
        // crossings of a ray to the right with the boundary of each face (even-odd per face)
        let mut count = vec![0usize; self.faces + 1];
        for (e, segs) in self.edges.iter().zip(lines) {
            for w in segs.windows(2) {
                let (a, b) = (w[0], w[1]);
                if (a.1 > p.1) != (b.1 > p.1) && p.0 < (b.0 - a.0) * (p.1 - a.1) / (b.1 - a.1) + a.0 {
                    if e.left > 0 {
                        count[e.left] += 1;
                    }
                    if e.right > 0 {
                        count[e.right] += 1;
                    }
                }
            }
        }
        (1..=self.faces).find(|&f| count[f] % 2 == 1).unwrap_or(0)
    }

    /// The polylines of all edges, for [`Geometry::face_of`].
    pub fn polylines(&self) -> Vec<Vec<Pt>> {
        self.edges.iter().map(|e| self.polyline(e)).collect()
    }

    pub(crate) fn polyline(&self, e: &Edge) -> Vec<Pt> {
        match e.kind {
            EdgeKind::Line(p, q) => vec![p, q],
            EdgeKind::Arc { .. } => (0..=48).map(|k| e.at(k as f64 / 48.0)).collect(),
        }
    }

    /// Size of the bounding box (for default mesh sizes).
    pub fn extent(&self) -> (f64, f64, f64, f64) {
        let mut b = (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY);
        for e in &self.edges {
            for p in self.polyline(e) {
                b = (b.0.min(p.0), b.1.max(p.0), b.2.min(p.1), b.3.max(p.1));
            }
        }
        b
    }
}

/// Shapes from a geometry description matrix (one column per shape).
pub fn shapes_of(rows: usize, cols: usize, data: &[f64]) -> Result<Vec<Shape>> {
    (0..cols).map(|c| Shape::from_column(&data[c * rows..(c + 1) * rows])).collect()
}
