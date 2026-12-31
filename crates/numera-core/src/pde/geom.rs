//! 2-D geometry for the finite-element solver: shapes (rectangles, polygons, circles,
//! ellipses), MATLAB's `decsg` set formulas over them, and the decomposed geometry (edges
//! with the faces on their left and right) that `geometryFromEdges` and the mesh generator
//! use.
//!
//! Shapes that are nested or apart: every minimal region is one shape minus the shapes directly
//! inside it, and a set formula such as `R1 - C1 + C2` picks regions by which shapes contain
//! them. Shapes whose boundaries cross or touch: the boundaries are cut where they meet and
//! the minimal regions are the faces of that planar graph (`decsg_crossing`).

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
    if let Some(g) = decsg_crossing(shapes, &|inside: &[bool]| formula.as_ref().is_none_or(|f| f.eval(inside)))? {
        return Ok(g);
    }
    let outlines: Vec<Vec<Pt>> = shapes.iter().map(|s| s.outline()).collect();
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

// ---------------------------------------------------------------- crossing shapes

/// A boundary curve of a shape in the arrangement: an edge of the shape, its shape, and the
/// parameters s ∈ [0, 1] at which other boundaries meet it.
struct Curve {
    kind: EdgeKind,
    shape: usize,
    cuts: Vec<f64>,
}

impl Curve {
    fn edge(&self) -> Edge {
        Edge { kind: self.kind.clone(), left: 0, right: 0 }
    }
    fn at(&self, s: f64) -> Pt {
        self.edge().at(s)
    }
    /// The parameter of p on the curve, if p lies on it (within tol).
    fn param_of(&self, p: Pt, tol: f64) -> Option<f64> {
        let slack = 1e-9;
        let s = match &self.kind {
            EdgeKind::Line(a, b) => {
                let (dx, dy) = (b.0 - a.0, b.1 - a.1);
                ((p.0 - a.0) * dx + (p.1 - a.1) * dy) / (dx * dx + dy * dy)
            }
            EdgeKind::Arc { c, a, b, rot, t0, t1 } => {
                let (x, y) = local(p, *c, *rot);
                let mut t = (y / b).atan2(x / a);
                while t < t0 - PI {
                    t += 2.0 * PI;
                }
                while t > t0 + PI {
                    t -= 2.0 * PI;
                }
                (t - t0) / (t1 - t0)
            }
        };
        if !(-slack..=1.0 + slack).contains(&s) {
            return None;
        }
        let s = s.clamp(0.0, 1.0);
        let q = self.at(s);
        ((q.0 - p.0).hypot(q.1 - p.1) <= tol).then_some(s)
    }
}

/// p in the frame of an ellipse (centre c, rotated by rot).
fn local(p: Pt, c: Pt, rot: f64) -> Pt {
    let (dx, dy) = (p.0 - c.0, p.1 - c.1);
    let (cr, sr) = (rot.cos(), rot.sin());
    (cr * dx + sr * dy, -sr * dx + cr * dy)
}

