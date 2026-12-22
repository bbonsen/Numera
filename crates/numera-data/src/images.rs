//! `imread` and `imwrite`: PNG, JPEG, GIF, BMP and WebP through the `image` crate, TIFF
//! by hand (the `tiff` crate is not in the dependency tree; `weezl` and `flate2` are, for
//! LZW and Deflate).
//!
//! As in MATLAB, an image comes back as an H×W (grey) or H×W×3 (colour) array of class
//! uint8 for 8-bit files, uint16 for 16-bit ones, single (0–1) for floating point, and
//! logical for 1-bit TIFF (see numera_core::imaging).

use numera_core::error::{Error, Result};
use numera_core::imaging::{channels, image_value, Image};
use numera_core::numtype::NumClass;
use numera_core::interp::Interpreter;
use numera_core::matrix::Matrix;
use numera_core::value::Value;
use std::io::Read;
use std::path::Path;

/// Pixels as read: `samples` per pixel (1 grey, 2 grey+alpha, 3 RGB, 4 RGBA), row-major.
pub struct Pixels {
    pub width: usize,
    pub height: usize,
    pub samples: usize,
    pub data: Vec<f64>,
    /// Bits per sample: 8, 16, 32 or 64, or 1 (black and white, 0 or 255).
    pub bits: u8,
    /// What a sample is, as TIFF's SampleFormat: 1 unsigned integer, 2 signed integer,
    /// 3 floating point.
    pub format: u8,
}

impl Pixels {
    /// One H×W matrix per sample.
    pub(crate) fn planes(&self) -> Vec<Matrix> {
        let (w, h, s) = (self.width, self.height, self.samples);
        (0..s)
            .map(|k| {
                let mut d = vec![0.0; w * h];
                for r in 0..h {
                    for c in 0..w {
                        d[c * h + r] = self.data[(r * w + c) * s + k];
                    }
                }
                Matrix::new(h, w, d)
            })
            .collect()
    }
}

fn format_of(path: &Path) -> Option<String> {
    path.extension().map(|e| e.to_string_lossy().to_lowercase())
}

fn bad_format(ext: &str) -> Error {
    Error::msg(format!("cannot read or write \".{ext}\" images")).hint("use PNG, JPEG (.jpg), TIFF (.tif), GIF, BMP or WebP")
}

pub fn read(path: &Path) -> Result<Pixels> {
    let bytes = std::fs::read(path).map_err(|e| {
        Error::msg(format!("cannot read \"{}\": {e}", path.display()))
            .hint(format!("paths are relative to the working directory ({})", std::env::current_dir().map(|d| d.display().to_string()).unwrap_or_default()))
    })?;
    if bytes.starts_with(b"II*\0") || bytes.starts_with(b"MM\0*") {
        return tiff::read(&bytes).map_err(|e| Error::msg(format!("cannot read the TIFF file \"{}\": {e}", path.display())));
    }
    let img = image::ImageReader::new(std::io::Cursor::new(&bytes))
        .with_guessed_format()
        .map_err(|e| Error::msg(format!("cannot read \"{}\": {e}", path.display())))?
        .decode()
        .map_err(|e| match e {
            image::ImageError::Unsupported(_) => bad_format(&format_of(path).unwrap_or_default()),
            e => Error::msg(format!("cannot read the image \"{}\": {e}", path.display())),
        })?;
    let ct = img.color();
    let samples = ct.channel_count() as usize;
    let (w, h) = (img.width() as usize, img.height() as usize);
    let colour = ct.has_color();
    let alpha = ct.has_alpha();
    let s = match (colour, alpha) {
        (false, false) => 1,
        (false, true) => 2,
        (true, false) => 3,
        (true, true) => 4,
    };
    debug_assert_eq!(s, samples);
    let data: Vec<f64> = match (ct.bytes_per_pixel() as usize / samples, colour, alpha) {
        (1, false, false) => img.to_luma8().into_raw().into_iter().map(f64::from).collect(),
        (1, false, true) => img.to_luma_alpha8().into_raw().into_iter().map(f64::from).collect(),
        (1, true, false) => img.to_rgb8().into_raw().into_iter().map(f64::from).collect(),
        (1, true, true) => img.to_rgba8().into_raw().into_iter().map(f64::from).collect(),
        (2, false, false) => img.to_luma16().into_raw().into_iter().map(f64::from).collect(),
        (2, false, true) => img.to_luma_alpha16().into_raw().into_iter().map(f64::from).collect(),
        (2, true, false) => img.to_rgb16().into_raw().into_iter().map(f64::from).collect(),
        (2, true, true) => img.to_rgba16().into_raw().into_iter().map(f64::from).collect(),
        (_, _, false) => img.to_rgb32f().into_raw().into_iter().map(f64::from).collect(),
        (_, _, true) => img.to_rgba32f().into_raw().into_iter().map(f64::from).collect(),
    };
    let per = ct.bytes_per_pixel() as usize / samples;
    let s = if !colour && per > 2 { if alpha { 4 } else { 3 } } else { s };
    let bits = [8, 16].get(per - 1).copied().unwrap_or(32);
    Ok(Pixels { width: w, height: h, samples: s, data, bits, format: if bits == 32 { 3 } else { 1 } })
}

