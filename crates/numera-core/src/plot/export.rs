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
