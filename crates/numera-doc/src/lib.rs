//! Notebook export to PDF (through Typst) and OpenDocument Text.
//!
//! Every export starts from one [`Document`]: a small block/inline model built either from
//! an executed notebook's Markdown ([`Document::from_markdown`]) or from the cells the
//! desktop app sends ([`Document::from_cells`]). The writers in [`pdf`] and [`odt`] only
//! read this model, so a notebook renders the same way in every format.
//!
//! Math stays LaTeX in the model. The PDF writer turns it into Typst math and the ODT writer
//! into MathML, both through `numera_core::tex`, the parser that also draws formulas in the
//! app. Figures made by `show()` are recognised and exported as real formulas, not pictures.

pub mod bib;
pub mod front;
pub mod html;
pub mod image;
pub mod odt;
pub mod pdf;

pub use bib::Bibliography;
pub use front::{Meta, Template};

use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use std::path::Path;

/// Inline content of a paragraph, heading, list item or table cell.
#[derive(Clone, Debug, PartialEq)]
pub enum Inline {
    Text(String),
    Emph(Vec<Inline>),
    Strong(Vec<Inline>),
    Strike(Vec<Inline>),
    Code(String),
    /// LaTeX math, inline.
    Math(String),
    Link { url: String, children: Vec<Inline> },
    Break,
    /// Citations of bibliography entries; `text` is how they read in a numbered style
    /// (`[1, p. 4]`, `Smith [2]`), used where the writer does not format citations itself.
    Cite { cites: Vec<bib::Citation>, text: String },
}

/// Image data for a figure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImageFormat {
    Svg,
    Png,
    Jpeg,
}

impl ImageFormat {
    pub fn extension(&self) -> &'static str {
        match self {
            ImageFormat::Svg => "svg",
            ImageFormat::Png => "png",
            ImageFormat::Jpeg => "jpg",
        }
    }
    pub fn mime(&self) -> &'static str {
        match self {
            ImageFormat::Svg => "image/svg+xml",
            ImageFormat::Png => "image/png",
            ImageFormat::Jpeg => "image/jpeg",
        }
    }
    fn from_path(p: &str) -> Option<ImageFormat> {
        let p = p.to_ascii_lowercase();
        if p.ends_with(".svg") {
            Some(ImageFormat::Svg)
        } else if p.ends_with(".png") {
            Some(ImageFormat::Png)
        } else if p.ends_with(".jpg") || p.ends_with(".jpeg") {
            Some(ImageFormat::Jpeg)
        } else {
            None
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Figure {
    pub data: Vec<u8>,
    pub format: ImageFormat,
    pub alt: String,
}

impl Figure {
    /// Size in CSS pixels, if the image says so (SVG width/height or the PNG header).
    pub fn pixel_size(&self) -> Option<(f64, f64)> {
        match self.format {
            ImageFormat::Svg => {
                let s = std::str::from_utf8(&self.data).ok()?;
                let head = &s[s.find("<svg")?..];
                let head = &head[..head.find('>')?];
                let attr = |name: &str| -> Option<f64> {
                    let i = head.find(&format!(" {name}=\""))? + name.len() + 3;
                    let v = &head[i..];
                    v[..v.find('"')?].trim_end_matches("px").parse().ok()
                };
                Some((attr("width")?, attr("height")?))
            }
            ImageFormat::Png if self.data.len() > 24 && &self.data[1..4] == b"PNG" => {
                let be = |i: usize| u32::from_be_bytes([self.data[i], self.data[i + 1], self.data[i + 2], self.data[i + 3]]) as f64;
                Some((be(16), be(20)))
            }
            _ => None,
        }
    }
}

/// A block of the document.
#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Heading(u8, Vec<Inline>),
    Para(Vec<Inline>),
    /// LaTeX math on its own line.
    Math(String),
    /// Numera code from a notebook cell.
    Code(String),
    /// A code listing in another language (a fenced block in the text).
    Listing(String),
    /// Text output of a cell.
    Output(String),
    /// Error output of a cell.
    Error(String),
    Figure(Figure),
    List { ordered: bool, start: u64, items: Vec<Vec<Block>> },
    Quote(Vec<Block>),
    Rule,
    Table { head: Vec<Vec<Inline>>, rows: Vec<Vec<Vec<Inline>>> },
}

/// Options for what an export includes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExportOptions {
    /// Include the code of code cells (outputs and figures are always included).
    pub include_code: bool,
    /// The page layout; `None` keeps the notebook's own choice (its front matter), else article.
    pub template: Option<Template>,
}

