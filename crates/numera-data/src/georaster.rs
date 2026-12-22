//! GeoTIFF: `readgeoraster`, `geotiffread`, `georasterinfo` and `geotiffwrite`.
//!
//! A GeoTIFF is a TIFF (read by hand in images.rs) with tags that say where its pixels
//! lie: ModelPixelScale (33550) and ModelTiepoint (33922), or ModelTransformation
//! (34264), and the GeoKeyDirectory (34735), whose keys give the model type (1024:
//! 1 projected, 2 geographic), the raster type (1025: 1 pixel is area, 2 pixel is point)
//! and the EPSG code of the coordinate system (2048 geographic, 3072 projected).
//! GDAL writes the no-data value as text in tag 42113.
//!
//! The reference comes back as a struct with the property names of MATLAB's raster
//! reference objects ([`RasterRef`]); `geoshow(A, R)` and `mapshow(A, R)` draw it.

use crate::images::{to_values, tiff, Pixels};
use numera_core::containers::{struct_val, StructArray};
use numera_core::error::{Error, Result};
use numera_core::geo_cmds::RasterRef;
use numera_core::imaging::{channels, image_value};
use numera_core::interp::Interpreter;
use numera_core::matrix::Matrix;
use numera_core::numtype::NumClass;
use numera_core::value::Value;
use std::path::Path;

fn text(v: &Value) -> Option<String> {
    match v {
        Value::Str(s) | Value::Char(s) => Some(s.clone()),
        _ => None,
    }
}

/// A GeoKey stored in the directory itself (location 0).
fn key(keys: &[u64], id: u64) -> Option<u64> {
    keys.get(4..)?.as_chunks::<4>().0.iter().find(|e| e[0] == id && e[1] == 0).map(|e| e[3])
}

/// Where the pixels of a `w`×`h` GeoTIFF lie.
pub fn reference(t: &tiff::GeoTags, w: usize, h: usize) -> std::result::Result<RasterRef, String> {
    let keys = t.keys.as_deref().unwrap_or(&[]);
    let model = key(keys, 1024);
    let point = key(keys, 1025) == Some(2);
    let epsg = key(keys, 2048).or_else(|| key(keys, 3072)).filter(|&c| c != 0 && c != 32767).map(|c| c as u32);
    let (sx, sy, x0, y0, i, j) = if let Some(m) = &t.transform {
        if m.len() < 16 {
            return Err("the ModelTransformation tag needs 16 numbers".into());
        }
        if m[1] != 0.0 || m[4] != 0.0 {
            return Err("rotated or sheared rasters are not supported".into());
        }
        (m[0], -m[5], m[3], m[7], 0.0, 0.0)
    } else {
        match (&t.scale, &t.tiepoints) {
            (Some(s), Some(p)) if s.len() >= 2 && p.len() >= 6 => (s[0], s[1], p[3], p[4], p[0], p[1]),
            _ => return Err("the file has no georeferencing (it is a plain TIFF, not a GeoTIFF)".into()),
        }
    };
    if !(sx.is_finite() && sy.is_finite()) || sx == 0.0 || sy == 0.0 {
        return Err("the pixel size in the file is zero".into());
    }
    let west = x0 - i * sx;
    let north = y0 + j * sy;
    let (nx, ny) = if point { (w.max(2) - 1, h.max(2) - 1) } else { (w, h) };
    let east = west + nx as f64 * sx;
    let south = north - ny as f64 * sy;
    let geographic = match model {
        Some(2) => true,
        Some(_) => false,
        None => west.abs() <= 360.0 && east.abs() <= 360.0 && north.abs() <= 90.0 && south.abs() <= 90.0,
    };
    Ok(RasterRef {
        geographic,
        xlim: (west.min(east), west.max(east)),
        ylim: (south.min(north), south.max(north)),
        size: (h, w),
        cells: !point,
        north_first: sy > 0.0,
        west_first: sx > 0.0,
        epsg: epsg.or(if geographic && model == Some(2) { Some(4326) } else { None }),
    })
}

/// A GeoTIFF read: its pixels, tags and reference.
struct GeoRaster {
    pixels: Pixels,
    tags: tiff::GeoTags,
    r: RasterRef,
    bytes: usize,
}

