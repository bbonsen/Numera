//! Maps: geographic axes (`geoplot`, `geoscatter`, `geodensityplot`).
//!
//! A map figure keeps its data in degrees: series x is the longitude, y the latitude
//! (and `ylim` is in latitude). When it is drawn, [`Figure::projected`] makes a copy in
//! map coordinates: x stays the longitude, y becomes the projected latitude, in degrees
//! at the equator. The axes then show degree ticks (30°N, 15°W), and the basemap (land,
//! coastlines, country borders from a small bundled outline of the world) is drawn
//! under the data. The interactive readout gets the projection through the axes marker
//! (`data-time="lon lat"` or `"lon mercator"`).
//!
//! The outline (`geodata/world.txt`) is made with Natural Earth's 1:50m land and
//! country boundary lines (public domain, naturalearthdata.com), simplified by
//! `scripts/world-outline.py`.

use super::layer::{Layer, Pixels, Raster};
use super::{Axes, Figure};
use std::fmt::Write;
use std::sync::OnceLock;

/// Latitudes beyond this are not shown in the Mercator projection (as web maps).
pub const MERCATOR_LIMIT: f64 = 85.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Projection {
    /// Plate carrée: x = longitude, y = latitude.
    #[default]
    Equirectangular,
    /// y = ln(tan(45° + φ/2)) in degrees; angles are kept, areas grow towards the poles.
    Mercator,
}

impl Projection {
    pub fn parse(s: &str) -> Option<Projection> {
        match s.to_lowercase().as_str() {
            "equirectangular" | "platecarree" | "plate carree" | "equidistant" | "latlon" => Some(Projection::Equirectangular),
            "mercator" | "webmercator" => Some(Projection::Mercator),
            _ => None,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Projection::Equirectangular => "equirectangular",
            Projection::Mercator => "mercator",
        }
    }
    /// The map y of a latitude (degrees).
    pub fn y(self, lat: f64) -> f64 {
        match self {
            Projection::Equirectangular => lat,
            Projection::Mercator => {
                let p = lat.clamp(-MERCATOR_LIMIT, MERCATOR_LIMIT).to_radians();
                (std::f64::consts::FRAC_PI_4 + p / 2.0).tan().ln().to_degrees()
            }
        }
    }
    /// The latitude of a map y.
    pub fn lat(self, y: f64) -> f64 {
        match self {
            Projection::Equirectangular => y,
            Projection::Mercator => y.to_radians().sinh().atan().to_degrees(),
        }
    }
    /// The latitudes a map of this projection can show.
    pub fn lat_range(self) -> (f64, f64) {
        match self {
            Projection::Equirectangular => (-90.0, 90.0),
            Projection::Mercator => (-MERCATOR_LIMIT, MERCATOR_LIMIT),
        }
    }
}

/// What is drawn under the data.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Basemap {
    /// Land, coastlines and country borders.
    #[default]
    Countries,
    /// Land and coastlines only.
    Coastlines,
    /// Nothing: an empty frame with lat/lon axes.
    None,
    /// Map tiles from a folder (`addCustomBasemap`): an index into the tile sets.
    Tiles(u16),
}

impl Basemap {
    pub fn parse(s: &str) -> Option<Basemap> {
        match s.to_lowercase().as_str() {
            "countries" | "borders" | "grayland" | "greyland" | "default" => Some(Basemap::Countries),
            "coastlines" | "coast" | "land" => Some(Basemap::Coastlines),
            "none" => Some(Basemap::None),
            _ => tiles::find(s).map(Basemap::Tiles),
        }
    }
    pub fn name(self) -> String {
        match self {
            Basemap::Countries => "countries".into(),
            Basemap::Coastlines => "coastlines".into(),
            Basemap::None => "none".into(),
            Basemap::Tiles(k) => tiles::get(k).map(|t| t.name).unwrap_or_default(),
        }
    }
}