/// Options of `imwrite`.
#[derive(Default)]
pub struct WriteOptions {
    pub quality: Option<u8>,
    pub bit_depth: Option<u8>,
}

/// Write pixels (`samples` per pixel, 8- or 16-bit values) to a file of the format its
/// extension names (or `fmt`).
pub fn write(path: &Path, fmt: &str, p: &Pixels, depth: u8, opts: &WriteOptions) -> Result<()> {
    let (w, h) = (p.width as u32, p.height as u32);
    let err = |e: &dyn std::fmt::Display| Error::msg(format!("cannot write \"{}\": {e}", path.display()));
    let bytes: Vec<u8> = match fmt {
        "tif" | "tiff" => tiff::write(p, depth),
        "jpg" | "jpeg" => {
            if p.samples == 2 || p.samples == 4 {
                return Err(Error::msg("JPEG files have no transparency").hint("save as PNG or TIFF to keep the alpha channel"));
            }
            let px: Vec<u8> = p.data.iter().map(|&v| if depth == 16 { (v / 257.0).round() as u8 } else { v as u8 }).collect();
            let ct = if p.samples == 1 { image::ExtendedColorType::L8 } else { image::ExtendedColorType::Rgb8 };
            let mut out = Vec::new();
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, opts.quality.unwrap_or(75)).encode(&px, w, h, ct).map_err(|e| err(&e))?;
            out
        }
        "png" | "gif" | "bmp" | "webp" => {
            let format = image::ImageFormat::from_extension(fmt).ok_or_else(|| bad_format(fmt))?;
            let deep = depth == 16 && fmt == "png";
            let img: image::DynamicImage = if deep {
                let d: Vec<u16> = p.data.iter().map(|&v| v as u16).collect();
                match p.samples {
                    1 => image::ImageBuffer::<image::Luma<u16>, _>::from_raw(w, h, d).map(Into::into),
                    2 => image::ImageBuffer::<image::LumaA<u16>, _>::from_raw(w, h, d).map(Into::into),
                    3 => image::ImageBuffer::<image::Rgb<u16>, _>::from_raw(w, h, d).map(Into::into),
                    _ => image::ImageBuffer::<image::Rgba<u16>, _>::from_raw(w, h, d).map(Into::into),
                }
            } else {
                let d: Vec<u8> = p.data.iter().map(|&v| if depth == 16 { (v / 257.0).round() as u8 } else { v as u8 }).collect();
                match p.samples {
                    1 => image::ImageBuffer::<image::Luma<u8>, _>::from_raw(w, h, d).map(Into::into),
                    2 => image::ImageBuffer::<image::LumaA<u8>, _>::from_raw(w, h, d).map(Into::into),
                    3 => image::ImageBuffer::<image::Rgb<u8>, _>::from_raw(w, h, d).map(Into::into),
                    _ => image::ImageBuffer::<image::Rgba<u8>, _>::from_raw(w, h, d).map(Into::into),
                }
            }
            .ok_or_else(|| Error::msg("internal error: image buffer size"))?;
            // GIF, BMP and WebP take 8-bit RGB(A) only
            let img = match (fmt, p.samples) {
                ("png", _) => img,
                (_, 2 | 4) => image::DynamicImage::ImageRgba8(img.to_rgba8()),
                _ => image::DynamicImage::ImageRgb8(img.to_rgb8()),
            };
            let mut out = std::io::Cursor::new(Vec::new());
            img.write_to(&mut out, format).map_err(|e| err(&e))?;
            out.into_inner()
        }
        other => return Err(bad_format(other)),
    };
    std::fs::write(path, bytes).map_err(|e| err(&e))
}

// ---------------------------------------------------------------- builtins

fn text(v: &Value) -> Option<String> {
    match v {
        Value::Str(s) | Value::Char(s) => Some(s.clone()),
        _ => None,
    }
}

/// Integer sample values for a file of `depth` bits from image values from black `lo` to
/// white `hi` (the image's class range).
fn quantize(m: &Matrix, (lo, hi): (f64, f64), depth: u8) -> Vec<f64> {
    let top = if depth == 16 { 65535.0 } else { 255.0 };
    m.data.iter().map(|&v| if v.is_nan() { 0.0 } else { ((v - lo) / (hi - lo) * top).round().clamp(0.0, top) }).collect()
}

/// The image value of decoded pixels (without alpha) and the alpha plane, by bit depth.
pub fn to_values(p: &Pixels) -> (Value, Option<Value>) {
    let mut planes = p.planes();
    let alpha = if p.samples == 2 || p.samples == 4 { planes.pop() } else { None };
    let make = |ch: Vec<Matrix>| match (p.bits, p.format) {
        (1, _) => {
            let img = image_value(ch, None);
            Value::Bool(img.to_matrix().expect("numbers").map(|v| f64::from(v > 0.0)))
        }
        (64, _) => image_value(ch, None),
        (_, 3) => image_value(ch, Some(NumClass::Single)),
        (8, 2) => image_value(ch, Some(NumClass::Int8)),
        (16, 2) => image_value(ch, Some(NumClass::Int16)),
        (32, 2) => image_value(ch, Some(NumClass::Int32)),
        (16, _) => image_value(ch, Some(NumClass::UInt16)),
        (32, _) => image_value(ch, Some(NumClass::UInt32)),
        _ => image_value(ch, Some(NumClass::UInt8)),
    };
    (make(planes), alpha.map(|a| make(vec![a])))
}