fn read(path: &Path) -> Result<GeoRaster> {
    let b = std::fs::read(path).map_err(|e| Error::msg(format!("cannot read \"{}\": {e}", path.display())))?;
    let fail = |e: String| Error::msg(format!("cannot read the GeoTIFF \"{}\": {e}", path.display()));
    let pixels = tiff::read(&b).map_err(fail)?;
    let tags = tiff::geo_tags(&b).map_err(fail)?;
    let r = reference(&tags, pixels.width, pixels.height).map_err(fail)?;
    Ok(GeoRaster { pixels, tags, r, bytes: b.len() })
}

fn nodata(g: &GeoRaster) -> Option<f64> {
    let s = g.tags.nodata.as_deref()?.trim().to_lowercase();
    if s == "nan" { Some(f64::NAN) } else { s.parse().ok() }
}

/// The class name of the file's samples.
fn native(p: &Pixels) -> &'static str {
    match (p.bits, p.format) {
        (1, _) => "logical",
        (64, _) => "double",
        (_, 3) => "single",
        (8, 2) => "int8",
        (16, 2) => "int16",
        (32, 2) => "int32",
        (16, _) => "uint16",
        (32, _) => "uint32",
        _ => "uint8",
    }
}

/// The raster as `OutputType` gives it: the file's own class, or double/single with the
/// no-data value as NaN.
fn values(g: &GeoRaster, output: &str) -> Result<Value> {
    match output {
        "native" => Ok(to_values(&g.pixels).0),
        "double" | "single" => {
            let nd = nodata(g);
            let mut ch = g.pixels.planes();
            if let Some(nd) = nd {
                for m in &mut ch {
                    m.data.iter_mut().filter(|v| **v == nd).for_each(|v| *v = f64::NAN);
                }
            }
            if ch.len() == 2 || ch.len() == 4 {
                ch.pop();
            }
            Ok(image_value(ch, if output == "single" { Some(NumClass::Single) } else { None }))
        }
        _ => Err(Error::msg(format!("unknown OutputType \"{output}\"")).hint("use \"native\", \"double\" or \"single\"")),
    }
}

fn info(path: &Path, g: &GeoRaster) -> Value {
    let full = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf()).display().to_string();
    let full = full.strip_prefix(r"\\?\").map(str::to_string).unwrap_or(full);
    let num = |v: f64| Value::Num(Matrix::scalar(v));
    let p = &g.pixels;
    let bands = if p.samples == 2 || p.samples == 4 { p.samples - 1 } else { p.samples };
    let fields = vec![
        ("Filename".to_string(), Value::Str(full)),
        ("FileSize".to_string(), num(g.bytes as f64)),
        ("FileFormat".to_string(), Value::Str("GeoTIFF".into())),
        ("RasterSize".to_string(), Value::Num(Matrix::row_vec(vec![p.height as f64, p.width as f64]))),
        ("NumBands".to_string(), num(bands as f64)),
        ("NativeFormat".to_string(), Value::Str(native(p).into())),
        ("MissingDataIndicator".to_string(), nodata(g).map(num).unwrap_or_else(|| Value::Num(Matrix::empty()))),
        ("CoordinateReferenceSystem".to_string(), Value::Str(g.r.epsg.map(|c| format!("EPSG:{c}")).unwrap_or_default())),
        ("RasterReference".to_string(), g.r.to_value()),
    ];
    struct_val(StructArray::scalar(fields))
}

