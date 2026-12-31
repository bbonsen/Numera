//! Map commands: `geoplot`, `geoscatter`, `geodensityplot`, `geobasemap`, `geolimits`.
//!
//! They take latitude before longitude, as MATLAB, and build ordinary figures whose
//! series hold (longitude, latitude) in degrees with [`GeoAxes`] set; the projection,
//! the degree ticks and the basemap are applied when the figure is drawn (plot/geo.rs).
//! `geoplot(S)` draws the shapes `readgeojson` reads (polygons filled): a struct array with fields `Lat`
//! and `Lon` (NaN between parts) and `Type`.

use crate::error::{Error, Result};
use crate::interp::Interpreter;
use crate::plot::geo::{self, Basemap, GeoAxes, Projection};
use crate::plot::{Figure, Layer, PlotKind, Series, Style};
use crate::plot_cmds::{is_option_key, str_of, xy_figure};
use crate::value::Value;

/// The map options of a call, taken out of its arguments.
#[derive(Default)]
struct MapOpts {
    projection: Option<Projection>,
    basemap: Option<Basemap>,
}

fn text(v: &Value) -> Option<String> {
    match v {
        Value::Str(s) | Value::Char(s) => Some(s.clone()),
        _ => None,
    }
}

/// Remove `"Projection", p` and `"Basemap", b` from the arguments.
fn take_map_options(a: Vec<Value>) -> Result<(Vec<Value>, MapOpts)> {
    let mut out = Vec::with_capacity(a.len());
    let mut o = MapOpts::default();
    let mut it = a.into_iter();
    while let Some(v) = it.next() {
        match text(&v).map(|s| s.to_lowercase()).as_deref() {
            Some("projection") => {
                let s = it.next().as_ref().and_then(text).ok_or_else(|| Error::msg("\"Projection\" needs a name, e.g. \"mercator\""))?;
                o.projection = Some(Projection::parse(&s).ok_or_else(|| Error::msg(format!("unknown projection \"{s}\"")).hint("use \"equirectangular\" or \"mercator\""))?);
            }
            Some("basemap") => {
                let s = it.next().as_ref().and_then(text).ok_or_else(|| Error::msg("\"Basemap\" needs a name, e.g. \"coastlines\""))?;
                o.basemap = Some(parse_basemap(&s)?);
            }
            _ => out.push(v),
        }
    }
    Ok((out, o))
}

fn parse_basemap(s: &str) -> Result<Basemap> {
    Basemap::parse(s).ok_or_else(|| {
        let custom = geo::tiles::names();
        let extra = if custom.is_empty() { String::from("; tiles from a folder are added with addCustomBasemap") } else { format!(", or a tile folder added with addCustomBasemap: {}", custom.join(", ")) };
        Error::msg(format!("unknown basemap \"{s}\"")).hint(format!("use \"countries\" (land and borders), \"coastlines\" or \"none\"{extra}"))
    })
}