/// Geographic axes of a figure.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GeoAxes {
    pub projection: Projection,
    pub basemap: Basemap,
    /// This figure is the projected copy being drawn (map coordinates, not degrees).
    pub(crate) projected: bool,
}

// ---------------------------------------------------------------- the world outline

/// Polygons of land and lines of country borders, as (lon, lat) in degrees.
pub struct World {
    pub land: Vec<Vec<(f64, f64)>>,
    pub borders: Vec<Vec<(f64, f64)>>,
}

/// The bundled outline: one shape per line, `L` (land ring) or `B` (border line), then
/// points as `lon lat` pairs in hundredths of a degree, each relative to the one before
/// (the first relative to 0 0). Other lines (`#` comments) are skipped.
static WORLD_TXT: &str = include_str!("geodata/world.txt");

pub fn world() -> &'static World {
    static W: OnceLock<World> = OnceLock::new();
    W.get_or_init(|| parse_world(WORLD_TXT))
}

fn parse_world(src: &str) -> World {
    let mut w = World { land: Vec::new(), borders: Vec::new() };
    for line in src.lines() {
        let mut it = line.split_ascii_whitespace();
        let Some(kind) = it.next() else { continue };
        let nums: Vec<i64> = it.filter_map(|t| t.parse().ok()).collect();
        let (mut x, mut y) = (0i64, 0i64);
        let pts: Vec<(f64, f64)> = nums
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&[dx, dy]| {
                x += dx;
                y += dy;
                (x as f64 / 100.0, y as f64 / 100.0)
            })
            .collect();
        match kind {
            "L" => w.land.push(pts),
            "B" => w.borders.push(pts),
            _ => {}
        }
    }
    w
}

// ---------------------------------------------------------------- ticks

/// Degree ticks between `lo` and `hi` (degrees), about `target` of them.
fn degree_ticks(lo: f64, hi: f64, target: usize) -> (Vec<f64>, f64) {
    const STEPS: [f64; 16] = [0.01, 0.02, 0.05, 0.1, 0.2, 0.25, 0.5, 1.0, 2.0, 2.5, 5.0, 10.0, 15.0, 30.0, 45.0, 90.0];
    let span = (hi - lo).abs().max(1e-9);
    let step = STEPS.iter().copied().find(|s| span / s <= target as f64).unwrap_or(90.0);
    let first = (lo / step).ceil() as i64;
    let last = (hi / step).floor() as i64;
    ((first..=last).map(|k| k as f64 * step).collect(), step)
}

/// `30°N`, `12.5°W`, `0°`.
pub fn fmt_degrees(v: f64, step: f64, is_lon: bool) -> String {
    let decimals = if step >= 1.0 { 0 } else if step >= 0.1 { 1 } else { 2 };
    let a = v.abs();
    let num = format!("{a:.decimals$}");
    if num.trim_start_matches(['0', '.']).is_empty() || (is_lon && (a - 180.0).abs() < 1e-9) {
        return format!("{num}°");
    }
    let hemi = match (is_lon, v < 0.0) {
        (true, false) => 'E',
        (true, true) => 'W',
        (false, false) => 'N',
        (false, true) => 'S',
    };
    format!("{num}°{hemi}")
}

/// Ticks of a map axis between `lo` and `hi` in map units: positions and labels.
pub(crate) fn ticks(g: &GeoAxes, is_x: bool, lo: f64, hi: f64) -> (Vec<f64>, Vec<String>) {
    let (lo, hi) = (lo.min(hi), lo.max(hi));
    if is_x {
        // a wide frame (equal axes) can run past the world: no ticks beyond ±180°
        let (t, step) = degree_ticks(lo.max(-180.0), hi.min(180.0), 8);
        let labels = t.iter().map(|&v| fmt_degrees(v, step, true)).collect();
        (t, labels)
    } else {
        let p = g.projection;
        let (t, step) = degree_ticks(p.lat(lo), p.lat(hi), 6);
        let labels = t.iter().map(|&v| fmt_degrees(v, step, false)).collect();
        (t.iter().map(|&v| p.y(v)).collect(), labels)
    }
}

