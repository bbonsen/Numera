//! Plot elements beyond x/y series. Each kind is drawn by its own module.

/// How a gridded scalar field is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldKind {
    /// Contour lines (`contour`).
    Contour,
    /// Filled bands between contour levels (`contourf`).
    Filled,
    /// One coloured cell per value (`imagesc`, `heatmap`).
    Image,
}

/// A scalar field `z` sampled on a grid: `z[j * x.len() + i]` is the value at `(x[i], y[j])`.
#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub x: Vec<f64>,
    pub y: Vec<f64>,
    pub z: Vec<f64>,
    pub kind: FieldKind,
    /// Contour levels; empty picks about ten "nice" levels.
    pub levels: Vec<f64>,
    /// Write each cell's value in it (heatmaps).
    pub annotate: bool,
    pub colorbar: bool,
}

/// A 3-D plot: a surface `z(x, y)` (`surf`, `mesh`) and/or lines and points in space
/// (`plot3`, `scatter3`), drawn in one box in an orthographic projection. All the 3-D
/// layers of a figure (made under `hold on`) share that box.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Surface {
    /// The grid; empty when the layer has only curves.
    pub x: Vec<f64>,
    pub y: Vec<f64>,
    /// `z[j * x.len() + i]` at `(x[i], y[j])`.
    pub z: Vec<f64>,
    /// Wire frame only (`mesh`) instead of filled faces.
    pub mesh: bool,
    /// View azimuth and elevation in degrees, as in MATLAB's `view(az, el)`.
    pub az: f64,
    pub el: f64,
    /// Lines and points in space (`plot3`, `scatter3`).
    pub curves: Vec<Curve3>,
    /// Triangles (`trisurf`, `trimesh`): corners as indices into `x`, `y`, `z`, which then
    /// hold one point each instead of a grid.
    pub tri: Vec<[usize; 3]>,
    /// One value per point, colouring the faces instead of their height: with `tri` a solution
    /// on a tetrahedral mesh (`tetramesh(T, X, c)`); on a grid `surf(X, Y, Z, C)`, laid out as `z`.
    pub cdata: Vec<f64>,
    /// Faces without outlines (slices through a mesh, whose cut triangles mean nothing).
    pub smooth: bool,
    /// One colour for every face ("#rrggbb") instead of the colour scale: with `tri` shaded by
    /// how it faces the viewer (the geometry or mesh of a solid, `pdegplot`/`pdemesh`); on a grid
    /// `"FaceColor"`.
    pub fill: Option<String>,
    /// `"EdgeColor"`: `"none"` (no outlines) or "#rrggbb"; None: the standard outlines.
    pub edge: Option<String>,
    /// `"LineWidth"` of the outlines (of a mesh's wires).
    pub edge_width: Option<f64>,
    /// With `tri`: a region number per triangle (a solid's geometry faces); edges between
    /// regions, and edges of the surface, are drawn dark.
    pub regions: Vec<usize>,
    /// Text at points in space (face labels "F1", …), drawn on top: point, the outward normal
    /// of the face it names (hidden when the face is turned away; zero: always shown), text.
    pub labels: Vec<([f64; 3], [f64; 3], String)>,
    /// `"FaceAlpha"`: opacity of the faces, 0–1 (None: opaque). The faces behind show through,
    /// drawn back to front.
    pub alpha: Option<f64>,
    /// A parametric surface (`surf(X, Y, Z)` with X and Y not a meshgrid, `sphere`): rows ×
    /// columns of points, row by row, in `x`, `y` and `z`, joined to their neighbours by faces.
    pub pgrid: Option<(usize, usize)>,
}

impl Surface {
    /// Does the layer have a grid to draw faces from?
    pub fn has_grid(&self) -> bool {
        if let Some((r, c)) = self.pgrid {
            return self.tri.is_empty() && r >= 2 && c >= 2 && self.x.len().min(self.y.len()).min(self.z.len()) >= r * c;
        }
        self.tri.is_empty() && self.x.len() >= 2 && self.y.len() >= 2 && self.z.len() >= self.x.len() * self.y.len()
    }
}