impl Default for ExportOptions {
    fn default() -> Self {
        ExportOptions { include_code: true, template: None }
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Document {
    pub title: String,
    pub blocks: Vec<Block>,
    /// The notebook's front matter (title block, template, bibliography).
    pub meta: Meta,
    /// The bibliography, once loaded with [`Document::load_bibliography`].
    pub bib: Option<Bibliography>,
}

/// A notebook cell as the desktop app sends it for export.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct ExportCell {
    pub markdown: bool,
    pub source: String,
    pub output: String,
    pub error: Option<String>,
    /// SVG figures produced by the cell.
    pub figures: Vec<String>,
}

impl Document {
    /// Build a document from Markdown, such as an executed `.nmd` notebook. Outputs between
    /// `<!-- numera:output -->` markers become output blocks; images are read relative to
    /// `base_dir`.
    pub fn from_markdown(title: &str, markdown: &str, base_dir: &Path) -> Document {
        Document::from_markdown_in(title, markdown, &[base_dir])
    }

    /// Like [`Document::from_markdown`], looking for images in each folder in turn.
    pub fn from_markdown_in(title: &str, markdown: &str, image_dirs: &[&Path]) -> Document {
        let (meta, markdown) = front::split(markdown);
        let mut b = Builder { dirs: image_dirs.to_vec(), in_output: false };
        let mut events = Parser::new_ext(markdown, md_options()).peekable();
        let blocks = b.blocks(&mut events, None);
        Document { title: title.to_string(), blocks, meta: meta.unwrap_or_default(), bib: None }
    }

    /// Build a document from the desktop app's cells.
    pub fn from_cells(title: &str, cells: &[ExportCell]) -> Document {
        let mut blocks = Vec::new();
        let mut meta = Meta::default();
        for (k, c) in cells.iter().enumerate() {
            if c.markdown {
                let mut source = c.source.as_str();
                if k == 0 {
                    // front matter at the top of the first cell
                    let (m, rest) = front::split(source);
                    meta = m.unwrap_or_default();
                    source = rest;
                }
                let mut b = Builder { dirs: Vec::new(), in_output: false };
                let mut events = Parser::new_ext(source, md_options()).peekable();
                blocks.extend(b.blocks(&mut events, None));
                continue;
            }
            if !c.source.trim().is_empty() {
                blocks.push(Block::Code(c.source.trim_end().to_string()));
            }
            if !c.output.trim().is_empty() {
                blocks.push(Block::Output(c.output.trim_end().to_string()));
            }
            if let Some(e) = c.error.as_ref().filter(|e| !e.trim().is_empty()) {
                blocks.push(Block::Error(e.trim_end().to_string()));
            }
            for (i, svg) in c.figures.iter().enumerate() {
                blocks.push(figure_block(svg.as_bytes().to_vec(), ImageFormat::Svg, format!("Figure {}", i + 1)));
            }
        }
        Document { title: title.to_string(), blocks, meta, bib: None }
    }

    /// Apply export options, such as leaving out the code or choosing the template.
    pub fn with_options(mut self, opts: ExportOptions) -> Document {
        if !opts.include_code {
            self.blocks.retain(|b| !matches!(b, Block::Code(_)));
        }
        if opts.template.is_some() {
            self.meta.template = opts.template;
        }
        self
    }

    /// The page layout: the export option or front matter, else article.
    pub fn template(&self) -> Template {
        self.meta.template.unwrap_or_default()
    }

    /// The title for the title block: the front matter's, else the document's.
    pub fn display_title(&self) -> &str {
        self.meta.title.as_deref().unwrap_or(&self.title)
    }

