//! Notebook export to PDF (through Typst), OpenDocument Text and LaTeX.
//!
//! Every export starts from one [`Document`]: a small block/inline model built either from
//! an executed notebook's Markdown ([`Document::from_markdown`]) or from the cells the
//! desktop app sends ([`Document::from_cells`]). The writers in [`pdf`], [`odt`] and [`latex`] only
//! read this model, so a notebook renders the same way in every format.
//!
//! Math stays LaTeX in the model. The PDF writer turns it into Typst math and the ODT writer
//! into MathML, both through `numera_core::tex`, the parser that also draws formulas in the
//! app. Figures made by `show()` are recognised and exported as real formulas, not pictures.

pub mod bib;
pub mod front;
pub mod html;
pub mod image;
pub mod latex;
pub mod odt;
pub mod pdf;
mod tables;
pub mod xref;

/// The link target if it is safe to follow: `http`, `https`, `mailto` or a relative link
/// (`results.csv`, `#fig:step`). Anything else (`javascript:`, `file:`, `data:`, …) is dropped.
/// Notebooks come from anywhere, and their links end up in the app, in HTML and in PDFs.
pub fn safe_url(url: &str) -> Option<&str> {
    let u = url.trim();
    let end = u.find(['/', '?', '#']).unwrap_or(u.len());
    match u[..end].find(':') {
        None => Some(u),
        Some(i) => {
            let scheme = u[..i].to_ascii_lowercase();
            matches!(scheme.as_str(), "http" | "https" | "mailto").then_some(u)
        }
    }
}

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
    /// A reference to a figure or equation (`@fig:step`); `text` is how it reads ("Figure 2",
    /// or `@fig:step??` for an unknown label). `known` is true when the labelled figure or
    /// equation is in the document, so a writer can link to it.
    Ref { id: String, text: String, known: bool },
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
    /// The caption and number, for a labelled or captioned figure.
    pub caption: Option<Caption>,
}

/// The caption of a numbered figure or table.
#[derive(Clone, Debug, PartialEq)]
pub struct Caption {
    pub number: usize,
    /// The label (`fig:step`, `tbl:data`), the target of references.
    pub id: Option<String>,
    pub text: Vec<Inline>,
    /// A table's caption (above it) rather than a figure's (below it).
    pub table: bool,
}

impl Caption {
    /// "Figure 2" or "Table 2"; the writers put the caption text after it, as
    /// "Figure 2: Step response".
    pub fn prefix(&self) -> String {
        format!("{} {}", if self.table { "Table" } else { "Figure" }, self.number)
    }
}

impl Figure {
    /// The alternative text: the image's own (a plot's title), else its caption, else
    /// "Figure".
    pub fn alt_text(&self) -> String {
        if !self.alt.trim().is_empty() {
            return self.alt.clone();
        }
        match &self.caption {
            Some(c) if !plain_text(&c.text).trim().is_empty() => plain_text(&c.text),
            Some(c) => c.prefix(),
            None => "Figure".into(),
        }
    }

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
    /// A numbered equation: LaTeX math on its own line with its number, `(n)`.
    Equation { tex: String, number: usize, id: Option<String> },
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
    /// A table from the text; `align` is each column's alignment: `l`, `c` or `r`.
    Table { head: Vec<Vec<Inline>>, rows: Vec<Vec<Vec<Inline>>>, align: Vec<char> },
    /// A numbered table: a [`Block::Table`] from the text, or the text output of a code cell
    /// labelled `tbl:`, with its caption above it.
    Captioned { caption: Caption, body: Box<Block> },
}

/// Options for what an export includes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExportOptions {
    /// Include the code of code cells (outputs and figures are always included).
    pub include_code: bool,
    /// The page layout; `None` keeps the notebook's own choice (its front matter), else article.
    pub template: Option<Template>,
    /// How the LaTeX export writes citations.
    pub citations: latex::Citations,
}