/// A line or a set of points in space.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Curve3 {
    pub x: Vec<f64>,
    pub y: Vec<f64>,
    pub z: Vec<f64>,
    /// Colour, line style (`dash: None` with a marker draws points only), marker and sizes.
    pub style: super::Style,
    /// Draw the line between the points (`plot3`); `scatter3` draws markers only.
    pub line: bool,
    /// `scatter3(x, y, z, s)`: marker areas in points² (one, or one per point); empty: the style's size.
    pub sizes: Vec<f64>,
    /// `scatter3(x, y, z, s, c)` with one value per point: coloured through the colormap;
    /// a line with one value (`contour3`) takes that value's colour.
    pub values: Vec<f64>,
    /// One colour per point (`scatter3(x, y, z, s, C)` with C an n×3 matrix of RGB rows).
    pub rgb: Vec<String>,
    /// Filled markers (`scatter3(…, "filled")`); outlines otherwise.
    pub filled: bool,
    pub label: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pie {
    pub values: Vec<f64>,
    pub labels: Vec<String>,
}

/// Box-and-whisker summaries (or violins) of several groups, at x = 1, 2, …
#[derive(Clone, Debug, PartialEq)]
pub struct Boxes {
    pub groups: Vec<Vec<f64>>,
    /// Draw a density outline with the quartiles inside instead of a box.
    pub violin: bool,
    /// Kernel bandwidth for violins; None for Silverman's rule.
    pub bandwidth: Option<f64>,
}

/// Arrows (u, v) at points (x, y).
#[derive(Clone, Debug, PartialEq)]
pub struct Quiver {
    pub x: Vec<f64>,
    pub y: Vec<f64>,
    pub u: Vec<f64>,
    pub v: Vec<f64>,
    /// Arrow length multiplier; 0 scales automatically so arrows do not overlap.
    pub scale: f64,
    pub label: Option<String>,
}

/// Points joined by a line with symmetric vertical error bars.
#[derive(Clone, Debug, PartialEq)]
pub struct ErrorBar {
    pub x: Vec<f64>,
    pub y: Vec<f64>,
    pub err: Vec<f64>,
    pub label: Option<String>,
}

/// Histogram bars: `counts[k]` between `edges[k]` and `edges[k + 1]`.
#[derive(Clone, Debug, PartialEq)]
pub struct Hist {
    pub edges: Vec<f64>,
    pub counts: Vec<f64>,
    pub label: Option<String>,
}

/// The pixels of a raster, row by row from the first.
#[derive(Clone, Debug, PartialEq)]
pub enum Pixels {
    /// True colour: 4 bytes per pixel.
    Rgba(Vec<u8>),
    /// Values coloured with the figure's colormap from `lo` to `hi` when drawn (so a later
    /// `colormap(...)` recolours them); NaN is transparent.
    Scaled { values: Vec<f64>, lo: f64, hi: f64 },
    /// Values 1, 2, … pick colours of the figure's colormap directly (`image(C)`): the
    /// rows of a custom map, or 256 steps of a named one. NaN is transparent.
    Indexed(Vec<f64>),
}

/// A pixel image (`imshow`, `image`). Pixel centres run from `x.0` to `x.1` and from
/// `y.0` (row 1) to `y.1`.
#[derive(Clone, Debug, PartialEq)]
pub struct Raster {
    pub width: usize,
    pub height: usize,
    pub pixels: Pixels,
    pub x: (f64, f64),
    pub y: (f64, f64),
    /// Show the colormap beside the plot (`colorbar`); grey and indexed pixels only.
    pub colorbar: bool,
}