/// The tags that place a raster written by `geotiffwrite`.
fn geo_tags(r: &RasterRef) -> Vec<tiff::Tag> {
    let (h, w) = r.size;
    let (nx, ny) = if r.cells { (w, h) } else { (w.max(2) - 1, h.max(2) - 1) };
    let sx = (r.xlim.1 - r.xlim.0) / nx as f64;
    let sy = (r.ylim.1 - r.ylim.0) / ny as f64;
    let doubles = |v: &[f64]| v.iter().flat_map(|d| d.to_le_bytes()).collect::<Vec<u8>>();
    let mut keys: Vec<u16> = vec![1, 1, 0, 0];
    let mut add = |id: u16, v: u16| keys.extend([id, 0, 1, v]);
    add(1024, if r.geographic { 2 } else { 1 });
    add(1025, if r.cells { 1 } else { 2 });
    match (r.geographic, r.epsg) {
        (true, c) => add(2048, c.unwrap_or(4326) as u16),
        (false, Some(c)) => add(3072, c as u16),
        (false, None) => {}
    }
    keys[3] = (keys.len() / 4 - 1) as u16;
    vec![
        (33550, 12, 3, doubles(&[sx, sy, 0.0])),
        (33922, 12, 6, doubles(&[0.0, 0.0, 0.0, r.xlim.0, r.ylim.1, 0.0])),
        (34735, 3, keys.len() as u32, keys.iter().flat_map(|k| k.to_le_bytes()).collect()),
    ]
}

