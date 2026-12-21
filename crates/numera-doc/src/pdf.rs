//! PDF export: the document becomes Typst markup, compiled in-process with fonts bundled in
//! the binary. Nothing is downloaded and no TeX or Typst install is needed.

use crate::{Block, Document, Figure, Inline};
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
#let numera-code(body) = block(fill: rgb("#f3f4f6"), inset: (x: 8pt, y: 6pt), radius: 3pt, width: 100%, body)
#let numera-output(body) = block(stroke: (left: 1.5pt + rgb("#2563eb")), inset: (left: 8pt, y: 3pt), width: 100%, body)
#let numera-error(body) = block(stroke: (left: 1.5pt + rgb("#dc2626")), inset: (left: 8pt, y: 3pt), width: 100%, text(fill: rgb("#b91c1c"), body))
"##;

/// Typst source for the document, plus the image files it refers to.
pub fn to_typst(doc: &Document) -> (String, Vec<(String, Vec<u8>)>) {
    let mut w = TypstWriter { files: Vec::new(), out: String::new() };
    let _ = writeln!(w.out, "#set document(title: {})", typst_string(&doc.title));
    w.out.push_str(PREAMBLE);
    w.out.push('\n');
    for b in &doc.blocks {
        w.block(b);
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

    fn content(&mut self, blocks: &[Block]) -> String {
        let mut inner = TypstWriter { files: std::mem::take(&mut self.files), out: String::new() };
        for b in blocks {
            inner.block(b);
        }
        self.files = inner.files;
        inner.out.trim_end().to_string()
    }

    fn figure(&mut self, f: &Figure) -> String {
        let name = format!("fig{}.{}", self.files.len() + 1, f.format.extension());
        self.files.push((name.clone(), crate::image::document_figure(f)));
        // plots are 640 px wide; keep them a little narrower than the text
        let width = match f.pixel_size() {
            Some((w, _)) if w < 500.0 => format!("{:.0}%", (w / 640.0 * 85.0).max(30.0)),
            _ => "85%".to_string(),
        };
        format!("#figure(image({}, width: {width}, alt: {}))\n\n", typst_string(&name), typst_string(&f.alt))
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
            Block::Code(c) => {
                let _ = writeln!(self.out, "#numera-code(raw(block: true, lang: \"matlab\", {}))\n", typst_string(c));
            }
            Block::Listing(c) => {
                let _ = writeln!(self.out, "#numera-code(raw(block: true, {}))\n", typst_string(c));
            }
            Block::Output(c) => {
                let _ = writeln!(self.out, "#numera-output(raw(block: true, {}))\n", typst_string(c));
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
            Block::Table { head, rows } => {
                let cols = head.len().max(rows.iter().map(Vec::len).max().unwrap_or(0)).max(1);
                let cell = |w: &Self, c: &[Inline]| format!("[{}]", w.inlines(c));
                let mut cells = Vec::new();
                if !head.is_empty() {
                    let h: Vec<String> = head.iter().map(|c| format!("[#strong[{}]]", self.inlines(c))).collect();
                    cells.push(format!("table.header({})", h.join(", ")));
                }
                for r in rows {
                    for k in 0..cols {
                        cells.push(r.get(k).map_or("[]".to_string(), |c| cell(self, c)));
                    }
                }
                let _ = writeln!(
                    self.out,
                    "#align(center, table(columns: {cols}, stroke: 0.5pt + luma(170), inset: (x: 7pt, y: 4pt), {}))\n",
                    cells.join(", ")
                );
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
mod tests {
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
}