impl Raster {
    /// Outer edges [x0, x1, y0, y1] of the first and last pixels.
    pub fn edges(&self) -> [f64; 4] {
        let half = |(a, b): (f64, f64), n: usize| if n > 1 { (b - a) / (n - 1) as f64 / 2.0 } else { 0.5 };
        let (hx, hy) = (half(self.x, self.width), half(self.y, self.height));
        [self.x.0 - hx, self.x.1 + hx, self.y.0 - hy, self.y.1 + hy]
    }
}

/// How the markers of a [`Bubbles`] layer are coloured.
#[derive(Clone, Debug, PartialEq)]
pub enum BubbleColors {
    /// All in the layer's colour.
    One,
    /// One value per point, through the figure's colormap (`scatter(x, y, s, c)`).
    Values(Vec<f64>),
    /// One `#rrggbb` per point (an N×3 matrix of RGB rows).
    Rgb(Vec<String>),
}

/// Markers with a size and colour per point: `scatter(x, y, s, c)`, `geoscatter`,
/// `bubblechart`.
#[derive(Clone, Debug, PartialEq)]
pub struct Bubbles {
    pub x: Vec<f64>,
    pub y: Vec<f64>,
    /// Marker areas in points² (MATLAB's `S`; 36 is the usual marker), one per point.
    pub sizes: Vec<f64>,
    pub colors: BubbleColors,
    /// Solid markers; otherwise outlines.
    pub filled: bool,
    pub marker: super::Marker,
    pub label: Option<String>,
    /// Show the colormap beside the plot (`colorbar`); colours by value only.
    pub colorbar: bool,
}

impl Bubbles {
    /// The range of the colour values.
    pub fn crange(&self) -> (f64, f64) {
        match &self.colors {
            BubbleColors::Values(v) => {
                let (a, b) = span(v);
                if !a.is_finite() {
                    (0.0, 1.0)
                } else if b - a < 1e-300 {
                    (a - 0.5, b + 0.5)
                } else {
                    (a, b)
                }
            }
            _ => (0.0, 1.0),
        }
    }
}

/// Filled shapes: `fill(x, y, c)`, the polygons of `geoplot(S)`. Each shape is one or
/// more rings separated by NaN; rings inside others are holes (even-odd filling).
#[derive(Clone, Debug, PartialEq)]
pub struct Polygons {
    /// (x, y) of each shape.
    pub shapes: Vec<(Vec<f64>, Vec<f64>)>,
    /// One value per shape, coloured through the colormap; otherwise the layer colour.
    pub values: Option<Vec<f64>>,
    /// Opacity of the faces, 0–1.
    pub face_alpha: f64,
    /// Outline colour (`#rrggbb`), `None` for the layer colour, `Some("none")` for none.
    pub edge: Option<String>,
    pub label: Option<String>,
    pub colorbar: bool,
}

