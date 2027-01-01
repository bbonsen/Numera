//! OpenDocument Text export (`.odt`), for LibreOffice and Word users who edit after export.
//!
//! The package is written directly: `content.xml` with the text, `styles.xml` with named
//! styles (headings, body, code, output, error, figure), figures under `Pictures/`, and each
//! formula as an embedded formula object (`Object N/content.xml`, MathML) with an SVG
//! picture of it as replacement for programs that cannot edit formulas.

use crate::{mixed_inlines, tables, xml_esc, Block, Document, Figure, Inline, Template};
use numera_core::tex;
use std::fmt::Write as _;
use std::io::Write as _;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

const NS: &str = r#"xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" xmlns:xlink="http://www.w3.org/1999/xlink" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:meta="urn:oasis:names:tc:opendocument:xmlns:meta:1.0" xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0" xmlns:math="http://www.w3.org/1998/Math/MathML" office:version="1.3""#;

/// Body text size in points; formulas are measured at this size.
const BODY_PT: f64 = 11.0;
/// LibreOffice's formula boxes are about this much taller than Numera's layout of them.
const LO_HEIGHT_RATIO: f64 = 1.3;
/// Widest a figure may be, in cm (A4 with 2 cm margins leaves 17 cm).
const MAX_FIG_CM: f64 = 15.5;

/// Write the document as an `.odt` file's bytes.
pub fn to_odt(doc: &Document) -> Result<Vec<u8>, String> {
    let mut w = OdtWriter::default();
    let mut body = String::new();
    let template = doc.template();
    w.narrow = template == Template::TwoColumn;
    w.title_block(doc, template, &mut body);
    let mut text = String::new();
    for b in doc.blocks.iter().chain(&doc.reference_blocks()) {
        w.top_block(b, &mut text);
    }
    if template == Template::TwoColumn {
        // the text in a two-column section, below the title block
        let _ = write!(body, r#"<text:section text:style-name="Sect_columns" text:name="Text">{text}</text:section>"#);
    } else {
        body.push_str(&text);
    }
    let content = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document-content {NS}><office:automatic-styles>{AUTO_STYLES}{}</office:automatic-styles><office:body><office:text>{body}</office:text></office:body></office:document-content>"#,
        w.auto
    );
    let meta = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document-meta {NS}><office:meta><meta:generator>Numera {}</meta:generator><dc:title>{}</dc:title><dc:language>{}</dc:language>{}</office:meta></office:document-meta>"#,
        env!("CARGO_PKG_VERSION"),
        xml_esc(doc.display_title()),
        xml_esc(&doc.language().0),
        if doc.meta.authors.is_empty() { String::new() } else { format!("<dc:creator>{}</dc:creator>", xml_esc(&doc.meta.authors.join(", "))) }
    );

    let mut manifest = String::from(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0" manifest:version="1.3"><manifest:file-entry manifest:full-path="/" manifest:version="1.3" manifest:media-type="application/vnd.oasis.opendocument.text"/><manifest:file-entry manifest:full-path="content.xml" manifest:media-type="text/xml"/><manifest:file-entry manifest:full-path="styles.xml" manifest:media-type="text/xml"/><manifest:file-entry manifest:full-path="meta.xml" manifest:media-type="text/xml"/><manifest:file-entry manifest:full-path="settings.xml" manifest:media-type="text/xml"/>"#,
    );
    for (path, mime, _) in &w.parts {
        let _ = write!(manifest, r#"<manifest:file-entry manifest:full-path="{}" manifest:media-type="{mime}"/>"#, xml_esc(path));
    }
    for k in 1..=w.formulas {
        let _ = write!(
            manifest,
            r#"<manifest:file-entry manifest:full-path="Object {k}/" manifest:version="1.3" manifest:media-type="application/vnd.oasis.opendocument.formula"/>"#
        );
    }
    manifest.push_str("</manifest:manifest>");

    let mut zip = ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    let deflated = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    let err = |e: zip::result::ZipError| format!("ODT export failed: {e}");
    let io = |e: std::io::Error| format!("ODT export failed: {e}");
    // The mimetype must come first and uncompressed, so tools can recognise the file.
    zip.start_file("mimetype", stored).map_err(err)?;
    zip.write_all(b"application/vnd.oasis.opendocument.text").map_err(io)?;
    for (name, data) in [
        ("content.xml", content.into_bytes()),
        ("styles.xml", styles(doc).into_bytes()),
        ("meta.xml", meta.into_bytes()),
        ("settings.xml", SETTINGS.as_bytes().to_vec()),
        ("META-INF/manifest.xml", manifest.into_bytes()),
    ] {
        zip.start_file(name, deflated).map_err(err)?;
        zip.write_all(&data).map_err(io)?;
    }
    for (path, mime, data) in &w.parts {
        if path.ends_with('/') {
            continue;
        }
        let opts = if mime.starts_with("image/png") || mime.starts_with("image/jpeg") { stored } else { deflated };
        zip.start_file(path, opts).map_err(err)?;
        zip.write_all(data).map_err(io)?;
    }
    Ok(zip.finish().map_err(err)?.into_inner())
}

/// Asks LibreOffice to align inline formulas on the text baseline.
const SETTINGS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document-settings xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:config="urn:oasis:names:tc:opendocument:xmlns:config:1.0" office:version="1.3"><office:settings><config:config-item-set config:name="ooo:configuration-settings"><config:config-item config:name="MathBaselineAlignment" config:type="boolean">true</config:config-item></config:config-item-set></office:settings></office:document-settings>"#;

#[derive(Default)]
struct OdtWriter {
    /// Extra package files: (path, media type, bytes).
    parts: Vec<(String, String, Vec<u8>)>,
    formulas: usize,
    figures: usize,
    tables: usize,
    /// Two columns: numbered equations use the narrower tab stops.
    narrow: bool,
    /// Automatic styles made while writing (table and column widths, smaller type).
    auto: String,
    auto_names: std::collections::HashSet<String>,
    /// Set by a table too wide for an upright page: its block goes on a landscape page.
    turn: bool,
    /// Where the last block of the text starts, if it is code: code goes on the landscape
    /// page of its output.
    code_at: Option<usize>,
}

/// The text width in points: A4 with 2 cm margins, upright and landscape; a column of two.
const TEXT_PT: f64 = 17.0 / 2.54 * 72.0;
const TURNED_PT: f64 = 25.7 / 2.54 * 72.0;
const COLUMN_PT: f64 = 8.15 / 2.54 * 72.0;
/// Cell padding on each side, in em.
const CELL_PAD_EM: f64 = 0.25;