// ---------------------------------------------------------------- limits

/// Automatic limits of a map in degrees, [lon0, lon1, lat0, lat1]: the data with some
/// room around it, at least two degrees across, within the world.
pub(crate) fn auto_limits(fig: &Figure, proj: Projection) -> [f64; 4] {
    let mut lon: Vec<f64> = fig.series.iter().flat_map(|s| s.x.iter().copied()).collect();
    let mut lat: Vec<f64> = fig.series.iter().flat_map(|s| s.y.iter().copied()).collect();
    for l in &fig.layers {
        if let Some([a, b, c, d]) = l.bounds() {
            lon.extend([a, b]);
            lat.extend([c, d]);
        }
    }
    let fold = |v: &[f64]| v.iter().filter(|v| v.is_finite()).fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), &v| (a.min(v), b.max(v)));
    let (lat_lo, lat_hi) = proj.lat_range();
    let (mut x0, mut x1) = fold(&lon);
    let (mut y0, mut y1) = fold(&lat);
    if !x0.is_finite() || !y0.is_finite() {
        return [-180.0, 180.0, lat_lo, lat_hi];
    }
    let pad = |a: &mut f64, b: &mut f64| {
        let room = ((*b - *a) * 0.1).max((2.0 - (*b - *a)) / 2.0).max(0.0);
        *a -= room;
        *b += room;
    };
    pad(&mut x0, &mut x1);
    pad(&mut y0, &mut y1);
    [x0.max(-180.0), x1.min(180.0), y0.max(lat_lo), y1.min(lat_hi)]
}

// ---------------------------------------------------------------- projecting

impl Figure {
    /// The copy of a map figure that is drawn: y in map units, limits set, rasters
    /// resampled to the projection. Other figures are returned as they are.
    pub fn projected(&self) -> Figure {
        let Some(g) = self.geo.filter(|g| !g.projected) else { return self.clone() };
        let p = g.projection;
        let mut f = self.clone();
        f.geo = Some(GeoAxes { projected: true, ..g });
        let [x0, x1, y0, y1] = auto_limits(self, p);
        f.xlim = Some(self.xlim.unwrap_or((x0, x1)));
        let (ya, yb) = self.ylim.unwrap_or((y0, y1));
        f.ylim = Some((p.y(ya), p.y(yb)));
        for s in &mut f.series {
            s.y.iter_mut().for_each(|v| *v = p.y(*v));
        }
        for l in &mut f.layers {
            match l {
                Layer::Raster(r) => *r = project_raster(r, p),
                Layer::Bubbles(b) => b.y.iter_mut().for_each(|v| *v = p.y(*v)),
                Layer::Polygons(g) => g.shapes.iter_mut().for_each(|s| s.1.iter_mut().for_each(|v| *v = p.y(*v))),
                _ => {}
            }
        }
        f.axis_equal = true;
        f
    }
}

/// A raster whose rows are evenly spaced in latitude, resampled so they are evenly
/// spaced in map y (nearest row).
fn project_raster(r: &Raster, p: Projection) -> Raster {
    if p == Projection::Equirectangular || r.height < 2 {
        let mut out = r.clone();
        out.y = (p.y(r.y.0), p.y(r.y.1));
        return out;
    }
    let (y0, y1) = (p.y(r.y.0), p.y(r.y.1));
    let n = (r.height * 2).min(2000);
    let src_row = |k: usize| -> usize {
        let lat = p.lat(y0 + (y1 - y0) * k as f64 / (n - 1) as f64);
        let f = (lat - r.y.0) / (r.y.1 - r.y.0) * (r.height - 1) as f64;
        f.round().clamp(0.0, (r.height - 1) as f64) as usize
    };
    Raster { height: n, pixels: pick_rows(r, n, src_row), y: (y0, y1), ..r.clone() }
}

