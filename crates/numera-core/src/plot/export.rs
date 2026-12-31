//! Saving figures as files: SVG here, PNG and PDF through an exporter that a crate with
//! a rasterizer and PDF writer installs (numera-doc does, for the CLI and the app).

use std::sync::RwLock;

/// Image formats a figure can be saved as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageFormat {
    Svg,
    Png,
    Pdf,
}

impl ImageFormat {
    /// From a file extension or a `print` device (`png`, `-dpng`, `pdf`, `-dsvg`…).
    pub fn parse(s: &str) -> Option<ImageFormat> {
        match s.trim_start_matches("-d").to_ascii_lowercase().as_str() {
            "svg" => Some(ImageFormat::Svg),
            "png" => Some(ImageFormat::Png),
            "pdf" => Some(ImageFormat::Pdf),
            _ => None,
        }
    }
    pub fn extension(self) -> &'static str {
        match self {
            ImageFormat::Svg => "svg",
            ImageFormat::Png => "png",
            ImageFormat::Pdf => "pdf",
        }
    }
}

/// Turns a figure's SVG into PNG or PDF bytes. `scale` is pixels per SVG pixel (PNG only).
pub type Exporter = fn(svg: &str, format: ImageFormat, scale: f64) -> Result<Vec<u8>, String>;

static EXPORTER: RwLock<Option<Exporter>> = RwLock::new(None);

/// Install the PNG/PDF exporter (process-wide).
pub fn set_exporter(f: Exporter) {
    *EXPORTER.write().unwrap_or_else(|e| e.into_inner()) = Some(f);
}

/// The figure as file bytes.
pub fn export(svg: &str, format: ImageFormat, scale: f64) -> Result<Vec<u8>, String> {
    if format == ImageFormat::Svg {
        return Ok(svg.as_bytes().to_vec());
    }
    let f = *EXPORTER.read().unwrap_or_else(|e| e.into_inner());
    match f {
        Some(f) => f(svg, format, scale),
        None => Err(format!("saving as {} needs the numera-doc crate (the numera CLI and app include it)", format.extension().to_uppercase())),
    }
}

/// Encodes the frames of an animation (PNG bytes, as the exporter makes them) as an animated GIF:
/// `delay_ms` per frame, `repeat` times (0: for ever). numera-data installs one (it has the image
/// codecs; numera-core has none).
pub type GifEncoder = fn(frames: &[Vec<u8>], delay_ms: u32, repeat: u16) -> Result<Vec<u8>, String>;

static GIF: RwLock<Option<GifEncoder>> = RwLock::new(None);

/// Install the animated-GIF encoder (process-wide).
pub fn set_gif_encoder(f: GifEncoder) {
    *GIF.write().unwrap_or_else(|e| e.into_inner()) = Some(f);
}

/// A figure as an animated GIF: its frames (`movie`) or the figure itself as one frame, each drawn
/// through the PNG exporter at `scale`.
pub fn animated_gif(fig: &super::Figure, scale: f64) -> Result<Vec<u8>, String> {
    let enc = (*GIF.read().unwrap_or_else(|e| e.into_inner())).ok_or("saving as GIF needs the numera-data crate (the numera CLI and app include it)")?;
    let frames: Vec<&super::Figure> = if fig.frames.is_empty() { vec![fig] } else { fig.frames.iter().collect() };
    let pngs = frames.iter().map(|f| export(&f.to_svg_export(), ImageFormat::Png, scale)).collect::<Result<Vec<_>, _>>()?;
    let fps = if fig.fps > 0.0 { fig.fps } else { 12.0 };
    let delay = (1000.0 / fps).round().max(10.0) as u32;
    enc(&pngs, delay, fig.repeat.min(u16::MAX as usize) as u16)
}

/// Appends the frames of the GIF `new` to the GIF `old` (`exportgraphics(…, "Append", true)`): the
/// frame blocks of `new` go in before the end of `old`, byte for byte, so that a loop appending a
/// frame each step does not decode and encode again what is written. Both must have the same size,
/// as MATLAB asks.
pub fn append_gif(old: &[u8], new: &[u8]) -> Result<Vec<u8>, String> {
    let a = gif_blocks(old).map_err(|e| format!("the file to append to is not a GIF Numera can add to ({e})"))?;
    let b = gif_blocks(new)?;
    if a.size != b.size {
        return Err(format!("the frame is {}×{} pixels and the GIF {}×{}: appended frames must have the same size", b.size.0, b.size.1, a.size.0, a.size.1));
    }
    let mut out = Vec::with_capacity(old.len() + new.len());
    out.extend_from_slice(&old[..a.end]);
    for r in &b.frames {
        out.extend_from_slice(&new[r.clone()]);
    }
    out.push(0x3B);
    Ok(out)
}