const AUTO_STYLES: &str = r#"<style:style style:name="Sect_columns" style:family="section"><style:section-properties text:dont-balance-text-columns="false"><style:columns fo:column-count="2" fo:column-gap="0.7cm"/></style:section-properties></style:style><style:style style:name="P_landscape" style:family="paragraph" style:parent-style-name="Standard" style:master-page-name="Landscape"><style:paragraph-properties fo:margin-top="0cm" fo:margin-bottom="0cm"/><style:text-properties fo:font-size="2pt"/></style:style><style:style style:name="P_portrait" style:family="paragraph" style:parent-style-name="Standard" style:master-page-name="Standard"><style:paragraph-properties fo:margin-top="0cm" fo:margin-bottom="0cm"/><style:text-properties fo:font-size="2pt"/></style:style><style:style style:name="P_title_page_end" style:family="paragraph" style:parent-style-name="Standard"><style:paragraph-properties fo:break-after="page"/></style:style><style:style style:name="T_strike" style:family="text"><style:text-properties style:text-line-through-style="solid" style:text-line-through-type="single"/></style:style><style:style style:name="fr_formula" style:family="graphic" style:parent-style-name="Formula"><style:graphic-properties style:vertical-pos="from-top" style:vertical-rel="baseline" fo:padding="0cm" fo:border="none"/></style:style><style:style style:name="fr_figure" style:family="graphic" style:parent-style-name="Graphics"><style:graphic-properties style:vertical-pos="top" style:vertical-rel="baseline" fo:padding="0cm" fo:border="none"/></style:style><text:list-style style:name="L_bullet"><text:list-level-style-bullet text:level="1" text:bullet-char="•"><style:list-level-properties text:list-level-position-and-space-mode="label-alignment"><style:list-level-label-alignment text:label-followed-by="listtab" text:list-tab-stop-position="0.635cm" fo:text-indent="-0.635cm" fo:margin-left="0.635cm"/></style:list-level-properties></text:list-level-style-bullet><text:list-level-style-bullet text:level="2" text:bullet-char="◦"><style:list-level-properties text:list-level-position-and-space-mode="label-alignment"><style:list-level-label-alignment text:label-followed-by="listtab" text:list-tab-stop-position="1.27cm" fo:text-indent="-0.635cm" fo:margin-left="1.27cm"/></style:list-level-properties></text:list-level-style-bullet></text:list-style><text:list-style style:name="L_number"><text:list-level-style-number text:level="1" style:num-suffix="." style:num-format="1"><style:list-level-properties text:list-level-position-and-space-mode="label-alignment"><style:list-level-label-alignment text:label-followed-by="listtab" text:list-tab-stop-position="0.635cm" fo:text-indent="-0.635cm" fo:margin-left="0.635cm"/></style:list-level-properties></text:list-level-style-number><text:list-level-style-number text:level="2" style:num-suffix="." style:num-format="a"><style:list-level-properties text:list-level-position-and-space-mode="label-alignment"><style:list-level-label-alignment text:label-followed-by="listtab" text:list-tab-stop-position="1.27cm" fo:text-indent="-0.635cm" fo:margin-left="1.27cm"/></style:list-level-properties></text:list-level-style-number></text:list-style>"#;