    /// Read the `.bib` file the front matter names (looking in each folder in turn, the
    /// notebook's first) and turn citations in the text into [`Inline::Cite`]. Without a
    /// `bibliography` key this does nothing.
    pub fn load_bibliography(&mut self, dirs: &[&Path]) -> Result<(), String> {
        if let Some(bib) = load_bibliography(&self.meta, dirs)? {
            self.set_bibliography(bib);
        }
        Ok(())
    }

    /// The abstract from the front matter as paragraphs of inline content, with math and,
    /// once a bibliography is set, citations.
    pub fn abstract_inlines(&self) -> Option<Vec<Vec<Inline>>> {
        let text = self.meta.abstract_text.as_ref()?;
        // the abstract comes first, so its citations are numbered first (as in set_bibliography)
        let mut numbering = bib::Numbering::default();
        Some(
            text.split("\n\n")
                .map(|p| {
                    let inl = mixed_inlines(p.trim());
                    match &self.bib {
                        Some(b) => cite_inlines(inl, b, &mut numbering),
                        None => inl,
                    }
                })
                .collect(),
        )
    }

    /// Use `bib` for the citations in the text.
    pub fn set_bibliography(&mut self, mut bib: Bibliography) {
        let mut numbering = bib::Numbering::default();
        if let Some(a) = &self.meta.abstract_text {
            for p in a.split("\n\n") {
                cite_inlines(mixed_inlines(p.trim()), &bib, &mut numbering);
            }
        }
        let mut blocks = std::mem::take(&mut self.blocks);
        for b in &mut blocks {
            cite_block(b, &bib, &mut numbering);
        }
        self.blocks = blocks;
        bib.cited = numbering.order;
        self.bib = Some(bib);
    }

    /// The reference list as blocks (a heading, then one paragraph per cited entry, `[n] …`),
    /// for writers that do not format references themselves. Empty without citations.
    pub fn reference_blocks(&self) -> Vec<Block> {
        let Some(bib) = &self.bib else { return Vec::new() };
        if bib.cited.is_empty() {
            return Vec::new();
        }
        let mut out = vec![Block::Heading(1, vec![Inline::Text(bib.title.clone())])];
        for (n, key) in bib.cited.iter().enumerate() {
            let Some(e) = bib.entry(key) else { continue };
            let mut inl = vec![Inline::Text(format!("[{}] ", n + 1))];
            for r in bib::format_entry(e) {
                inl.push(match r {
                    bib::Run::Plain(t) => Inline::Text(t),
                    bib::Run::Italic(t) => Inline::Emph(vec![Inline::Text(t)]),
                    bib::Run::Link(u) => Inline::Link { url: u.clone(), children: vec![Inline::Text(u)] },
                });
            }
            out.push(Block::Para(inl));
        }
        out
    }