/// The points where curve `u` may meet curve `v` (candidates: they are checked against both
/// curves' parameter ranges afterwards).
fn meeting_points(u: &EdgeKind, v: &EdgeKind) -> Vec<Pt> {
    match (u, v) {
        (EdgeKind::Line(p1, p2), EdgeKind::Line(q1, q2)) => {
            let (d, e) = ((p2.0 - p1.0, p2.1 - p1.1), (q2.0 - q1.0, q2.1 - q1.1));
            let den = d.0 * e.1 - d.1 * e.0;
            if den.abs() <= 1e-14 * d.0.hypot(d.1) * e.0.hypot(e.1) {
                return vec![]; // parallel; overlaps are found by the end points
            }
            let s = ((q1.0 - p1.0) * e.1 - (q1.1 - p1.1) * e.0) / den;
            vec![(p1.0 + s * d.0, p1.1 + s * d.1)]
        }
        (EdgeKind::Line(p1, p2), EdgeKind::Arc { c, a, b, rot, .. }) | (EdgeKind::Arc { c, a, b, rot, .. }, EdgeKind::Line(p1, p2)) => {
            // |X0 + s·D|² = 1 in the ellipse's frame scaled to the unit circle
            let (x0, y0) = local(*p1, *c, *rot);
            let (x1, y1) = local(*p2, *c, *rot);
            let (x0, y0, dx, dy) = (x0 / a, y0 / b, (x1 - x0) / a, (y1 - y0) / b);
            let qa = dx * dx + dy * dy;
            let qb = 2.0 * (x0 * dx + y0 * dy);
            let qc = x0 * x0 + y0 * y0 - 1.0;
            let disc = qb * qb - 4.0 * qa * qc;
            let at = |s: f64| (p1.0 + s * (p2.0 - p1.0), p1.1 + s * (p2.1 - p1.1));
            if disc < -1e-12 * qb * qb.max(qa) {
                vec![]
            } else if disc <= 1e-12 * (qb * qb).max(qa * qa) {
                vec![at(-qb / (2.0 * qa))] // tangent
            } else {
                let r = disc.sqrt();
                vec![at((-qb - r) / (2.0 * qa)), at((-qb + r) / (2.0 * qa))]
            }
        }
        (EdgeKind::Arc { t0, t1, .. }, EdgeKind::Arc { c, a, b, rot, .. }) => {
            // sign changes (and touching minima) of v's implicit function along u
            let e = Edge { kind: u.clone(), left: 0, right: 0 };
            let g = |s: f64| {
                let (x, y) = local(e.at(s), *c, *rot);
                (x / a).powi(2) + (y / b).powi(2) - 1.0
            };
            let n = ((t1 - t0).abs() * 128.0 / PI).ceil().max(16.0) as usize;
            let vals: Vec<f64> = (0..=n).map(|k| g(k as f64 / n as f64)).collect();
            let mut out = Vec::new();
            for k in 0..n {
                let (mut lo, mut hi) = (k as f64 / n as f64, (k + 1) as f64 / n as f64);
                let (glo, ghi) = (vals[k], vals[k + 1]);
                if glo == 0.0 {
                    out.push(e.at(lo));
                } else if (glo < 0.0) != (ghi < 0.0) && ghi != 0.0 {
                    let neg_lo = glo < 0.0;
                    for _ in 0..80 {
                        let m = 0.5 * (lo + hi);
                        if (g(m) < 0.0) == neg_lo {
                            lo = m;
                        } else {
                            hi = m;
                        }
                    }
                    out.push(e.at(0.5 * (lo + hi)));
                } else if k > 0 && k + 1 < n && vals[k].abs() < vals[k - 1].abs() && vals[k].abs() <= vals[k + 1].abs() {
                    // a local minimum of |g|: the curves may touch; golden-section search
                    let (mut l, mut h) = ((k - 1) as f64 / n as f64, (k + 1) as f64 / n as f64);
                    let r = 0.5 * (5f64.sqrt() - 1.0);
                    for _ in 0..100 {
                        let (m1, m2) = (h - r * (h - l), l + r * (h - l));
                        if g(m1).abs() < g(m2).abs() {
                            h = m2;
                        } else {
                            l = m1;
                        }
                    }
                    let s = 0.5 * (l + h);
                    if g(s).abs() < 1e-10 {
                        out.push(e.at(s));
                    }
                }
            }
            out
        }
    }
}