/// `n` rows, row k a copy of row `src(k)` of `r`.
fn pick_rows(r: &Raster, n: usize, src: impl Fn(usize) -> usize) -> Pixels {
    let w = r.width;
    match &r.pixels {
        Pixels::Rgba(b) => Pixels::Rgba((0..n).flat_map(|k| b[src(k) * w * 4..(src(k) + 1) * w * 4].to_vec()).collect()),
        Pixels::Scaled { values, lo, hi } => Pixels::Scaled { values: (0..n).flat_map(|k| values[src(k) * w..(src(k) + 1) * w].to_vec()).collect(), lo: *lo, hi: *hi },
        Pixels::Indexed(values) => Pixels::Indexed((0..n).flat_map(|k| values[src(k) * w..(src(k) + 1) * w].to_vec()).collect()),
    }
}

/// The radius of the Web Mercator sphere (EPSG:3857), metres.
pub const WEB_MERCATOR_RADIUS: f64 = 6_378_137.0;

/// A raster in Web Mercator metres (pixel centres `x`, `y`) as one in longitude and
/// latitude: rows resampled (nearest) so they are evenly spaced in latitude.
pub fn from_web_mercator(r: &Raster) -> Raster {
    let deg = |m: f64| (m / WEB_MERCATOR_RADIUS).to_degrees();
    let (my0, my1) = (deg(r.y.0), deg(r.y.1));
    let m = Projection::Mercator;
    let (la0, la1) = (m.lat(my0), m.lat(my1));
    let n = r.height.max(1);
    let src_row = |k: usize| -> usize {
        if n < 2 {
            return 0;
        }
        let lat = la0 + (la1 - la0) * k as f64 / (n - 1) as f64;
        let f = (m.y(lat) - my0) / (my1 - my0) * (r.height - 1) as f64;
        f.round().clamp(0.0, (r.height - 1) as f64) as usize
    };
    Raster { pixels: pick_rows(r, n, src_row), x: (deg(r.x.0), deg(r.x.1)), y: (la0, la1), ..r.clone() }
}

// ---------------------------------------------------------------- drawing