    /// The title from the first level-1 heading, if any.
    pub fn first_heading(&self) -> Option<String> {
        self.blocks.iter().find_map(|b| match b {
            Block::Heading(1, inl) => Some(plain_text(inl)),
            _ => None,
        })
    }
}

/// Plain text of inline content (for titles and alt text).
pub fn plain_text(inl: &[Inline]) -> String {
    let mut s = String::new();
    for i in inl {
        match i {
            Inline::Text(t) | Inline::Code(t) | Inline::Math(t) => s.push_str(t),
            Inline::Emph(v) | Inline::Strong(v) | Inline::Strike(v) | Inline::Link { children: v, .. } => s.push_str(&plain_text(v)),
            Inline::Break => s.push(' '),
            Inline::Cite { text, .. } => s.push_str(text),
        }
    }
    s
}

/// The bibliography the front matter names, read from the first of `dirs` that has it
/// (the current folder when `dirs` is empty); `None` without a `bibliography` key.
pub fn load_bibliography(meta: &Meta, dirs: &[&Path]) -> Result<Option<Bibliography>, String> {
    let Some(name) = meta.bibliography.clone() else { return Ok(None) };
    let candidates: Vec<std::path::PathBuf> =
        if Path::new(&name).is_absolute() || dirs.is_empty() { vec![Path::new(&name).to_path_buf()] } else { dirs.iter().map(|d| d.join(&name)).collect() };
    let source = candidates
        .iter()
        .find_map(|p| std::fs::read(p).ok())
        .ok_or_else(|| format!("cannot read the bibliography {name}: put the .bib file next to the notebook, or give its path in the front matter"))?;
    let source = String::from_utf8_lossy(&source).into_owned();
    let file = Path::new(&name).file_name().map_or("refs.bib".to_string(), |f| f.to_string_lossy().into_owned());
    let mut bib = Bibliography::parse(&file, &source);
    bib.style = meta.citation_style.clone();
    if let Some(t) = &meta.references_title {
        bib.title = t.clone();
    }
    Ok(Some(bib))
}

/// Turn citations in the text of a block into [`Inline::Cite`].
fn cite_block(b: &mut Block, bib: &Bibliography, n: &mut bib::Numbering) {
    match b {
        Block::Heading(_, inl) | Block::Para(inl) => *inl = cite_inlines(std::mem::take(inl), bib, n),
        Block::List { items, .. } => items.iter_mut().flatten().for_each(|b| cite_block(b, bib, n)),
        Block::Quote(inner) => inner.iter_mut().for_each(|b| cite_block(b, bib, n)),
        Block::Table { head, rows } => {
            for c in head.iter_mut().chain(rows.iter_mut().flatten()) {
                *c = cite_inlines(std::mem::take(c), bib, n);
            }
        }
        _ => {}
    }
}

fn cite_inlines(inl: Vec<Inline>, bib: &Bibliography, n: &mut bib::Numbering) -> Vec<Inline> {
    let mut out = Vec::new();
    for i in inl {
        match i {
            Inline::Text(t) if t.contains('@') => {
                for part in bib::split_citations(&t, &|k| bib.has(k)) {
                    out.push(match part {
                        bib::Part::Text(t) => Inline::Text(t),
                        bib::Part::Cite(cites) => {
                            let text = n.text(&cites, bib);
                            Inline::Cite { cites, text }
                        }
                    });
                }
            }
            Inline::Emph(v) => out.push(Inline::Emph(cite_inlines(v, bib, n))),
            Inline::Strong(v) => out.push(Inline::Strong(cite_inlines(v, bib, n))),
            Inline::Strike(v) => out.push(Inline::Strike(cite_inlines(v, bib, n))),
            other => out.push(other),
        }
    }
    out
}

fn md_options() -> Options {
    Options::ENABLE_MATH | Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH
}

/// A figure, or the formula it shows: `show()` output carries its LaTeX source, so exports
/// typeset it natively instead of embedding a picture.
fn figure_block(data: Vec<u8>, format: ImageFormat, alt: String) -> Block {
    if format == ImageFormat::Svg {
        if let Some(src) = std::str::from_utf8(&data).ok().and_then(math_source) {
            if numera_core::tex::has_math(&src) {
                return Block::Para(mixed_inlines(&src));
            }
            return Block::Math(src);
        }
    }
    Block::Figure(Figure { data, format, alt })
}

/// The LaTeX source of a `show()` SVG (its `aria-label`).
fn math_source(svg: &str) -> Option<String> {
    let head = &svg[svg.find("<svg")?..];
    let head = &head[..head.find('>')?];
    if !head.contains("class=\"math\"") {
        return None;
    }
    let i = head.find("aria-label=\"")? + 12;
    let v = &head[i..];
    let raw = &v[..v.find('"')?];
    Some(raw.replace("&quot;", "\"").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&"))
}

/// Text with `$…$` spans as inline content.
fn mixed_inlines(src: &str) -> Vec<Inline> {
    numera_core::tex::split_math(src)
        .into_iter()
        .map(|(m, t)| if m { Inline::Math(t) } else { Inline::Text(t) })
        .collect()
}

type Events<'a> = std::iter::Peekable<Parser<'a>>;

enum Piece {
    Inline(Inline),
    Image { url: String, alt: String },
    DisplayMath(String),
}

struct Builder<'p> {
    dirs: Vec<&'p Path>,
    in_output: bool,
}

fn is_inline(ev: &Event) -> bool {
    matches!(
        ev,
        Event::Text(_)
            | Event::Code(_)
            | Event::InlineMath(_)
            | Event::DisplayMath(_)
            | Event::SoftBreak
            | Event::HardBreak
            | Event::InlineHtml(_)
            | Event::FootnoteReference(_)
            | Event::TaskListMarker(_)
            | Event::Start(Tag::Emphasis | Tag::Strong | Tag::Strikethrough | Tag::Link { .. } | Tag::Image { .. })
    )
}

impl Builder<'_> {
    fn blocks(&mut self, it: &mut Events, end: Option<TagEnd>) -> Vec<Block> {
        let mut out = Vec::new();
        while let Some(ev) = it.next() {
            if is_inline(&ev) {
                // loose inline content, as in tight list items
                let mut pieces = Vec::new();
                self.piece(ev, it, &mut pieces);
                while it.peek().is_some_and(is_inline) {
                    let ev = it.next().unwrap();
                    self.piece(ev, it, &mut pieces);
                }
                out.extend(self.paragraph(pieces));
                continue;
            }
            match ev {
                Event::End(e) if Some(e) == end => break,
                Event::Start(Tag::Paragraph) => {
                    let pieces = self.pieces(it, TagEnd::Paragraph);
                    out.extend(self.paragraph(pieces));
                }
                Event::Start(Tag::Heading { level, .. }) => {
                    let pieces = self.pieces(it, TagEnd::Heading(level));
                    let inl = pieces.into_iter().filter_map(|p| if let Piece::Inline(i) = p { Some(i) } else { None }).collect();
                    out.push(Block::Heading(level as u8, inl));
                }
                Event::Start(Tag::BlockQuote(k)) => {
                    let inner = self.blocks(it, Some(TagEnd::BlockQuote(k)));
                    out.push(Block::Quote(inner));
                }
                Event::Start(Tag::CodeBlock(kind)) => {
                    let mut text = String::new();
                    for ev in it.by_ref() {
                        match ev {
                            Event::Text(t) => text.push_str(&t),
                            Event::End(TagEnd::CodeBlock) => break,
                            _ => {}
                        }
                    }
                    let lang = match &kind {
                        CodeBlockKind::Fenced(l) => l.trim().to_string(),
                        CodeBlockKind::Indented => String::new(),
                    };
                    let text = text.trim_end_matches('\n').to_string();
                    let block = if self.in_output {
                        if lang == "error" || text.starts_with("error: ") { Block::Error(text) } else { Block::Output(text) }
                    } else if matches!(lang.as_str(), "numera" | "nm" | "{numera}") {
                        Block::Code(text)
                    } else {
                        Block::Listing(text)
                    };
                    out.push(block);
                }
                Event::Start(Tag::List(start)) => {
                    let mut items = Vec::new();
                    while let Some(ev) = it.next() {
                        match ev {
                            Event::Start(Tag::Item) => items.push(self.blocks(it, Some(TagEnd::Item))),
                            Event::End(TagEnd::List(_)) => break,
                            _ => {}
                        }
                    }
                    out.push(Block::List { ordered: start.is_some(), start: start.unwrap_or(1), items });
                }
                Event::Start(Tag::Table(_)) => out.push(self.table(it)),
                Event::Rule => out.push(Block::Rule),
                Event::Html(h) => self.marker(&h),
                _ => {}
            }
        }
        out
    }