impl Polygons {
    /// The range of the colour values.
    pub fn crange(&self) -> (f64, f64) {
        let (a, b) = span(self.values.as_deref().unwrap_or(&[]));
        if !a.is_finite() {
            (0.0, 1.0)
        } else if b - a < 1e-300 {
            (a - 0.5, b + 0.5)
        } else {
            (a, b)
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Layer {
    Field(Field),
    Surface(Surface),
    Pie(Pie),
    Boxes(Boxes),
    Quiver(Quiver),
    ErrorBar(ErrorBar),
    Hist(Hist),
    Raster(Raster),
    Bubbles(Bubbles),
    Polygons(Polygons),
}

fn span(v: &[f64]) -> (f64, f64) {
    v.iter().filter(|x| x.is_finite()).fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), &x| (a.min(x), b.max(x)))
}

/// Cell edges around centres `c` (uniform spacing assumed at the ends).
pub(crate) fn cell_edges(c: &[f64]) -> Vec<f64> {
    match c.len() {
        0 => vec![],
        1 => vec![c[0] - 0.5, c[0] + 0.5],
        n => {
            let mut e = Vec::with_capacity(n + 1);
            e.push(c[0] - (c[1] - c[0]) / 2.0);
            for k in 0..n - 1 {
                e.push((c[k] + c[k + 1]) / 2.0);
            }
            e.push(c[n - 1] + (c[n - 1] - c[n - 2]) / 2.0);
            e
        }
    }
}

impl Field {
    /// Range of the finite values.
    pub fn zrange(&self) -> (f64, f64) {
        let (a, b) = span(&self.z);
        if !a.is_finite() {
            (0.0, 1.0)
        } else if b - a < 1e-300 {
            (a - 0.5, b + 0.5)
        } else {
            (a, b)
        }
    }
    /// Contour levels: the given ones, or nice values strictly inside the range.
    pub fn levels(&self) -> Vec<f64> {
        if !self.levels.is_empty() {
            return self.levels.clone();
        }
        let (a, b) = self.zrange();
        super::ticks(a, b, 10).into_iter().filter(|l| *l > a && *l < b).collect()
    }
}

impl Layer {
    /// Data extent (xmin, xmax, ymin, ymax) on cartesian axes, if the layer uses them.
    pub fn bounds(&self) -> Option<[f64; 4]> {
        let b = match self {
            Layer::Field(f) => {
                let (x, y) = if f.kind == FieldKind::Image { (cell_edges(&f.x), cell_edges(&f.y)) } else { (f.x.clone(), f.y.clone()) };
                let ((a, b), (c, d)) = (span(&x), span(&y));
                [a, b, c, d]
            }
            Layer::Boxes(b) => {
                let all: Vec<f64> = b.groups.iter().flatten().copied().collect();
                let (c, d) = span(&all);
                [0.5, b.groups.len() as f64 + 0.5, c, d]
            }
            Layer::Quiver(q) => {
                let k = super::marks::quiver_scale(q);
                let xs: Vec<f64> = q.x.iter().chain(q.x.iter().zip(&q.u).map(|(x, u)| x + k * u).collect::<Vec<_>>().iter()).copied().collect();
                let ys: Vec<f64> = q.y.iter().chain(q.y.iter().zip(&q.v).map(|(y, v)| y + k * v).collect::<Vec<_>>().iter()).copied().collect();
                let ((a, b), (c, d)) = (span(&xs), span(&ys));
                [a, b, c, d]
            }
            Layer::ErrorBar(e) => {
                let lo: Vec<f64> = e.y.iter().zip(&e.err).map(|(y, d)| y - d.abs()).collect();
                let hi: Vec<f64> = e.y.iter().zip(&e.err).map(|(y, d)| y + d.abs()).collect();
                let (a, b) = span(&e.x);
                [a, b, span(&lo).0, span(&hi).1]
            }
            Layer::Hist(h) => {
                let ((a, b), (_, d)) = (span(&h.edges), span(&h.counts));
                [a, b, 0.0, d]
            }
            Layer::Raster(r) => {
                let [a, b, c, d] = r.edges();
                [a.min(b), a.max(b), c.min(d), c.max(d)]
            }
            Layer::Bubbles(b) => {
                let ((a, bb), (c, d)) = (span(&b.x), span(&b.y));
                [a, bb, c, d]
            }
            Layer::Polygons(p) => {
                let xs: Vec<f64> = p.shapes.iter().flat_map(|s| s.0.iter().copied()).collect();
                let ys: Vec<f64> = p.shapes.iter().flat_map(|s| s.1.iter().copied()).collect();
                let ((a, b), (c, d)) = (span(&xs), span(&ys));
                [a, b, c, d]
            }
            Layer::Surface(_) | Layer::Pie(_) => return None,
        };
        b.iter().all(|v| v.is_finite()).then_some(b)
    }

    /// No padding around the data (fields fill the plot area).
    pub fn tight(&self) -> bool {
        matches!(self, Layer::Field(_) | Layer::Raster(_))
    }

    /// The y range includes 0 (bars standing on the axis).
    pub fn baseline(&self) -> bool {
        matches!(self, Layer::Hist(_))
    }

