//! A figure's SVG as PNG (resvg) or as a one-page PDF (Typst, like the document export),
//! for `saveas`, `print` and `exportgraphics`. [`register`] installs this as numera-core's
//! figure exporter.

use numera_core::plot::export::ImageFormat;
use std::sync::{Arc, OnceLock};

/// Install the PNG/PDF figure exporter for `saveas`, `print` and `exportgraphics`.
pub fn register() {
    numera_core::plot::export::set_exporter(export);
}

fn export(svg: &str, format: ImageFormat, scale: f64) -> Result<Vec<u8>, String> {
    match format {
        ImageFormat::Png => figure_png(svg, scale),
        ImageFormat::Pdf => figure_pdf(svg),
        ImageFormat::Svg => Ok(svg.as_bytes().to_vec()),
    }
}

/// Fonts for rasterizing: the system's, plus Typst's bundled fonts so math and text
/// still render on a machine without the usual fonts.
fn fontdb() -> Arc<resvg::usvg::fontdb::Database> {
    static DB: OnceLock<Arc<resvg::usvg::fontdb::Database>> = OnceLock::new();
    DB.get_or_init(|| {
        let mut db = resvg::usvg::fontdb::Database::new();
        db.load_system_fonts();
        for data in typst_assets::fonts() {
            db.load_font_data(data.to_vec());
        }
        let families: std::collections::HashSet<String> = db.faces().flat_map(|f| f.families.iter().map(|(n, _)| n.clone())).collect();
        let first = |names: &[&'static str]| names.iter().copied().find(|n| families.contains(*n));
        let sans = first(&["Helvetica", "Arial", "Segoe UI", "DejaVu Sans", "Liberation Sans", "Noto Sans"]).unwrap_or("New Computer Modern");
        let serif = first(&["Times New Roman", "Times", "Libertinus Serif"]).unwrap_or("New Computer Modern");
        db.set_sans_serif_family(sans);
        db.set_serif_family(serif);
        Arc::new(db)
    })
    .clone()
}

fn options() -> resvg::usvg::Options<'static> {
    let mut opt = resvg::usvg::Options { fontdb: fontdb(), ..Default::default() };
    opt.font_resolver.select_font = select_font();
    opt
}

/// Like usvg's default font choice, except that italic text skips families without an
/// italic face: math is set in 'STIX Two Math', which has none, and browsers then slant
/// it; resvg cannot, so a later family in the list (Times) supplies real italics.
fn select_font() -> resvg::usvg::FontSelectionFn<'static> {
    use resvg::usvg::fontdb::{Family, Query, Style, Weight};
    use resvg::usvg::{FontFamily, FontStyle};
    let default = resvg::usvg::FontResolver::default_font_selector();
    Box::new(move |font, db| {
        if font.style() != FontStyle::Normal {
            for fam in font.families() {
                let family = match fam {
                    FontFamily::Named(s) => Family::Name(s),
                    FontFamily::Serif => Family::Serif,
                    FontFamily::SansSerif => Family::SansSerif,
                    FontFamily::Monospace => Family::Monospace,
                    _ => continue,
                };
                let q = Query { families: &[family], weight: Weight(font.weight()), style: Style::Italic, ..Default::default() };
                if let Some(id) = db.query(&q) {
                    if db.face(id).is_some_and(|f| f.style != Style::Normal) {
                        return Some(id);
                    }
                }
            }
        }
        default(font, db)
    })
}

/// PNG bytes of an SVG figure, `scale` device pixels per SVG pixel, on white.
pub fn figure_png(svg: &str, scale: f64) -> Result<Vec<u8>, String> {
    let opt = options();
    let tree = resvg::usvg::Tree::from_str(svg, &opt).map_err(|e| format!("cannot read the figure SVG: {e}"))?;
    let size = tree.size().to_int_size().scale_by(scale as f32).ok_or("the figure is too large to rasterize")?;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(size.width(), size.height()).ok_or("the figure is too large to rasterize")?;
    pixmap.fill(resvg::tiny_skia::Color::WHITE);
    resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(scale as f32, scale as f32), &mut pixmap.as_mut());
    pixmap.encode_png().map_err(|e| format!("cannot encode PNG: {e}"))
}

/// The SVG with its text turned into outlines, set in the same fonts as the PNG export
/// (system fonts, then Typst's). Documents embed figures this way so their text looks
/// as in the app instead of in Typst's or the word processor's fallback fonts.
pub fn outline_text(svg: &str) -> Result<String, String> {
    let tree = resvg::usvg::Tree::from_str(svg, &options()).map_err(|e| format!("cannot read the figure SVG: {e}"))?;
    Ok(tree.to_string(&resvg::usvg::WriteOptions::default()))
}