/// `addCustomBasemap(name, "folder/{z}/{x}/{y}.png", …)`.
fn add_basemap(a: &[Value]) -> Result<()> {
    let usage = || Error::msg("give addCustomBasemap(name, \"folder/{z}/{x}/{y}.png\")").hint("the folder holds map tiles (Web Mercator, as OpenStreetMap) saved on this computer");
    let (Some(name), Some(template)) = (a.first().and_then(text), a.get(1).and_then(text)) else { return Err(usage()) };
    if Basemap::parse(&name).is_some_and(|b| !matches!(b, Basemap::Tiles(_))) || name.trim().is_empty() {
        return Err(Error::msg(format!("\"{name}\" is the name of a built-in basemap")).hint("pick another name"));
    }
    let lower = template.to_lowercase();
    if ["http:", "https:", "ftp:", "//"].iter().any(|p| lower.starts_with(p)) {
        return Err(Error::msg("Numera reads map tiles from a folder on this computer; it does not download them")
            .hint("save the tiles first (respecting the tile server's terms of use), then give their path, e.g. \"tiles/{z}/{x}/{y}.png\""));
    }
    if !(template.contains("{z}") && template.contains("{x}") && (template.contains("{y}") || template.contains("{-y}"))) {
        return Err(Error::msg("the tile path needs {z}, {x} and {y}").hint("e.g. \"tiles/{z}/{x}/{y}.png\"; {-y} counts rows from the south (TMS)"));
    }
    // the folder before the first {…} must exist; it is kept absolute so a later cd
    // does not lose it
    let head = &template[..template.find('{').unwrap_or(0)];
    let split = head.rfind(['/', '\\']).map_or(0, |k| k + 1);
    let (dir, rest) = template.split_at(split);
    let dir = if dir.is_empty() { "." } else { dir };
    let full = std::fs::canonicalize(dir).map_err(|_| {
        Error::msg(format!("there is no folder \"{dir}\"")).hint(format!("paths are relative to the working directory ({})", std::env::current_dir().map(|d| d.display().to_string()).unwrap_or_default()))
    })?;
    let full = full.display().to_string();
    let full = full.strip_prefix(r"\\?\").map(str::to_string).unwrap_or(full);
    let template = format!("{}/{rest}", full.trim_end_matches(['/', '\\']));
    let mut set = geo::tiles::TileSet { name, template, max_zoom: 19, attribution: String::new() };
    for kv in a[2..].chunks(2) {
        let key = kv.first().and_then(text).unwrap_or_default().to_lowercase();
        let val = kv.get(1).ok_or_else(|| Error::msg(format!("option \"{key}\" needs a value")))?;
        match key.as_str() {
            "attribution" => set.attribution = str_of(val, "the attribution")?,
            "maxzoomlevel" => {
                let z = val.as_scalar()?;
                if !(0.0..=25.0).contains(&z) {
                    return Err(Error::msg("MaxZoomLevel is between 0 and 25"));
                }
                set.max_zoom = z as u8;
            }
            "displayname" => {}
            _ => return Err(Error::msg(format!("unknown option \"{key}\"")).hint("use \"Attribution\" and \"MaxZoomLevel\"")),
        }
    }
    geo::tiles::add(set);
    Ok(())
}

/// `lat, lon` pairs become `lon, lat` (x, y) for the plot code; text and option values
/// are passed on as they are.
fn swap_pairs(a: Vec<Value>, what: &str) -> Result<Vec<Value>> {
    let mut out = Vec::with_capacity(a.len());
    let mut pending: Vec<Value> = Vec::new();
    let mut it = a.into_iter().peekable();
    let flush = |pending: &mut Vec<Value>, out: &mut Vec<Value>| -> Result<()> {
        if pending.len() % 2 == 1 {
            return Err(Error::msg(format!("{what} needs latitude and longitude in pairs")).hint(format!("e.g. {what}(lat, lon) or {what}(lat1, lon1, \"r\", lat2, lon2)")));
        }
        for p in pending.chunks(2) {
            check_degrees(&p[0], &p[1])?;
            out.push(p[1].clone());
            out.push(p[0].clone());
        }
        pending.clear();
        Ok(())
    };
    while let Some(v) = it.next() {
        match text(&v) {
            Some(s) if is_option_key(&s) || crate::plot::parse_linespec(&s).is_none() => {
                flush(&mut pending, &mut out)?;
                out.push(Value::Str(s));
                // the rest are name/value options
                out.extend(it.by_ref().map(|v| match v {
                    Value::Char(s) => Value::Str(s),
                    v => v,
                }));
            }
            Some(s) => {
                flush(&mut pending, &mut out)?;
                out.push(Value::Str(s));
            }
            None => pending.push(v),
        }
    }
    flush(&mut pending, &mut out)?;
    Ok(out)
}

fn check_degrees(lat: &Value, lon: &Value) -> Result<()> {
    let (la, lo) = (lat.to_matrix()?, lon.to_matrix()?);
    if la.data.iter().any(|v| v.abs() > 90.0) {
        return Err(Error::msg("latitudes must be between -90 and 90 degrees").hint("give the latitude first: geoplot(lat, lon)"));
    }
    if lo.data.iter().any(|v| v.abs() > 540.0) {
        return Err(Error::msg("longitudes must be in degrees (-180 to 180)"));
    }
    Ok(())
}

/// Longitudes into -180..180.
fn wrap_lon(x: f64) -> f64 {
    if (-180.0..=180.0).contains(&x) { x } else { (x + 180.0).rem_euclid(360.0) - 180.0 }
}

fn finish(mut fig: Figure, o: &MapOpts) -> Figure {
    for s in &mut fig.series {
        s.x.iter_mut().for_each(|v| *v = wrap_lon(*v));
    }
    for l in &mut fig.layers {
        match l {
            Layer::Bubbles(b) => b.x.iter_mut().for_each(|v| *v = wrap_lon(*v)),
            Layer::Polygons(p) => p.shapes.iter_mut().for_each(|s| s.0.iter_mut().for_each(|v| *v = wrap_lon(*v))),
            _ => {}
        }
    }
    fig.geo = Some(GeoAxes { projection: o.projection.unwrap_or_default(), basemap: o.basemap.unwrap_or_default(), projected: false });
    fig.axis_equal = true;
    fig.grid = true;
    fig
}

/// Push a map figure; under `hold on` an earlier map keeps its projection and basemap
/// unless this call names them.
fn push_map(it: &mut Interpreter, fig: Figure, o: &MapOpts) {
    it.push_figure(fig);
    if o.projection.is_some() || o.basemap.is_some() {
        if let Ok(f) = it.current_axes() {
            if let Some(g) = &mut f.geo {
                g.projection = o.projection.unwrap_or(g.projection);
                g.basemap = o.basemap.unwrap_or(g.basemap);
            }
        }
    }
}

/// `geoplot(S)` for shapes read from GeoJSON: polygons filled (see-through, or coloured
/// by `ColorData`), lines in one colour, points as markers.
fn shapes_figure(s: &crate::containers::StructArray, rest: &[Value]) -> Result<Figure> {
    let (Some(_), Some(_)) = (s.field_index("Lat"), s.field_index("Lon")) else {
        return Err(Error::msg("geoplot(S) needs a struct with fields Lat and Lon").hint("as readgeojson(\"file.geojson\") gives it"));
    };
    let o = crate::plot_cmds::polygon_options(rest)?;
    // ColorData: one number per shape, or the name of a numeric property
    let data: Option<Vec<f64>> = match &o.color_data {
        None => None,
        Some(Value::Str(name) | Value::Char(name)) => Some(
            (0..s.numel())
                .map(|k| match s.get(k, "Properties") {
                    Some(Value::Struct(p)) => p.get(0, name).and_then(|v| v.as_scalar().ok()).unwrap_or(f64::NAN),
                    _ => f64::NAN,
                })
                .collect(),
        ),
        Some(v) => {
            let m = v.to_matrix()?;
            if m.numel() != s.numel() {
                return Err(Error::msg(format!("ColorData has {} values for {} shapes", m.numel(), s.numel())).hint("give one value per shape, or the name of a property: \"ColorData\", \"pop_est\""));
            }
            Some(m.data.to_vec())
        }
    };
    if let (Some(d), Some(Value::Str(name) | Value::Char(name))) = (&data, &o.color_data) {
        if d.iter().all(|v| v.is_nan()) {
            return Err(Error::msg(format!("no shape has a numeric property \"{name}\"")).hint("S(1).Properties lists the properties"));
        }
    }
    let mut fig = Figure { grid: true, ..Default::default() };
    let colour = crate::plot::PALETTE[0].to_string();
    let mut shapes = Vec::new();
    let mut values = Vec::new();
    for k in 0..s.numel() {
        let lat = s.get(k, "Lat").map(Value::to_matrix).transpose()?.unwrap_or_else(crate::matrix::Matrix::empty);
        let lon = s.get(k, "Lon").map(Value::to_matrix).transpose()?.unwrap_or_else(crate::matrix::Matrix::empty);
        if lat.numel() != lon.numel() {
            return Err(Error::msg(format!("shape {} has {} latitudes and {} longitudes", k + 1, lat.numel(), lon.numel())));
        }
        let ty = s.get(k, "Type").and_then(text).unwrap_or_default();
        if ty.ends_with("Polygon") {
            shapes.push((lon.data.into_vec(), lat.data.into_vec()));
            values.push(data.as_ref().map_or(f64::NAN, |d| d[k]));
            continue;
        }
        let kind = if ty.ends_with("Point") { PlotKind::Scatter } else { PlotKind::Line };
        fig.series.push(Series { x: lon.data.to_vec(), y: lat.data.to_vec(), label: None, kind });
        fig.styles.push(Style { color: Some(colour.clone()), ..Default::default() });
    }
    if !shapes.is_empty() {
        let face = o.face.clone().unwrap_or_else(|| colour.clone());
        let by_value = data.is_some();
        let alpha = if face == "none" { 0.0 } else { o.face_alpha.unwrap_or(if by_value { 0.9 } else { 0.35 }) };
        let edge = o.edge.clone().or_else(|| by_value.then(|| "nm:coast".to_string()));
        fig.layers.push(Layer::Polygons(crate::plot::Polygons { shapes, values: data.map(|_| values), face_alpha: alpha, edge, label: o.label.clone(), colorbar: false }));
        fig.layer_styles.push(Style { color: Some(if face == "none" { colour } else { face }), ..Default::default() });
    }
    if fig.series.is_empty() && fig.layers.is_empty() {
        return Err(Error::msg("the struct holds no shapes"));
    }
    crate::plot_cmds::apply_image_options(&mut fig, &o.rest)?;
    Ok(fig)
}

/// A latitude or longitude range `[lo hi]`.
fn range(v: &Value, what: &str, limit: f64) -> Result<(f64, f64)> {
    let m = v.to_matrix()?;
    match m.data.as_slice() {
        [a, b] if a < b && a.abs() <= limit && b.abs() <= limit => Ok((*a, *b)),
        _ => Err(Error::msg(format!("the {what} limits are [low high] within ±{limit} degrees"))),
    }
}

pub fn register(it: &mut Interpreter) {
    register_rasters(it);
    it.register(
        "addCustomBasemap",
        "addCustomBasemap(name, \"folder/{z}/{x}/{y}.png\") — use map tiles saved on this computer as a basemap: geobasemap name,\n  or \"Basemap\", name. The folder holds the usual Web Mercator tile pyramid (as OpenStreetMap; PNG or JPEG); nothing is\n  downloaded. Options \"Attribution\", text (credit shown on the map) and \"MaxZoomLevel\", n",
        |_, a, _| {
            add_basemap(&a)?;
            Ok(vec![])
        },
    );
    it.register("removeCustomBasemap", "removeCustomBasemap(name) — forget a basemap added with addCustomBasemap", |_, a, _| {
        let name = a.first().and_then(text).ok_or_else(|| Error::msg("give the basemap's name: removeCustomBasemap(\"osm\")"))?;
        if !geo::tiles::remove(&name) {
            return Err(Error::msg(format!("there is no custom basemap \"{name}\"")));
        }
        Ok(vec![])
    });
    it.register(
        "geoplot",
        "geoplot(lat, lon) — a line on a map (latitude first, degrees), over land, coastlines and country borders (Natural Earth 1:50m);\n  line specs and options as plot: geoplot(lat, lon, \"r-o\", \"LineWidth\", 2); several lines: geoplot(lat1, lon1, lat2, lon2).\n  Map options: \"Projection\", \"equirectangular\" (default) | \"mercator\"; \"Basemap\", \"countries\" (default) | \"coastlines\" | \"none\".\n  geoplot(S) draws the shapes of readgeojson(\"file.geojson\"), polygons filled: options \"FaceColor\", \"FaceAlpha\" (0.35),\n  \"EdgeColor\", and \"ColorData\" (one value per shape, or a property name such as \"pop_est\") to colour them by value.",
        |it, a, _| {
            let (a, o) = take_map_options(a)?;
            let fig = match a.first() {
                Some(Value::Struct(s)) => shapes_figure(s, &a[1..])?,
                _ => xy_figure(swap_pairs(a, "geoplot")?, PlotKind::Line)?,
            };
            push_map(it, finish(fig, &o), &o);
            Ok(vec![])
        },
    );
    it.register(
        "geoscatter",
        "geoscatter(lat, lon) — markers on a map (latitude first, degrees); marker specs and options as scatter,\n  e.g. geoscatter(lat, lon, \"r^\"); geoscatter(lat, lon, s, c, \"filled\") sizes (points²) and colours each marker\n  (one value per point through the colormap, or RGB rows), as scatter; \"Projection\" and \"Basemap\" as geoplot",
        |it, a, _| {
            let (a, o) = take_map_options(a)?;
            let fig = if crate::plot_cmds::is_bubble_call(&a) {
                check_degrees(&a[0], &a[1])?;
                let mut a = a;
                a.swap(0, 1);
                crate::plot_cmds::bubbles_figure(a)?
            } else {
                xy_figure(swap_pairs(crate::plot_cmds::strip_filled(a, PlotKind::Scatter), "geoscatter")?, PlotKind::Scatter)?
            };
            push_map(it, finish(fig, &o), &o);
            Ok(vec![])
        },
    );
    for name in ["geodensityplot", "geodensity"] {
        it.register(
            name,
            "geodensityplot(lat, lon) — how densely points lie on a map, as a coloured surface (transparent where there are few);\n  geodensityplot(lat, lon, w) weighs the points; options \"Radius\", km (spread of each point; default from the data),\n  \"colormap\", name, \"Projection\", \"Basemap\". colorbar shows the scale (relative density).",
            |it, a, _| {
                let (a, o) = take_map_options(a)?;
                let (lat, lon) = match (a.first(), a.get(1)) {
                    (Some(la), Some(lo)) if text(la).is_none() && text(lo).is_none() => (la.to_matrix()?, lo.to_matrix()?),
                    _ => return Err(Error::msg("give geodensityplot(lat, lon)").hint("latitude first, in degrees")),
                };
                if lat.numel() != lon.numel() {
                    return Err(Error::msg(format!("{} latitudes but {} longitudes", lat.numel(), lon.numel())));
                }
                check_degrees(&a[0], &a[1])?;
                let mut rest = &a[2..];
                let w = match rest.first() {
                    Some(v) if text(v).is_none() => {
                        rest = &rest[1..];
                        let w = v.to_matrix()?;
                        if w.numel() == 1 {
                            vec![w.data[0]; lat.numel()]
                        } else if w.numel() == lat.numel() {
                            w.data.into_vec()
                        } else {
                            return Err(Error::msg("the weights must be one per point"));
                        }.to_vec().to_vec()
                    }
                    _ => vec![1.0; lat.numel()],
                };
                let mut radius: Option<f64> = None;
                let mut opts = Vec::new();
                let mut k = 0;
                while k < rest.len() {
                    if text(&rest[k]).is_some_and(|s| s.eq_ignore_ascii_case("radius")) {
                        let r = rest.get(k + 1).ok_or_else(|| Error::msg("\"Radius\" needs a distance in km"))?.as_scalar()?;
                        if !(r > 0.0 && r.is_finite()) {
                            return Err(Error::msg("the radius must be a positive number of km"));
                        }
                        radius = Some(r);
                        k += 2;
                    } else {
                        opts.push(rest[k].clone());
                        k += 1;
                    }
                }
                let lon: Vec<f64> = lon.data.iter().map(|&x| wrap_lon(x)).collect();
                let radius = radius.unwrap_or_else(|| default_radius(&lat.data, &lon));
                let (raster, _) = geo::density(&lat.data, &lon, &w, radius, 240).ok_or_else(|| Error::msg("no points with finite latitude, longitude and weight"))?;
                let mut fig = Figure { grid: true, ..Default::default() };
                fig.colormap = crate::plot::Colormap::parse("hot_r").expect("a colormap");
                fig.layers.push(Layer::Raster(raster));
                fig.layer_styles.push(Style { opacity: Some(0.75), ..Default::default() });
                crate::plot_cmds::apply_image_options(&mut fig, &opts)?;
                push_map(it, finish(fig, &o), &o);
                Ok(vec![])
            },
        );
    }
    it.register(
        "geobasemap",
        "geobasemap name — what the current map shows under its data: \"countries\" (land, coastlines and borders),\n  \"coastlines\" or \"none\";\n  geobasemap() returns the current one",
        |it, a, _| {
            let f = it.current_axes()?;
            let Some(g) = &mut f.geo else {
                return Err(Error::msg("the current plot is not a map").hint("make one first with geoplot, geoscatter or geodensityplot"));
            };
            match a.first() {
                Some(v) => g.basemap = parse_basemap(&str_of(v, "the basemap")?)?,
                None => return Ok(vec![Value::Str(g.basemap.name())]),
            }
            Ok(vec![])
        },
    );
    it.register(
        "geolimits",
        "geolimits(latlim, lonlim) — the part of the current map shown, e.g. geolimits([35 60], [-12 30]);\n  geolimits(\"auto\") fits the data again; [latlim, lonlim] = geolimits() returns them",
        |it, a, _| {
            let f = it.current_axes()?;
            let Some(g) = f.geo else {
                return Err(Error::msg("the current plot is not a map").hint("make one first with geoplot, geoscatter or geodensityplot"));
            };
            match a.as_slice() {
                [] => {
                    let [x0, x1, y0, y1] = geo::auto_limits(f, g.projection);
                    let (la, lo) = (f.ylim.unwrap_or((y0, y1)), f.xlim.unwrap_or((x0, x1)));
                    let row = |(a, b): (f64, f64)| Value::Num(crate::matrix::Matrix::row_vec(vec![a, b]));
                    Ok(vec![row(la), row(lo)])
                }
                [v] if text(v).is_some_and(|s| s.eq_ignore_ascii_case("auto")) => {
                    f.xlim = None;
                    f.ylim = None;
                    Ok(vec![])
                }
                [la, lo] => {
                    f.ylim = Some(range(la, "latitude", 90.0)?);
                    f.xlim = Some(range(lo, "longitude", 180.0)?);
                    Ok(vec![])
                }
                _ => Err(Error::msg("give geolimits(latlim, lonlim), e.g. geolimits([35 60], [-12 30])")),
            }
        },
    );
}

/// A spread that shows structure: about a twentieth of the data's extent, between 5 and
/// 500 km.
fn default_radius(lat: &[f64], lon: &[f64]) -> f64 {
    let fold = |v: &[f64]| v.iter().filter(|v| v.is_finite()).fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), &v| (a.min(v), b.max(v)));
    let ((a0, a1), (o0, o1)) = (fold(lat), fold(lon));
    if !a0.is_finite() {
        return 50.0;
    }
    let mid = (a0 + a1) / 2.0;
    let diag = geo::distance_km(a0, o0, a1, o1).max(geo::distance_km(mid, o0, mid, o1));
    (diag / 20.0).clamp(5.0, 500.0)
}