/// The decomposed geometry of shapes whose boundaries cross or touch: the plane cut by all
/// boundaries into minimal regions (faces), found by tracing the faces of the planar graph
/// of the boundary pieces; `selected` says which faces belong to the geometry, from the shapes
/// containing each. Faces are numbered by the first shape containing them, then from the
/// bottom up and left to right; edges are the boundary pieces in shape order. `None` when no
/// two boundaries meet (the nested-or-apart case, numbered as before).
fn decsg_crossing(shapes: &[Shape], selected: &dyn Fn(&[bool]) -> bool) -> Result<Option<Geometry>> {
    let mut curves: Vec<Curve> = shapes.iter().enumerate().flat_map(|(i, s)| s.edges().into_iter().map(move |k| Curve { kind: k, shape: i, cuts: vec![0.0, 1.0] })).collect();
    let mut b = (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY);
    for c in &curves {
        for k in 0..=16 {
            let p = c.at(k as f64 / 16.0);
            b = (b.0.min(p.0), b.1.max(p.0), b.2.min(p.1), b.3.max(p.1));
        }
    }
    let ext = (b.1 - b.0).max(b.3 - b.2).max(1e-300);
    let tol = 1e-10 * ext;
    let mut met = false;
    let nc = curves.len();
    for i in 0..nc {
        for j in i + 1..nc {
            if curves[i].shape == curves[j].shape {
                continue;
            }
            let mut pts = meeting_points(&curves[i].kind, &curves[j].kind);
            // the ends of each lying on the other (touching corners, shared sides)
            pts.extend([curves[i].at(0.0), curves[i].at(1.0), curves[j].at(0.0), curves[j].at(1.0)]);
            for p in pts {
                if let (Some(si), Some(sj)) = (curves[i].param_of(p, tol * 10.0), curves[j].param_of(p, tol * 10.0)) {
                    curves[i].cuts.push(si);
                    curves[j].cuts.push(sj);
                    met = true;
                }
            }
        }
    }
    if !met {
        return Ok(None);
    }
    // vertices (merged within 1e-9 of the extent) and the boundary pieces between them
    let mut verts: Vec<Pt> = Vec::new();
    let mut vertex = |p: Pt| -> usize {
        if let Some(k) = verts.iter().position(|q| (q.0 - p.0).abs() <= 1e-9 * ext && (q.1 - p.1).abs() <= 1e-9 * ext) {
            return k;
        }
        verts.push(p);
        verts.len() - 1
    };
    struct Piece {
        kind: EdgeKind,
        a: usize,
        b: usize,
    }
    let mut pieces: Vec<Piece> = Vec::new();
    for c in &mut curves {
        c.cuts.sort_by(f64::total_cmp);
        c.cuts.dedup_by(|x, y| (*x - *y).abs() < 1e-12);
        for w in c.cuts.windows(2) {
            let (s0, s1) = (w[0], w[1]);
            let (a, b) = (vertex(c.at(s0)), vertex(c.at(s1)));
            if a == b {
                continue;
            }
            let kind = match &c.kind {
                EdgeKind::Line(..) => EdgeKind::Line(c.at(s0), c.at(s1)),
                EdgeKind::Arc { c: cen, a: ra, b: rb, rot, t0, t1 } => EdgeKind::Arc { c: *cen, a: *ra, b: *rb, rot: *rot, t0: t0 + s0 * (t1 - t0), t1: t0 + s1 * (t1 - t0) },
            };
            let mid = Edge { kind: kind.clone(), left: 0, right: 0 }.at(0.5);
            // a piece already there (a side shared by two shapes) is kept once
            let dup = pieces.iter().any(|q| {
                (q.a == a && q.b == b || q.a == b && q.b == a) && {
                    let m = Edge { kind: q.kind.clone(), left: 0, right: 0 }.at(0.5);
                    (m.0 - mid.0).hypot(m.1 - mid.1) <= 1e-7 * ext
                }
            });
            if !dup {
                pieces.push(Piece { kind, a, b });
            }
        }
    }
    for p in &mut pieces {
        if let EdgeKind::Line(..) = p.kind {
            p.kind = EdgeKind::Line(verts[p.a], verts[p.b]);
        }
    }
    // half-edges: 2k runs along piece k, 2k + 1 against it
    let nh = 2 * pieces.len();
    let edge_of = |k: usize| Edge { kind: pieces[k].kind.clone(), left: 0, right: 0 };
    let point = |h: usize, s: f64| edge_of(h / 2).at(if h.is_multiple_of(2) { s } else { 1.0 - s });
    let from = |h: usize| if h.is_multiple_of(2) { pieces[h / 2].a } else { pieces[h / 2].b };
    // the direction leaving the start vertex (towards a point just along the curve, which
    // also tells apart curves that leave tangentially)
    let angle = |h: usize| {
        let (p, q) = (point(h, 0.0), point(h, 1e-3));
        (q.1 - p.1).atan2(q.0 - p.0)
    };
    let mut out: Vec<Vec<usize>> = vec![Vec::new(); verts.len()];
    for h in 0..nh {
        out[from(h)].push(h);
    }
    for v in &mut out {
        v.sort_by(|&x, &y| angle(x).total_cmp(&angle(y)));
    }
    // next half-edge around the face on the left: at the end vertex, the outgoing half-edge
    // just clockwise of the way back
    let next = |h: usize| {
        let twin = h ^ 1;
        let around = &out[from(twin)];
        let k = around.iter().position(|&x| x == twin).unwrap();
        around[(k + around.len() - 1) % around.len()]
    };
    let mut cycle_of = vec![usize::MAX; nh];
    let mut cycles: Vec<Vec<usize>> = Vec::new();
    for h0 in 0..nh {
        if cycle_of[h0] != usize::MAX {
            continue;
        }
        let mut cyc = Vec::new();
        let mut h = h0;
        while cycle_of[h] == usize::MAX {
            cycle_of[h] = cycles.len();
            cyc.push(h);
            h = next(h);
        }
        cycles.push(cyc);
    }
    let outline = |cyc: &[usize]| -> Vec<Pt> {
        let mut pts = Vec::new();
        for &h in cyc {
            let n = if matches!(pieces[h / 2].kind, EdgeKind::Arc { .. }) { 32 } else { 1 };
            for k in 0..n {
                pts.push(point(h, k as f64 / n as f64));
            }
        }
        pts
    };
    let polys: Vec<Vec<Pt>> = cycles.iter().map(|c| outline(c)).collect();
    let areas: Vec<f64> = polys.iter().map(|p| signed_area(p)).collect();
    // a point just left of a half-edge's middle
    let probe = |h: usize| {
        let e = edge_of(h / 2);
        let len = e.length();
        let m = e.at(0.5);
        let (nx, ny) = e.normal_right(0.5);
        let eps = (1e-6 * ext).min(1e-3 * len);
        let sign = if h.is_multiple_of(2) { -1.0 } else { 1.0 };
        (m.0 + sign * eps * nx, m.1 + sign * eps * ny)
    };
    // faces: one per counter-clockwise cycle; a clockwise cycle (a hole, or the outside)
    // belongs to the smallest counter-clockwise cycle around a point just left of it
    let mut face_of_cycle = vec![usize::MAX; cycles.len()];
    let mut faces: Vec<usize> = Vec::new(); // the cycle of each face
    for (k, a) in areas.iter().enumerate() {
        if *a > 0.0 {
            face_of_cycle[k] = faces.len();
            faces.push(k);
        }
    }
    for k in 0..cycles.len() {
        if areas[k] > 0.0 {
            continue;
        }
        let p = probe(cycles[k][0]);
        let owner = (0..cycles.len()).filter(|&j| areas[j] > 0.0 && point_in_polygon(&polys[j], p)).min_by(|&x, &y| areas[x].total_cmp(&areas[y]));
        face_of_cycle[k] = owner.map_or(usize::MAX, |j| face_of_cycle[j]);
    }
    // which faces belong to the geometry, by the shapes around a point inside each
    let n = shapes.len();
    let mut keep: Vec<(usize, Pt, usize)> = Vec::new(); // (first shape, probe point, face)
    for (f, &k) in faces.iter().enumerate() {
        let h = *cycles[k].iter().max_by(|&&x, &&y| edge_of(x / 2).length().total_cmp(&edge_of(y / 2).length())).unwrap();
        let p = probe(h);
        let inside: Vec<bool> = shapes.iter().map(|s| s.contains(p)).collect();
        if inside.iter().any(|&x| x) && selected(&inside) {
            keep.push((inside.iter().position(|&x| x).unwrap_or(n), p, f));
        }
    }
    if keep.is_empty() {
        return Err(Error::msg("decsg: the set formula leaves an empty region"));
    }
    keep.sort_by(|x, y| x.0.cmp(&y.0).then(x.1 .1.total_cmp(&y.1 .1)).then(x.1 .0.total_cmp(&y.1 .0)));
    let mut number = vec![0usize; faces.len()];
    for (i, k) in keep.iter().enumerate() {
        number[k.2] = i + 1;
    }
    let face_num = |h: usize| match face_of_cycle[cycle_of[h]] {
        usize::MAX => 0,
        f => number[f],
    };
    let mut edges = Vec::new();
    for (k, p) in pieces.iter().enumerate() {
        let (left, right) = (face_num(2 * k), face_num(2 * k + 1));
        if left != right {
            edges.push(Edge { kind: p.kind.clone(), left, right });
        }
    }
    Ok(Some(Geometry { edges, faces: keep.len() }))
}

