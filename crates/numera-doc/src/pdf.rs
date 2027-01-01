//! PDF export: the document becomes Typst markup, compiled in-process with fonts bundled in
//! the binary. Nothing is downloaded and no TeX or Typst install is needed.

use crate::{mixed_inlines, tables, Block, Document, Figure, Inline, Template};
use numera_core::tex;
use std::collections::HashMap;
use std::fmt::Write;
use std::sync::OnceLock;
use typst::diag::{FileError, FileResult, SourceDiagnostic};
use typst::foundations::{Bytes, Datetime};
use typst_layout::PagedDocument;
use typst::syntax::{FileId, RootedPath, Source, VirtualPath, VirtualRoot};
use typst::text::{Font, FontBook};
use typst::utils::LazyHash;
use typst::{Library, LibraryExt, World};

/// The Typst preamble: page, fonts and the look of code, output and figures.
const PREAMBLE: &str = r##"#set page(paper: "a4", margin: (x: 2.3cm, y: 2.5cm), numbering: "1")
#set text(font: "New Computer Modern", size: 10.5pt)
#set par(justify: true, leading: 0.62em, spacing: 1.1em)
#show heading: set block(above: 1.5em, below: 0.8em)
#show heading.where(level: 1): set text(size: 17pt)
#show heading.where(level: 2): set text(size: 13pt)
#show raw: set text(font: "DejaVu Sans Mono", size: 8.5pt)
#show math.equation: set text(font: "New Computer Modern Math")
#show link: set text(fill: rgb("#1d4ed8"))
#let numera-code(body) = block(fill: rgb("#f3f4f6"), inset: (x: 8pt, y: 6pt), radius: 3pt, width: 100%, sticky: true, body)
// code and its output stay on the page of what follows them (the output, a figure)
#let numera-output(body) = block(stroke: (left: 1.5pt + rgb("#2563eb")), inset: (left: 8pt, y: 3pt), width: 100%, sticky: true, body)
// a long table breaks over pages, its heading row repeated
#show figure.where(kind: table): set block(breakable: true)
#let numera-error(body) = block(stroke: (left: 1.5pt + rgb("#dc2626")), inset: (left: 8pt, y: 3pt), width: 100%, text(fill: rgb("#b91c1c"), body))
"##;

/// The page set-up of each template, after the common preamble.
fn template_setup(t: Template) -> &'static str {
    match t {
        Template::Article => "",
        Template::Report => "#set heading(numbering: \"1.1\")\n#show heading.where(level: 1): it => { pagebreak(weak: true); v(1.5em); it }\n",
        Template::TwoColumn => {
            "#set page(margin: (x: 1.7cm, y: 2.2cm), columns: 2)\n#set columns(gutter: 0.7cm)\n#set text(size: 9.5pt)\n#show heading.where(level: 1): set text(size: 13pt)\n#show heading.where(level: 2): set text(size: 11pt)\n"
        }
    }
}

/// Typst source for the document, plus the image files it refers to.
pub fn to_typst(doc: &Document) -> (String, Vec<(String, Vec<u8>)>) {
    let template = doc.template();
    // the text width of A4 with the template's margins, upright and turned sideways (pt)
    let (width, turned) = match template {
        Template::TwoColumn => ((595.28 - 2.0 * 48.19 - 19.84) / 2.0, 841.89 - 2.0 * 48.19),
        _ => (595.28 - 2.0 * 65.2, 841.89 - 2.0 * 65.2),
    };
    let mut w = TypstWriter { files: Vec::new(), out: String::new(), width, turned, turn: false, code_at: None };
    let meta = &doc.meta;
    let authors: Vec<String> = meta.authors.iter().map(|a| typst_string(a)).collect();
    let _ = writeln!(
        w.out,
        "#set document(title: {}{})",
        typst_string(doc.display_title()),
        if authors.is_empty() { String::new() } else { format!(", author: ({},)", authors.join(", ")) }
    );
    w.out.push_str(PREAMBLE);
    // the text's language: hyphenation, quotes, and the language of the tagged PDF
    let (_, lang, region) = doc.language();
    let region = region.map(|r| format!(", region: {}", typst_string(&r))).unwrap_or_default();
    let _ = writeln!(w.out, "#set text(lang: {}{region})", typst_string(&lang));
    w.out.push_str(template_setup(template));
    w.out.push('\n');
    w.title_block(doc, template);
    for b in &doc.blocks {
        w.top_block(b);
    }
    if let Some(bib) = doc.bib.as_ref().filter(|b| !b.cited.is_empty()) {
        w.files.push((bib.file_name.clone(), bib.source.clone().into_bytes()));
        let style = bib.style.as_deref().unwrap_or("ieee");
        let _ = writeln!(w.out, "#bibliography({}, title: [{}], style: {})", typst_string(&bib.file_name), markup(&bib.title), typst_string(style));
    }
    (w.out, w.files)
}