/// The file format from the first bytes.
fn sniff(b: &[u8]) -> Option<&'static str> {
    Some(if b.starts_with(b"\x89PNG") {
        "png"
    } else if b.starts_with(&[0xFF, 0xD8]) {
        "jpg"
    } else if b.starts_with(b"II*\0") || b.starts_with(b"MM\0*") {
        "tif"
    } else if b.starts_with(b"GIF8") {
        "gif"
    } else if b.starts_with(b"BM") {
        "bmp"
    } else if b.len() >= 12 && &b[..4] == b"RIFF" && &b[8..12] == b"WEBP" {
        "webp"
    } else {
        return None;
    })
}

/// `imfinfo`: what a file holds, as MATLAB's fields (the ones every format has).
fn info(path: &Path) -> Result<Value> {
    use numera_core::containers::{struct_val, StructArray};
    let bytes = std::fs::read(path).map_err(|e| Error::msg(format!("cannot read \"{}\": {e}", path.display())))?;
    let format = sniff(&bytes).ok_or_else(|| bad_format(&format_of(path).unwrap_or_default()))?;
    let p = read(path)?;
    // palette images: PNG colour type 3, every GIF, TIFF photometric 3 (read as RGB)
    let indexed = match format {
        "png" => bytes.get(25) == Some(&3),
        "gif" => true,
        "bmp" => bytes.get(28).is_some_and(|&b| b <= 8),
        _ => false,
    };
    let colour = p.samples >= 3;
    let bits = if p.bits == 1 { 1 } else { p.bits as usize };
    let depth = if indexed { if format == "bmp" { bytes[28] as usize } else { 8 } } else { bits * p.samples };
    let colour_type = if indexed {
        "indexed"
    } else if colour {
        "truecolor"
    } else {
        "grayscale"
    };
    let meta = std::fs::metadata(path).ok();
    let modified = meta.as_ref().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs_f64().floor());
    let zone = numera_core::tz::zone("local").ok();
    let date = modified.map(|t| numera_core::time::format_zoned(t, "dd-MMM-yyyy HH:mm:ss", zone.as_deref())).unwrap_or_default();
    let full = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf()).display().to_string();
    let full = full.strip_prefix(r"\\?\").map(str::to_string).unwrap_or(full);
    let num = |v: f64| Value::Num(Matrix::scalar(v));
    let fields = vec![
        ("Filename".to_string(), Value::Str(full)),
        ("FileModDate".to_string(), Value::Str(date)),
        ("FileSize".to_string(), num(bytes.len() as f64)),
        ("Format".to_string(), Value::Str(format.into())),
        ("Width".to_string(), num(p.width as f64)),
        ("Height".to_string(), num(p.height as f64)),
        ("BitDepth".to_string(), num(depth as f64)),
        ("ColorType".to_string(), Value::Str(colour_type.into())),
        ("NumberOfSamples".to_string(), num(p.samples as f64)),
        ("HasAlpha".to_string(), Value::boolean(p.samples == 2 || p.samples == 4)),
    ];
    Ok(struct_val(StructArray::scalar(fields)))
}