    fn marker(&mut self, html: &str) {
        if html.contains("/numera:output") {
            self.in_output = false;
        } else if html.contains("numera:output") {
            self.in_output = true;
        }
    }

    fn table(&mut self, it: &mut Events) -> Block {
        let mut head = Vec::new();
        let mut rows = Vec::new();
        let mut cur: Vec<Vec<Inline>> = Vec::new();
        while let Some(ev) = it.next() {
            match ev {
                Event::Start(Tag::TableCell) => {
                    let pieces = self.pieces(it, TagEnd::TableCell);
                    cur.push(pieces.into_iter().filter_map(|p| if let Piece::Inline(i) = p { Some(i) } else { None }).collect());
                }
                Event::End(TagEnd::TableHead) => head = std::mem::take(&mut cur),
                Event::End(TagEnd::TableRow) => rows.push(std::mem::take(&mut cur)),
                Event::End(TagEnd::Table) => break,
                _ => {}
            }
        }
        Block::Table { head, rows }
    }

    fn pieces(&mut self, it: &mut Events, end: TagEnd) -> Vec<Piece> {
        let mut out = Vec::new();
        while let Some(ev) = it.next() {
            if matches!(&ev, Event::End(e) if *e == end) {
                break;
            }
            self.piece(ev, it, &mut out);
        }
        out
    }