impl Default for ExportOptions {
    fn default() -> Self {
        ExportOptions { include_code: true, template: None, citations: latex::Citations::Bibtex }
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
        let refs = xref::Refs::scan(&[xref::Part::Markdown(markdown)]);
        let mut b = Builder::new(image_dirs.to_vec(), &refs, 0);
        let mut events = Parser::new_ext(markdown, md_options()).peekable();
        let mut blocks = b.blocks(&mut events, None);
        caption_tables(&mut blocks, &mut refs.tables_of(0).into());
        let mut d = Document { title: title.to_string(), blocks, meta: meta.unwrap_or_default(), bib: None };
        d.resolve_refs(&refs);
        d
    }

    /// Build a document from the desktop app's cells.
    pub fn from_cells(title: &str, cells: &[ExportCell]) -> Document {
        let mut blocks = Vec::new();
        let mut meta = Meta::default();
        // front matter at the top of the first cell
        let mut sources: Vec<&str> = cells.iter().map(|c| c.source.as_str()).collect();
        if let Some(first) = cells.first().filter(|c| c.markdown) {
            let (m, rest) = front::split(&first.source);
            meta = m.unwrap_or_default();
            sources[0] = rest;
        }
        let parts: Vec<xref::Part> =
            cells.iter().zip(&sources).map(|(c, s)| if c.markdown { xref::Part::Markdown(s) } else { xref::Part::Code(s) }).collect();
        let refs = xref::Refs::scan(&parts);
        for (k, c) in cells.iter().enumerate() {
            if c.markdown {
                let mut b = Builder::new(Vec::new(), &refs, k);
                let mut events = Parser::new_ext(sources[k], md_options()).peekable();
                let mut part = b.blocks(&mut events, None);
                caption_tables(&mut part, &mut refs.tables_of(k).into());
                blocks.extend(part);
                continue;
            }
            let code = xref::strip_options(&c.source);
            if !code.trim().is_empty() {
                blocks.push(Block::Code(code.trim_end().to_string()));
            }
            let mut caption = refs.code_of(k).into_iter().next();
            if !c.output.trim().is_empty() {
                // a `tbl:` caption goes on the text output
                let out = Block::Output(c.output.trim_end().to_string());
                blocks.push(if caption.as_ref().is_some_and(|c| c.kind == xref::Kind::Table) { with_code_caption(out, &mut caption) } else { out });
            }
            if let Some(e) = c.error.as_ref().filter(|e| !e.trim().is_empty()) {
                blocks.push(Block::Error(e.trim_end().to_string()));
            }
            for svg in &c.figures {
                // alternative text: the plot's own name for itself (its title); see Figure::alt_text
                let alt = svg_title(svg).unwrap_or_default();
                let b = figure_block(svg.as_bytes().to_vec(), ImageFormat::Svg, alt);
                blocks.push(with_code_caption(b, &mut caption));
            }
        }
        let mut d = Document { title: title.to_string(), blocks, meta, bib: None };
        d.resolve_refs(&refs);
        d
    }

    /// Turn `@fig:…` and `@eq:…` in the text into [`Inline::Ref`]; label problems join the
    /// front matter's.
    fn resolve_refs(&mut self, refs: &xref::Refs) {
        self.meta.problems.extend(refs.problems.iter().cloned());
        let mut placed = std::collections::HashSet::new();
        placed_ids(&self.blocks, &mut placed);
        for b in &mut self.blocks {
            ref_block(b, refs, &placed);
        }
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
        let mut numbering = self.bib.as_ref().map(|b| bib::Numbering::new(b, &b.cited)).unwrap_or_default();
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
        // first find what is cited (an author-year style needs it for 2020a, 2020b), then cite
        let cite_all = |numbering: &mut bib::Numbering, blocks: &mut [Block], bib: &Bibliography| {
            if let Some(a) = &self.meta.abstract_text {
                for p in a.split("\n\n") {
                    cite_inlines(mixed_inlines(p.trim()), bib, numbering);
                }
            }
            for b in blocks.iter_mut() {
                cite_block(b, bib, numbering);
            }
        };
        let mut first = bib::Numbering::default();
        cite_all(&mut first, &mut self.blocks.clone(), &bib);
        let mut numbering = bib::Numbering::new(&bib, &first.order);
        let mut blocks = std::mem::take(&mut self.blocks);
        cite_all(&mut numbering, &mut blocks, &bib);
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
        let mut numbering = bib::Numbering::new(bib, &bib.cited);
        numbering.order = bib.cited.clone();
        for key in numbering.reference_order(bib) {
            let Some((before, runs)) = numbering.reference(&key, bib) else { continue };
            let mut inl = vec![Inline::Text(before)];
            inl.retain(|i| !matches!(i, Inline::Text(t) if t.is_empty()));
            for r in runs {
                inl.push(match r {
                    bib::Run::Plain(t) => Inline::Text(t),
                    bib::Run::Italic(t) => Inline::Emph(vec![Inline::Text(t)]),
                    bib::Run::Link(u) if safe_url(&u).is_some() => Inline::Link { url: u.clone(), children: vec![Inline::Text(u)] },
                    bib::Run::Link(u) => Inline::Text(u),
                });
            }
            out.push(Block::Para(inl));
        }
        out
    }