pub fn register(it: &mut Interpreter) {
    it.register(
        "imfinfo",
        "imfinfo(\"file\") — what an image file holds: Filename, FileModDate, FileSize, Format, Width, Height, BitDepth\n  (bits per pixel), ColorType (\"truecolor\", \"grayscale\" or \"indexed\"), NumberOfSamples and HasAlpha",
        |_, a, _| {
            let name = a.first().and_then(text).ok_or_else(|| Error::msg("give the file name: imfinfo(\"photo.png\")"))?;
            Ok(vec![info(Path::new(&name))?])
        },
    );
    it.register(
        "imread",
        "imread(\"file\") — read a PNG, JPEG, TIFF, GIF, BMP or WebP image: an H×W array for grey images, H×W×3 for colour,\n  uint8 (16-bit files uint16, float TIFF single); [A, map, alpha] = imread(...) also gives the transparency (map is always [])",
        |_, a, nargout| {
            let name = a.first().and_then(text).ok_or_else(|| Error::msg("give the file name: imread(\"photo.png\")"))?;
            if a.len() > 1 {
                return Err(Error::msg("imread takes one file name").hint("the format comes from the file itself"));
            }
            let p = read(Path::new(&name))?;
            let (img, alpha) = to_values(&p);
            let mut out = vec![img];
            if nargout > 1 {
                out.push(Value::Num(Matrix::empty()));
                out.push(alpha.unwrap_or_else(|| Value::Num(Matrix::empty())));
            }
            Ok(out)
        },
    );
    it.register(
        "imwrite",
        "imwrite(A, \"file\") — save an H×W or H×W×3 image (format from the extension: png, jpg, tif, gif, bmp, webp); uint8 and double (0–1)\n  give 8 bits, uint16 gives 16 bits (PNG, TIFF). imwrite(X, map, \"file\") writes an indexed image in colour.\n  Options: \"Alpha\", A (transparency, PNG/TIFF), \"Quality\", 0–100 (JPEG, default 75), \"BitDepth\", 8 | 16",
        |_, a, _| {
            let Some(fpos) = a.iter().position(|v| text(v).is_some()) else {
                return Err(Error::msg("give the image and a file name: imwrite(A, \"out.png\")"));
            };
            let name = text(&a[fpos]).expect("checked");
            let path = Path::new(&name);
            let img = match &a[..fpos] {
                [img] => channels(img, "imwrite's image")?,
                [x, map] => {
                    // values 1..N pick rows (uint8 images: 0..N-1, as MATLAB)
                    let shift = if matches!(x, Value::Typed(_)) { 1.0 } else { 0.0 };
                    let (x, map) = (x.to_matrix()?, map.to_matrix()?);
                    if map.cols != 3 || map.rows == 0 {
                        return Err(Error::msg("the colormap of an indexed image is N×3"));
                    }
                    Image::new((0..3).map(|k| x.map(|v| map.data[k * map.rows + ((v + shift).round().clamp(1.0, map.rows as f64) as usize - 1)])).collect(), None)
                }
                _ => return Err(Error::msg("give imwrite(A, \"file\") or imwrite(X, map, \"file\")")),
            };
            let mut rest = &a[fpos + 1..];
            let mut fmt = format_of(path).unwrap_or_default();
            if rest.len() % 2 == 1 {
                fmt = text(&rest[0]).ok_or_else(|| Error::msg("the format must be a string, e.g. \"png\""))?.to_lowercase();
                rest = &rest[1..];
            }
            let mut opts = WriteOptions::default();
            let mut alpha: Option<Value> = None;
            for kv in rest.chunks(2) {
                let key = text(&kv[0]).ok_or_else(|| Error::msg("imwrite options are name/value pairs"))?.to_lowercase();
                match key.as_str() {
                    "alpha" => alpha = Some(kv[1].clone()),
                    "quality" => {
                        let q = kv[1].as_scalar()?;
                        if !(0.0..=100.0).contains(&q) {
                            return Err(Error::msg("the JPEG quality is 0–100"));
                        }
                        opts.quality = Some(q.round().max(1.0) as u8);
                    }
                    "bitdepth" => {
                        let d = kv[1].as_scalar()?;
                        if d != 8.0 && d != 16.0 {
                            return Err(Error::msg("the bit depth is 8 or 16"));
                        }
                        opts.bit_depth = Some(d as u8);
                    }
                    _ => return Err(Error::msg(format!("unknown imwrite option \"{key}\"")).hint("use Alpha, Quality or BitDepth")),
                }
            }
            if !matches!(fmt.as_str(), "png" | "jpg" | "jpeg" | "tif" | "tiff" | "gif" | "bmp" | "webp") {
                return Err(bad_format(&fmt));
            }
            let (h, w) = (img.rows(), img.cols());
            if h == 0 || w == 0 {
                return Err(Error::msg("the image is empty"));
            }
            let deep = matches!(img.class, Some(NumClass::UInt16 | NumClass::Int16 | NumClass::UInt32 | NumClass::Int32 | NumClass::UInt64 | NumClass::Int64));
            let depth = opts.bit_depth.unwrap_or(if deep && matches!(fmt.as_str(), "png" | "tif" | "tiff") { 16 } else { 8 });
            let mut q: Vec<Vec<f64>> = img.ch.iter().map(|m| quantize(m, img.range(), depth)).collect();
            if let Some(al) = alpha {
                let al = channels(&al, "the alpha channel")?;
                if al.ch.len() != 1 || al.rows() != h || al.cols() != w {
                    return Err(Error::msg(format!("the alpha channel must be {h}×{w} like the image, got {}×{}", al.rows(), al.cols())));
                }
                q.push(quantize(&al.ch[0], al.range(), depth));
            }
            let n = q.len();
            let mut data = Vec::with_capacity(w * h * n);
            for r in 0..h {
                for c in 0..w {
                    data.extend(q.iter().map(|p| p[c * h + r]));
                }
            }
            write(path, &fmt, &Pixels { width: w, height: h, samples: n, data, bits: depth, format: 1 }, depth, &opts)?;
            Ok(vec![])
        },
    );
}

// ---------------------------------------------------------------- TIFF

pub(crate) mod tiff {
    use super::*;

