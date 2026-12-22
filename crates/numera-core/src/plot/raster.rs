//! Pixel images (`imshow`, `image`): RGBA pixels drawn as one embedded PNG.

use super::colormap::Colormap;
use super::layer::{Pixels, Raster};
use super::Axes;
use std::fmt::Write;
use std::io::Write as _;

fn crc32(data: &[u8]) -> u32 {
    let mut c = !0u32;
    for &b in data {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
        }
    }
    !c
}

/// A PNG file of 8-bit RGBA pixels, row by row from the top.
pub fn png_rgba(width: usize, height: usize, rgba: &[u8]) -> Vec<u8> {
    let mut raw = Vec::with_capacity(height * (width * 4 + 1));
    for row in rgba.chunks(width * 4).take(height) {
        raw.push(0);
        raw.extend_from_slice(row);
    }
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    let _ = z.write_all(&raw);
    let data = z.finish().unwrap_or_default();
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |ty: &[u8], body: &[u8]| {
        out.extend((body.len() as u32).to_be_bytes());
        let mut c = ty.to_vec();
        c.extend_from_slice(body);
        out.extend(&c);
        out.extend(crc32(&c).to_be_bytes());
    };
    let mut ihdr = (width as u32).to_be_bytes().to_vec();
    ihdr.extend((height as u32).to_be_bytes());
    ihdr.extend([8, 6, 0, 0, 0]);
    chunk(b"IHDR", &ihdr);
    chunk(b"IDAT", &data);
    chunk(b"IEND", &[]);
    out
}

pub fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        s.push(T[(n >> 18) as usize & 63] as char);
        s.push(T[(n >> 12) as usize & 63] as char);
        s.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        s.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    s
}

/// Draw the image over its cells: pixel (r, c) covers the cell around (x[c], y[r]).
pub(crate) fn draw(r: &Raster, ax: &Axes, s: &mut String, cmap: &Colormap, clim: Option<(f64, f64)>) {
    if r.width == 0 || r.height == 0 {
        return;
    }
    let [x0, x1, y0, y1] = r.edges();
    let (px0, px1) = (ax.sx(x0), ax.sx(x1));
    let (py0, py1) = (ax.sy(y0), ax.sy(y1));
    let (left, w) = (px0.min(px1), (px1 - px0).abs());
    let (top, h) = (py0.min(py1), (py1 - py0).abs());
    // row 1 is drawn at y0: at the top when the y axis grows downwards
    let flip_y = py0 > py1;
    let flip_x = px0 > px1;
    let scaled;
    let rgba = match &r.pixels {
        Pixels::Rgba(b) => b,
        Pixels::Indexed(values) => {
            let n = cmap.colors().map_or(256, <[_]>::len) as f64;
            scaled = values
                .iter()
                .flat_map(|&v| {
                    if v.is_nan() {
                        return [0, 0, 0, 0];
                    }
                    let (r, g, b) = cmap.rgb((v.floor().clamp(1.0, n) - 0.5) / n);
                    [r, g, b, 255]
                })
                .collect::<Vec<u8>>();
            &scaled
        }
        Pixels::Scaled { values, lo, hi } => {
            let (lo, hi) = clim.unwrap_or((*lo, *hi));
            let span = if hi > lo { hi - lo } else { 1.0 };
            scaled = values
                .iter()
                .flat_map(|&v| {
                    if v.is_nan() {
                        return [0, 0, 0, 0];
                    }
                    let (r, g, b) = cmap.rgb((v - lo) / span);
                    [r, g, b, 255]
                })
                .collect::<Vec<u8>>();
            &scaled
        }
    };
    let png = base64(&png_rgba(r.width, r.height, rgba));
    let transform = if flip_x || flip_y {
        format!(
            r#" transform="translate({:.2} {:.2}) scale({} {})""#,
            if flip_x { 2.0 * left + w } else { 0.0 },
            if flip_y { 2.0 * top + h } else { 0.0 },
            if flip_x { -1 } else { 1 },
            if flip_y { -1 } else { 1 }
        )
    } else {
        String::new()
    };
    let _ = write!(
        s,
        r#"<image class="raster" x="{left:.2}" y="{top:.2}" width="{w:.2}" height="{h:.2}" preserveAspectRatio="none" style="image-rendering:pixelated" image-rendering="optimizeSpeed"{transform} href="data:image/png;base64,{png}"/>"#
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_and_base64() {
        let png = png_rgba(2, 1, &[255, 0, 0, 255, 0, 0, 255, 128]);
        let _ = Pixels::Rgba(vec![]);
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert_eq!(&png[12..16], b"IHDR");
        assert_eq!(crc32(b"IEND"), 0xAE42_6082);
        assert_eq!(base64(b"Man"), "TWFu");
        assert_eq!(base64(b"Ma"), "TWE=");
    }
}