    fn inlines(&mut self, it: &mut Events, end: TagEnd) -> Vec<Inline> {
        self.pieces(it, end)
            .into_iter()
            .map(|p| match p {
                Piece::Inline(i) => i,
                Piece::DisplayMath(m) => Inline::Math(m),
                Piece::Image { alt, .. } => Inline::Text(alt),
            })
            .collect()
    }

    fn piece(&mut self, ev: Event, it: &mut Events, out: &mut Vec<Piece>) {
        let p = match ev {
            Event::Text(t) => Inline::Text(t.to_string()),
            Event::Code(t) => Inline::Code(t.to_string()),
            Event::InlineMath(m) => Inline::Math(m.to_string()),
            Event::DisplayMath(m) => {
                out.push(Piece::DisplayMath(m.to_string()));
                return;
            }
            Event::SoftBreak => Inline::Text(" ".into()),
            Event::HardBreak => Inline::Break,
            Event::InlineHtml(h) | Event::Html(h) => {
                self.marker(&h);
                return;
            }
            Event::Start(Tag::Emphasis) => Inline::Emph(self.inlines(it, TagEnd::Emphasis)),
            Event::Start(Tag::Strong) => Inline::Strong(self.inlines(it, TagEnd::Strong)),
            Event::Start(Tag::Strikethrough) => Inline::Strike(self.inlines(it, TagEnd::Strikethrough)),
            Event::Start(Tag::Link { dest_url, .. }) => Inline::Link { url: dest_url.to_string(), children: self.inlines(it, TagEnd::Link) },
            Event::Start(Tag::Image { dest_url, .. }) => {
                let alt = plain_text(&self.inlines(it, TagEnd::Image));
                out.push(Piece::Image { url: dest_url.to_string(), alt });
                return;
            }
            Event::TaskListMarker(done) => Inline::Text(if done { "☑ ".into() } else { "☐ ".into() }),
            _ => return,
        };
        // merge adjacent text
        if let (Inline::Text(t), Some(Piece::Inline(Inline::Text(prev)))) = (&p, out.last_mut()) {
            prev.push_str(t);
            return;
        }
        out.push(Piece::Inline(p));
    }

    /// A paragraph's pieces as blocks: images on their own become figures, and display
    /// math becomes a formula block.
    fn paragraph(&mut self, pieces: Vec<Piece>) -> Vec<Block> {
        let mut out = Vec::new();
        let mut run: Vec<Inline> = Vec::new();
        let flush = |run: &mut Vec<Inline>, out: &mut Vec<Block>| {
            let blank = run.iter().all(|i| matches!(i, Inline::Text(t) if t.trim().is_empty()) || matches!(i, Inline::Break));
            if !blank {
                if let Some(Inline::Text(t)) = run.first_mut() {
                    *t = t.trim_start().to_string();
                }
                if let Some(Inline::Text(t)) = run.last_mut() {
                    *t = t.trim_end().to_string();
                }
                out.push(Block::Para(std::mem::take(run)));
            }
            run.clear();
        };
        for p in pieces {
            match p {
                Piece::Inline(i) => run.push(i),
                Piece::DisplayMath(m) => {
                    flush(&mut run, &mut out);
                    out.push(Block::Math(m));
                }
                Piece::Image { url, alt } => {
                    flush(&mut run, &mut out);
                    out.push(self.load_image(&url, alt));
                }
            }
        }
        flush(&mut run, &mut out);
        out
    }