// ---------------------------------------------------------------- raster references

/// Where a raster lies: MATLAB's raster reference objects, kept as a struct
/// (`readgeoraster`, `georefcells`, `maprefcells`).
#[derive(Clone, Debug, PartialEq)]
pub struct RasterRef {
    /// Longitude and latitude (true) or map x and y (false).
    pub geographic: bool,
    /// West–east (or x) limits: outer edges for cells, first and last samples for postings.
    pub xlim: (f64, f64),
    /// South–north (or y) limits.
    pub ylim: (f64, f64),
    /// Rows, columns.
    pub size: (usize, usize),
    /// Cells (each value covers an area) or postings (each value is a point).
    pub cells: bool,
    /// Row 1 is the northern (top) edge; otherwise the southern.
    pub north_first: bool,
    /// Column 1 is the western edge; otherwise the eastern.
    pub west_first: bool,
    /// The EPSG code of the coordinate system, when known.
    pub epsg: Option<u32>,
}

impl RasterRef {
    /// Pixel centres: (first, last column) and (row 1, last row).
    pub fn centres(&self) -> ((f64, f64), (f64, f64)) {
        let (h, w) = self.size;
        let ends = |(a, b): (f64, f64), n: usize, forward: bool| {
            let half = if self.cells { (b - a) / n.max(1) as f64 / 2.0 } else { 0.0 };
            let (a, b) = (a + half, b - half);
            if forward { (a, b) } else { (b, a) }
        };
        (ends(self.xlim, w, self.west_first), ends(self.ylim, h, !self.north_first))
    }