    /// The language of the text (`lang:` in the front matter), English if it does not say:
    /// the tag, its language and its region (`en-GB` → `en`, `GB`).
    pub fn language(&self) -> (String, String, Option<String>) {
        let tag = self.meta.lang.clone().unwrap_or_else(|| "en".to_string());
        let lang = tag.split('-').next().unwrap_or("en").to_string();
        let region = tag.split('-').skip(1).find(|p| p.len() == 2 && p.chars().all(|c| c.is_ascii_alphabetic())).map(str::to_string);
        (tag, lang, region)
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
            Inline::Cite { text, .. } | Inline::Ref { text, .. } => s.push_str(text),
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
        Block::Table { head, rows, .. } => {
            for c in head.iter_mut().chain(rows.iter_mut().flatten()) {
                *c = cite_inlines(std::mem::take(c), bib, n);
            }
        }
        Block::Captioned { caption, body } => {
            caption.text = cite_inlines(std::mem::take(&mut caption.text), bib, n);
            cite_block(body, bib, n);
        }
        _ => {}
    }
}

/// Turn references in the text of a block into [`Inline::Ref`].
fn ref_block(b: &mut Block, refs: &xref::Refs, placed: &Placed) {
    match b {
        Block::Heading(_, inl) | Block::Para(inl) => *inl = ref_inlines(std::mem::take(inl), refs, placed),
        Block::Figure(Figure { caption: Some(c), .. }) => c.text = ref_inlines(std::mem::take(&mut c.text), refs, placed),
        Block::List { items, .. } => items.iter_mut().flatten().for_each(|b| ref_block(b, refs, placed)),
        Block::Quote(inner) => inner.iter_mut().for_each(|b| ref_block(b, refs, placed)),
        Block::Table { head, rows, .. } => {
            for c in head.iter_mut().chain(rows.iter_mut().flatten()) {
                *c = ref_inlines(std::mem::take(c), refs, placed);
            }
        }
        Block::Captioned { caption, body } => {
            caption.text = ref_inlines(std::mem::take(&mut caption.text), refs, placed);
            ref_block(body, refs, placed);
        }
        _ => {}
    }
}

type Placed = std::collections::HashSet<String>;

/// The labels of the figures and equations in `blocks`.
fn placed_ids(blocks: &[Block], out: &mut Placed) {
    for b in blocks {
        match b {
            Block::Figure(Figure { caption: Some(Caption { id: Some(id), .. }), .. })
            | Block::Equation { id: Some(id), .. }
            | Block::Captioned { caption: Caption { id: Some(id), .. }, .. } => {
                out.insert(id.clone());
            }
            Block::List { items, .. } => items.iter().for_each(|i| placed_ids(i, out)),
            Block::Quote(inner) => placed_ids(inner, out),
            _ => {}
        }
    }
}

fn ref_inlines(inl: Vec<Inline>, refs: &xref::Refs, placed: &Placed) -> Vec<Inline> {
    let mut out = Vec::new();
    for i in inl {
        match i {
            Inline::Text(t) => match xref::split_refs(&t, refs) {
                None => out.push(Inline::Text(t)),
                Some(pieces) => {
                    for p in pieces {
                        out.push(match &p {
                            xref::Piece::Text(t) => Inline::Text(t.clone()),
                            xref::Piece::Ref { id, .. } => Inline::Ref { id: id.clone(), text: p.shown(), known: placed.contains(id) },
                        });
                    }
                }
            },
            Inline::Emph(v) => out.push(Inline::Emph(ref_inlines(v, refs, placed))),
            Inline::Strong(v) => out.push(Inline::Strong(ref_inlines(v, refs, placed))),
            Inline::Strike(v) => out.push(Inline::Strike(ref_inlines(v, refs, placed))),
            other => out.push(other),
        }
    }
    out
}

