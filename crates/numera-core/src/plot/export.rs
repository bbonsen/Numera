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