    /// The reference as a struct with MATLAB's property names.
    pub fn to_value(&self) -> Value {
        use crate::containers::{struct_val, StructArray};
        use crate::matrix::Matrix;
        let row = |v: Vec<f64>| Value::Num(Matrix::row_vec(v));
        let (h, w) = self.size;
        let (lim_x, lim_y, ext_x, ext_y) = match (self.geographic, self.cells) {
            (true, true) => ("LongitudeLimits", "LatitudeLimits", "CellExtentInLongitude", "CellExtentInLatitude"),
            (true, false) => ("LongitudeLimits", "LatitudeLimits", "SampleSpacingInLongitude", "SampleSpacingInLatitude"),
            (false, true) => ("XWorldLimits", "YWorldLimits", "CellExtentInWorldX", "CellExtentInWorldY"),
            (false, false) => ("XWorldLimits", "YWorldLimits", "SampleSpacingInWorldX", "SampleSpacingInWorldY"),
        };
        let step = |(a, b): (f64, f64), n: usize| (b - a) / if self.cells { n.max(1) } else { n.max(2) - 1 } as f64;
        let (first, second) = ((lim_y, self.ylim), (lim_x, self.xlim));
        let (first, second) = if self.geographic { (first, second) } else { (second, first) };
        let fields = vec![
            (first.0.to_string(), row(vec![first.1 .0, first.1 .1])),
            (second.0.to_string(), row(vec![second.1 .0, second.1 .1])),
            ("RasterSize".to_string(), row(vec![h as f64, w as f64])),
            ("RasterInterpretation".to_string(), Value::Str(if self.cells { "cells" } else { "postings" }.into())),
            ("ColumnsStartFrom".to_string(), Value::Str(if self.north_first { "north" } else { "south" }.into())),
            ("RowsStartFrom".to_string(), Value::Str(if self.west_first { "west" } else { "east" }.into())),
            (ext_y.to_string(), Value::Num(Matrix::scalar(step(self.ylim, h)))),
            (ext_x.to_string(), Value::Num(Matrix::scalar(step(self.xlim, w)))),
            ("CoordinateSystemType".to_string(), Value::Str(if self.geographic { "geographic" } else { "planar" }.into())),
            ("EPSG".to_string(), Value::Num(self.epsg.map(|c| Matrix::scalar(c as f64)).unwrap_or_else(Matrix::empty))),
        ];
        struct_val(StructArray::scalar(fields))
    }