    pub fn label(&self) -> Option<&str> {
        match self {
            Layer::Quiver(q) => q.label.as_deref(),
            Layer::ErrorBar(e) => e.label.as_deref(),
            Layer::Hist(h) => h.label.as_deref(),
            Layer::Bubbles(b) => b.label.as_deref(),
            Layer::Polygons(p) => p.label.as_deref(),
            _ => None,
        }
    }

    /// The colorbar this layer wants: value range and, for filled contours, the band edges.
    pub(crate) fn colorbar(&self, cmap: &super::Colormap) -> Option<super::field::Colorbar> {
        match self {
            Layer::Field(f) if f.colorbar => {
                let (lo, hi) = f.zrange();
                let bands = if f.kind == FieldKind::Filled { Some(f.levels()) } else { None };
                Some(super::field::Colorbar { lo, hi, bands })
            }
            Layer::Bubbles(b) if b.colorbar && matches!(b.colors, BubbleColors::Values(_)) => {
                let (lo, hi) = b.crange();
                Some(super::field::Colorbar { lo, hi, bands: None })
            }
            Layer::Polygons(p) if p.colorbar && p.values.is_some() => {
                let (lo, hi) = p.crange();
                Some(super::field::Colorbar { lo, hi, bands: None })
            }
            Layer::Raster(r) if r.colorbar => match &r.pixels {
                Pixels::Scaled { lo, hi, .. } => Some(super::field::Colorbar { lo: *lo, hi: if hi > lo { *hi } else { lo + 1.0 }, bands: None }),
                // values 1..n pick colours: one band per colour of a custom map
                Pixels::Indexed(_) => Some(match cmap.colors() {
                    Some(c) => super::field::Colorbar { lo: 0.5, hi: c.len() as f64 + 0.5, bands: Some((1..c.len()).map(|k| k as f64 + 0.5).collect()) },
                    None => super::field::Colorbar { lo: 1.0, hi: 256.0, bands: None },
                }),
                Pixels::Rgba(_) => None,
            },
            _ => None,
        }
    }

    /// A hash of the data, for unique SVG ids.
    pub(crate) fn hash(&self) -> u64 {
        let v: Vec<&[f64]> = match self {
            Layer::Field(f) => vec![&f.x, &f.y, &f.z],
            Layer::Surface(s) => {
                let mut v: Vec<&[f64]> = vec![&s.x, &s.y, &s.z];
                for c in &s.curves {
                    v.extend([c.x.as_slice(), &c.y, &c.z]);
                }
                v
            }
            Layer::Pie(p) => vec![&p.values],
            Layer::Boxes(b) => b.groups.iter().map(|g| g.as_slice()).collect(),
            Layer::Quiver(q) => vec![&q.x, &q.y, &q.u, &q.v],
            Layer::ErrorBar(e) => vec![&e.x, &e.y, &e.err],
            Layer::Hist(h) => vec![&h.edges, &h.counts],
            Layer::Polygons(p) => p.shapes.iter().flat_map(|s| [s.0.as_slice(), s.1.as_slice()]).chain(p.values.as_deref()).collect(),
            Layer::Bubbles(b) => match &b.colors {
                BubbleColors::Values(c) => vec![&b.x, &b.y, &b.sizes, c],
                _ => vec![&b.x, &b.y, &b.sizes],
            },
            Layer::Raster(r) => {
                return match &r.pixels {
                    Pixels::Rgba(b) => super::fnv(b.chunks(8).map(|c| c.iter().fold(0u64, |a, &b| a << 8 | b as u64)).chain([r.width as u64])),
                    Pixels::Scaled { values, lo, hi } => super::fnv(values.iter().chain([lo, hi]).map(|x| x.to_bits()).chain([r.width as u64])),
                    Pixels::Indexed(values) => super::fnv(values.iter().map(|x| x.to_bits()).chain([r.width as u64, 1])),
                }
            }
        };
        super::fnv(v.into_iter().flatten().map(|x| x.to_bits()))
    }
}