/// Compile the document to PDF bytes.
pub fn to_pdf(doc: &Document) -> Result<Vec<u8>, String> {
    let (source, files) = to_typst(doc);
    compile(source, files)
}

/// Compile Typst markup, with extra files it can read, to PDF bytes.
pub(crate) fn compile(source: String, files: Vec<(String, Vec<u8>)>) -> Result<Vec<u8>, String> {
    let world = DocWorld::new(source, files);
    let result = typst::compile::<PagedDocument>(&world);
    let paged = result.output.map_err(|errs| diagnostics(&errs))?;
    typst_pdf::pdf(&paged, &typst_pdf::PdfOptions::default()).map_err(|errs| diagnostics(&errs))
}

fn diagnostics(errs: &[SourceDiagnostic]) -> String {
    let mut msg = String::from("PDF export failed:");
    for e in errs.iter().take(5) {
        let _ = write!(msg, "\n  {}", e.message);
        for h in e.hints.iter() {
            let _ = write!(msg, " (hint: {})", h.v);
        }
    }
    msg
}

struct TypstWriter {
    files: Vec<(String, Vec<u8>)>,
    out: String,
    /// The text width, upright and on a page turned sideways, in points.
    width: f64,
    turned: f64,
    /// Set by a table too wide for an upright page: its block goes on a turned page.
    turn: bool,
    /// Where the last block of the text starts, if it is code: code goes on the turned page
    /// of its output.
    code_at: Option<usize>,
}

/// A Typst string literal.
fn typst_string(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '\\' => o.push_str("\\\\"),
            '"' => o.push_str("\\\""),
            '\n' => o.push_str("\\n"),
            '\r' => {}
            '\t' => o.push_str("\\t"),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

/// Text escaped for Typst markup.
fn markup(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        if "\\#*_$@<>[]`~/".contains(c) {
            o.push('\\');
        }
        o.push(c);
    }
    o
}

/// Inline math as Typst; empty if there is nothing to typeset.
fn math(src: &str, display: bool) -> String {
    let t = tex::latex_to_typst(src);
    let t = t.trim();
    if t.is_empty() {
        String::new()
    } else if display {
        format!("$ {t} $")
    } else {
        format!("${t}$")
    }
}