    /// Read a reference struct back (from `readgeoraster` or `georefcells`).
    pub fn from_value(v: &Value) -> Result<RasterRef> {
        let Value::Struct(s) = v else {
            return Err(Error::msg("the raster reference must be a struct").hint("as readgeoraster or georefcells gives it"));
        };
        let pair = |name: &str| -> Option<Result<(f64, f64)>> {
            s.get(0, name).map(|v| {
                let m = v.to_matrix()?;
                match m.data.as_slice() {
                    [a, b] => Ok((*a, *b)),
                    _ => Err(Error::msg(format!("{name} must be [low high]"))),
                }
            })
        };
        let (geographic, xlim, ylim) = match (pair("LongitudeLimits"), pair("LatitudeLimits"), pair("XWorldLimits"), pair("YWorldLimits")) {
            (Some(x), Some(y), _, _) => (true, x?, y?),
            (_, _, Some(x), Some(y)) => (false, x?, y?),
            _ => return Err(Error::msg("the raster reference needs LatitudeLimits and LongitudeLimits (or XWorldLimits and YWorldLimits)")),
        };
        let size = s.get(0, "RasterSize").map(Value::to_matrix).transpose()?.map(|m| m.data);
        let size = match size.as_deref() {
            Some([h, w, ..]) if *h >= 1.0 && *w >= 1.0 => (*h as usize, *w as usize),
            _ => return Err(Error::msg("the raster reference needs RasterSize [rows cols]")),
        };
        let word = |name: &str| s.get(0, name).and_then(text).map(|t| t.to_lowercase());
        Ok(RasterRef {
            geographic,
            xlim,
            ylim,
            size,
            cells: word("RasterInterpretation").as_deref() != Some("postings"),
            north_first: word("ColumnsStartFrom").as_deref() == Some("north"),
            west_first: word("RowsStartFrom").as_deref() != Some("east"),
            epsg: s.get(0, "EPSG").and_then(|v| v.as_scalar().ok()).filter(|c| c.is_finite()).map(|c| c as u32),
        })
    }