/// Text of a code-like block as paragraphs, keeping spaces and tabs.
fn preformatted(text: &str, style: &str, out: &mut String) {
    for line in text.split('\n') {
        let _ = write!(out, r#"<text:p text:style-name="{style}">"#);
        let mut spaces = 0usize;
        let flush = |n: &mut usize, out: &mut String| {
            match *n {
                0 => {}
                1 => out.push(' '),
                k => {
                    let _ = write!(out, r#"<text:s text:c="{k}"/>"#);
                }
            }
            *n = 0;
        };
        for (i, c) in line.chars().enumerate() {
            match c {
                // a space at the start of a paragraph must be written as <text:s/>
                ' ' if i == 0 => out.push_str("<text:s/>"),
                ' ' => spaces += 1,
                '\t' => {
                    flush(&mut spaces, out);
                    out.push_str("<text:tab/>");
                }
                '\r' => {}
                c => {
                    flush(&mut spaces, out);
                    out.push_str(&xml_esc(&c.to_string()));
                }
            }
        }
        flush(&mut spaces, out);
        out.push_str("</text:p>");
    }
}

fn cm(px: f64) -> f64 {
    px * 2.54 / 96.0
}

impl OdtWriter {
    /// Add an automatic style once.
    fn style(&mut self, name: &str, xml: impl FnOnce() -> String) {
        if self.auto_names.insert(name.to_string()) {
            self.auto.push_str(&xml());
        }
    }

    /// A paragraph style like `parent` in a smaller font, aligned `l`, `c` or `r`.
    fn sized(&mut self, parent: &str, size: f64, align: char) -> String {
        let name = format!("{parent}_{}{}", (size * 10.0).round(), if align == 'l' { String::new() } else { format!("_{align}") });
        let align = match align {
            'r' => r#"<style:paragraph-properties fo:text-align="end"/>"#,
            'c' => r#"<style:paragraph-properties fo:text-align="center"/>"#,
            _ => "",
        };
        self.style(&name, || {
            format!(r#"<style:style style:name="{name}" style:family="paragraph" style:parent-style-name="{parent}">{align}<style:text-properties fo:font-size="{size}pt"/></style:style>"#)
        });
        name
    }

    /// A block of the text; one with a table too wide for an upright page goes on a page
    /// of its own in landscape, with the code before it.
    fn top_block(&mut self, b: &Block, out: &mut String) {
        let start = out.len();
        self.turn = false;
        self.block(b, out, None);
        let code_at = self.code_at.take();
        let code = matches!(b, Block::Code(_) | Block::Listing(_));
        if code {
            self.code_at = Some(start);
        }
        if self.turn {
            let s = out.split_off(if code { start } else { code_at.unwrap_or(start) });
            let _ = write!(out, r#"<text:p text:style-name="P_landscape"/>{s}<text:p text:style-name="P_portrait"/>"#);
        }
    }

    /// A table of cells already in ODF markup, columns `cols_em` wide, fitted to the page
    /// at `base` points; left-aligned and indented (output) or centred.
    fn table(&mut self, head: &[String], rows: &[Vec<String>], cols_em: &[f64], align: &[char], (base, indent): (f64, bool), out: &mut String) {
        self.tables += 1;
        let n = self.tables;
        let cols = cols_em.len().max(1);
        // LibreOffice's fonts run a little wider than the estimate; room for the borders
        let cols_em: Vec<f64> = cols_em.iter().map(|w| w * 1.08 + 0.2).collect();
        let cols_em = cols_em.as_slice();
        let (width, turned) = if self.narrow { (COLUMN_PT, None) } else { (TEXT_PT, Some(TURNED_PT)) };
        let f = tables::fit(cols_em, CELL_PAD_EM, base, width, turned);
        self.turn |= f.turn;
        let avail = if f.turn { TURNED_PT } else { width } - if indent { 10.0 } else { 0.0 };
        let col_pt: Vec<f64> = (0..cols).map(|k| (cols_em.get(k).copied().unwrap_or(1.0) + 2.0 * CELL_PAD_EM) * f.size * 1.04).collect();
        let total: f64 = col_pt.iter().sum();
        let scale = (avail / total).min(1.0);
        let cm = |pt: f64| pt * scale / 72.0 * 2.54;
        let placement = if indent { r#"table:align="left" fo:margin-left="0.35cm""# } else { r#"table:align="center""# };
        let mut styles = format!(
            r#"<style:style style:name="Tbl{n}" style:family="table"><style:table-properties style:width="{:.3}cm" {placement} fo:margin-top="0.1cm" fo:margin-bottom="0.25cm"/></style:style>"#,
            cm(total)
        );
        for (k, w) in col_pt.iter().enumerate() {
            let _ = write!(styles, r#"<style:style style:name="Tbl{n}.C{k}" style:family="table-column"><style:table-column-properties style:column-width="{:.3}cm"/></style:style>"#, cm(*w));
        }
        self.auto.push_str(&styles);
        // padding that scales with the font
        let cell = format!("Tbl_cell_{}", (f.size * 10.0).round());
        let pad = CELL_PAD_EM * f.size / 72.0 * 2.54;
        self.style(&cell, || {
            format!(
                r#"<style:style style:name="{cell}" style:family="table-cell"><style:table-cell-properties fo:border="0.5pt solid #aaaaaa" fo:padding-top="{:.3}cm" fo:padding-bottom="{:.3}cm" fo:padding-left="{pad:.3}cm" fo:padding-right="{pad:.3}cm"/></style:style>"#,
                pad * 0.5,
                pad * 0.5
            )
        });
        let _ = write!(out, r#"<table:table table:name="Table{n}" table:style-name="Tbl{n}">"#);
        for k in 0..cols {
            let _ = write!(out, r#"<table:table-column table:style-name="Tbl{n}.C{k}"/>"#);
        }
        let head_style = self.sized("Table_20_Heading", f.size, 'l');
        let styles: Vec<String> = (0..cols).map(|k| self.sized("Table_20_Contents", f.size, align.get(k).copied().unwrap_or('l'))).collect();
        let row = |cells: &[String], style: &dyn Fn(usize) -> String, out: &mut String| {
            out.push_str("<table:table-row>");
            for k in 0..cols {
                let _ = write!(
                    out,
                    r#"<table:table-cell table:style-name="{cell}" office:value-type="string"><text:p text:style-name="{}">{}</text:p></table:table-cell>"#,
                    style(k),
                    cells.get(k).map_or("", String::as_str)
                );
            }
            out.push_str("</table:table-row>");
        };
        if !head.is_empty() {
            // repeated at the top of each page
            out.push_str("<table:table-header-rows>");
            row(head, &|_| head_style.clone(), out);
            out.push_str("</table:table-header-rows>");
        }
        for r in rows {
            row(r, &|k| styles[k].clone(), out);
        }
        out.push_str("</table:table>");
    }

    /// A cell's text output; the tables printed in it become tables, and lines too long for
    /// the page are set smaller.
    fn output(&mut self, text: &str, out: &mut String) {
        let width = if self.narrow { COLUMN_PT } else { TEXT_PT } - 10.0;
        for p in tables::output_parts(text) {
            match p {
                tables::OutPart::Text(t) => {
                    let size = tables::mono_size(&t, 9.0, width);
                    let style = if size < 9.0 { self.sized("Numera_20_Output", size, 'l') } else { "Numera_20_Output".to_string() };
                    preformatted(&t, &style, out);
                }
                tables::OutPart::Table(t) => {
                    let cols_em = tables::column_em(&t.head, &t.rows);
                    let head: Vec<String> = t.head.iter().map(|c| xml_esc(c)).collect();
                    let rows: Vec<Vec<String>> = t.rows.iter().map(|r| r.iter().map(|c| xml_esc(c)).collect()).collect();
                    self.table(&head, &rows, &cols_em, &t.align(), (10.0, true), out);
                }
            }
        }
    }

    fn formula(&mut self, src: &str, display: bool) -> String {
        if src.trim().is_empty() {
            return String::new();
        }
        self.formulas += 1;
        let k = self.formulas;
        let mathml = format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n{}", tex::latex_to_mathml(src, display));
        self.parts.push((format!("Object {k}/content.xml"), "text/xml".into(), mathml.into_bytes()));
        // A picture of the formula, used by programs that cannot edit formulas.
        let svg = tex::display_svg(src).replace("currentColor", "#000000");
        self.parts.push((format!("ObjectReplacements/Object {k}"), "image/svg+xml".into(), svg.into_bytes()));
        // The frame gets no size: LibreOffice lays the formula out with its own fonts and
        // sizes the frame to fit (a fixed size would make it shrink the formula). The baseline
        // offset comes from Numera's layout, scaled to LibreOffice's taller formula boxes.
        let (_, ascent, _) = tex::measure(src, BODY_PT, display);
        let y_cm = ascent * LO_HEIGHT_RATIO * 2.54 / 72.0;
        format!(
            r#"<draw:frame draw:style-name="fr_formula" draw:name="Formula {k}" text:anchor-type="as-char" svg:y="-{y_cm:.3}cm" draw:z-index="0"><draw:object xlink:href="./Object {k}" xlink:type="simple" xlink:show="embed" xlink:actuate="onLoad"/><draw:image xlink:href="./ObjectReplacements/Object {k}" xlink:type="simple" xlink:show="embed" xlink:actuate="onLoad"/><svg:desc>{}</svg:desc></draw:frame>"#,
            xml_esc(src)
        )
    }

    fn figure(&mut self, f: &Figure) -> String {
        self.figures += 1;
        let n = self.figures;
        let path = format!("Pictures/figure{n}.{}", f.format.extension());
        self.parts.push((path.clone(), f.format.mime().into(), crate::image::document_figure(f)));
        let (wpx, hpx) = f.pixel_size().unwrap_or((640.0, 400.0));
        let scale = (MAX_FIG_CM / cm(wpx)).min(1.0);
        let (wcm, hcm) = (cm(wpx) * scale, cm(hpx) * scale);
        let caption = match &f.caption {
            Some(c) => {
                let mark = c.id.as_ref().map(|id| format!(r#"<text:bookmark text:name="{}"/>"#, xml_esc(id))).unwrap_or_default();
                let text = self.inlines(&c.text);
                let sep = if text.is_empty() { "" } else { ": " };
                format!(r#"<text:p text:style-name="Figure">{mark}{}{sep}{text}</text:p>"#, xml_esc(&c.prefix()))
            }
            None => String::new(),
        };
        // a figure stays on the page of its caption; one without a caption ends the run of
        // paragraphs that keep together (code, output, figure), so that run stays short
        let style = if caption.is_empty() { "Numera_20_Figure" } else { "Numera_20_Figure_20_Captioned" };
        format!(
            r#"<text:p text:style-name="{style}"><draw:frame draw:style-name="fr_figure" draw:name="Figure {n}" text:anchor-type="as-char" svg:width="{wcm:.3}cm" svg:height="{hcm:.3}cm" draw:z-index="0"><draw:image xlink:href="{path}" xlink:type="simple" xlink:show="embed" xlink:actuate="onLoad" draw:mime-type="{}"/><svg:title>{}</svg:title></draw:frame></text:p>{caption}"#,
            f.format.mime(),
            xml_esc(&f.alt_text())
        )
    }

    fn inlines(&mut self, inl: &[Inline]) -> String {
        let mut o = String::new();
        for i in inl {
            match i {
                Inline::Text(t) => o.push_str(&xml_esc(t)),
                Inline::Emph(v) => {
                    let c = self.inlines(v);
                    let _ = write!(o, r#"<text:span text:style-name="Emphasis">{c}</text:span>"#);
                }
                Inline::Strong(v) => {
                    let c = self.inlines(v);
                    let _ = write!(o, r#"<text:span text:style-name="Strong_20_Emphasis">{c}</text:span>"#);
                }
                Inline::Strike(v) => {
                    let c = self.inlines(v);
                    let _ = write!(o, r#"<text:span text:style-name="T_strike">{c}</text:span>"#);
                }
                Inline::Code(c) => {
                    let _ = write!(o, r#"<text:span text:style-name="Source_20_Text">{}</text:span>"#, xml_esc(c));
                }
                Inline::Math(m) => o.push_str(&self.formula(m, false)),
                Inline::Link { url, children } => {
                    let c = self.inlines(children);
                    let _ = write!(o, r#"<text:a xlink:type="simple" xlink:href="{}" text:style-name="Internet_20_link">{c}</text:a>"#, xml_esc(url));
                }
                Inline::Break => o.push_str("<text:line-break/>"),
                Inline::Cite { text, .. } => o.push_str(&xml_esc(text)),
                Inline::Ref { id, text, known: true } => {
                    let _ = write!(o, r##"<text:a xlink:type="simple" xlink:href="#{}">{}</text:a>"##, xml_esc(id), xml_esc(text));
                }
                Inline::Ref { text, .. } => o.push_str(&xml_esc(text)),
            }
        }
        o
    }

    /// Title, subtitle, authors, date and abstract from the front matter; for a report on a
    /// page of their own, followed by a table of contents.
    fn title_block(&mut self, doc: &Document, template: Template, out: &mut String) {
        let meta = &doc.meta;
        if !meta.has_title_block() && template != Template::Report {
            return;
        }
        if template == Template::Report {
            out.push_str(r#"<text:p text:style-name="Numera_20_Title_20_Space"/>"#);
        }
        let title = self.inlines(&mixed_inlines(doc.display_title()));
        let _ = write!(out, r#"<text:p text:style-name="Title">{title}</text:p>"#);
        if let Some(sub) = &meta.subtitle {
            let c = self.inlines(&mixed_inlines(sub));
            let _ = write!(out, r#"<text:p text:style-name="Subtitle">{c}</text:p>"#);
        }
        if !meta.authors.is_empty() {
            let _ = write!(out, r#"<text:p text:style-name="Numera_20_Author">{}</text:p>"#, xml_esc(&meta.authors.join(", ")));
        }
        if let Some(d) = &meta.date {
            let _ = write!(out, r#"<text:p text:style-name="Numera_20_Date">{}</text:p>"#, xml_esc(d));
        }
        if let Some(paras) = doc.abstract_inlines() {
            for (k, p) in paras.iter().enumerate() {
                let c = self.inlines(p);
                let lead = if k == 0 { r#"<text:span text:style-name="Strong_20_Emphasis">Abstract. </text:span>"# } else { "" };
                let _ = write!(out, r#"<text:p text:style-name="Numera_20_Abstract">{lead}{c}</text:p>"#);
            }
        }
        if template == Template::Report {
            out.push_str(r#"<text:p text:style-name="P_title_page_end"/>"#);
            // the entries without page numbers: the word processor adds them when it updates the index
            let mut entries = String::new();
            for b in &doc.blocks {
                if let Block::Heading(l, inl) = b {
                    if *l <= 3 {
                        let _ = write!(entries, r#"<text:p text:style-name="Contents_20_{l}">{}</text:p>"#, xml_esc(&crate::plain_text(inl)));
                    }
                }
            }
            let _ = write!(
                out,
                r#"<text:table-of-content text:name="Contents" text:protected="true"><text:table-of-content-source text:outline-level="3"><text:index-title-template text:style-name="Contents_20_Heading">Contents</text:index-title-template><text:table-of-content-entry-template text:outline-level="1" text:style-name="Contents_20_1"><text:index-entry-text/><text:index-entry-tab-stop style:type="right" style:leader-char="."/><text:index-entry-page-number/></text:table-of-content-entry-template><text:table-of-content-entry-template text:outline-level="2" text:style-name="Contents_20_2"><text:index-entry-text/><text:index-entry-tab-stop style:type="right" style:leader-char="."/><text:index-entry-page-number/></text:table-of-content-entry-template><text:table-of-content-entry-template text:outline-level="3" text:style-name="Contents_20_3"><text:index-entry-text/><text:index-entry-tab-stop style:type="right" style:leader-char="."/><text:index-entry-page-number/></text:table-of-content-entry-template></text:table-of-content-source><text:index-body><text:index-title text:name="Contents_Head"><text:p text:style-name="Contents_20_Heading">Contents</text:p></text:index-title>{entries}</text:index-body></text:table-of-content>"#
            );
            out.push_str(r#"<text:p text:style-name="P_title_page_end"/>"#);
        }
    }

    /// Write a block. `para_style` overrides the paragraph style (inside quotes and tables).
    fn block(&mut self, b: &Block, out: &mut String, para_style: Option<&str>) {
        match b {
            Block::Heading(level, inl) => {
                let l = (*level).clamp(1, 6);
                let c = self.inlines(inl);
                let _ = write!(out, r#"<text:h text:style-name="Heading_20_{l}" text:outline-level="{l}">{c}</text:h>"#);
            }
            Block::Para(inl) => {
                let c = self.inlines(inl);
                let _ = write!(out, r#"<text:p text:style-name="{}">{c}</text:p>"#, para_style.unwrap_or("Text_20_body"));
            }
            Block::Math(src) => {
                let f = self.formula(src, true);
                let _ = write!(out, r#"<text:p text:style-name="Numera_20_Formula">{f}</text:p>"#);
            }
            Block::Equation { tex, number, id } => {
                let f = self.formula(tex, true);
                let mark = id.as_ref().map(|id| format!(r#"<text:bookmark text:name="{}"/>"#, xml_esc(id))).unwrap_or_default();
                let style = if self.narrow { "Numera_20_Equation_20_Narrow" } else { "Numera_20_Equation" };
                let _ = write!(out, r#"<text:p text:style-name="{style}">{mark}<text:tab/>{f}<text:tab/>({number})</text:p>"#);
            }
            Block::Code(c) | Block::Listing(c) => preformatted(c, "Numera_20_Code", out),
            Block::Output(c) => self.output(c, out),
            Block::Error(c) => preformatted(c, "Numera_20_Error", out),
            Block::Figure(f) => {
                let s = self.figure(f);
                out.push_str(&s);
            }
            Block::List { ordered, start, items } => {
                let style = if *ordered { "L_number" } else { "L_bullet" };
                let _ = write!(out, r#"<text:list text:style-name="{style}">"#);
                for (k, item) in items.iter().enumerate() {
                    if *ordered && k == 0 && *start != 1 {
                        let _ = write!(out, r#"<text:list-item text:start-value="{start}">"#);
                    } else {
                        out.push_str("<text:list-item>");
                    }
                    if item.is_empty() {
                        out.push_str(r#"<text:p text:style-name="List_20_Contents"/>"#);
                    }
                    for b in item {
                        self.block(b, out, Some("List_20_Contents"));
                    }
                    out.push_str("</text:list-item>");
                }
                out.push_str("</text:list>");
            }
            Block::Quote(inner) => {
                for b in inner {
                    self.block(b, out, Some("Quotations"));
                }
            }
            Block::Rule => out.push_str(r#"<text:p text:style-name="Horizontal_20_Line"/>"#),
            Block::Captioned { caption: c, body } => {
                // above the table, in the Table caption style (LibreOffice lists them as tables)
                let mark = c.id.as_ref().map(|id| format!(r#"<text:bookmark text:name="{}"/>"#, xml_esc(id))).unwrap_or_default();
                let text = self.inlines(&c.text);
                let sep = if text.is_empty() { "" } else { ": " };
                let _ = write!(out, r#"<text:p text:style-name="Table">{mark}{}{sep}{text}</text:p>"#, xml_esc(&c.prefix()));
                self.block(body, out, para_style);
            }
            Block::Table { head, rows, align } => {
                let plain = |r: &[Vec<Inline>]| r.iter().map(|c| crate::plain_text(c)).collect::<Vec<_>>();
                let cols_em = tables::column_em(&plain(head), &rows.iter().map(|r| plain(r)).collect::<Vec<_>>());
                let h: Vec<String> = head.iter().map(|c| self.inlines(c)).collect();
                let r: Vec<Vec<String>> = rows.iter().map(|r| r.iter().map(|c| self.inlines(c)).collect()).collect();
                self.table(&h, &r, &cols_em, align, (BODY_PT, false), out);
            }
        }
    }
}

fn styles(doc: &Document) -> String {
    // the text's language, for spelling, hyphenation and screen readers
    let (_, lang, region) = doc.language();
    let country = match (region, doc.meta.lang.is_none()) {
        (Some(r), _) => format!(r#" fo:country="{r}""#),
        (None, true) => r#" fo:country="US""#.to_string(),
        (None, false) => String::new(),
    };
    format!(
        r##"<?xml version="1.0" encoding="UTF-8"?>
<office:document-styles {NS}>
<office:font-face-decls>
<style:font-face style:name="Liberation Serif" svg:font-family="'Liberation Serif'" style:font-family-generic="roman" style:font-pitch="variable"/>
<style:font-face style:name="Liberation Sans" svg:font-family="'Liberation Sans'" style:font-family-generic="swiss" style:font-pitch="variable"/>
<style:font-face style:name="Liberation Mono" svg:font-family="'Liberation Mono'" style:font-family-generic="modern" style:font-pitch="fixed"/>
</office:font-face-decls>
<office:styles>
<style:default-style style:family="paragraph"><style:paragraph-properties fo:hyphenation-ladder-count="no-limit" style:writing-mode="page"/><style:text-properties style:font-name="Liberation Serif" fo:font-size="{BODY_PT}pt" fo:language="{lang}"{country} fo:hyphenate="false"/></style:default-style>
<style:default-style style:family="graphic"><style:graphic-properties style:wrap="none" style:flow-with-text="false"/></style:default-style>
<style:style style:name="Standard" style:family="paragraph" style:class="text"/>
<style:style style:name="Text_20_body" style:display-name="Text body" style:family="paragraph" style:parent-style-name="Standard" style:class="text"><style:paragraph-properties fo:margin-top="0cm" fo:margin-bottom="0.22cm" fo:line-height="120%" fo:text-align="justify"/></style:style>
<style:style style:name="Heading" style:family="paragraph" style:parent-style-name="Standard" style:next-style-name="Text_20_body" style:class="text"><style:paragraph-properties fo:margin-top="0.45cm" fo:margin-bottom="0.2cm" fo:keep-with-next="always"/><style:text-properties style:font-name="Liberation Sans" fo:font-weight="bold"/></style:style>
<style:style style:name="Heading_20_1" style:display-name="Heading 1" style:family="paragraph" style:parent-style-name="Heading" style:default-outline-level="1" style:class="text"><style:text-properties fo:font-size="18pt"/></style:style>
<style:style style:name="Heading_20_2" style:display-name="Heading 2" style:family="paragraph" style:parent-style-name="Heading" style:default-outline-level="2" style:class="text"><style:text-properties fo:font-size="14pt"/></style:style>
<style:style style:name="Heading_20_3" style:display-name="Heading 3" style:family="paragraph" style:parent-style-name="Heading" style:default-outline-level="3" style:class="text"><style:text-properties fo:font-size="12pt"/></style:style>
<style:style style:name="Heading_20_4" style:display-name="Heading 4" style:family="paragraph" style:parent-style-name="Heading" style:default-outline-level="4" style:class="text"><style:text-properties fo:font-size="11pt" fo:font-style="italic"/></style:style>
<style:style style:name="Heading_20_5" style:display-name="Heading 5" style:family="paragraph" style:parent-style-name="Heading" style:default-outline-level="5" style:class="text"><style:text-properties fo:font-size="11pt"/></style:style>
<style:style style:name="Heading_20_6" style:display-name="Heading 6" style:family="paragraph" style:parent-style-name="Heading" style:default-outline-level="6" style:class="text"><style:text-properties fo:font-size="10pt"/></style:style>
<style:style style:name="List_20_Contents" style:display-name="List Contents" style:family="paragraph" style:parent-style-name="Text_20_body" style:class="list"><style:paragraph-properties fo:margin-bottom="0.1cm" fo:text-align="start"/></style:style>
<style:style style:name="Quotations" style:family="paragraph" style:parent-style-name="Text_20_body" style:class="html"><style:paragraph-properties fo:margin-left="1cm" fo:margin-right="1cm"/><style:text-properties fo:font-style="italic"/></style:style>
<style:style style:name="Numera_20_Code" style:display-name="Numera Code" style:family="paragraph" style:parent-style-name="Standard" style:class="html"><style:paragraph-properties fo:margin-top="0.1cm" fo:margin-bottom="0.25cm" style:contextual-spacing="true" fo:keep-with-next="always" fo:background-color="#f3f4f6" fo:padding-left="0.2cm" fo:padding-right="0.2cm" style:join-border="true"/><style:text-properties style:font-name="Liberation Mono" fo:font-size="9pt"/></style:style>
<style:style style:name="Numera_20_Output" style:display-name="Numera Output" style:family="paragraph" style:parent-style-name="Standard" style:class="html"><style:paragraph-properties fo:margin-top="0.1cm" fo:margin-bottom="0.25cm" style:contextual-spacing="true" fo:keep-with-next="always" fo:padding-left="0.25cm" fo:border-left="0.06cm solid #2563eb" style:join-border="true"/><style:text-properties style:font-name="Liberation Mono" fo:font-size="9pt"/></style:style>
<style:style style:name="Numera_20_Error" style:display-name="Numera Error" style:family="paragraph" style:parent-style-name="Numera_20_Output"><style:paragraph-properties fo:border-left="0.06cm solid #dc2626"/><style:text-properties fo:color="#b91c1c"/></style:style>
<style:style style:name="Numera_20_Figure" style:display-name="Numera Figure" style:family="paragraph" style:parent-style-name="Standard"><style:paragraph-properties fo:text-align="center" fo:margin-top="0.2cm" fo:margin-bottom="0.3cm"/></style:style>
<style:style style:name="Numera_20_Figure_20_Captioned" style:display-name="Numera Figure Captioned" style:family="paragraph" style:parent-style-name="Numera_20_Figure"><style:paragraph-properties fo:keep-with-next="always"/></style:style>
<style:style style:name="Caption" style:family="paragraph" style:parent-style-name="Standard" style:class="extra"><style:paragraph-properties fo:text-align="center" fo:margin-top="0cm" fo:margin-bottom="0.35cm"/><style:text-properties fo:font-size="10pt"/></style:style>
<style:style style:name="Figure" style:family="paragraph" style:parent-style-name="Caption" style:class="extra"/>
<style:style style:name="Table" style:family="paragraph" style:parent-style-name="Caption" style:class="extra"><style:paragraph-properties fo:margin-top="0.3cm" fo:margin-bottom="0.15cm" fo:keep-with-next="always"/></style:style>
<style:style style:name="Numera_20_Equation" style:display-name="Numera Equation" style:family="paragraph" style:parent-style-name="Standard"><style:paragraph-properties fo:margin-top="0.15cm" fo:margin-bottom="0.25cm"><style:tab-stops><style:tab-stop style:position="8.5cm" style:type="center"/><style:tab-stop style:position="17cm" style:type="right"/></style:tab-stops></style:paragraph-properties></style:style>
<style:style style:name="Numera_20_Equation_20_Narrow" style:display-name="Numera Equation Narrow" style:family="paragraph" style:parent-style-name="Numera_20_Equation"><style:paragraph-properties><style:tab-stops><style:tab-stop style:position="4.07cm" style:type="center"/><style:tab-stop style:position="8.15cm" style:type="right"/></style:tab-stops></style:paragraph-properties></style:style>
<style:style style:name="Numera_20_Formula" style:display-name="Numera Formula" style:family="paragraph" style:parent-style-name="Standard"><style:paragraph-properties fo:text-align="center" fo:margin-top="0.15cm" fo:margin-bottom="0.25cm"/></style:style>
<style:style style:name="Table_20_Contents" style:display-name="Table Contents" style:family="paragraph" style:parent-style-name="Standard" style:class="extra"/>
<style:style style:name="Table_20_Heading" style:display-name="Table Heading" style:family="paragraph" style:parent-style-name="Table_20_Contents" style:class="extra"><style:text-properties fo:font-weight="bold"/></style:style>
<style:style style:name="Horizontal_20_Line" style:display-name="Horizontal Line" style:family="paragraph" style:parent-style-name="Standard" style:class="html"><style:paragraph-properties fo:margin-bottom="0.3cm" fo:border-bottom="0.02cm solid #9ca3af" fo:padding="0cm"/><style:text-properties fo:font-size="6pt"/></style:style>
<style:style style:name="Title" style:family="paragraph" style:parent-style-name="Heading" style:next-style-name="Subtitle" style:class="chapter"><style:paragraph-properties fo:text-align="center" fo:margin-top="0cm" fo:margin-bottom="0.2cm"/><style:text-properties fo:font-size="22pt"/></style:style>
<style:style style:name="Subtitle" style:family="paragraph" style:parent-style-name="Heading" style:class="chapter"><style:paragraph-properties fo:text-align="center" fo:margin-top="0cm" fo:margin-bottom="0.3cm"/><style:text-properties fo:font-size="14pt" fo:font-weight="normal"/></style:style>
<style:style style:name="Numera_20_Author" style:display-name="Numera Author" style:family="paragraph" style:parent-style-name="Standard"><style:paragraph-properties fo:text-align="center" fo:margin-top="0.2cm" fo:margin-bottom="0.1cm"/><style:text-properties fo:font-size="12pt"/></style:style>
<style:style style:name="Numera_20_Date" style:display-name="Numera Date" style:family="paragraph" style:parent-style-name="Standard"><style:paragraph-properties fo:text-align="center" fo:margin-bottom="0.4cm"/></style:style>
<style:style style:name="Numera_20_Abstract" style:display-name="Numera Abstract" style:family="paragraph" style:parent-style-name="Text_20_body"><style:paragraph-properties fo:margin-left="1.2cm" fo:margin-right="1.2cm" fo:margin-bottom="0.3cm"/><style:text-properties fo:font-size="10pt"/></style:style>
<style:style style:name="Numera_20_Title_20_Space" style:display-name="Numera Title Space" style:family="paragraph" style:parent-style-name="Standard"><style:paragraph-properties fo:margin-top="7cm"/></style:style>
<style:style style:name="Contents_20_Heading" style:display-name="Contents Heading" style:family="paragraph" style:parent-style-name="Heading"><style:text-properties fo:font-size="16pt"/></style:style>
<style:style style:name="Contents_20_1" style:display-name="Contents 1" style:family="paragraph" style:parent-style-name="Standard" style:class="index"><style:paragraph-properties fo:margin-left="0cm" fo:margin-bottom="0.1cm"><style:tab-stops><style:tab-stop style:position="17cm" style:type="right" style:leader-style="dotted" style:leader-text="."/></style:tab-stops></style:paragraph-properties></style:style>
<style:style style:name="Contents_20_2" style:display-name="Contents 2" style:family="paragraph" style:parent-style-name="Contents_20_1" style:class="index"><style:paragraph-properties fo:margin-left="0.5cm"/></style:style>
<style:style style:name="Contents_20_3" style:display-name="Contents 3" style:family="paragraph" style:parent-style-name="Contents_20_1" style:class="index"><style:paragraph-properties fo:margin-left="1cm"/></style:style>
<style:style style:name="Emphasis" style:family="text"><style:text-properties fo:font-style="italic"/></style:style>
<style:style style:name="Strong_20_Emphasis" style:display-name="Strong Emphasis" style:family="text"><style:text-properties fo:font-weight="bold"/></style:style>
<style:style style:name="Source_20_Text" style:display-name="Source Text" style:family="text"><style:text-properties style:font-name="Liberation Mono" fo:font-size="9.5pt"/></style:style>
<style:style style:name="Internet_20_link" style:display-name="Internet link" style:family="text"><style:text-properties fo:color="#1d4ed8" style:text-underline-style="solid" style:text-underline-width="auto" style:text-underline-color="font-color"/></style:style>
<style:style style:name="Formula" style:family="graphic"><style:graphic-properties text:anchor-type="as-char" svg:y="0cm" fo:margin-left="0.05cm" fo:margin-right="0.05cm" style:vertical-pos="from-top" style:vertical-rel="baseline"/></style:style>
<style:style style:name="Graphics" style:family="graphic"><style:graphic-properties text:anchor-type="as-char" svg:x="0cm" svg:y="0cm" style:wrap="none" style:vertical-pos="top" style:vertical-rel="baseline"/></style:style>
</office:styles>
<office:automatic-styles>
<style:page-layout style:name="pm1"><style:page-layout-properties fo:page-width="21.001cm" fo:page-height="29.7cm" style:print-orientation="portrait" fo:margin-top="2cm" fo:margin-bottom="2cm" fo:margin-left="2cm" fo:margin-right="2cm"/></style:page-layout>
<style:page-layout style:name="pm2"><style:page-layout-properties fo:page-width="29.7cm" fo:page-height="21.001cm" style:print-orientation="landscape" fo:margin-top="2cm" fo:margin-bottom="2cm" fo:margin-left="2cm" fo:margin-right="2cm"/></style:page-layout>
</office:automatic-styles>
<office:master-styles><style:master-page style:name="Standard" style:page-layout-name="pm1"/><style:master-page style:name="Landscape" style:page-layout-name="pm2"/></office:master-styles>
</office:document-styles>"##
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ExportCell;
    use std::io::Read;

    fn unzip(bytes: &[u8]) -> Vec<(String, String)> {
        let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        (0..z.len())
            .map(|i| {
                let mut f = z.by_index(i).unwrap();
                let mut s = Vec::new();
                f.read_to_end(&mut s).unwrap();
                (f.name().unwrap().to_string(), String::from_utf8_lossy(&s).into_owned())
            })
            .collect()
    }

    #[test]
    fn writes_a_valid_package() {
        let mut it = numera_core::Interpreter::new();
        it.eval("plot(1:3, [1 4 9]); show('\\frac{a}{b}')").unwrap();
        let figures = it.take_figures().iter().map(|f| f.to_svg_export()).collect();
        let cells = vec![
            ExportCell { markdown: true, source: "# Title & more\n\nText with $x^2$ and **bold**.\n\n- a\n- b".into(), ..Default::default() },
            ExportCell { source: "y = 1;\n  indented".into(), output: "ok".into(), figures, ..Default::default() },
        ];
        let odt = to_odt(&Document::from_cells("Title", &cells)).unwrap();
        let files = unzip(&odt);
        // mimetype first, stored
        assert_eq!(files[0], ("mimetype".to_string(), "application/vnd.oasis.opendocument.text".to_string()));
        let get = |n: &str| files.iter().find(|(p, _)| p == n).map(|(_, c)| c.clone()).unwrap_or_else(|| panic!("missing {n}"));
        let content = get("content.xml");
        assert!(content.contains(r#"<text:h text:style-name="Heading_20_1" text:outline-level="1">Title &amp; more</text:h>"#));
        assert!(content.contains("Strong_20_Emphasis") && content.contains("<text:list "));
        assert!(content.contains(r#"<text:p text:style-name="Numera_20_Code"><text:s/> indented</text:p>"#));
        assert!(content.contains("Pictures/figure1.svg"));
        // code and output keep with what follows; a figure without a caption ends that run
        assert!(content.contains(r#"<text:p text:style-name="Numera_20_Figure"><draw:frame"#), "{content}");
        let styles = get("styles.xml");
        for name in ["Numera_20_Code", "Numera_20_Output", "Numera_20_Figure_20_Captioned"] {
            let at = styles.find(&format!(r#"style:name="{name}""#)).unwrap();
            assert!(styles[at..].split("</style:style>").next().unwrap().contains(r#"fo:keep-with-next="always""#), "{name}");
        }
        let at = styles.find(r#"style:name="Numera_20_Figure""#).unwrap();
        assert!(!styles[at..].split("</style:style>").next().unwrap().contains("keep-with-next"));
        // one inline formula (x^2) and one display formula (show), as MathML objects
        assert!(get("Object 1/content.xml").contains("<msup><mrow><mi>x</mi></mrow><mrow><mn>2</mn></mrow></msup>"));
        assert!(get("Object 2/content.xml").contains("<mfrac>"));
        let manifest = get("META-INF/manifest.xml");
        assert!(manifest.contains(r#"manifest:full-path="Object 2/" manifest:version="1.3" manifest:media-type="application/vnd.oasis.opendocument.formula""#));
        assert!(manifest.contains("Pictures/figure1.svg"));
        // every XML part is well-formed enough to have balanced root tags
        for (name, xml) in &files {
            if name.ends_with(".xml") {
                assert!(xml.trim_end().ends_with('>'), "{name}");
            }
        }
    }
    #[test]
    fn figures_equations_and_references() {
        let doc = crate::pdf::tests::xref_doc();
        let files = unzip(&to_odt(&doc).unwrap());
        let content = &files.iter().find(|(p, _)| p == "content.xml").unwrap().1;
        assert!(content.contains(r##"<text:a xlink:type="simple" xlink:href="#eq:newton">Equation (1)</text:a>"##), "{content}");
        assert!(content.contains(r#"<text:p text:style-name="Numera_20_Equation"><text:bookmark text:name="eq:newton"/><text:tab/>"#), "{content}");
        assert!(content.contains("<text:tab/>(3)</text:p>"), "{content}");
        assert!(content.contains(r#"<text:p text:style-name="Figure"><text:bookmark text:name="fig:step"/>Figure 1: Step response of "#), "{content}");
        // a figure with a caption stays on the page of its caption
        assert!(content.contains(r#"<text:p text:style-name="Numera_20_Figure_20_Captioned"><draw:frame draw:style-name="fr_figure" draw:name="Figure 1""#), "{content}");
        assert!(content.contains(r#"<text:p text:style-name="Figure">Figure 2: A Bode plot</text:p>"#), "{content}");
        assert!(content.contains(r#"<text:p text:style-name="Table"><text:bookmark text:name="tbl:gains"/>Table 2: Controller <text:span"#), "{content}");
        let cap = content.find(r#"<text:bookmark text:name="tbl:last"/>Table 3: Measured</text:p>"#).expect("caption");
        assert!(content[cap..].starts_with(r#"<text:bookmark text:name="tbl:last"/>Table 3: Measured</text:p><table:table"#), "caption above its table");
        assert!(content.contains(r#"<text:p text:style-name="Table"><text:bookmark text:name="tbl:out"/>Table 1: The table as printed</text:p>"#), "{content}");
        assert!(content.contains("@fig:nope??") || content.contains("@eq:nope??"));
        if let Some(dir) = std::env::var_os("NUMERA_DOC_OUT") {
            std::fs::write(std::path::Path::new(&dir).join("xref.odt"), to_odt(&doc).unwrap()).unwrap();
        }
    }

    #[test]
    fn title_block_templates_and_references() {
        use crate::Template;
        let get = |files: &[(String, String)], n: &str| files.iter().find(|(p, _)| p == n).map(|(_, c)| c.clone()).unwrap();
        let doc = crate::pdf::tests::paper(None);
        let files = unzip(&to_odt(&doc).unwrap());
        let content = get(&files, "content.xml");
        assert!(content.contains(r#"<text:p text:style-name="Title">Damping of a "#), "{content}");
        assert!(content.contains(r#"<text:p text:style-name="Numera_20_Author">Ada Lovelace, Charles Babbage</text:p>"#));
        assert!(content.contains("Abstract. </text:span>We study"));
        assert!(content.contains("State-space methods go back to R. E. Kalman [1]; feedback is treated in [2, ch. 5], [3]. An unknown key stays: [@nope?]."), "{content}");
        assert!(content.contains(r#">References</text:h>"#));
        assert!(content.contains("[2] K. J. Åström and R. M. Murray, <text:span text:style-name=\"Emphasis\">Feedback Systems</text:span>. Princeton University Press, 2008."), "{content}");
        assert!(!content.contains("Never cited"));
        assert!(get(&files, "meta.xml").contains("<dc:creator>Ada Lovelace, Charles Babbage</dc:creator>"));
        let content = get(&unzip(&to_odt(&crate::pdf::tests::paper(Some(Template::TwoColumn))).unwrap()), "content.xml");
        assert!(content.contains(r#"<text:section text:style-name="Sect_columns""#));
        let content = get(&unzip(&to_odt(&crate::pdf::tests::paper(Some(Template::Report))).unwrap()), "content.xml");
        assert!(content.contains("<text:table-of-content ") && content.contains(r#"<text:p text:style-name="Contents_20_1">Introduction</text:p>"#));
        // an author-year style, as the PDF's
        let apa = crate::pdf::tests::paper_apa();
        let content = get(&unzip(&to_odt(&apa).unwrap()), "content.xml");
        assert!(content.contains("State-space methods go back to Kalman (1960); feedback is treated in (Åström &amp; Murray, 2008, ch. 5; Doe &amp; Roe, 2020)."), "{content}");
        assert!(content.contains("<text:p text:style-name=\"Text_20_body\">Åström, K. J., &amp; Murray, R. M. (2008). <text:span text:style-name=\"Emphasis\">Feedback Systems</text:span>. Princeton University Press.</text:p>"), "{content}");
        assert!(content.find(">Åström, K. J.").unwrap() < content.find(">Kalman, R. E.").unwrap(), "alphabetical");
        if let Some(dir) = std::env::var_os("NUMERA_DOC_OUT") {
            std::fs::write(std::path::Path::new(&dir).join("paper-apa.odt"), to_odt(&apa).unwrap()).unwrap();
            for t in [Template::Article, Template::Report, Template::TwoColumn] {
                std::fs::write(std::path::Path::new(&dir).join(format!("paper-{}.odt", t.name())), to_odt(&crate::pdf::tests::paper(Some(t))).unwrap()).unwrap();
            }
        }
    }
}