impl TypstWriter {
    fn inlines(&self, inl: &[Inline]) -> String {
        let mut o = String::new();
        for i in inl {
            match i {
                Inline::Text(t) => o.push_str(&markup(t)),
                Inline::Emph(v) => {
                    let _ = write!(o, "#emph[{}];", self.inlines(v));
                }
                Inline::Strong(v) => {
                    let _ = write!(o, "#strong[{}];", self.inlines(v));
                }
                Inline::Strike(v) => {
                    let _ = write!(o, "#strike[{}];", self.inlines(v));
                }
                Inline::Code(c) => {
                    let _ = write!(o, "#raw({});", typst_string(c));
                }
                Inline::Math(m) => o.push_str(&math(m, false)),
                Inline::Link { url, children } => {
                    let _ = write!(o, "#link({})[{}];", typst_string(url), self.inlines(children));
                }
                Inline::Break => o.push_str(" \\\n"),
                Inline::Ref { id, text, known: true } => {
                    let _ = write!(o, "#link(label({}))[{}];", typst_string(id), markup(text));
                }
                Inline::Ref { text, .. } if !text.ends_with("??") => o.push_str(&markup(text)),
                Inline::Ref { text, .. } => {
                    let _ = write!(o, "#text(fill: rgb(\"#b00020\"))[{}];", markup(text));
                }
                Inline::Cite { cites, .. } => {
                    for c in cites {
                        let mut args = format!("label({})", typst_string(&c.key));
                        if let Some(sup) = &c.supplement {
                            let _ = write!(args, ", supplement: [{}]", markup(sup));
                        }
                        if c.prose {
                            args.push_str(", form: \"prose\"");
                        }
                        let _ = write!(o, "#cite({args});");
                    }
                }
            }
        }
        // A line must not start like a heading, list item or numbered item.
        let t = o.trim_start();
        let starts_markup = t.starts_with(['=', '-', '+']) || t.split_once(". ").is_some_and(|(n, _)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()));
        if starts_markup {
            format!("#[]{t}")
        } else {
            t.to_string()
        }
    }

    /// Title, subtitle, authors, date and abstract from the front matter, laid out for the
    /// template: above the text, on a title page (report) or across both columns.
    fn title_block(&mut self, doc: &Document, template: Template) {
        let meta = &doc.meta;
        if !meta.has_title_block() && template != Template::Report {
            return;
        }
        let text = |s: &str| self.inlines(&mixed_inlines(s));
        let (title_pt, sub_pt) = match template {
            Template::Report => (24, 15),
            Template::TwoColumn => (18, 12),
            Template::Article => (20, 13),
        };
        let mut head = format!("#text(size: {title_pt}pt, weight: \"bold\")[{}]", text(doc.display_title()));
        if let Some(sub) = &meta.subtitle {
            let _ = write!(head, " \\\n#v(0.2em)#text(size: {sub_pt}pt)[{}]", text(sub));
        }
        if !meta.authors.is_empty() {
            let names: Vec<String> = meta.authors.iter().map(|a| markup(a)).collect();
            let _ = write!(head, " \\\n#v(0.6em)#text(size: 12pt)[{}]", names.join(" #h(1.2em) "));
        }
        if let Some(date) = &meta.date {
            let _ = write!(head, " \\\n#v(0.3em)#text(size: 10.5pt)[{}]", markup(date));
        }
        let abstract_ = doc.abstract_inlines().map(|paras| {
            let paras: Vec<String> = paras.iter().map(|p| self.inlines(p)).collect();
            format!("#text(weight: \"bold\")[Abstract.] {}", paras.join("\n\n"))
        });
        match template {
            Template::Article => {
                let _ = writeln!(self.out, "#align(center)[{head}]\n#v(1em)");
                if let Some(a) = abstract_ {
                    let _ = writeln!(self.out, "#pad(x: 1.2cm)[#set text(size: 9.5pt)\n{a}]\n#v(0.8em)");
                }
            }
            Template::TwoColumn => {
                let abs = abstract_.map(|a| format!("#v(0.8em)\n#pad(x: 1.5cm)[#set align(left)\n#set text(size: 9pt)\n{a}]")).unwrap_or_default();
                let _ = writeln!(self.out, "#place(top + center, float: true, scope: \"parent\", clearance: 1.8em)[{head}\n{abs}]");
            }
            Template::Report => {
                let abs = abstract_.map(|a| format!("#v(1fr)\n#pad(x: 1cm)[#set align(left)\n{a}]")).unwrap_or_default();
                let _ = writeln!(self.out, "#page(numbering: none)[#v(28%)\n#align(center)[{head}]\n{abs}\n#v(2cm)]");
                let _ = writeln!(self.out, "#page(numbering: none)[#outline()]\n#counter(page).update(1)\n");
            }
        }
        self.out.push('\n');
    }

    fn content(&mut self, blocks: &[Block]) -> String {
        let mut inner = TypstWriter { files: std::mem::take(&mut self.files), out: String::new(), width: self.width, turned: self.turned, turn: false, code_at: None };
        for b in blocks {
            inner.block(b);
        }
        self.files = inner.files;
        self.turn |= inner.turn;
        inner.out.trim_end().to_string()
    }

    /// A block of the text; one with a table too wide for the page goes on a page of its
    /// own, turned sideways.
    fn top_block(&mut self, b: &Block) {
        let start = self.out.len();
        self.turn = false;
        self.block(b);
        let code_at = self.code_at.take();
        if matches!(b, Block::Code(_)) {
            self.code_at = Some(start);
        }
        if self.turn {
            let s = self.out.split_off(if matches!(b, Block::Code(_)) { start } else { code_at.unwrap_or(start) });
            let _ = writeln!(self.out, "#page(flipped: true, columns: 1)[\n{}\n]\n", s.trim_end());
        }
    }

    /// A table of Typst cells, columns `cols_em` wide, fitted to the page at `base` points.
    fn table(&mut self, head: &[String], rows: &[Vec<String>], cols_em: &[f64], align: &[char], base: f64) -> String {
        let cols = cols_em.len().max(1);
        let f = tables::fit(cols_em, 0.6, base, self.width, Some(self.turned));
        self.turn |= f.turn;
        let mut cells = Vec::new();
        if !head.is_empty() {
            let h: Vec<String> = (0..cols).map(|k| format!("[#strong[{}]]", head.get(k).map_or("", String::as_str))).collect();
            cells.push(format!("table.header({})", h.join(", ")));
        }
        for r in rows {
            for k in 0..cols {
                cells.push(format!("[{}]", r.get(k).map_or("", String::as_str)));
            }
        }
        let align = if align.iter().any(|a| *a != 'l') {
            let a: Vec<&str> = (0..cols)
                .map(|k| match align.get(k) {
                    Some('r') => "right",
                    Some('c') => "center",
                    _ => "left",
                })
                .collect();
            format!(", align: ({},)", a.join(", "))
        } else {
            String::new()
        };
        let size = if f.size == base { String::new() } else { format!("size: {}pt, ", f.size) };
        format!(
            "#[#set text({size}hyphenate: false)\n#table(columns: {cols}, stroke: 0.5pt + luma(170), inset: (x: 0.6em, y: 0.35em){align}, {})]",
            cells.join(", ")
        )
    }

    /// A cell's text output; the tables printed in it become tables, and lines too long for
    /// the page are set smaller.
    fn output(&mut self, text: &str) -> String {
        let parts = tables::output_parts(text);
        let avail = self.width - 10.0;
        if let [tables::OutPart::Text(t)] = parts.as_slice() {
            if tables::mono_size(t, 8.5, avail) == 8.5 {
                return format!("#numera-output(raw(block: true, {}))", typst_string(t));
            }
        }
        let mut items = Vec::new();
        for p in &parts {
            match p {
                tables::OutPart::Text(t) => match tables::mono_size(t, 8.5, avail) {
                    s if s < 8.5 => items.push(format!("#[#show raw: set text(size: {s}pt)\n#raw(block: true, {})]", typst_string(t))),
                    _ => items.push(format!("#raw(block: true, {})", typst_string(t))),
                },
                tables::OutPart::Table(t) => {
                    let cols_em = tables::column_em(&t.head, &t.rows);
                    let head: Vec<String> = t.head.iter().map(|c| markup(c)).collect();
                    let rows: Vec<Vec<String>> = t.rows.iter().map(|r| r.iter().map(|c| markup(c)).collect()).collect();
                    items.push(self.table(&head, &rows, &cols_em, &t.align(), 9.5));
                }
            }
        }
        // left-aligned, also in the figure of a numbered table
        format!("#numera-output[#set align(left)\n{}]", items.join("\n"))
    }

    fn figure(&mut self, f: &Figure) -> String {
        let name = format!("fig{}.{}", self.files.len() + 1, f.format.extension());
        self.files.push((name.clone(), crate::image::document_figure(f)));
        // plots are 640 px wide; keep them a little narrower than the text
        let width = match f.pixel_size() {
            Some((w, _)) if w < 500.0 => format!("{:.0}%", (w / 640.0 * 85.0).max(30.0)),
            _ => "85%".to_string(),
        };
        let img = format!("image({}, width: {width}, alt: {})", typst_string(&name), typst_string(&f.alt_text()));
        match &f.caption {
            // our own number, so that it matches the app and the other exports
            Some(c) => {
                let label = c.id.as_ref().map(|id| format!(" <{id}>")).unwrap_or_default();
                format!("#figure({img}, caption: [{}], supplement: [Figure], numbering: (..n) => \"{}\"){label}\n\n", self.inlines(&c.text), c.number)
            }
            None => format!("#figure({img})\n\n"),
        }
    }

    fn block(&mut self, b: &Block) {
        match b {
            Block::Heading(level, inl) => {
                let _ = writeln!(self.out, "{} {}\n", "=".repeat((*level).clamp(1, 6) as usize), self.inlines(inl));
            }
            Block::Para(inl) => {
                let _ = writeln!(self.out, "{}\n", self.inlines(inl));
            }
            Block::Math(src) => {
                let m = math(src, true);
                if !m.is_empty() {
                    let _ = writeln!(self.out, "{m}\n");
                }
            }
            Block::Equation { tex, number, id } => {
                let m = math(tex, true);
                if !m.is_empty() {
                    let label = id.as_ref().map(|id| format!(" <{id}>")).unwrap_or_default();
                    let _ = writeln!(self.out, "#[#set math.equation(numbering: (..n) => \"({number})\")\n{m}{label}]\n");
                }
            }
            Block::Code(c) => {
                let _ = writeln!(self.out, "#numera-code(raw(block: true, lang: \"matlab\", {}))\n", typst_string(c));
            }
            Block::Listing(c) => {
                let _ = writeln!(self.out, "#numera-code(raw(block: true, {}))\n", typst_string(c));
            }
            Block::Output(c) => {
                let s = self.output(c);
                let _ = writeln!(self.out, "{s}\n");
            }
            Block::Error(c) => {
                let _ = writeln!(self.out, "#numera-error(raw(block: true, {}))\n", typst_string(c));
            }
            Block::Figure(f) => {
                let s = self.figure(f);
                self.out.push_str(&s);
            }
            Block::List { ordered, start, items } => {
                let items: Vec<String> = items.iter().map(|it| format!("[{}]", self.content(it))).collect();
                if *ordered {
                    let _ = writeln!(self.out, "#enum(start: {start}, {})\n", items.join(", "));
                } else {
                    let _ = writeln!(self.out, "#list({})\n", items.join(", "));
                }
            }
            Block::Quote(inner) => {
                let c = self.content(inner);
                let _ = writeln!(self.out, "#quote(block: true)[{c}]\n");
            }
            Block::Rule => self.out.push_str("#line(length: 100%, stroke: 0.5pt + luma(180))\n\n"),
            Block::Captioned { caption: c, body } => {
                // our own number, as for figures; the caption above the table
                let inner = self.content(std::slice::from_ref(&**body));
                let label = c.id.as_ref().map(|id| format!(" <{id}>")).unwrap_or_default();
                let _ = writeln!(
                    self.out,
                    "#figure([{inner}], caption: figure.caption(position: top, [{}]), kind: table, supplement: [Table], numbering: (..n) => \"{}\"){label}\n",
                    self.inlines(&c.text),
                    c.number
                );
            }
            Block::Table { head, rows, align } => {
                let plain = |r: &[Vec<Inline>]| r.iter().map(|c| crate::plain_text(c)).collect::<Vec<_>>();
                let cols_em = tables::column_em(&plain(head), &rows.iter().map(|r| plain(r)).collect::<Vec<_>>());
                let h: Vec<String> = head.iter().map(|c| self.inlines(c)).collect();
                let r: Vec<Vec<String>> = rows.iter().map(|r| r.iter().map(|c| self.inlines(c)).collect()).collect();
                let t = self.table(&h, &r, &cols_em, align, 10.5);
                let _ = writeln!(self.out, "#align(center)[{t}]\n");
            }
        }
    }
}