    /// A raster layer showing `A` at this reference.
    pub fn raster(&self, a: &Value, what: &str) -> Result<crate::plot::Raster> {
        let img = crate::imaging::channels(a, what)?;
        if (img.rows(), img.cols()) != self.size {
            return Err(Error::msg(format!(
                "the raster is {}×{} but its reference is for {}×{}",
                img.rows(),
                img.cols(),
                self.size.0,
                self.size.1
            )));
        }
        let (x, y) = self.centres();
        let (lo, hi) = if img.ch.len() >= 3 {
            img.range()
        } else {
            let f = img.ch[0].data.iter().filter(|v| v.is_finite()).fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), &v| (a.min(v), b.max(v)));
            if f.0.is_finite() { f } else { (0.0, 1.0) }
        };
        Ok(crate::imaging::raster(&img.ch[..img.ch.len().min(3)], lo, hi, x, y))
    }
}

/// `georefcells(latlim, lonlim, size, …)` and the other three constructors.
fn make_ref(a: &[Value], geographic: bool, cells: bool, name: &str) -> Result<Value> {
    let usage = || {
        let (l1, l2) = if geographic { ("latlim", "lonlim") } else { ("xlim", "ylim") };
        Error::msg(format!("give {name}({l1}, {l2}, rasterSize)")).hint(format!("e.g. {name}([40 60], [-10 30], [200 400]); rasterSize may also be size(A)"))
    };
    if a.len() < 3 || a.len().is_multiple_of(2) {
        return Err(usage());
    }
    let lim = |v: &Value| -> Result<(f64, f64)> {
        match v.to_matrix()?.data.as_slice() {
            [p, q] if p < q => Ok((*p, *q)),
            _ => Err(usage()),
        }
    };
    let (first, second) = (lim(&a[0])?, lim(&a[1])?);
    let (xlim, ylim) = if geographic { (second, first) } else { (first, second) };
    if geographic && (ylim.0 < -90.0 || ylim.1 > 90.0) {
        return Err(Error::msg("latitude limits must lie within ±90 degrees"));
    }
    let size = match a[2].to_matrix()?.data.as_slice() {
        [h, w, ..] if *h >= 1.0 && *w >= 1.0 => (*h as usize, *w as usize),
        _ => return Err(usage()),
    };
    let mut r = RasterRef { geographic, xlim, ylim, size, cells, north_first: false, west_first: true, epsg: None };
    for kv in a[3..].chunks(2) {
        let key = text(&kv[0]).unwrap_or_default().to_lowercase();
        let val = text(&kv[1]).unwrap_or_default().to_lowercase();
        match (key.as_str(), val.as_str()) {
            ("columnsstartfrom", "north") => r.north_first = true,
            ("columnsstartfrom", "south") => r.north_first = false,
            ("rowsstartfrom", "west") => r.west_first = true,
            ("rowsstartfrom", "east") => r.west_first = false,
            _ => return Err(Error::msg(format!("unknown {name} option \"{key}\" = \"{val}\"")).hint("use \"ColumnsStartFrom\", \"north\"/\"south\" or \"RowsStartFrom\", \"west\"/\"east\"")),
        }
    }
    Ok(r.to_value())
}