/// Figure bytes for a document: SVG with outlined text (unchanged if that fails), other
/// formats as they are.
pub(crate) fn document_figure(f: &crate::Figure) -> Vec<u8> {
    if f.format != crate::ImageFormat::Svg {
        return f.data.clone();
    }
    std::str::from_utf8(&f.data).ok().and_then(|s| outline_text(s).ok()).map_or_else(|| f.data.clone(), String::into_bytes)
}

/// A one-page PDF the size of the figure, all vector graphics. Text is turned into
/// outlines with the same fonts as the PNG, so both look like the figure in the app
/// (Typst would otherwise set it in its own bundled serif fonts).
pub fn figure_pdf(svg: &str) -> Result<Vec<u8>, String> {
    let fig = crate::Figure { data: svg.as_bytes().to_vec(), format: crate::ImageFormat::Svg, alt: String::new(), caption: None };
    let (w, h) = fig.pixel_size().unwrap_or((640.0, 400.0));
    let svg = outline_text(svg)?;
    // CSS pixels are 3/4 of a point
    let source = format!("#set page(width: {:.2}pt, height: {:.2}pt, margin: 0pt)\n#image(\"figure.svg\", width: 100%)\n", w * 0.75, h * 0.75);
    crate::pdf::compile(source, vec![("figure.svg".into(), svg.as_bytes().to_vec())])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn figure_svg() -> String {
        let mut it = numera_core::interp::Interpreter::new();
        let (_, err) = it.run("x = linspace(0, 1, 20); plot(x, x.^2); title(\"$y = x^2$\"); xlabel(\"x\")");
        assert!(err.is_none());
        it.take_figures()[0].to_svg_export()
    }

    #[test]
    fn document_figures_have_outlined_text() {
        let svg = figure_svg();
        assert!(svg.contains("<text"));
        let f = crate::Figure { data: svg.into_bytes(), format: crate::ImageFormat::Svg, alt: String::new(), caption: None };
        let out = String::from_utf8(document_figure(&f)).unwrap();
        assert!(!out.contains("<text") && out.contains("<path"), "text became outlines");
        let png = crate::Figure { data: vec![1, 2, 3], format: crate::ImageFormat::Png, alt: String::new(), caption: None };
        assert_eq!(document_figure(&png), vec![1, 2, 3]);
    }

    #[test]
    fn png_has_the_figure_size_times_scale() {
        let png = figure_png(&figure_svg(), 2.0).unwrap();
        assert_eq!(&png[1..4], b"PNG");
        let be = |i: usize| u32::from_be_bytes([png[i], png[i + 1], png[i + 2], png[i + 3]]);
        assert_eq!((be(16), be(20)), (1280, 800));
    }

    #[test]
    fn pdf_is_one_page() {
        let pdf = figure_pdf(&figure_svg()).unwrap();
        assert!(pdf.starts_with(b"%PDF"));
        let text = String::from_utf8_lossy(&pdf);
        assert_eq!(text.matches("/Type /Page\n").count() + text.matches("/Type /Page ").count() + text.matches("/Type/Page/").count(), 1, "one page");
    }

    #[test]
    fn saveas_and_print_write_files() {
        register();
        let dir = std::env::temp_dir().join(format!("numera_saveas_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let d = dir.display().to_string().replace('\\', "/");
        let mut it = numera_core::interp::Interpreter::new();
        let (_, err) = it.run(&format!(
            "plot(1:3)\nsaveas(gcf, \"{d}/a.png\")\nsaveas(gcf, \"{d}/b\", \"pdf\")\nprint -dsvg {d}/c\nprint(\"-r48\", \"{d}/d.png\")\nexportgraphics(gcf, \"{d}/e.pdf\")"
        ));
        assert!(err.is_none(), "{err:?}");
        let read = |n: &str| std::fs::read(dir.join(n)).unwrap_or_else(|e| panic!("{n}: {e}"));
        assert_eq!(&read("a.png")[1..4], b"PNG");
        assert!(read("b.pdf").starts_with(b"%PDF"));
        assert!(String::from_utf8(read("c.svg")).unwrap().starts_with("<svg"));
        let d48 = read("d.png");
        let w = u32::from_be_bytes([d48[16], d48[17], d48[18], d48[19]]);
        assert_eq!(w, 320, "48 dpi is half the figure's 640 px");
        assert!(read("e.pdf").starts_with(b"%PDF"));
        std::fs::remove_dir_all(&dir).ok();
    }
}