/// Pair `Table: …` paragraphs with the table next to them, as [`xref::table_captions`] does
/// on the Markdown, taking the numbers from `numbers` in order. Nested blocks are visited
/// where they stand, so the order is the document's.
fn caption_tables(blocks: &mut Vec<Block>, numbers: &mut std::collections::VecDeque<xref::TableCaption>) {
    let is_caption = |b: &Block| matches!(b, Block::Para(inl) if matches!(inl.first(), Some(Inline::Text(t)) if xref::is_table_caption(t)));
    let mut i = 0;
    while i < blocks.len() {
        match &mut blocks[i] {
            Block::List { items, .. } => items.iter_mut().for_each(|it| caption_tables(it, numbers)),
            Block::Quote(inner) => caption_tables(inner, numbers),
            _ => {}
        }
        if !is_caption(&blocks[i]) {
            i += 1;
            continue;
        }
        let table_at = if matches!(blocks.get(i + 1), Some(Block::Table { .. })) {
            Some(i + 1)
        } else if i > 0 && matches!(blocks[i - 1], Block::Table { .. }) {
            Some(i - 1)
        } else {
            None
        };
        let Some(t) = table_at else {
            i += 1;
            continue;
        };
        let Block::Para(mut inl) = blocks.remove(i) else { unreachable!() };
        let t = if t > i { t - 1 } else { t };
        // the text after `Table:`, without the label at its end
        let mut merged: Vec<Inline> = Vec::new();
        for x in inl.drain(..) {
            match (x, merged.last_mut()) {
                (Inline::Text(s), Some(Inline::Text(prev))) => prev.push_str(&s),
                (x, _) => merged.push(x),
            }
        }
        if let Some(Inline::Text(s)) = merged.first_mut() {
            *s = xref::strip_caption_prefix(s).to_string();
        }
        let mut label = None;
        if let Some(Inline::Text(s)) = merged.last_mut() {
            if let Some((id, at)) = xref::trailing_label(s) {
                label = Some(id.to_string());
                *s = s[..at].trim_end().to_string();
            }
        }
        merged.retain(|x| !matches!(x, Inline::Text(s) if s.is_empty()));
        let n = numbers.pop_front();
        let caption = Caption {
            number: n.as_ref().map_or(0, |n| n.number),
            id: n.and_then(|n| n.id).or(label.filter(|l| l.starts_with("tbl:"))),
            text: merged,
            table: true,
        };
        let body = Box::new(std::mem::replace(&mut blocks[t], Block::Rule));
        blocks[t] = Block::Captioned { caption, body };
        i = t + 1;
    }
}