pub fn register(it: &mut Interpreter) {
    for name in ["readgeoraster", "geotiffread"] {
        it.register(
            name,
            if name == "readgeoraster" {
                "[A, R] = readgeoraster(\"file.tif\") — read a GeoTIFF: A holds the values (in the file's own class), R says where\n  they lie (LatitudeLimits, LongitudeLimits, RasterSize, …; XWorldLimits and YWorldLimits for projected files).\n  Show it with geoshow(A, R). Option \"OutputType\", \"double\" gives doubles with the no-data value as NaN"
            } else {
                "[A, R] = geotiffread(\"file.tif\") — read a GeoTIFF, as readgeoraster"
            },
            |_, a, _| {
                let file = a.first().and_then(text).ok_or_else(|| Error::msg("give the file name: [A, R] = readgeoraster(\"dem.tif\")"))?;
                let mut output = "native".to_string();
                for kv in a[1..].chunks(2) {
                    match (text(&kv[0]).map(|s| s.to_lowercase()).as_deref(), kv.get(1).and_then(text)) {
                        (Some("outputtype"), Some(t)) => output = t.to_lowercase(),
                        _ => return Err(Error::msg("readgeoraster's options are \"OutputType\", \"native\" | \"double\" | \"single\"")),
                    }
                }
                let g = read(Path::new(&file))?;
                Ok(vec![values(&g, &output)?, g.r.to_value()])
            },
        );
    }
    it.register(
        "georasterinfo",
        "georasterinfo(\"file.tif\") — what a GeoTIFF holds without reading it into a variable: RasterSize, NumBands,\n  NativeFormat, MissingDataIndicator, CoordinateReferenceSystem (\"EPSG:4326\") and RasterReference",
        |_, a, _| {
            let file = a.first().and_then(text).ok_or_else(|| Error::msg("give the file name: georasterinfo(\"dem.tif\")"))?;
            let path = Path::new(&file);
            let g = read(path)?;
            Ok(vec![info(path, &g)])
        },
    );
    it.register(
        "geotiffwrite",
        "geotiffwrite(\"file.tif\", A, R) — save a raster with its reference (from georefcells or readgeoraster) as a\n  GeoTIFF; uint8 and uint16 values are kept, other numbers are written as 32-bit floats",
        |_, a, _| {
            let [file, img, r] = a.as_slice() else {
                return Err(Error::msg("give geotiffwrite(\"file.tif\", A, R)").hint("R from georefcells(latlim, lonlim, size(A))"));
            };
            let file = text(file).ok_or_else(|| Error::msg("the first argument of geotiffwrite is the file name"))?;
            let r = RasterRef::from_value(r)?;
            let img = channels(img, "geotiffwrite's raster")?;
            let (h, w) = (img.rows(), img.cols());
            if (h, w) != r.size {
                return Err(Error::msg(format!("the raster is {h}×{w} but its reference is for {}×{}", r.size.0, r.size.1)));
            }
            let depth = match img.class {
                Some(NumClass::UInt8) => 8,
                Some(NumClass::UInt16) => 16,
                _ if img.logical => 8,
                _ => 32,
            };
            let s = img.ch.len();
            // the file is written north-up, west-first
            let mut data = Vec::with_capacity(h * w * s);
            for row in 0..h {
                let rr = if r.north_first { row } else { h - 1 - row };
                for col in 0..w {
                    let cc = if r.west_first { col } else { w - 1 - col };
                    data.extend(img.ch.iter().map(|m| m.data[cc * h + rr]));
                }
            }
            let up = RasterRef { north_first: true, west_first: true, ..r.clone() };
            let p = Pixels { width: w, height: h, samples: s, data, bits: depth, format: if depth == 32 { 3 } else { 1 } };
            let bytes = tiff::write_tags(&p, depth, &geo_tags(&up));
            std::fs::write(&file, bytes).map_err(|e| Error::msg(format!("cannot write \"{file}\": {e}")))?;
            Ok(vec![])
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 3×2 big-endian int16 GeoTIFF, pixel-is-point, with a no-data value.
    fn big_endian() -> Vec<u8> {
        let mut b: Vec<u8> = b"MM\0*\0\0\0\0".to_vec();
        let data_at = b.len() as u32;
        for v in [-9999i16, 2, 3, 4, 5, 6] {
            b.extend(v.to_be_bytes());
        }
        let scale_at = b.len() as u32;
        for v in [0.5f64, 0.25, 0.0] {
            b.extend(v.to_be_bytes());
        }
        let tie_at = b.len() as u32;
        for v in [0.0f64, 0.0, 0.0, 4.0, 52.0, 0.0] {
            b.extend(v.to_be_bytes());
        }
        let keys_at = b.len() as u32;
        for k in [1u16, 1, 0, 2, 1024, 0, 1, 2, 1025, 0, 1, 2] {
            b.extend(k.to_be_bytes());
        }
        let ifd = b.len() as u32;
        b[4..8].copy_from_slice(&ifd.to_be_bytes());
        let short = |v: u16| (v as u32) << 16;
        let tags: [(u16, u16, u32, u32); 13] = [
            (256, 3, 1, short(2)),
            (257, 3, 1, short(3)),
            (258, 3, 1, short(16)),
            (259, 3, 1, short(1)),
            (262, 3, 1, short(1)),
            (273, 4, 1, data_at),
            (277, 3, 1, short(1)),
            (278, 3, 1, short(3)),
            (279, 4, 1, 12),
            (339, 3, 1, short(2)),
            (33550, 12, 3, scale_at),
            (33922, 12, 6, tie_at),
            (34735, 3, 12, keys_at),
        ];
        b.extend((tags.len() as u16 + 1).to_be_bytes());
        for (t, ty, n, v) in tags {
            b.extend(t.to_be_bytes());
            b.extend(ty.to_be_bytes());
            b.extend(n.to_be_bytes());
            b.extend(v.to_be_bytes());
        }
        // GDAL_NODATA "-9999" (6 bytes with the NUL), stored after the directory
        let nd_at = b.len() as u32 + 12 + 4;
        b.extend(42113u16.to_be_bytes());
        b.extend(2u16.to_be_bytes());
        b.extend(6u32.to_be_bytes());
        b.extend(nd_at.to_be_bytes());
        b.extend(0u32.to_be_bytes());
        b.extend(b"-9999\0");
        b
    }

    #[test]
    fn reads_big_endian_points() {
        let b = big_endian();
        let p = tiff::read(&b).unwrap();
        assert_eq!((p.width, p.height, p.bits, p.format), (2, 3, 16, 2));
        assert_eq!(p.data, vec![-9999.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
        let t = tiff::geo_tags(&b).unwrap();
        assert_eq!(t.nodata.as_deref(), Some("-9999"));
        let r = reference(&t, p.width, p.height).unwrap();
        assert!(r.geographic && !r.cells && r.north_first && r.west_first);
        // postings: the limits are the first and last samples
        assert_eq!((r.xlim, r.ylim), ((4.0, 4.5), (51.5, 52.0)));
        let g = GeoRaster { pixels: p, tags: t, r, bytes: b.len() };
        let v = values(&g, "double").unwrap().to_matrix().unwrap();
        assert!(v.data[0].is_nan());
        assert_eq!(native(&g.pixels), "int16");
    }
}