pub(crate) fn register_rasters(it: &mut Interpreter) {
    macro_rules! help {
        ($n:literal, geo) => {
            concat!("R = ", $n, "(latlim, lonlim, rasterSize) — a reference saying where a raster lies on the globe, for geoshow(A, R);\n  row 1 is the southern edge unless \"ColumnsStartFrom\", \"north\" is given")
        };
        ($n:literal, map) => {
            concat!("R = ", $n, "(xlim, ylim, rasterSize) — a reference saying where a raster lies in map x and y, for mapshow(A, R);\n  row 1 is at the lowest y unless \"ColumnsStartFrom\", \"north\" is given")
        };
    }
    let all: [(&'static str, bool, bool, &'static str); 4] = [
        ("georefcells", true, true, help!("georefcells", geo)),
        ("georefpostings", true, false, help!("georefpostings", geo)),
        ("maprefcells", false, true, help!("maprefcells", map)),
        ("maprefpostings", false, false, help!("maprefpostings", map)),
    ];
    for (name, geographic, cells, help) in all {
        it.register(name, help, move |_, a, _| Ok(vec![make_ref(&a, geographic, cells, name)?]));
    }
    it.register(
        "geoshow",
        "geoshow(A, R) — show a raster on a map: A is a grid of values (coloured by the colormap) or an RGB image,\n  R the reference from readgeoraster or georefcells. Rasters in Web Mercator (EPSG:3857) are placed too.\n  Options: \"Projection\", \"Basemap\" (as geoplot) and image options such as \"AlphaData\"",
        |it, a, _| {
            let (a, o) = take_map_options(a)?;
            let [img, r, rest @ ..] = a.as_slice() else {
                return Err(Error::msg("give geoshow(A, R)").hint("[A, R] = readgeoraster(\"file.tif\") gives both"));
            };
            let rf = RasterRef::from_value(r)?;
            let mut raster = rf.raster(img, "geoshow's raster")?;
            if !rf.geographic {
                if rf.epsg != Some(3857) {
                    return Err(Error::msg("this raster is in map x and y, not latitude and longitude")
                        .hint("show it with mapshow(A, R); geoshow places only geographic and Web Mercator (EPSG:3857) rasters"));
                }
                raster = geo::from_web_mercator(&raster);
            }
            let mut fig = Figure { grid: true, ..Default::default() };
            fig.layers.push(Layer::Raster(raster));
            crate::plot_cmds::apply_image_options(&mut fig, rest)?;
            push_map(it, finish(fig, &o), &o);
            Ok(vec![])
        },
    );
    it.register(
        "mapshow",
        "mapshow(A, R) — show a raster in map x and y (metres, feet, …) from readgeoraster or maprefcells, equal axes",
        |it, a, _| {
            let [img, r, rest @ ..] = a.as_slice() else {
                return Err(Error::msg("give mapshow(A, R)").hint("[A, R] = readgeoraster(\"file.tif\") gives both"));
            };
            let rf = RasterRef::from_value(r)?;
            let mut fig = Figure { axis_equal: true, ..Default::default() };
            fig.layers.push(Layer::Raster(rf.raster(img, "mapshow's raster")?));
            crate::plot_cmds::apply_image_options(&mut fig, rest)?;
            it.push_figure(fig);
            Ok(vec![])
        },
    );
}

