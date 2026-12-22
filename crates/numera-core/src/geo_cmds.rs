//! Map commands: `geoplot`, `geoscatter`, `geodensityplot`, `geobasemap`, `geolimits`.
//!
//! They take latitude before longitude, as MATLAB, and build ordinary figures whose
//! series hold (longitude, latitude) in degrees with [`GeoAxes`] set; the projection,
//! the degree ticks and the basemap are applied when the figure is drawn (plot/geo.rs).
//! `geoplot(S)` draws the shapes `readgeojson` reads: a struct array with fields `Lat`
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
    Basemap::parse(s).ok_or_else(|| Error::msg(format!("unknown basemap \"{s}\"")).hint("use \"countries\" (land and borders), \"coastlines\" or \"none\""))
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

/// `geoplot(S)` for shapes read from GeoJSON: lines and outlines in one colour, points as
/// markers.
fn shapes_figure(s: &crate::containers::StructArray, rest: &[Value]) -> Result<Figure> {
    let (Some(_), Some(_)) = (s.field_index("Lat"), s.field_index("Lon")) else {
        return Err(Error::msg("geoplot(S) needs a struct with fields Lat and Lon").hint("as readgeojson(\"file.geojson\") gives it"));
    };
    let mut fig = Figure { grid: true, ..Default::default() };
    let colour = crate::plot::PALETTE[0].to_string();
    for k in 0..s.numel() {
        let lat = s.get(k, "Lat").map(Value::to_matrix).transpose()?.unwrap_or_else(crate::matrix::Matrix::empty);
        let lon = s.get(k, "Lon").map(Value::to_matrix).transpose()?.unwrap_or_else(crate::matrix::Matrix::empty);
        if lat.numel() != lon.numel() {
            return Err(Error::msg(format!("shape {} has {} latitudes and {} longitudes", k + 1, lat.numel(), lon.numel())));
        }
        let point = s.get(k, "Type").and_then(text).is_some_and(|t| t.ends_with("Point"));
        let kind = if point { PlotKind::Scatter } else { PlotKind::Line };
        fig.series.push(Series { x: lon.data, y: lat.data, label: None, kind });
        fig.styles.push(Style { color: Some(colour.clone()), ..Default::default() });
    }
    if fig.series.is_empty() {
        return Err(Error::msg("the struct holds no shapes"));
    }
    crate::plot_cmds::apply_image_options(&mut fig, rest)?;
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
    it.register(
        "geoplot",
        "geoplot(lat, lon) — a line on a map (latitude first, degrees), over land, coastlines and country borders (Natural Earth 1:110m);\n  line specs and options as plot: geoplot(lat, lon, \"r-o\", \"LineWidth\", 2); several lines: geoplot(lat1, lon1, lat2, lon2).\n  Map options: \"Projection\", \"equirectangular\" (default) | \"mercator\"; \"Basemap\", \"countries\" (default) | \"coastlines\" | \"none\".\n  geoplot(S) draws the shapes of readgeojson(\"file.geojson\").",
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
        "geoscatter(lat, lon) — markers on a map (latitude first, degrees); marker specs and options as scatter,\n  e.g. geoscatter(lat, lon, \"r^\"); \"Projection\" and \"Basemap\" as geoplot",
        |it, a, _| {
            let (a, o) = take_map_options(a)?;
            if a.len() >= 3 && text(&a[2]).is_none() {
                return Err(Error::msg("geoscatter takes lat, lon and then a marker spec or options").hint("per-point sizes and colours are not supported yet; to colour by value, use geodensityplot(lat, lon, w) or several geoscatter calls with hold on"));
            }
            let fig = xy_figure(swap_pairs(a, "geoscatter")?, PlotKind::Scatter)?;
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
                            w.data
                        } else {
                            return Err(Error::msg("the weights must be one per point"));
                        }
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
                None => return Ok(vec![Value::Str(g.basemap.name().into())]),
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