/// Give a code cell's first figure (or `show()` formula) its caption and number.
fn with_code_caption(b: Block, caption: &mut Option<xref::CodeCaption>) -> Block {
    let Some(c) = caption.take() else { return b };
    match (b, c.kind) {
        (Block::Figure(mut f), xref::Kind::Figure) => {
            f.caption = Some(Caption { number: c.number, id: c.id, text: markdown_inlines(&c.caption), table: false });
            Block::Figure(f)
        }
        (b @ Block::Output(_), xref::Kind::Table) => {
            Block::Captioned { caption: Caption { number: c.number, id: c.id, text: markdown_inlines(&c.caption), table: true }, body: Box::new(b) }
        }
        (Block::Math(tex), xref::Kind::Equation) => Block::Equation { tex, number: c.number, id: c.id },
        (b, _) => b,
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
    Block::Figure(Figure { data, format, alt, caption: None })
}

/// The `<title>` right inside an SVG's root element (a plot's title, see
/// `Figure::accessible_name`).
pub fn svg_title(svg: &str) -> Option<String> {
    let open = svg.find("<svg")?;
    let after = open + svg[open..].find('>')? + 1;
    let rest = svg[after..].trim_start().strip_prefix("<title>")?;
    let t = &rest[..rest.find("</title>")?];
    let t = t.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'").replace("&amp;", "&");
    (!t.trim().is_empty()).then(|| t.trim().to_string())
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

/// One line of Markdown (a caption) as inline content.
fn markdown_inlines(src: &str) -> Vec<Inline> {
    let refs = xref::Refs::default();
    let mut b = Builder::new(Vec::new(), &refs, usize::MAX);
    let mut events = Parser::new_ext(src, md_options()).peekable();
    let mut out = Vec::new();
    for block in b.blocks(&mut events, None) {
        if let Block::Para(inl) = block {
            if !out.is_empty() {
                out.push(Inline::Text(" ".into()));
            }
            out.extend(inl);
        }
    }
    out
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
    Image { url: String, alt: String, inl: Vec<Inline> },
    DisplayMath(String),
}

struct Builder<'p> {
    dirs: Vec<&'p Path>,
    in_output: bool,
    refs: &'p xref::Refs,
    /// Captions of the `numera` code fences of this part, in order.
    captions: std::collections::VecDeque<xref::CodeCaption>,
    /// The caption for the next figure in the output of the code fence just read.
    pending: Option<xref::CodeCaption>,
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

impl<'p> Builder<'p> {
    fn new(dirs: Vec<&'p Path>, refs: &'p xref::Refs, part: usize) -> Self {
        Builder { dirs, in_output: false, refs, captions: refs.code_of(part).into(), pending: None }
    }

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
                        if lang == "error" || text.starts_with("error: ") {
                            Block::Error(text)
                        } else if self.pending.as_ref().is_some_and(|c| c.kind == xref::Kind::Table) {
                            with_code_caption(Block::Output(text), &mut self.pending)
                        } else {
                            Block::Output(text)
                        }
                    } else if matches!(lang.as_str(), "numera" | "nm" | "{numera}") {
                        self.pending = if xref::cell_options(&text).label.is_some() || xref::cell_options(&text).caption.is_some() {
                            self.captions.pop_front()
                        } else {
                            None
                        };
                        Block::Code(xref::strip_options(&text))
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
                Event::Start(Tag::Table(aligns)) => {
                    let align = aligns
                        .iter()
                        .map(|a| match a {
                            pulldown_cmark::Alignment::Right => 'r',
                            pulldown_cmark::Alignment::Center => 'c',
                            _ => 'l',
                        })
                        .collect();
                    out.push(self.table(it, align))
                }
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
            self.pending = None;
        } else if html.contains("numera:output") {
            self.in_output = true;
        }
    }

    fn table(&mut self, it: &mut Events, align: Vec<char>) -> Block {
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
        Block::Table { head, rows, align }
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
            Event::Start(Tag::Link { dest_url, .. }) => {
                let children = self.inlines(it, TagEnd::Link);
                match safe_url(&dest_url) {
                    Some(u) => Inline::Link { url: u.to_string(), children },
                    None => Inline::Emph(children), // shown, but not a link
                }
            }
            Event::Start(Tag::Image { dest_url, .. }) => {
                let inl = self.inlines(it, TagEnd::Image);
                out.push(Piece::Image { url: dest_url.to_string(), alt: plain_text(&inl), inl });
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
        let mut pieces = pieces.into_iter().peekable();
        while let Some(p) = pieces.next() {
            // a label right after the image or formula: `{#fig:id}`, `{#eq:id}`
            let mut label = None;
            if matches!(p, Piece::Image { .. } | Piece::DisplayMath(_)) {
                if let Some(Piece::Inline(Inline::Text(t))) = pieces.peek_mut() {
                    let lead = t.len() - t.trim_start().len();
                    if let Some((id, len)) = xref::label_at(&t[lead..]) {
                        label = Some(id.to_string());
                        *t = t[lead + len..].to_string();
                    }
                }
            }
            let target = label.as_ref().and_then(|id| self.refs.get(id).map(|t| (id.clone(), t.number)));
            match p {
                Piece::Inline(i) => run.push(i),
                Piece::DisplayMath(m) => {
                    flush(&mut run, &mut out);
                    out.push(match target {
                        Some((id, number)) => Block::Equation { tex: m, number, id: Some(id) },
                        None => Block::Math(m),
                    });
                }
                Piece::Image { url, alt, inl } => {
                    flush(&mut run, &mut out);
                    let mut b = self.load_image(&url, alt);
                    match (&mut b, target) {
                        (Block::Figure(f), Some((id, number))) => f.caption = Some(Caption { number, id: Some(id), text: inl, table: false }),
                        (Block::Math(_), Some((id, number))) => {
                            let Block::Math(tex) = std::mem::replace(&mut b, Block::Rule) else { unreachable!() };
                            b = Block::Equation { tex, number, id: Some(id) };
                        }
                        _ if self.in_output => b = with_code_caption(b, &mut self.pending),
                        _ => {}
                    }
                    out.push(b);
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
            Some(data) => {
                // an image without alternative text: a plot's title, if it is one
                let alt = if alt.trim().is_empty() && format == ImageFormat::Svg { std::str::from_utf8(&data).ok().and_then(svg_title).unwrap_or(alt) } else { alt };
                figure_block(data, format, alt)
            }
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

    /// A run `.nmd`: a `tbl:` code fence's output gets the caption; a Markdown table its own.
    #[test]
    fn table_captions_in_a_run_notebook() {
        let md = "Table: Gains {#tbl:g}\n\n| K |\n|---|\n| 2 |\n\n```numera\n%| label: tbl:t\n%| caption: Printed\nt = table('K', 2)\n```\n\n<!-- numera:output -->\n```text\nt =\n  K\n```\n<!-- /numera:output -->\n\nSee @tbl:t.";
        let d = Document::from_markdown("t", md, Path::new("."));
        let caps: Vec<(String, usize, Option<String>, &str)> = d
            .blocks
            .iter()
            .filter_map(|b| match b {
                Block::Captioned { caption: c, body } => Some((c.prefix(), c.number, c.id.clone(), if matches!(**body, Block::Table { .. }) { "table" } else { "output" })),
                _ => None,
            })
            .collect();
        assert_eq!(caps, vec![("Table 1".into(), 1, Some("tbl:g".into()), "table"), ("Table 2".into(), 2, Some("tbl:t".into()), "output")]);
        assert!(d.meta.problems.is_empty(), "{:?}", d.meta.problems);
    }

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
    fn captions_in_executed_notebooks() {
        let dir = std::env::temp_dir().join(format!("numera_doc_xref_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("f1.svg"), r#"<svg xmlns="http://www.w3.org/2000/svg" width="640" height="400"></svg>"#).unwrap();
        std::fs::write(dir.join("f2.svg"), numera_core::tex::display_svg("a^2 + b^2 = c^2")).unwrap();
        let md = "As @fig:plot and @eq:pyth show.\n\n```numera\n%| label: fig:plot\n%| caption: The *plot*\nplot(1)\n```\n\n<!-- numera:output -->\n![](f1.svg)\n<!-- /numera:output -->\n\n```numera\n%| label: eq:pyth\nshow('a^2 + b^2 = c^2')\n```\n\n<!-- numera:output -->\n![](f2.svg)\n<!-- /numera:output -->\n\n```numera\nplot(2)\n```\n\n<!-- numera:output -->\n![](f1.svg)\n<!-- /numera:output -->\n";
        let d = Document::from_markdown("t", md, &dir);
        assert_eq!(d.blocks[1], Block::Code("plot(1)".into()));
        match &d.blocks[2] {
            Block::Figure(f) => assert_eq!(f.caption, Some(Caption { number: 1, id: Some("fig:plot".into()), text: vec![Inline::Text("The ".into()), Inline::Emph(vec![Inline::Text("plot".into())])], table: false })),
            b => panic!("{b:?}"),
        }
        assert_eq!(d.blocks[4], Block::Equation { tex: "a^2 + b^2 = c^2".into(), number: 1, id: Some("eq:pyth".into()) });
        assert!(matches!(&d.blocks[6], Block::Figure(f) if f.caption.is_none()));
        assert!(matches!(&d.blocks[0], Block::Para(i) if i[1] == Inline::Ref { id: "fig:plot".into(), text: "Figure 1".into(), known: true }));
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