/// `csgdel(dl)`: the borders between faces removed, each set of faces that touch merged into one
/// (numbered by its lowest face); `csgdel(dl, bl)` removes only the borders in `bl` (edge numbers).
pub fn csgdel(g: &Geometry, borders: Option<&[usize]>) -> Result<Geometry> {
    let mut parent: Vec<usize> = (0..=g.faces).collect();
    fn root(p: &mut [usize], mut x: usize) -> usize {
        while p[x] != x {
            p[x] = p[p[x]];
            x = p[x];
        }
        x
    }
    let remove: Vec<bool> = match borders {
        None => g.edges.iter().map(|e| e.left > 0 && e.right > 0).collect(),
        Some(list) => {
            let mut r = vec![false; g.edges.len()];
            for &k in list {
                if k == 0 || k > g.edges.len() {
                    return Err(Error::msg(format!("csgdel: there is no edge {k} (the geometry has {})", g.edges.len())));
                }
                let e = &g.edges[k - 1];
                if e.left == 0 || e.right == 0 {
                    return Err(Error::msg(format!("csgdel: edge {k} is on the outer boundary, not a border between faces")));
                }
                r[k - 1] = true;
            }
            r
        }
    };
    for (e, &r) in g.edges.iter().zip(&remove) {
        if r {
            let (a, b) = (root(&mut parent, e.left), root(&mut parent, e.right));
            parent[a.max(b)] = a.min(b);
        }
    }
    let mut number = vec![0usize; g.faces + 1];
    let mut faces = 0;
    for f in 1..=g.faces {
        let r = root(&mut parent, f);
        if number[r] == 0 {
            faces += 1;
            number[r] = faces;
        }
        number[f] = number[r];
    }
    let edges = g
        .edges
        .iter()
        .zip(&remove)
        .filter_map(|(e, &r)| {
            let (left, right) = (number[e.left], number[e.right]);
            (!r && left != right).then(|| Edge { kind: e.kind.clone(), left, right })
        })
        .collect();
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pde::mesh;

    fn circle(x: f64, y: f64, r: f64) -> Shape {
        Shape::Ellipse { c: (x, y), a: r, b: r, rot: 0.0 }
    }

    fn rect(x0: f64, x1: f64, y0: f64, y1: f64) -> Shape {
        Shape::Polygon(vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1)])
    }

    fn names(n: usize) -> Vec<String> {
        (1..=n).map(|k| format!("S{k}")).collect()
    }

    /// The area of each face of a fine mesh of the geometry.
    fn face_areas(g: &Geometry, h: f64) -> Vec<f64> {
        let m = mesh::generate(g, h).unwrap();
        let mut a = vec![0.0; g.faces];
        for (e, &f) in m.tface.iter().enumerate() {
            a[f - 1] += m.area(e);
        }
        a
    }

    fn lens(r1: f64, r2: f64, d: f64) -> f64 {
        // the area common to two circles at distance d
        let a1 = r1 * r1 * ((d * d + r1 * r1 - r2 * r2) / (2.0 * d * r1)).acos();
        let a2 = r2 * r2 * ((d * d + r2 * r2 - r1 * r1) / (2.0 * d * r2)).acos();
        a1 + a2 - 0.5 * ((-d + r1 + r2) * (d + r1 - r2) * (d - r1 + r2) * (d + r1 + r2)).sqrt()
    }

    #[test]
    fn overlapping_circles_give_three_faces() {
        let (r1, r2, d) = (1.0, 0.8, 1.2);
        let shapes = [circle(0.0, 0.0, r1), circle(d, 0.0, r2)];
        let g = decsg(&shapes, None, &names(2)).unwrap();
        assert_eq!(g.faces, 3);
        // every edge borders a face, and each circle is cut in two at the crossing points (plus
        // its own four quarter points that stay)
        assert!(g.edges.iter().all(|e| e.left != e.right));
        let lens = lens(r1, r2, d);
        let mut a = face_areas(&g, 0.02);
        a.sort_by(f64::total_cmp);
        let mut want = [PI * r1 * r1 - lens, PI * r2 * r2 - lens, lens];
        want.sort_by(f64::total_cmp);
        for (x, w) in a.iter().zip(&want) {
            assert!((x - w).abs() < 2e-3 * w, "{a:?} against {want:?}");
        }
        // intersection and difference by a formula
        let i = decsg(&shapes, Some("S1*S2"), &names(2)).unwrap();
        assert_eq!(i.faces, 1);
        assert!((face_areas(&i, 0.02)[0] - lens).abs() < 2e-3 * lens);
        let dif = decsg(&shapes, Some("S1-S2"), &names(2)).unwrap();
        assert!((face_areas(&dif, 0.02)[0] - (PI - lens)).abs() < 2e-3 * PI);
        // and csgdel merges the union into one face, the circle-circle arcs inside dropped
        let u = csgdel(&g, None).unwrap();
        assert_eq!(u.faces, 1);
        assert!(u.edges.iter().all(|e| e.left == 1 && e.right == 0 || e.left == 0 && e.right == 1));
        let total: f64 = face_areas(&u, 0.02).iter().sum();
        assert!((total - (PI * (r1 * r1 + r2 * r2) - lens)).abs() < 3e-3 * total);
    }

    #[test]
    fn a_polygon_across_an_ellipse_and_touching_shapes() {
        // a rotated ellipse with a wide, flat triangle through it
        let e = Shape::Ellipse { c: (0.0, 0.0), a: 1.0, b: 0.5, rot: 0.3 };
        let t = Shape::Polygon(vec![(-1.5, -0.1), (1.5, -0.1), (0.0, 0.2)]);
        let both = [e, t];
        let g = decsg(&both, None, &names(2)).unwrap();
        // the ellipse above and below the triangle (2), the common part (1), the triangle's
        // two tips outside the ellipse (2)
        assert_eq!(g.faces, 5, "{:?}", g.edges.iter().map(|e| (e.left, e.right)).collect::<Vec<_>>());
        let total: f64 = face_areas(&g, 0.02).iter().sum();
        let tri = signed_area(&[(-1.5, -0.1), (1.5, -0.1), (0.0, 0.2)]);
        let common = face_areas(&decsg(&both, Some("S1*S2"), &names(2)).unwrap(), 0.02)[0];
        assert!((total - (PI * 0.5 + tri - common)).abs() < 3e-3 * total, "{total} {common}");
        let tips = decsg(&both, Some("S2-S1"), &names(2)).unwrap();
        assert_eq!(tips.faces, 2);
        // two squares sharing a side, and a third touching the second at one corner
        let s = [rect(0.0, 1.0, 0.0, 1.0), rect(1.0, 2.0, 0.0, 1.0), rect(2.0, 3.0, 1.0, 2.0)];
        let g = decsg(&s, None, &names(3)).unwrap();
        assert_eq!(g.faces, 3);
        // the shared side is one edge between faces 1 and 2; the rest are outer edges
        let inner: Vec<&Edge> = g.edges.iter().filter(|e| e.left > 0 && e.right > 0).collect();
        assert_eq!(inner.len(), 1);
        assert_eq!(g.edges.len(), 11); // 4 + 3 + 4 (the shared side once)
        for (x, w) in face_areas(&g, 0.1).iter().zip([1.0, 1.0, 1.0]) {
            assert!((x - w).abs() < 1e-12);
        }
    }

    #[test]
    fn nested_shapes_keep_their_numbering() {
        // no boundary meets another: the old path (shape order)
        let g = decsg(&[rect(0.0, 2.0, 0.0, 2.0), circle(1.0, 1.0, 0.5)], None, &names(2)).unwrap();
        assert_eq!(g.faces, 2);
        assert_eq!(g.edges.len(), 8);
        assert!(g.edges[..4].iter().all(|e| e.left == 1 && e.right == 0));
        assert!(g.edges[4..].iter().all(|e| e.left == 2 && e.right == 1));
    }
}