// ---------------------------------------------------------------- Typst world

fn fonts() -> &'static (LazyHash<FontBook>, Vec<Font>) {
    static FONTS: OnceLock<(LazyHash<FontBook>, Vec<Font>)> = OnceLock::new();
    FONTS.get_or_init(|| {
        let fonts: Vec<Font> = typst_assets::fonts().flat_map(|data| Font::iter(Bytes::new(data))).collect();
        (LazyHash::new(FontBook::from_fonts(&fonts)), fonts)
    })
}

fn library() -> &'static LazyHash<Library> {
    static LIB: OnceLock<LazyHash<Library>> = OnceLock::new();
    LIB.get_or_init(|| LazyHash::new(Library::default()))
}

struct DocWorld {
    main: Source,
    files: HashMap<String, Bytes>,
}

impl DocWorld {
    fn new(source: String, files: Vec<(String, Vec<u8>)>) -> DocWorld {
        let id = RootedPath::new(VirtualRoot::Project, VirtualPath::new("main.typ").expect("valid path")).intern();
        DocWorld { main: Source::new(id, source), files: files.into_iter().map(|(n, d)| (n, Bytes::new(d))).collect() }
    }
}

impl World for DocWorld {
    fn library(&self) -> &LazyHash<Library> {
        library()
    }
    fn book(&self) -> &LazyHash<FontBook> {
        &fonts().0
    }
    fn main(&self) -> FileId {
        self.main.id()
    }
    fn source(&self, id: FileId) -> FileResult<Source> {
        if id == self.main.id() {
            Ok(self.main.clone())
        } else {
            Err(FileError::NotFound(id.get().vpath().get_without_slash().into()))
        }
    }
    fn file(&self, id: FileId) -> FileResult<Bytes> {
        let name = id.get().vpath().get_without_slash();
        self.files.get(name).cloned().ok_or_else(|| FileError::NotFound(name.into()))
    }
    fn font(&self, index: usize) -> Option<Font> {
        fonts().1.get(index).cloned()
    }
    fn today(&self, _offset: Option<typst::foundations::Duration>) -> Option<Datetime> {
        None
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::ExportCell;

    #[test]
    fn typst_markup_escapes_and_math() {
        let doc = Document {
            title: "T \"q\"".into(),
            blocks: vec![
                Block::Heading(1, vec![Inline::Text("Intro #1".into())]),
                Block::Para(vec![Inline::Text("- not a list, cost $5 [sic]".into()), Inline::Math("x^2".into())]),
                Block::Math("\\frac{a}{b}".into()),
            ],
            ..Default::default()
        };
        let (src, _) = to_typst(&doc);
        assert!(src.contains("#set document(title: \"T \\\"q\\\"\")"));
        assert!(src.contains("= Intro \\#1\n"));
        assert!(src.contains("#[]- not a list, cost \\$5 \\[sic\\]$x^(2)$"));
        assert!(src.contains("$ frac(a, b) $"));
    }

    #[test]
    fn compiles_a_notebook_to_pdf() {
        let mut it = numera_core::Interpreter::new();
        it.eval("x = linspace(0, 1, 20); plot(x, x.^2, \"title\", \"$y = x^2$\"); show('\\int_0^1 x^2 dx = \\frac{1}{3}')").unwrap();
        let figures = it.take_figures().iter().map(|f| f.to_svg_export()).collect();
        let cells = vec![
            ExportCell {
                markdown: true,
                source: "# A test\n\nSome *text* with $\\alpha_i$, a list:\n\n1. one\n2. two\n\n| a | b |\n|---|---|\n| 1 | 2 |".into(),
                ..Default::default()
            },
            ExportCell { source: "x = 1".into(), output: "x = 1".into(), figures, ..Default::default() },
            ExportCell { source: "y = z".into(), error: Some("Undefined variable `z`".into()), ..Default::default() },
        ];
        let doc = Document::from_cells("A test", &cells);
        let pdf = to_pdf(&doc).unwrap_or_else(|e| panic!("{e}\n\n{}", to_typst(&doc).0));
        assert!(pdf.starts_with(b"%PDF-"));
        assert!(pdf.len() > 10_000);
    }
    pub(crate) const PAPER: &str = "---\ntitle: Damping of a $2$-mass system\nsubtitle: A Numera notebook\nauthor: [Ada Lovelace, Charles Babbage]\ndate: 22 December 2026\nabstract: |\n  We study the step response $y(t)$ of a damped system and compare it with the classic results [@kalman1960].\nbibliography: refs.bib\n---\n# Introduction\n\nState-space methods go back to @kalman1960; feedback is treated in [@astrom2008, ch. 5; @doe:2020]. An unknown key stays: [@nope]. Mail a@b.org.\n\n## Model\n\nThe plant is $G(s) = \\frac{1}{s^2 + 0.4 s + 2}$ [@astrom2008].\n\n```numera\nG = tf(1, [1 0.4 2])\n```\n\n# Results\n\nSee @astrom2008 again.\n";

    pub(crate) const BIB: &str = "@article{kalman1960, author = {Kalman, Rudolf E.}, title = {A New Approach to Linear Filtering and Prediction Problems}, journal = {Journal of Basic Engineering}, volume = 82, number = 1, pages = {35--45}, year = 1960}\n@book{astrom2008, author = {{\\AA}str{\\\"o}m, Karl Johan and Murray, Richard M.}, title = {Feedback Systems}, publisher = {Princeton University Press}, year = 2008}\n@inproceedings{doe:2020, author = {Jane Doe and John Roe}, title = {On {PID} Tuning}, booktitle = {Proc. Control Workshop}, year = 2020, pages = {1--8}}\n@misc{unused, title = {Never cited}, year = 2000}\n";

    pub(crate) fn paper(template: Option<crate::Template>) -> Document {
        paper_in(template, PAPER)
    }

    /// The paper in an author-year citation style.
    pub(crate) fn paper_apa() -> Document {
        paper_in(None, &PAPER.replace("bibliography:", "citation-style: apa\nbibliography:"))
    }

    fn paper_in(template: Option<crate::Template>, source: &str) -> Document {
        // a folder per call: tests run in parallel, and one rewriting refs.bib while another
        // reads it would leave the other without citations
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("numera-doc-bib-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("refs.bib"), BIB).unwrap();
        let mut doc = Document::from_markdown("paper", source, &dir).with_options(crate::ExportOptions { include_code: true, template, ..Default::default() });
        doc.load_bibliography(&[&dir]).unwrap();
        doc
    }

    /// A notebook with labelled figures and equations, as the app sends it.
    pub(crate) fn xref_doc() -> Document {
        use crate::ExportCell;
        let plot = r##"<svg xmlns="http://www.w3.org/2000/svg" width="320" height="200"><rect x="10" y="10" width="300" height="180" fill="none" stroke="#2563eb"/><path d="M10 190 L160 40 L310 120" fill="none" stroke="#dc2626"/></svg>"##.to_string();
        let md = |s: &str| ExportCell { markdown: true, source: s.into(), ..Default::default() };
        let cells = vec![
            md("# Cross-references\n\nNewton's law @eq:newton and the energy [-@eq:energy] lead to @fig:step; see also @fig:bode and @eq:nope.\n\n$$F = m a$$ {#eq:newton}\n\n$$E = \\frac{1}{2} m v^2$$ {#eq:energy}"),
            ExportCell { source: "%| label: fig:step\n%| caption: Step response of $G$\nstep(G)".into(), figures: vec![plot.clone()], ..Default::default() },
            ExportCell { source: "%| label: eq:law\nshow('P = U I')".into(), figures: vec![numera_core::tex::display_svg("P = U I")], ..Default::default() },
            ExportCell { source: "%| caption: A Bode plot\nbode(G)".into(), figures: vec![plot.clone(), plot], ..Default::default() },
            md("The power law [@eq:law] holds; @fig:step is Figure 1 and the Bode plot is Figure 2.\n\n![Bode plot again](missing.svg){#fig:bode}"),
            // tables: a code cell's output, a caption before a table and one after a table
            ExportCell {
                source: "%| label: tbl:out\n%| caption: The table as printed\nt = table('K', [2; 3])".into(),
                output: "t =\n    K\n    _\n    2\n    3\n".into(),
                ..Default::default()
            },
            md("Gains in @tbl:gains and [-@tbl:out]; @tbl:last is last.\n\nTable: Controller *gains* {#tbl:gains}\n\n| K | Ti |\n|---|---|\n| 2 | 0.5 |\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\nTable: Measured {#tbl:last}\n\nTable: no table here"),
        ];
        Document::from_cells("xref", &cells)
    }

    #[test]
    fn figures_equations_and_references() {
        let doc = xref_doc();
        assert!(doc.meta.problems.is_empty(), "{:?}", doc.meta.problems);
        let (src, _) = to_typst(&doc);
        assert!(src.contains("#link(label(\"eq:newton\"))[Equation (1)];"), "{src}");
        // code and output stay on the page of what follows them
        assert!(src.contains("width: 100%, sticky: true, body)") && src.contains("inset: (left: 8pt, y: 3pt), width: 100%, sticky: true, body)"), "{src}");
        assert!(src.contains("energy #link(label(\"eq:energy\"))[(2)];"), "{src}");
        assert!(src.contains("#link(label(\"fig:step\"))[Figure 1];"), "{src}");
        assert!(src.contains("\\@fig:nope??") || src.contains("\\@eq:nope??"), "{src}");
        assert!(src.contains("#set math.equation(numbering: (..n) => \"(1)\")\n$ F = m a $ <eq:newton>]"), "{src}");
        assert!(src.contains("numbering: (..n) => \"(3)\")\n$ P = U I $ <eq:law>]"), "{src}");
        assert!(src.contains("caption: [Step response of $G$], supplement: [Figure], numbering: (..n) => \"1\") <fig:step>"), "{src}");
        assert!(src.contains("caption: [A Bode plot], supplement: [Figure], numbering: (..n) => \"2\")\n"), "{src}");
        assert!(!src.contains("%|"), "options are not printed");
        // tables, numbered on their own with the caption above
        assert!(src.contains("Gains in #link(label(\"tbl:gains\"))[Table 2]; and #link(label(\"tbl:out\"))[1];"), "{src}");
        assert!(src.contains("caption: figure.caption(position: top, [Controller #emph[gains];]), kind: table, supplement: [Table], numbering: (..n) => \"2\") <tbl:gains>"), "{src}");
        assert!(src.contains("caption: figure.caption(position: top, [Measured]), kind: table, supplement: [Table], numbering: (..n) => \"3\") <tbl:last>"), "{src}");
        assert!(src.contains("#figure([#numera-output(raw(block: true, \"t =\\n    K"), "{src}");
        assert!(src.contains("[The table as printed]), kind: table, supplement: [Table], numbering: (..n) => \"1\") <tbl:out>"), "{src}");
        assert!(src.contains("Table: no table here"), "a caption without a table stays text: {src}");
        let pdf = to_pdf(&doc).unwrap_or_else(|e| panic!("{e}\n\n{src}"));
        if let Some(dir) = std::env::var_os("NUMERA_DOC_OUT") {
            std::fs::write(std::path::Path::new(&dir).join("xref.pdf"), &pdf).unwrap();
        }
    }

    #[test]
    fn templates_and_bibliography() {
        use crate::Template;
        let doc = paper(None);
        assert_eq!(doc.template(), Template::Article);
        assert_eq!(doc.bib.as_ref().unwrap().cited, ["kalman1960", "astrom2008", "doe:2020"]);
        let (src, files) = to_typst(&doc);
        assert!(src.contains("#cite(label(\"kalman1960\"), form: \"prose\");"), "{src}");
        assert!(src.contains("#cite(label(\"astrom2008\"), supplement: [ch. 5]);#cite(label(\"doe:2020\"));"), "{src}");
        assert!(src.contains("\\[\\@nope?\\]") && src.contains("a\\@b.org"), "{src}");
        assert!(src.contains("#bibliography(\"refs.bib\", title: [References], style: \"ieee\")"));
        assert!(src.contains("author: (\"Ada Lovelace\", \"Charles Babbage\",)"));
        assert!(files.iter().any(|(n, _)| n == "refs.bib"));
        let out = std::env::var_os("NUMERA_DOC_OUT");
        for t in [Template::Article, Template::Report, Template::TwoColumn] {
            let doc = paper(Some(t));
            let pdf = to_pdf(&doc).unwrap_or_else(|e| panic!("{t:?}: {e}\n\n{}", to_typst(&doc).0));
            assert!(pdf.starts_with(b"%PDF-"));
            if let Some(dir) = &out {
                std::fs::write(std::path::Path::new(dir).join(format!("paper-{}.pdf", t.name())), &pdf).unwrap();
            }
        }
        // another citation style
        let doc = paper_apa();
        let pdf = to_pdf(&doc).unwrap_or_else(|e| panic!("apa: {e}"));
        if let Some(dir) = &out {
            std::fs::write(std::path::Path::new(dir).join("paper-apa.pdf"), &pdf).unwrap();
        }
        // a missing bibliography is a clear error
        let mut doc = Document::from_markdown("x", "---\nbibliography: missing.bib\n---\ntext", std::path::Path::new("."));
        assert!(doc.load_bibliography(&[std::path::Path::new(".")]).unwrap_err().contains("missing.bib"));
    }
}