/// Sea, land and borders under the data of a projected map figure.
pub(crate) fn draw_basemap(g: &GeoAxes, ax: &Axes, s: &mut String) {
    let _ = write!(s, r##"<rect x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" fill="nm:sea"/>"##, ax.left, ax.top, ax.pw, ax.ph);
    if let Basemap::Tiles(k) = g.basemap {
        tiles::draw(k, g.projection, ax, s);
        return;
    }
    if g.basemap == Basemap::None {
        return;
    }
    let w = world();
    let p = g.projection;
    let (lon0, lon1) = (ax.x0.min(ax.x1), ax.x0.max(ax.x1));
    let (lat0, lat1) = (p.lat(ax.y0.min(ax.y1)), p.lat(ax.y0.max(ax.y1)));
    let visible = |pts: &[(f64, f64)]| {
        let (mut a, mut b, mut c, mut d) = (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY);
        for &(x, y) in pts {
            (a, b, c, d) = (a.min(x), b.max(x), c.min(y), d.max(y));
        }
        b >= lon0 && a <= lon1 && d >= lat0 && c <= lat1
    };
    let path = |shapes: &[Vec<(f64, f64)>], close: bool| -> String {
        let mut d = String::new();
        for pts in shapes.iter().filter(|p| p.len() > 1 && visible(p)) {
            // points within half a pixel of the last one drawn add nothing (world maps)
            let mut last = (f64::NAN, f64::NAN);
            for (k, &(x, y)) in pts.iter().enumerate() {
                let (px, py) = (ax.sx(x), ax.sy(p.y(y)));
                if k > 0 && k + 1 < pts.len() && (px - last.0).abs() < 0.5 && (py - last.1).abs() < 0.5 {
                    continue;
                }
                last = (px, py);
                let _ = write!(d, "{}{px:.1},{py:.1}", if k == 0 { 'M' } else { 'L' });
            }
            if close {
                d.push('Z');
            }
        }
        d
    };
    let land = path(&w.land, true);
    if !land.is_empty() {
        let _ = write!(s, r##"<path class="geo-land" d="{land}" fill="nm:land" stroke="nm:coast" stroke-width="0.7" stroke-linejoin="round" fill-rule="evenodd"/>"##);
    }
    if g.basemap == Basemap::Countries {
        let b = path(&w.borders, false);
        if !b.is_empty() {
            let _ = write!(s, r##"<path class="geo-borders" d="{b}" fill="none" stroke="nm:border" stroke-width="0.6" stroke-linejoin="round"/>"##);
        }
    }
}

pub mod tiles {
    //! Map tiles from a folder on this computer (`addCustomBasemap`): the usual "slippy
    //! map" pyramid in Web Mercator, 256-pixel tiles at `{z}/{x}/{y}.png`. Nothing is
    //! downloaded. At each drawing the visible area is put together from the tiles of
    //! the zoom level that suits the plot's size, row by row through the map's
    //! projection, and embedded as one image.
    //!
    //! numera-core does not decode images itself: numera-data installs a decoder with
    //! [`set_decoder`] (Numera's own builds always do).

    use super::{Axes, Projection};
    use crate::plot::{Pixels, Raster};
    use std::collections::HashMap;
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex, OnceLock};

    /// A folder of tiles.
    #[derive(Clone, Debug, PartialEq)]
    pub struct TileSet {
        pub name: String,
        /// The path of a tile with `{z}`, `{x}` and `{y}` (or `{-y}`, rows counted from the south).
        pub template: String,
        pub max_zoom: u8,
        /// Credit drawn in the corner of the map, e.g. "© OpenStreetMap contributors".
        pub attribution: String,
    }

    /// Decoded tile: width, height and RGBA bytes.
    pub type Decoded = (u32, u32, Vec<u8>);
    pub type Decoder = fn(&std::path::Path) -> Option<Decoded>;

    static DECODER: OnceLock<Decoder> = OnceLock::new();
    static SETS: Mutex<Vec<Option<TileSet>>> = Mutex::new(Vec::new());
    type Cache = HashMap<PathBuf, Option<Arc<Decoded>>>;
    static CACHE: OnceLock<Mutex<Cache>> = OnceLock::new();

    /// Install the image decoder (numera-data does this).
    pub fn set_decoder(f: Decoder) {
        let _ = DECODER.set(f);
    }

    /// Add (or replace) a tile set; returns its index.
    pub fn add(t: TileSet) -> u16 {
        let mut sets = SETS.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(k) = sets.iter().position(|s| s.as_ref().is_some_and(|s| s.name.eq_ignore_ascii_case(&t.name))) {
            sets[k] = Some(t);
            if let Some(c) = CACHE.get() {
                c.lock().unwrap_or_else(|e| e.into_inner()).clear();
            }
            return k as u16;
        }
        sets.push(Some(t));
        (sets.len() - 1) as u16
    }

    /// Forget a tile set; true if there was one.
    pub fn remove(name: &str) -> bool {
        let mut sets = SETS.lock().unwrap_or_else(|e| e.into_inner());
        match sets.iter().position(|s| s.as_ref().is_some_and(|s| s.name.eq_ignore_ascii_case(name))) {
            Some(k) => {
                sets[k] = None;
                true
            }
            None => false,
        }
    }

    pub fn find(name: &str) -> Option<u16> {
        let sets = SETS.lock().unwrap_or_else(|e| e.into_inner());
        sets.iter().position(|s| s.as_ref().is_some_and(|s| s.name.eq_ignore_ascii_case(name))).map(|k| k as u16)
    }

    pub fn get(k: u16) -> Option<TileSet> {
        SETS.lock().unwrap_or_else(|e| e.into_inner()).get(k as usize).cloned().flatten()
    }

    /// The names of the tile sets.
    pub fn names() -> Vec<String> {
        SETS.lock().unwrap_or_else(|e| e.into_inner()).iter().flatten().map(|t| t.name.clone()).collect()
    }

    fn path(t: &TileSet, z: u32, x: u32, y: u32) -> PathBuf {
        let n = 1u32 << z;
        PathBuf::from(t.template.replace("{z}", &z.to_string()).replace("{x}", &x.to_string()).replace("{-y}", &(n - 1 - y).to_string()).replace("{y}", &y.to_string()))
    }

    fn load(p: PathBuf) -> Option<Arc<Decoded>> {
        let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
        if let Some(hit) = cache.lock().unwrap_or_else(|e| e.into_inner()).get(&p) {
            return hit.clone();
        }
        let decoded = if p.is_file() { DECODER.get().and_then(|f| f(&p)).filter(|d| d.0 > 0 && d.1 > 0 && d.2.len() == (d.0 * d.1 * 4) as usize).map(Arc::new) } else { None };
        let mut c = cache.lock().unwrap_or_else(|e| e.into_inner());
        if c.len() > 512 {
            c.clear();
        }
        c.insert(p, decoded.clone());
        decoded
    }

    /// Tile x (fractional, 0..2^z) of a longitude, and tile y of a latitude.
    fn tile_x(lon: f64, z: u32) -> f64 {
        ((lon + 180.0) / 360.0).rem_euclid(1.0) * f64::from(1u32 << z)
    }
    /// None beyond the latitudes the tiles cover (±85.05°).
    fn tile_y(lat: f64, z: u32) -> Option<f64> {
        if lat.is_nan() || lat.abs() >= 85.0511 {
            return None;
        }
        let v = (1.0 - lat.to_radians().tan().asinh() / std::f64::consts::PI) / 2.0;
        (0.0..1.0).contains(&v).then(|| v * f64::from(1u32 << z))
    }

    /// The image of the visible part of the map, `w`×`h` pixels, from tile set `t`;
    /// None if no tile of it is in the folder.
    pub fn compose(t: &TileSet, proj: Projection, lon: (f64, f64), y: (f64, f64), w: usize, h: usize) -> Option<Vec<u8>> {
        // the zoom whose pixels are about the size of the image's
        let span = (lon.1 - lon.0).abs().max(1e-9);
        let want = ((w as f64 * 360.0 / (256.0 * span)).log2().ceil()).clamp(0.0, f64::from(t.max_zoom)) as u32;
        let lat_at = |r: usize| proj.lat(y.1 - (r as f64 + 0.5) / h as f64 * (y.1 - y.0));
        let lon_at = |c: usize| lon.0 + (c as f64 + 0.5) / w as f64 * (lon.1 - lon.0);
        // fall back to coarser levels while the folder has no tile there, and keep the
        // number of tiles reasonable
        for z in (0..=want).rev() {
            let cols: Vec<(u32, usize)> = (0..w).map(|c| split(tile_x(lon_at(c), z))).collect();
            let rows: Vec<Option<(u32, usize)>> = (0..h).map(|r| tile_y(lat_at(r), z).map(split)).collect();
            let mut tx: Vec<u32> = cols.iter().map(|c| c.0).collect();
            let mut ty: Vec<u32> = rows.iter().flatten().map(|r| r.0).collect();
            tx.dedup();
            ty.dedup();
            if tx.len() * ty.len() > 144 && z > 0 {
                continue;
            }
            let mut tiles: HashMap<(u32, u32), Arc<Decoded>> = HashMap::new();
            for &a in &tx {
                for &b in &ty {
                    if let Some(d) = load(path(t, z, a, b)) {
                        tiles.insert((a, b), d);
                    }
                }
            }
            if tiles.is_empty() {
                continue;
            }
            let mut out = vec![0u8; w * h * 4];
            for (r, &(ty, py)) in rows.iter().enumerate().filter_map(|(r, v)| v.as_ref().map(|v| (r, v))) {
                for (c, &(tx, px)) in cols.iter().enumerate() {
                    let Some(d) = tiles.get(&(tx, ty)) else { continue };
                    // tiles of any size: scale the 256-pixel position
                    let (dw, dh) = (d.0 as usize, d.1 as usize);
                    let (sx, sy) = ((px * dw / 256).min(dw - 1), (py * dh / 256).min(dh - 1));
                    let k = (sy * dw + sx) * 4;
                    out[(r * w + c) * 4..(r * w + c) * 4 + 4].copy_from_slice(&d.2[k..k + 4]);
                }
            }
            return Some(out);
        }
        None
    }

    /// Whole tile and pixel (0..256) of a fractional tile coordinate.
    fn split(v: f64) -> (u32, usize) {
        let t = v.floor().max(0.0);
        (t as u32, ((v - t) * 256.0).floor().clamp(0.0, 255.0) as usize)
    }

    pub(crate) fn draw(k: u16, proj: Projection, ax: &Axes, s: &mut String) {
        use std::fmt::Write;
        let Some(t) = get(k) else { return };
        // twice the plot's size, as PNG exports are
        let w = ((ax.pw * 2.0).round() as usize).clamp(1, 2400);
        let h = ((ax.ph * 2.0).round() as usize).clamp(1, 2400);
        let (x0, x1) = (ax.x0.min(ax.x1), ax.x0.max(ax.x1));
        let (y0, y1) = (ax.y0.min(ax.y1), ax.y0.max(ax.y1));
        if let Some(rgba) = compose(&t, proj, (x0, x1), (y0, y1), w, h) {
            let (dx, dy) = ((x1 - x0) / w as f64, (y1 - y0) / h as f64);
            let r = Raster { width: w, height: h, pixels: Pixels::Rgba(rgba), x: (x0 + dx / 2.0, x1 - dx / 2.0), y: (y1 - dy / 2.0, y0 + dy / 2.0), colorbar: false };
            crate::plot::raster::draw(&r, ax, s, &crate::plot::Colormap::default(), None);
        }
        if !t.attribution.is_empty() {
            let _ = write!(
                s,
                r##"<text class="geo-credit" x="{:.1}" y="{:.1}" text-anchor="end" font-size="9" fill="nm:sub" stroke="nm:bg" stroke-width="3" paint-order="stroke">{}</text>"##,
                ax.left + ax.pw - 4.0,
                ax.top + ax.ph - 4.0,
                crate::plot::esc(&t.attribution)
            );
        }
    }
}

/// The kinds of the axes for the interactive readout.
pub(crate) fn axis_kinds(g: &GeoAxes) -> (&'static str, &'static str) {
    ("lon", if g.projection == Projection::Mercator { "mercator" } else { "lat" })
}

// ---------------------------------------------------------------- density

/// Great-circle distance in km between two points in degrees.
pub fn distance_km(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    const R: f64 = 6371.0088;
    let (p1, p2) = (lat1.to_radians(), lat2.to_radians());
    let (dp, dl) = (p2 - p1, (lon2 - lon1).to_radians());
    let a = (dp / 2.0).sin().powi(2) + p1.cos() * p2.cos() * (dl / 2.0).sin().powi(2);
    2.0 * R * a.sqrt().min(1.0).asin()
}

/// A density surface of points (with weights) over a grid of `cols` columns, rows
/// evenly spaced in latitude: a Gaussian bump of standard deviation `radius_km / 2`
/// around each point, cut off at `radius_km * 1.5`. Cells below 2% of the peak are
/// left out (NaN, transparent). Returns the raster and the peak value.
pub fn density(lat: &[f64], lon: &[f64], w: &[f64], radius_km: f64, cols: usize) -> Option<(Raster, f64)> {
    let pts: Vec<(f64, f64, f64)> = lat.iter().zip(lon).zip(w).filter(|((a, b), c)| a.is_finite() && b.is_finite() && c.is_finite()).map(|((a, b), c)| (*a, *b, *c)).collect();
    if pts.is_empty() || radius_km <= 0.0 {
        return None;
    }
    let reach = radius_km * 1.5;
    let deg = reach / 111.195;
    let (mut la0, mut la1, mut lo0, mut lo1) = (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY);
    for &(a, b, _) in &pts {
        (la0, la1, lo0, lo1) = (la0.min(a), la1.max(a), lo0.min(b), lo1.max(b));
    }
    let coslat = la0.abs().max(la1.abs()).min(89.0).to_radians().cos();
    let (la0, la1) = ((la0 - deg).max(-89.9), (la1 + deg).min(89.9));
    let (lo0, lo1) = ((lo0 - deg / coslat).max(-180.0), (lo1 + deg / coslat).min(180.0));
    let cols = cols.max(2);
    let dx = (lo1 - lo0) / (cols - 1) as f64;
    let rows = (((la1 - la0) / dx).round() as usize).clamp(2, 4 * cols);
    let dy = (la1 - la0) / (rows - 1) as f64;
    let mut z = vec![0.0; rows * cols];
    let sigma = radius_km / 2.0;
    for &(a, b, wt) in &pts {
        let (r0, r1) = (((a - deg - la0) / dy).floor().max(0.0) as usize, (((a + deg - la0) / dy).ceil().max(0.0) as usize).min(rows - 1));
        let span = deg / a.to_radians().cos().max(0.01);
        let (c0, c1) = (((b - span - lo0) / dx).floor().max(0.0) as usize, (((b + span - lo0) / dx).ceil().max(0.0) as usize).min(cols - 1));
        for r in r0..=r1 {
            let cl = la0 + r as f64 * dy;
            for c in c0..=c1 {
                let d = distance_km(a, b, cl, lo0 + c as f64 * dx);
                if d <= reach {
                    z[r * cols + c] += wt * (-(d * d) / (2.0 * sigma * sigma)).exp();
                }
            }
        }
    }
    let peak = z.iter().copied().fold(0.0f64, f64::max);
    if peak <= 0.0 {
        return None;
    }
    // rows run from the first (south) up: the raster's row 1 is at y.0
    let values = z.iter().map(|&v| if v < 0.02 * peak { f64::NAN } else { v }).collect();
    let raster = Raster { width: cols, height: rows, pixels: Pixels::Scaled { values, lo: 0.0, hi: peak }, x: (lo0, lo1), y: (la0, la1), colorbar: false };
    Some((raster, peak))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mercator_round_trip_and_labels() {
        let p = Projection::Mercator;
        assert!(p.y(0.0).abs() < 1e-12);
        for lat in [-80.0, -45.0, 10.0, 60.0] {
            assert!((p.lat(p.y(lat)) - lat).abs() < 1e-9);
        }
        // y(45°) = ln(tan(67.5°)) in degrees
        assert!((p.y(45.0) - 50.498_986_710_526_23).abs() < 1e-9);
        assert_eq!(fmt_degrees(30.0, 10.0, false), "30°N");
        assert_eq!(fmt_degrees(-12.5, 0.5, true), "12.5°W");
        assert_eq!(fmt_degrees(0.0, 10.0, true), "0°");
        assert_eq!(fmt_degrees(-180.0, 30.0, true), "180°");
        let (t, step) = degree_ticks(-180.0, 180.0, 8);
        assert_eq!((step, t.len()), (45.0, 9));
    }

    #[test]
    fn distances() {
        // one degree of latitude ≈ 111.195 km; Amsterdam–Paris ≈ 430 km
        assert!((distance_km(0.0, 0.0, 1.0, 0.0) - 111.195).abs() < 0.01);
        assert!((distance_km(52.37, 4.90, 48.86, 2.35) - 430.0).abs() < 5.0);
    }

    #[test]
    fn world_outline_parses() {
        let w = world();
        assert!(w.land.len() > 100 && w.borders.len() > 300, "{} land rings, {} borders", w.land.len(), w.borders.len());
        assert!(w.land.iter().flatten().all(|&(x, y)| (-180.0..=180.0).contains(&x) && (-90.0..=90.0).contains(&y)));
    }
}