    struct Ifd<'a> {
        b: &'a [u8],
        le: bool,
        entries: Vec<(u16, u16, u32, usize)>,
    }

    impl Ifd<'_> {
        fn u16(&self, at: usize) -> u16 {
            let s = [self.b[at], self.b[at + 1]];
            if self.le { u16::from_le_bytes(s) } else { u16::from_be_bytes(s) }
        }
        fn u32(&self, at: usize) -> u32 {
            let s = [self.b[at], self.b[at + 1], self.b[at + 2], self.b[at + 3]];
            if self.le { u32::from_le_bytes(s) } else { u32::from_be_bytes(s) }
        }
        /// The values of a tag (integers of any width).
        fn get(&self, tag: u16) -> Option<Vec<u64>> {
            let &(_, ty, count, at) = self.entries.iter().find(|e| e.0 == tag)?;
            let size = match ty {
                1 | 2 | 6 | 7 => 1,
                3 | 8 => 2,
                4 | 9 | 11 => 4,
                16 => 8,
                _ => return None,
            };
            let count = count as usize;
            let start = if size * count <= 4 { at } else { self.u32(at) as usize };
            if start + size * count > self.b.len() {
                return None;
            }
            Some(
                (0..count)
                    .map(|k| match size {
                        1 => self.b[start + k] as u64,
                        2 => self.u16(start + 2 * k) as u64,
                        _ => self.u32(start + 4 * k) as u64,
                    })
                    .collect(),
            )
        }
        fn one(&self, tag: u16) -> Option<u64> {
            self.get(tag).and_then(|v| v.first().copied())
        }
        /// The values of a FLOAT, DOUBLE or integer tag as f64.
        fn f64s(&self, tag: u16) -> Option<Vec<f64>> {
            let &(_, ty, count, at) = self.entries.iter().find(|e| e.0 == tag)?;
            let size = match ty {
                11 => 4,
                12 => 8,
                _ => return self.get(tag).map(|v| v.into_iter().map(|x| x as f64).collect()),
            };
            let count = count as usize;
            let start = if size * count <= 4 { at } else { self.u32(at) as usize };
            let bytes = self.b.get(start..start.checked_add(size * count)?)?;
            Some(
                bytes
                    .chunks(size)
                    .map(|c| {
                        let mut q = [0u8; 8];
                        q[..size].copy_from_slice(c);
                        if !self.le {
                            q[..size].reverse();
                        }
                        if size == 4 { f64::from(f32::from_le_bytes([q[0], q[1], q[2], q[3]])) } else { f64::from_le_bytes(q) }
                    })
                    .collect(),
            )
        }
        /// An ASCII tag without its final NUL.
        fn ascii(&self, tag: u16) -> Option<String> {
            let b: Vec<u8> = self.get(tag)?.into_iter().map(|x| x as u8).collect();
            Some(String::from_utf8_lossy(&b).trim_end_matches('\0').trim().to_string())
        }
    }

    /// The georeferencing tags of a GeoTIFF (first image).
    #[derive(Default, Debug)]
    pub struct GeoTags {
        /// ModelPixelScale (33550): sx, sy, sz.
        pub scale: Option<Vec<f64>>,
        /// ModelTiepoint (33922): i, j, k, x, y, z (several tie points in a row).
        pub tiepoints: Option<Vec<f64>>,
        /// ModelTransformation (34264): a 4×4 matrix, row by row.
        pub transform: Option<Vec<f64>>,
        /// GeoKeyDirectory (34735).
        pub keys: Option<Vec<u64>>,
        /// GeoDoubleParams (34736).
        pub doubles: Option<Vec<f64>>,
        /// GDAL_NODATA (42113).
        pub nodata: Option<String>,
    }

    pub fn geo_tags(b: &[u8]) -> std::result::Result<GeoTags, String> {
        if !(b.starts_with(b"II*\0") || b.starts_with(b"MM\0*")) {
            return Err("not a TIFF file".into());
        }
        let le = b[0] == b'I';
        let mut ifd = Ifd { b, le, entries: Vec::new() };
        let off = ifd.u32(4) as usize;
        if off + 2 > b.len() {
            return Err("truncated file".into());
        }
        let n = ifd.u16(off) as usize;
        if off + 2 + 12 * n > b.len() {
            return Err("truncated directory".into());
        }
        ifd.entries = (0..n).map(|k| off + 2 + 12 * k).map(|e| (ifd.u16(e), ifd.u16(e + 2), ifd.u32(e + 4), e + 8)).collect();
        Ok(GeoTags {
            scale: ifd.f64s(33550),
            tiepoints: ifd.f64s(33922),
            transform: ifd.f64s(34264),
            keys: ifd.get(34735),
            doubles: ifd.f64s(34736),
            nodata: ifd.ascii(42113),
        })
    }

    fn inflate(c: u64, data: &[u8], expect: usize) -> std::result::Result<Vec<u8>, String> {
        match c {
            1 => Ok(data.to_vec()),
            5 => {
                let mut out = Vec::with_capacity(expect);
                let r = weezl::decode::Decoder::with_tiff_size_switch(weezl::BitOrder::Msb, 8).into_vec(&mut out).decode(data);
                // a strip may end without an end code; what was decoded is kept
                if out.is_empty() {
                    r.status.map_err(|e| format!("LZW: {e}"))?;
                }
                Ok(out)
            }
            8 | 32946 => {
                let mut out = Vec::with_capacity(expect);
                flate2::read::ZlibDecoder::new(data).read_to_end(&mut out).map_err(|e| format!("Deflate: {e}"))?;
                Ok(out)
            }
            32773 => {
                let mut out = Vec::with_capacity(expect);
                let mut i = 0;
                while i < data.len() && out.len() < expect {
                    let n = data[i] as i8;
                    i += 1;
                    if n >= 0 {
                        let end = (i + n as usize + 1).min(data.len());
                        out.extend_from_slice(&data[i..end]);
                        i = end;
                    } else if n != -128 {
                        if let Some(&b) = data.get(i) {
                            out.extend(std::iter::repeat_n(b, (1 - n as i32) as usize));
                        }
                        i += 1;
                    }
                }
                Ok(out)
            }
            7 => Err("JPEG-compressed TIFF is not supported; convert it to PNG or an uncompressed TIFF".into()),
            other => Err(format!("compression {other} is not supported (none, LZW, Deflate and PackBits are)")),
        }
    }

    pub fn read(b: &[u8]) -> std::result::Result<Pixels, String> {
        let le = b[0] == b'I';
        let mut ifd = Ifd { b, le, entries: Vec::new() };
        let off = ifd.u32(4) as usize;
        if off + 2 > b.len() {
            return Err("truncated file".into());
        }
        let n = ifd.u16(off) as usize;
        if off + 2 + 12 * n > b.len() {
            return Err("truncated directory".into());
        }
        ifd.entries = (0..n).map(|k| off + 2 + 12 * k).map(|e| (ifd.u16(e), ifd.u16(e + 2), ifd.u32(e + 4), e + 8)).collect();
        let w = ifd.one(256).ok_or("no width")? as usize;
        let h = ifd.one(257).ok_or("no height")? as usize;
        if w == 0 || h == 0 || w * h > 1 << 28 {
            return Err(format!("unsupported size {w}×{h}"));
        }
        let spp = ifd.one(277).unwrap_or(1) as usize;
        let bits = ifd.one(258).unwrap_or(1) as usize;
        let comp = ifd.one(259).unwrap_or(1);
        let photo = ifd.one(262).unwrap_or(1);
        let planar = ifd.one(284).unwrap_or(1);
        let predictor = ifd.one(317).unwrap_or(1);
        // SampleFormat: 1 unsigned, 2 signed, 3 floating point
        let fmt = match ifd.one(339).unwrap_or(1) {
            f @ (2 | 3) => f,
            _ => 1,
        };
        let float = fmt == 3;
        if !matches!(bits, 1 | 8 | 16 | 32 | 64) || (float && bits < 32) || (bits == 64 && !float) || spp == 0 || spp > 4 {
            return Err(format!("{bits}-bit {} samples are not supported", if float { "float" } else { "integer" }));
        }
        if photo == 3 && (spp != 1 || bits >= 32) {
            return Err("unsupported palette image".into());
        }
        // strips or tiles: (offsets, byte counts, block width, block height)
        let (offsets, counts, bw, bh) = if let Some(to) = ifd.get(324) {
            let tw = ifd.one(322).ok_or("no tile width")? as usize;
            let th = ifd.one(323).ok_or("no tile length")? as usize;
            (to, ifd.get(325).ok_or("no tile byte counts")?, tw, th)
        } else {
            let rps = (ifd.one(278).unwrap_or(h as u64) as usize).min(h).max(1);
            (ifd.get(273).ok_or("no strip offsets")?, ifd.get(279).ok_or("no strip byte counts")?, w, rps)
        };
        if bw == 0 || bh == 0 {
            return Err("zero tile size".into());
        }
        let per_plane = if planar == 2 { 1 } else { spp };
        let row_bytes = (bw * per_plane * bits).div_ceil(8);
        let (across, down) = (w.div_ceil(bw), h.div_ceil(bh));
        let blocks_per_plane = across * down;
        let planes = if planar == 2 { spp } else { 1 };
        if offsets.len() < blocks_per_plane * planes || counts.len() < offsets.len() {
            return Err("missing strips or tiles".into());
        }
        let mut data = vec![0.0; w * h * spp];
        for plane in 0..planes {
            for blk in 0..blocks_per_plane {
                let k = plane * blocks_per_plane + blk;
                let (o, c) = (offsets[k] as usize, counts[k] as usize);
                let raw = b.get(o..o.saturating_add(c).min(b.len())).ok_or("strip outside the file")?;
                let mut px = inflate(comp, raw, row_bytes * bh)?;
                let (bx, by) = ((blk % across) * bw, (blk / across) * bh);
                if predictor == 2 {
                    let step = per_plane;
                    for row in px.chunks_mut(row_bytes) {
                        match bits {
                            8 => {
                                for i in step..row.len() {
                                    row[i] = row[i].wrapping_add(row[i - step]);
                                }
                            }
                            16 => {
                                let get = |r: &[u8], i: usize| if le { u16::from_le_bytes([r[2 * i], r[2 * i + 1]]) } else { u16::from_be_bytes([r[2 * i], r[2 * i + 1]]) };
                                for i in step..row.len() / 2 {
                                    let v = get(row, i).wrapping_add(get(row, i - step));
                                    let bytes = if le { v.to_le_bytes() } else { v.to_be_bytes() };
                                    row[2 * i] = bytes[0];
                                    row[2 * i + 1] = bytes[1];
                                }
                            }
                            _ => {}
                        }
                    }
                } else if predictor == 3 {
                    return Err("the floating-point predictor is not supported".into());
                }
                for yy in 0..bh {
                    let y = by + yy;
                    if y >= h {
                        break;
                    }
                    let row = match px.get(yy * row_bytes..(yy + 1) * row_bytes) {
                        Some(r) => r,
                        None => break,
                    };
                    for xx in 0..bw {
                        let x = bx + xx;
                        if x >= w {
                            break;
                        }
                        for s in 0..per_plane {
                            let i = xx * per_plane + s;
                            let bytes = |n: usize| -> [u8; 8] {
                                let mut q = [0u8; 8];
                                q[..n].copy_from_slice(&row[n * i..n * i + n]);
                                if !le {
                                    q[..n].reverse();
                                }
                                q
                            };
                            let v = match (bits, fmt) {
                                (1, _) => f64::from((row[i / 8] >> (7 - i % 8)) & 1) * 255.0,
                                (8, 2) => f64::from(row[i] as i8),
                                (8, _) => f64::from(row[i]),
                                (16, f) => {
                                    let q = bytes(2);
                                    let u = u16::from_le_bytes([q[0], q[1]]);
                                    if f == 2 { f64::from(u as i16) } else { f64::from(u) }
                                }
                                (32, f) => {
                                    let q = bytes(4);
                                    let u = u32::from_le_bytes([q[0], q[1], q[2], q[3]]);
                                    match f {
                                        3 => f64::from(f32::from_bits(u)),
                                        2 => f64::from(u as i32),
                                        _ => f64::from(u),
                                    }
                                }
                                _ => f64::from_le_bytes(bytes(8)),
                            };
                            let ch = if planar == 2 { plane } else { s };
                            data[(y * w + x) * spp + ch] = v;
                        }
                    }
                }
                px.clear();
            }
        }
        let top = match (bits, fmt) {
            (_, 3) => 1.0,
            (16, _) => 65535.0,
            (32, _) => u32::MAX as f64,
            _ => 255.0,
        };
        if photo == 0 {
            data.iter_mut().for_each(|v| *v = top - *v);
        }
        if photo == 3 {
            let map = ifd.get(320).ok_or("no colour map")?;
            let n = 1usize << bits;
            if map.len() < 3 * n {
                return Err("short colour map".into());
            }
            let idx = |v: f64| if bits == 1 { (v / 255.0) as usize } else { v as usize };
            let map = &map;
            let rgb: Vec<f64> = data.iter().flat_map(|&v| (0..3).map(move |k| (map[k * n + idx(v).min(n - 1)] as f64 / 257.0).round())).collect();
            return Ok(Pixels { width: w, height: h, samples: 3, data: rgb, bits: 8, format: 1 });
        }
        // extra samples beyond grey+alpha / RGBA are dropped
        let samples = match (photo, spp) {
            (2, 3) | (2, 4) => spp,
            (2, _) => return Err("an RGB TIFF needs 3 or 4 samples per pixel".into()),
            (_, 1) | (_, 2) => spp,
            _ => {
                let keep: Vec<f64> = data.chunks(spp).map(|c| c[0]).collect();
                return Ok(Pixels { width: w, height: h, samples: 1, data: keep, bits: bits as u8, format: fmt as u8 });
            }
        };
        Ok(Pixels { width: w, height: h, samples, data, bits: bits as u8, format: fmt as u8 })
    }

    /// A little-endian baseline TIFF with LZW strips.
    pub fn write(p: &Pixels, depth: u8) -> Vec<u8> {
        write_tags(p, depth, &[])
    }

    /// An extra tag for [`write_tags`]: tag, type, count and the little-endian bytes.
    pub type Tag = (u16, u16, u32, Vec<u8>);

    /// Write a TIFF with extra tags (GeoTIFF). 32-bit samples are written as float.
    pub fn write_tags(p: &Pixels, depth: u8, extra: &[Tag]) -> Vec<u8> {
        let (w, h, s) = (p.width, p.height, p.samples);
        let bps = depth as usize / 8;
        let row_bytes = w * s * bps;
        let rows_per_strip = (65536 / row_bytes.max(1)).clamp(1, h);
        let mut strips: Vec<Vec<u8>> = Vec::new();
        for r0 in (0..h).step_by(rows_per_strip) {
            let mut raw = Vec::with_capacity(rows_per_strip * row_bytes);
            for v in &p.data[r0 * w * s..((r0 + rows_per_strip).min(h)) * w * s] {
                if depth == 32 {
                    raw.extend((*v as f32).to_le_bytes());
                } else if depth == 16 {
                    raw.extend((*v as u16).to_le_bytes());
                } else {
                    raw.push(*v as u8);
                }
            }
            let mut enc = weezl::encode::Encoder::with_tiff_size_switch(weezl::BitOrder::Msb, 8);
            strips.push(enc.encode(&raw).unwrap_or_default());
        }
        let mut out: Vec<u8> = b"II*\0\0\0\0\0".to_vec();
        let mut offsets = Vec::new();
        for st in &strips {
            offsets.push(out.len() as u32);
            out.extend(st);
            if out.len() % 2 == 1 {
                out.push(0);
            }
        }
        // out-of-line values
        let mut put = |vals: &[u32], short: bool| -> u32 {
            let at = out.len() as u32;
            for v in vals {
                if short {
                    out.extend((*v as u16).to_le_bytes());
                } else {
                    out.extend(v.to_le_bytes());
                }
            }
            at
        };
        let n = strips.len() as u32;
        let counts: Vec<u32> = strips.iter().map(|s| s.len() as u32).collect();
        let bits_at = if s > 2 { Some(put(&vec![depth as u32; s], true)) } else { None };
        let off_at = if n > 1 { put(&offsets, false) } else { offsets[0] };
        let cnt_at = if n > 1 { put(&counts, false) } else { counts[0] };
        let colour = s >= 3;
        let alpha = s == 2 || s == 4;
        // (tag, type, count, value): type 3 SHORT, 4 LONG
        let mut tags: Vec<(u16, u16, u32, u32)> = vec![
            (256, 4, 1, w as u32),
            (257, 4, 1, h as u32),
            (258, 3, s as u32, bits_at.unwrap_or(if s == 2 { (depth as u32) | (depth as u32) << 16 } else { depth as u32 })),
            (259, 3, 1, 5),
            (262, 3, 1, if colour { 2 } else { 1 }),
            (273, 4, n, off_at),
            (277, 3, 1, s as u32),
            (278, 4, 1, rows_per_strip as u32),
            (279, 4, n, cnt_at),
            (284, 3, 1, 1),
        ];
        if alpha {
            tags.push((338, 3, 1, 2)); // unassociated alpha
        }
        if depth == 32 {
            tags.push((339, 3, 1, 3)); // floating point
        }
        for (tag, ty, count, bytes) in extra {
            let v = if bytes.len() <= 4 {
                let mut q = [0u8; 4];
                q[..bytes.len()].copy_from_slice(bytes);
                u32::from_le_bytes(q)
            } else {
                if out.len() % 2 == 1 {
                    out.push(0);
                }
                let at = out.len() as u32;
                out.extend(bytes);
                at
            };
            tags.push((*tag, *ty, *count, v));
        }
        tags.sort_by_key(|t| t.0);
        if out.len() % 2 == 1 {
            out.push(0);
        }
        let ifd = out.len() as u32;
        out[4..8].copy_from_slice(&ifd.to_le_bytes());
        out.extend((tags.len() as u16).to_le_bytes());
        for (tag, ty, count, v) in tags {
            out.extend(tag.to_le_bytes());
            out.extend(ty.to_le_bytes());
            out.extend(count.to_le_bytes());
            out.extend(v.to_le_bytes());
        }
        out.extend(0u32.to_le_bytes());
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiff_round_trip() {
        for (s, depth) in [(1, 8), (3, 8), (4, 16), (2, 8)] {
            let (w, h) = (37, 5000 / 37);
            let top = if depth == 16 { 65535 } else { 255 };
            let data: Vec<f64> = (0..w * h * s).map(|k| ((k * 7919) % (top + 1)) as f64).collect();
            let p = Pixels { width: w, height: h, samples: s, data: data.clone(), bits: depth, format: 1 };
            let bytes = tiff::write(&p, depth);
            let back = tiff::read(&bytes).unwrap();
            assert_eq!((back.width, back.height, back.samples), (w, h, s));
            assert_eq!(back.data, data, "{s} samples, {depth} bits");
        }
    }

    #[test]
    fn packbits() {
        // the example from the TIFF 6.0 specification
        let packed = [0xFE, 0xAA, 0x02, 0x80, 0x00, 0x2A, 0xFD, 0xAA, 0x03, 0x80, 0x00, 0x2A, 0x22, 0xF7, 0xAA];
        let f = packed.to_vec();
        // via a tiny one-row file: 24 bytes, grey 8-bit
        let n = 24u32;
        let mut b: Vec<u8> = b"II*\0".to_vec();
        b.extend(8u32.to_le_bytes());
        let tags: [(u16, u16, u32, u32); 7] = [(256, 4, 1, n), (257, 4, 1, 1), (258, 3, 1, 8), (259, 3, 1, 32773), (262, 3, 1, 1), (273, 4, 1, 8 + 2 + 7 * 12 + 4), (279, 4, 1, f.len() as u32)];
        b.extend((tags.len() as u16).to_le_bytes());
        for (t, ty, c, v) in tags {
            b.extend(t.to_le_bytes());
            b.extend(ty.to_le_bytes());
            b.extend(c.to_le_bytes());
            b.extend(v.to_le_bytes());
        }
        b.extend(0u32.to_le_bytes());
        b.extend(&f);
        let p = tiff::read(&b).unwrap();
        let want: Vec<f64> = [0xAA, 0xAA, 0xAA, 0x80, 0x00, 0x2A, 0xAA, 0xAA, 0xAA, 0xAA, 0x80, 0x00, 0x2A, 0x22, 0xAA, 0xAA, 0xAA, 0xAA, 0xAA, 0xAA, 0xAA, 0xAA, 0xAA, 0xAA].iter().map(|&v| v as f64).collect();
        assert_eq!(p.data, want);
    }
}