    fn load_image(&self, url: &str, alt: String) -> Block {
        let missing = |why: &str| Block::Para(vec![Inline::Emph(vec![Inline::Text(format!("[figure {url}: {why}]"))])]);
        let Some(format) = ImageFormat::from_path(url) else { return missing("unsupported image type") };
        if url.contains("://") {
            return missing("web images are not embedded");
        }
        let candidates: Vec<std::path::PathBuf> =
            if self.dirs.is_empty() { vec![Path::new(url).to_path_buf()] } else { self.dirs.iter().map(|d| d.join(url)).collect() };
        match candidates.iter().find_map(|p| std::fs::read(p).ok()) {
            Some(data) => figure_block(data, format, alt),
            None => missing("file not found"),
        }
    }
}

/// Escape text for XML.
pub(crate) fn xml_esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&apos;"),
            // characters XML 1.0 does not allow
            c if (c as u32) < 0x20 && !matches!(c, '\n' | '\t' | '\r') => {}
            c => o.push(c),
        }
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    const NB: &str = r#"# Motor study

Speed $\omega$ follows *first-order* dynamics:

$$\tau \dot\omega = -\omega + K u$$

```numera
K = 2;
disp(K)
```

<!-- numera:output -->
```text
2
```

![step response](figs/fig1.svg)
<!-- /numera:output -->

- one
- two with `code`

| a | b |
|---|---|
| 1 | $x^2$ |
"#;

    #[test]
    fn markdown_with_outputs_becomes_blocks() {
        let dir = std::env::temp_dir().join(format!("numera_doc_md_{}", std::process::id()));
        std::fs::create_dir_all(dir.join("figs")).unwrap();
        std::fs::write(dir.join("figs/fig1.svg"), r#"<svg xmlns="http://www.w3.org/2000/svg" width="640" height="400"></svg>"#).unwrap();
        let d = Document::from_markdown("t", NB, &dir);
        assert_eq!(d.first_heading().as_deref(), Some("Motor study"));
        let kinds: Vec<&str> = d
            .blocks
            .iter()
            .map(|b| match b {
                Block::Heading(..) => "h",
                Block::Para(_) => "p",
                Block::Math(_) => "math",
                Block::Code(_) => "code",
                Block::Output(_) => "out",
                Block::Figure(_) => "fig",
                Block::List { .. } => "list",
                Block::Table { .. } => "table",
                _ => "?",
            })
            .collect();
        assert_eq!(kinds, ["h", "p", "math", "code", "out", "fig", "list", "table"]);
        match &d.blocks[1] {
            Block::Para(i) => assert!(i.contains(&Inline::Math("\\omega".into())) && i.iter().any(|x| matches!(x, Inline::Emph(_)))),
            _ => unreachable!(),
        }
        match &d.blocks[5] {
            Block::Figure(f) => {
                assert_eq!(f.alt, "step response");
                assert_eq!(f.pixel_size(), Some((640.0, 400.0)));
            }
            _ => unreachable!(),
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn show_figures_become_formulas() {
        let svg = numera_core::tex::display_svg("E = mc^2");
        let d = Document::from_cells(
            "t",
            &[ExportCell { markdown: false, source: "show('E = mc^2')".into(), figures: vec![svg], ..Default::default() }],
        );
        assert_eq!(d.blocks[1], Block::Math("E = mc^2".into()));
        let svg = numera_core::tex::display_svg("gain $K = 1$");
        let d = Document::from_cells("t", &[ExportCell { figures: vec![svg], ..Default::default() }]);
        assert_eq!(d.blocks[0], Block::Para(vec![Inline::Text("gain ".into()), Inline::Math("K = 1".into())]));
        let d = Document::from_cells("t", &[ExportCell { source: "x".into(), ..Default::default() }]).with_options(ExportOptions { include_code: false, ..Default::default() });
        assert!(d.blocks.is_empty());
    }
}