struct GifBlocks {
    size: (u16, u16),
    /// Each frame: its graphic control extension (if any) through its image data.
    frames: Vec<std::ops::Range<usize>>,
    /// Where the trailer starts (or the data ends).
    end: usize,
}

/// The block structure of a GIF file (GIF89a, the Graphics Interchange Format specification).
fn gif_blocks(g: &[u8]) -> Result<GifBlocks, String> {
    let bad = || "it is cut short".to_string();
    if g.len() < 13 || !(g.starts_with(b"GIF89a") || g.starts_with(b"GIF87a")) {
        return Err("no GIF header".into());
    }
    let size = (u16::from_le_bytes([g[6], g[7]]), u16::from_le_bytes([g[8], g[9]]));
    let table = |flags: u8| if flags & 0x80 != 0 { 3usize << ((flags & 7) + 1) } else { 0 };
    let mut i = 13 + table(g[10]);
    // the data sub-blocks starting at j: where they end
    let sub_blocks = |mut j: usize| -> Result<usize, String> {
        loop {
            let n = *g.get(j).ok_or_else(bad)? as usize;
            j += 1 + n;
            if n == 0 {
                return Ok(j);
            }
        }
    };
    let mut frames = Vec::new();
    let mut start: Option<usize> = None;
    loop {
        match g.get(i).copied() {
            None => return Ok(GifBlocks { size, frames, end: i }),
            Some(0x3B) => return Ok(GifBlocks { size, frames, end: i }),
            Some(0x21) => {
                let label = *g.get(i + 1).ok_or_else(bad)?;
                if label == 0xF9 {
                    start = Some(i);
                }
                i = sub_blocks(i + 2)?;
            }
            Some(0x2C) => {
                let flags = *g.get(i + 9).ok_or_else(bad)?;
                let from = start.take().unwrap_or(i);
                // descriptor, local colour table, LZW code size, then the image data
                i = sub_blocks(i + 10 + table(flags) + 1)?;
                frames.push(from..i);
            }
            Some(b) => return Err(format!("unknown block 0x{b:02X} at byte {i}")),
        }
    }
}

#[cfg(test)]
mod gif_tests {
    use super::*;

    /// A GIF of w×h with one frame per colour index (a 2-colour local table, one LZW block).
    fn gif(w: u16, h: u16, frames: usize) -> Vec<u8> {
        let mut g = b"GIF89a".to_vec();
        g.extend_from_slice(&w.to_le_bytes());
        g.extend_from_slice(&h.to_le_bytes());
        g.extend_from_slice(&[0, 0, 0]);
        g.extend_from_slice(&[0x21, 0xFF, 11]);
        g.extend_from_slice(b"NETSCAPE2.0");
        g.extend_from_slice(&[3, 1, 0, 0, 0]);
        for k in 0..frames {
            g.extend_from_slice(&[0x21, 0xF9, 4, 0, 10, 0, 0, 0]);
            g.push(0x2C);
            g.extend_from_slice(&[0, 0, 0, 0]);
            g.extend_from_slice(&w.to_le_bytes());
            g.extend_from_slice(&h.to_le_bytes());
            g.push(0x80); // a local table of 2 colours
            g.extend_from_slice(&[k as u8, 0, 0, 255, 255, 255]);
            g.extend_from_slice(&[2, 2, 0x44, 0x01, 0]);
        }
        g.push(0x3B);
        g
    }

    #[test]
    fn frames_are_added_before_the_end() {
        let old = gif(4, 3, 2);
        let new = gif(4, 3, 1);
        let both = append_gif(&old, &new).unwrap();
        let b = gif_blocks(&both).unwrap();
        assert_eq!(b.frames.len(), 3);
        assert_eq!(b.size, (4, 3));
        assert_eq!(*both.last().unwrap(), 0x3B);
        // the header and loop extension are the old file's, once
        assert_eq!(both.windows(11).filter(|w| w == b"NETSCAPE2.0").count(), 1);
        assert!(both.starts_with(&old[..old.len() - 1]));
        let e = append_gif(&old, &gif(5, 3, 1)).unwrap_err();
        assert!(e.contains("same size"), "{e}");
        assert!(append_gif(b"\x89PNG....", &new).unwrap_err().contains("not a GIF"));
    }
}
