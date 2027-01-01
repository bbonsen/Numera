//! LaTeX export: the document as a `.tex` file plus its figure files, for people who finish a
//! paper in LaTeX or Overleaf. It compiles with pdflatex or lualatex using only packages that
//! every TeX distribution has.
//!
//! Plots become one-page vector PDFs (the same outlined figure as the PDF export), PNG and
//! JPEG images are kept. Figures, tables and equations keep Numera's numbers (the counters
//! are set before each caption, and equations get `\tag`), so a reference reads the same as
//! in the app; labels are LaTeX labels, so `\ref` works too when the text is edited later.
//!
//! Citations ([`Citations`]) and the document's `.bib` file, written beside the `.tex` as
//! `{stem}.bib`:
//! - BibTeX (the default): natbib `\citep`/`\citet`; numbered styles use `unsrtnat` (numbers in
//!   order of first citation, as Numera numbers them), author-year styles `plainnat`. Compile
//!   with pdflatex, bibtex, pdflatex, pdflatex.
//! - biblatex: `\parencite`/`\textcite` with `\addbibresource` and `\printbibliography`
//!   (`numeric-comp` unsorted, or `authoryear`). Compile with pdflatex, biber, pdflatex.
//! - text: citations are the text the document's citation style gives ("[1, p. 4]") and the
//!   reference list is typeset in the file, so one engine run is enough and no `.bib` is needed.
//!
//! Overleaf and latexmk run BibTeX or Biber by themselves.

use crate::{bib, mixed_inlines, tables, Block, Document, Figure, ImageFormat, Inline, Template};
use std::collections::BTreeSet;
use std::fmt::Write;
use std::io::Write as _;

/// The packages and environments every export uses.
const PREAMBLE: &str = r"\usepackage{iftex}
\ifPDFTeX
  \usepackage[utf8]{inputenc}
  \usepackage[T1]{fontenc}
  \usepackage{lmodern}
\else
  \usepackage{fontspec}
\fi
\usepackage{amsmath,amssymb}
\usepackage{graphicx}
% alternative text of figures (the key is new in LaTeX 2021; older versions ignore it)
\makeatletter\@ifundefined{KV@Gin@alt}{\define@key{Gin}{alt}{}}{}\makeatother
\usepackage{float}
\usepackage{xcolor}
\usepackage{fancyvrb}
\usepackage{enumitem}
\usepackage[normalem]{ulem}
\usepackage{newunicodechar}
\definecolor{numeralink}{HTML}{1D4ED8}
\definecolor{numeraframe}{HTML}{D1D5DB}
\definecolor{numeraoutput}{HTML}{2563EB}
\definecolor{numeraerror}{HTML}{DC2626}
\definecolor{numeraerrortext}{HTML}{B91C1C}
\DefineVerbatimEnvironment{numeracode}{Verbatim}{fontsize=\small, frame=single, rulecolor=\color{numeraframe}, framesep=2mm}
\DefineVerbatimEnvironment{numeraoutput}{Verbatim}{fontsize=\small, frame=leftline, framerule=1.5pt, rulecolor=\color{numeraoutput}, framesep=3mm}
\DefineVerbatimEnvironment{numeraerror}{Verbatim}{fontsize=\small, frame=leftline, framerule=1.5pt, rulecolor=\color{numeraerror}, framesep=3mm, formatcom=\color{numeraerrortext}}
";

/// Characters outside Latin-1 that Numera's output and math commonly use, with what LaTeX
/// writes for them (in text and in verbatim blocks). Only those in the document are declared.
const UNICODE: &[(char, &str)] = &[
    ('─', "-"),
    ('━', "-"),
    ('│', "|"),
    ('…', r"\ldots{}"),
    ('−', r"\ensuremath{-}"),
    ('·', r"\ensuremath{\cdot}"),
    ('×', r"\ensuremath{\times}"),
    ('±', r"\ensuremath{\pm}"),
    ('°', r"\ensuremath{^\circ}"),
    ('℃', r"\ensuremath{^\circ}C"),
    ('℉', r"\ensuremath{^\circ}F"),
    ('µ', r"\ensuremath{\mu}"),
    ('²', r"\ensuremath{^2}"),
    ('³', r"\ensuremath{^3}"),
    ('≤', r"\ensuremath{\le}"),
    ('≥', r"\ensuremath{\ge}"),
    ('≠', r"\ensuremath{\ne}"),
    ('≈', r"\ensuremath{\approx}"),
    ('∞', r"\ensuremath{\infty}"),
    ('√', r"\ensuremath{\surd}"),
    ('∑', r"\ensuremath{\sum}"),
    ('∫', r"\ensuremath{\int}"),
    ('∂', r"\ensuremath{\partial}"),
    ('∇', r"\ensuremath{\nabla}"),
    ('→', r"\ensuremath{\rightarrow}"),
    ('←', r"\ensuremath{\leftarrow}"),
    ('⇒', r"\ensuremath{\Rightarrow}"),
    ('′', r"\ensuremath{'}"),
    ('α', r"\ensuremath{\alpha}"),
    ('β', r"\ensuremath{\beta}"),
    ('γ', r"\ensuremath{\gamma}"),
    ('δ', r"\ensuremath{\delta}"),
    ('ε', r"\ensuremath{\varepsilon}"),
    ('ζ', r"\ensuremath{\zeta}"),
    ('η', r"\ensuremath{\eta}"),
    ('θ', r"\ensuremath{\theta}"),
    ('ι', r"\ensuremath{\iota}"),
    ('κ', r"\ensuremath{\kappa}"),
    ('λ', r"\ensuremath{\lambda}"),
    ('μ', r"\ensuremath{\mu}"),
    ('ν', r"\ensuremath{\nu}"),
    ('ξ', r"\ensuremath{\xi}"),
    ('π', r"\ensuremath{\pi}"),
    ('ρ', r"\ensuremath{\rho}"),
    ('σ', r"\ensuremath{\sigma}"),
    ('τ', r"\ensuremath{\tau}"),
    ('υ', r"\ensuremath{\upsilon}"),
    ('φ', r"\ensuremath{\varphi}"),
    ('χ', r"\ensuremath{\chi}"),
    ('ψ', r"\ensuremath{\psi}"),
    ('ω', r"\ensuremath{\omega}"),
    ('Γ', r"\ensuremath{\Gamma}"),
    ('Δ', r"\ensuremath{\Delta}"),
    ('Θ', r"\ensuremath{\Theta}"),
    ('Λ', r"\ensuremath{\Lambda}"),
    ('Ξ', r"\ensuremath{\Xi}"),
    ('Π', r"\ensuremath{\Pi}"),
    ('Σ', r"\ensuremath{\Sigma}"),
    ('Υ', r"\ensuremath{\Upsilon}"),
    ('Φ', r"\ensuremath{\Phi}"),
    ('Ψ', r"\ensuremath{\Psi}"),
    ('Ω', r"\ensuremath{\Omega}"),
];

/// How the LaTeX export writes citations and the reference list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Citations {
    /// natbib commands and a `.bib` file for BibTeX.
    #[default]
    Bibtex,
    /// biblatex commands and a `.bib` file for Biber.
    Biblatex,
    /// The style's text, with the reference list typeset in the `.tex` file.
    Text,
}

impl Citations {
    /// `bibtex`, `biblatex` (or `biber`), `text` (or `none`).
    pub fn parse(s: &str) -> Option<Citations> {
        match s.trim().to_ascii_lowercase().as_str() {
            "bibtex" | "natbib" => Some(Citations::Bibtex),
            "biblatex" | "biber" => Some(Citations::Biblatex),
            "text" | "none" => Some(Citations::Text),
            _ => None,
        }
    }
}

/// Options of the LaTeX export.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LatexOptions {
    pub citations: Citations,
}

/// The `.tex` source for the document, named `{stem}.tex`, followed by the files it refers to
/// (figures as `{stem}-fig1.pdf`, …, and `{stem}.bib`), all to be put in one folder.
pub fn to_latex(doc: &Document, stem: &str) -> Result<Vec<(String, Vec<u8>)>, String> {
    to_latex_with(doc, stem, LatexOptions::default())
}

/// [`to_latex`] with options.
pub fn to_latex_with(doc: &Document, stem: &str, opts: LatexOptions) -> Result<Vec<(String, Vec<u8>)>, String> {
    // a .bib file only when there is something to cite
    let bib = doc.bib.as_ref().filter(|b| opts.citations != Citations::Text && !b.cited.is_empty());
    let author_year = bib.is_some_and(|b| bib::Numbering::new(b, &b.cited).is_author_year());
    let citations = if bib.is_some() { opts.citations } else { Citations::Text };
    let mut w = LatexWriter {
        stem: stem.to_string(),
        files: Vec::new(),
        out: String::new(),
        template: doc.template(),
        citations,
        packages: BTreeSet::new(),
        turn: false,
        code_at: None,
    };
    let mut body = String::new();
    std::mem::swap(&mut w.out, &mut body);
    w.title_block(doc);
    for b in &doc.blocks {
        w.top_block(b)?;
    }
    w.references(doc);
    std::mem::swap(&mut w.out, &mut body);

    let class = match w.template {
        Template::Article => r"\documentclass[11pt,a4paper]{article}",
        Template::Report => r"\documentclass[11pt,a4paper]{report}",
        Template::TwoColumn => r"\documentclass[10pt,a4paper,twocolumn]{article}",
    };
    let margins = match w.template {
        Template::TwoColumn => r"\usepackage[a4paper,hmargin=1.7cm,vmargin=2.2cm,columnsep=0.7cm]{geometry}",
        _ => r"\usepackage[a4paper,hmargin=2.3cm,vmargin=2.5cm]{geometry}",
    };
    let how = match citations {
        Citations::Bibtex => "compile with pdflatex (or lualatex), bibtex, then pdflatex twice",
        Citations::Biblatex => "compile with pdflatex (or lualatex), biber, then pdflatex",
        Citations::Text => "compile with pdflatex or lualatex",
    };
    let mut tex = format!("% Exported from Numera {}; {how}.\n{class}\n{PREAMBLE}{margins}\n", env!("CARGO_PKG_VERSION"));
    // long tables break over pages with their heading; wide ones go on a landscape page
    for p in &w.packages {
        let _ = writeln!(tex, "\\usepackage{{{p}}}");
    }
    if w.template != Template::Report {
        // headings without numbers that still make PDF bookmarks
        tex.push_str("\\setcounter{secnumdepth}{0}\n");
    }
    if let Some(b) = bib {
        // before hyperref: natbib with numbers in square brackets or (Author, year); biblatex
        // numbered in order of citation, or author-year
        if citations == Citations::Bibtex {
            let opts = if author_year { "round,authoryear" } else { "numbers,square" };
            let _ = writeln!(tex, "\\usepackage[{opts}]{{natbib}}");
        } else {
            let style = if author_year { "authoryear" } else { "numeric-comp,sorting=none" };
            let _ = writeln!(tex, "\\usepackage[backend=biber,style={style}]{{biblatex}}\n\\addbibresource{{{stem}.bib}}");
        }
        w.files.push((format!("{stem}.bib"), b.source.clone().into_bytes()));
    }
    // characters of the reference list (from the .bib file) too
    let used: BTreeSet<char> = body.chars().chain(bib.map(|b| b.source.as_str()).unwrap_or("").chars()).filter(|c| !c.is_ascii()).collect();
    for (c, def) in UNICODE.iter().filter(|(c, _)| used.contains(c)) {
        let _ = writeln!(tex, r"\newunicodechar{{{c}}}{{{def}}}");
    }
    let authors = doc.meta.authors.join(", ");
    let _ = writeln!(
        tex,
        "\\usepackage[colorlinks=true,linkcolor=numeralink,urlcolor=numeralink,citecolor=numeralink,pdftitle={{{}}},pdfauthor={{{}}},pdflang={{{}}}]{{hyperref}}\n\\setlength{{\\parskip}}{{0.5em}}\n\\setlength{{\\parindent}}{{0pt}}\n\n\\begin{{document}}\n",
        pdf_string(&crate::plain_text(&mixed_inlines(doc.display_title()))),
        pdf_string(&authors),
        doc.language().0
    );
    tex.push_str(&body);
    tex.push_str("\\end{document}\n");
    let mut files = vec![(format!("{stem}.tex"), tex.into_bytes())];
    files.append(&mut w.files);
    Ok(files)
}

/// The `.tex` file, its figures and `.bib` file in one `.zip` (the `.tex` at the top), as
/// Overleaf and other editors take a project.
pub fn to_latex_zip(doc: &Document, stem: &str) -> Result<Vec<u8>, String> {
    to_latex_zip_with(doc, stem, LatexOptions::default())
}

/// [`to_latex_zip`] with options.
pub fn to_latex_zip_with(doc: &Document, stem: &str, opts: LatexOptions) -> Result<Vec<u8>, String> {
    let files = to_latex_with(doc, stem, opts)?;
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let err = |e: zip::result::ZipError| format!("LaTeX export failed: {e}");
    for (name, data) in files {
        zip.start_file(name, opts).map_err(err)?;
        zip.write_all(&data).map_err(|e| format!("LaTeX export failed: {e}"))?;
    }
    Ok(zip.finish().map_err(err)?.into_inner())
}

/// A file name stem from a title: letters, digits, `-` and `_`.
pub fn file_stem(title: &str) -> String {
    let s: String = title.trim().chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '-' }).collect();
    let s = s.split('-').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("-");
    if s.is_empty() { "notebook".into() } else { s }
}

struct LatexWriter {
    stem: String,
    files: Vec<(String, Vec<u8>)>,
    out: String,
    template: Template,
    /// How citations and the reference list are written.
    citations: Citations,
    /// Packages the text needs beyond the preamble's (longtable, pdflscape).
    packages: BTreeSet<&'static str>,
    /// Set by a table too wide for an upright page: its block goes on a landscape page.
    turn: bool,
    /// Where the last block of the text starts, if it is code: code goes on the landscape
    /// page of its output.
    code_at: Option<usize>,
}

/// The font size commands and the sizes they give with a base size of 11 pt and 10 pt.
const SIZES_11: &[(f64, &str)] = &[(11.0, ""), (10.0, "\\small"), (9.0, "\\footnotesize"), (8.0, "\\scriptsize"), (6.0, "\\tiny")];
const SIZES_10: &[(f64, &str)] = &[(10.0, ""), (9.0, "\\small"), (8.0, "\\footnotesize"), (7.0, "\\scriptsize"), (5.0, "\\tiny")];

/// The largest size command no larger than `pt` (the smallest there is if none is).
fn size_command(sizes: &[(f64, &'static str)], pt: f64) -> &'static str {
    sizes.iter().find(|(s, _)| *s <= pt + 0.01).or(sizes.last()).map_or("", |(_, c)| c)
}

/// natbib commands for one citation: `\citep{a,b}`, `\citep[p.~4]{a}`, `\citet{a}` in the
/// sentence. Keys with a locator get a command of their own. With `biblatex`, `\parencite`
/// and `\textcite`.
fn cite_commands(cites: &[bib::Citation], biblatex: bool) -> String {
    let (paren, text) = if biblatex { ("parencite", "textcite") } else { ("citep", "citet") };
    let mut parts: Vec<String> = Vec::new();
    let mut plain: Vec<&str> = Vec::new();
    let flush = |plain: &mut Vec<&str>, parts: &mut Vec<String>| {
        if !plain.is_empty() {
            parts.push(format!("\\{paren}{{{}}}", plain.join(",")));
            plain.clear();
        }
    };
    for c in cites {
        let cmd = if c.prose { text } else { paren };
        match &c.supplement {
            None if !c.prose => plain.push(&c.key),
            None => {
                flush(&mut plain, &mut parts);
                parts.push(format!("\\{cmd}{{{}}}", c.key));
            }
            Some(sup) => {
                flush(&mut plain, &mut parts);
                parts.push(format!("\\{cmd}[{}]{{{}}}", escape(sup).replace(". ", ".~"), c.key));
            }
        }
    }
    flush(&mut plain, &mut parts);
    parts.join(", ")
}

/// Text escaped for LaTeX.
pub fn escape(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => o.push_str(r"\textbackslash{}"),
            '{' | '}' | '#' | '$' | '%' | '&' | '_' => {
                o.push('\\');
                o.push(c);
            }
            '~' => o.push_str(r"\textasciitilde{}"),
            '^' => o.push_str(r"\textasciicircum{}"),
            '<' => o.push_str(r"\textless{}"),
            '>' => o.push_str(r"\textgreater{}"),
            '|' => o.push_str(r"\textbar{}"),
            '\n' | '\r' => o.push(' '),
            c => o.push(c),
        }
    }
    o
}

/// Text for a PDF info field inside hyperref's options: no braces or commands.
fn pdf_string(s: &str) -> String {
    s.chars().filter(|c| !"\\{}%#$&_^~".contains(*c)).collect()
}

/// A name usable in `\hypertarget` and `\hyperlink`.
fn anchor(key: &str) -> String {
    let k: String = key.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    format!("ref-{k}")
}

/// A label usable in `\label` and `\hyperref`.
fn label(id: &str) -> String {
    id.chars().filter(|c| !"\\{}%#$&^~ ".contains(*c)).collect()
}

/// A URL for `\href`.
fn url(u: &str) -> String {
    let mut o = String::new();
    for c in u.chars() {
        if matches!(c, '%' | '#' | '\\' | '{' | '}' | '~' | '^' | '&' | '_' | '$') {
            o.push('\\');
        }
        o.push(c);
    }
    o
}

/// Lines for a verbatim environment: nothing in them may end it early.
fn verbatim(s: &str) -> String {
    let s = s.replace("\\end{", "\\end {").replace('\t', "    ");
    s.trim_end_matches('\n').to_string()
}

impl LatexWriter {
    fn inlines(&self, inl: &[Inline]) -> String {
        let mut o = String::new();
        for i in inl {
            match i {
                Inline::Text(t) => o.push_str(&escape(t)),
                Inline::Emph(v) => {
                    let _ = write!(o, r"\emph{{{}}}", self.inlines(v));
                }
                Inline::Strong(v) => {
                    let _ = write!(o, r"\textbf{{{}}}", self.inlines(v));
                }
                Inline::Strike(v) => {
                    let _ = write!(o, r"\sout{{{}}}", self.inlines(v));
                }
                Inline::Code(c) => {
                    let _ = write!(o, r"\texttt{{{}}}", escape(c));
                }
                Inline::Math(m) if m.trim().is_empty() => {}
                Inline::Math(m) => {
                    let _ = write!(o, "${}$", m.trim());
                }
                Inline::Link { url: u, children } => {
                    let _ = write!(o, r"\href{{{}}}{{{}}}", url(u), self.inlines(children));
                }
                Inline::Break => o.push_str("\\newline\n"),
                Inline::Ref { id, text, known: true } => {
                    let _ = write!(o, r"\hyperref[{}]{{{}}}", label(id), escape(text));
                }
                Inline::Ref { text, .. } if !text.ends_with("??") => o.push_str(&escape(text)),
                Inline::Ref { text, .. } => {
                    let _ = write!(o, r"\textcolor[HTML]{{B00020}}{{{}}}", escape(text));
                }
                Inline::Cite { cites, .. } if self.citations != Citations::Text && !cites.is_empty() => o.push_str(&cite_commands(cites, self.citations == Citations::Biblatex)),
                Inline::Cite { cites, text } => match cites.first() {
                    Some(c) => {
                        let _ = write!(o, r"\hyperlink{{{}}}{{{}}}", anchor(&c.key), escape(text));
                    }
                    None => o.push_str(&escape(text)),
                },
            }
        }
        o
    }

    /// Title, subtitle, authors, date and abstract: above the text, on a title page (report)
    /// or across both columns.
    fn title_block(&mut self, doc: &Document) {
        let meta = &doc.meta;
        if !meta.has_title_block() && self.template != Template::Report {
            return;
        }
        let text = |s: &str| self.inlines(&mixed_inlines(s));
        let mut head = format!("{{\\LARGE\\bfseries {}\\par}}\n", text(doc.display_title()));
        if let Some(sub) = &meta.subtitle {
            let _ = writeln!(head, "\\vspace{{0.4em}}{{\\large {}\\par}}", text(sub));
        }
        if !meta.authors.is_empty() {
            let names: Vec<String> = meta.authors.iter().map(|a| escape(a)).collect();
            let _ = writeln!(head, "\\vspace{{0.8em}}{{\\large {}\\par}}", names.join(r"\quad "));
        }
        if let Some(date) = &meta.date {
            let _ = writeln!(head, "\\vspace{{0.4em}}{{{}\\par}}", escape(date));
        }
        let abstract_ = doc.abstract_inlines().map(|paras| {
            let paras: Vec<String> = paras.iter().map(|p| self.inlines(p)).collect();
            format!("\\textbf{{Abstract.}} {}", paras.join("\n\n"))
        });
        match self.template {
            Template::Article => {
                let _ = writeln!(self.out, "\\begin{{center}}\n{head}\\end{{center}}");
                if let Some(a) = abstract_ {
                    let _ = writeln!(self.out, "\\begin{{quote}}\\small\n{a}\n\\end{{quote}}");
                }
            }
            Template::TwoColumn => {
                let abs = abstract_.map(|a| format!("\\begin{{minipage}}{{0.8\\textwidth}}\\small\n{a}\n\\end{{minipage}}\n")).unwrap_or_default();
                let _ = writeln!(self.out, "\\twocolumn[{{\\begin{{center}}\n{head}\\vspace{{0.8em}}\n{abs}\\end{{center}}\\vspace{{1.5em}}}}]");
            }
            Template::Report => {
                let abs = abstract_.map(|a| format!("\\vfill\n\\begin{{quote}}\n{a}\n\\end{{quote}}\n")).unwrap_or_default();
                let _ = writeln!(self.out, "\\begin{{titlepage}}\n\\vspace*{{0.25\\textheight}}\n\\begin{{center}}\n{head}\\end{{center}}\n{abs}\\vspace{{2cm}}\n\\end{{titlepage}}\n\\tableofcontents\n\\clearpage");
            }
        }
        self.out.push('\n');
    }

    fn heading(&self, level: u8) -> &'static str {
        match (self.template, level) {
            (Template::Report, 1) => "chapter",
            (Template::Report, 2) => "section",
            (Template::Report, 3) => "subsection",
            (Template::Report, 4) => "subsubsection",
            (Template::Report, _) => "paragraph",
            // not numbered (secnumdepth 0), but in the PDF bookmarks
            (_, 1) => "section",
            (_, 2) => "subsection",
            (_, 3) => "subsubsection",
            (_, 4) => "paragraph",
            _ => "subparagraph",
        }
    }

    fn figure(&mut self, f: &Figure) -> Result<(), String> {
        let (ext, data) = match f.format {
            ImageFormat::Svg => {
                let svg = std::str::from_utf8(&f.data).map_err(|_| "a figure is not valid SVG".to_string())?;
                ("pdf", crate::image::figure_pdf(svg)?)
            }
            ImageFormat::Png => ("png", f.data.clone()),
            ImageFormat::Jpeg => ("jpg", f.data.clone()),
        };
        let name = format!("{}-fig{}.{ext}", self.stem, self.files.len() + 1);
        self.files.push((name.clone(), data));
        // plots are 640 px wide; keep them a little narrower than the text
        let width = match f.pixel_size() {
            Some((w, _)) if w < 500.0 => (w / 640.0 * 0.85).max(0.3),
            _ => 0.85,
        };
        let _ = writeln!(self.out, "\\begin{{figure}}[H]\n\\centering\n\\includegraphics[width={width:.2}\\linewidth,alt={{{}}}]{{{name}}}", pdf_string(&f.alt_text()));
        if let Some(c) = &f.caption {
            // our own number, so that it matches the app and the other exports
            let _ = writeln!(self.out, "\\setcounter{{figure}}{{{}}}\n\\caption{{{}}}", c.number - 1, self.inlines(&c.text));
            if let Some(id) = &c.id {
                let _ = writeln!(self.out, "\\label{{{}}}", label(id));
            }
        }
        self.out.push_str("\\end{figure}\n\n");
        Ok(())
    }

    /// A block of the text; one with a table too wide for an upright page goes on a
    /// landscape page (with the code before it).
    fn top_block(&mut self, b: &Block) -> Result<(), String> {
        let start = self.out.len();
        self.turn = false;
        self.block(b)?;
        let code_at = self.code_at.take();
        let code = matches!(b, Block::Code(_) | Block::Listing(_));
        if code {
            self.code_at = Some(start);
        }
        if self.turn && self.template != Template::TwoColumn {
            self.packages.insert("pdflscape");
            let s = self.out.split_off(if code { start } else { code_at.unwrap_or(start) });
            let _ = writeln!(self.out, "\\begin{{landscape}}\n{}\n\\end{{landscape}}\n", s.trim_end());
        }
        Ok(())
    }

    /// The base font size and size commands, and the text width upright and on a page
    /// turned sideways (both columns for two columns), in points.
    fn page(&self) -> (f64, &'static [(f64, &'static str)], f64, f64) {
        match self.template {
            Template::TwoColumn => (10.0, SIZES_10, (595.28 - 2.0 * 48.19 - 19.84) / 2.0, 595.28 - 2.0 * 48.19),
            _ => (11.0, SIZES_11, 595.28 - 2.0 * 65.2, 841.89 - 2.0 * 65.2),
        }
    }

    /// A verbatim environment; long lines in a smaller font.
    fn verbatim(&mut self, env: &str, text: &str) {
        let (base, sizes, width, _) = self.page();
        // the environments are \small, one step below the text
        let small = sizes[1].0;
        let size = tables::mono_size(text, small, width - 10.0);
        let opt = if size < small { format!("[fontsize={}]", size_command(sizes, size)) } else { String::new() };
        let _ = base;
        let _ = writeln!(self.out, "\\begin{{{env}}}{opt}\n{}\n\\end{{{env}}}\n", verbatim(text));
    }

    /// A cell's text output: text in verbatim, the tables printed in it as tables; `caption`
    /// goes on the first table.
    fn output(&mut self, text: &str, mut caption: Option<(usize, String)>) {
        for p in tables::output_parts(text) {
            match p {
                tables::OutPart::Text(t) => self.verbatim("numeraoutput", &t),
                tables::OutPart::Table(t) => {
                    let head: Vec<String> = t.head.iter().map(|c| escape(c)).collect();
                    let rows: Vec<Vec<String>> = t.rows.iter().map(|r| r.iter().map(|c| escape(c)).collect()).collect();
                    let em = tables::column_em(&t.head, &t.rows);
                    self.table(&head, &rows, &em, &t.align(), caption.take(), true);
                }
            }
        }
    }

    /// The cells of a table from the text as LaTeX, and its columns' widths in em.
    fn md_cells(&self, head: &[Vec<Inline>], rows: &[Vec<Vec<Inline>>]) -> (Vec<String>, Vec<Vec<String>>, Vec<f64>) {
        let plain = |r: &[Vec<Inline>]| r.iter().map(|c| crate::plain_text(c)).collect::<Vec<_>>();
        let em = tables::column_em(&plain(head), &rows.iter().map(|r| plain(r)).collect::<Vec<_>>());
        let h = head.iter().map(|c| self.inlines(c)).collect();
        let r = rows.iter().map(|r| r.iter().map(|c| self.inlines(c)).collect()).collect();
        (h, r, em)
    }

    fn md_table(&mut self, head: &[Vec<Inline>], rows: &[Vec<Vec<Inline>>], align: &[char], caption: Option<(usize, String)>) {
        let (h, r, em) = self.md_cells(head, rows);
        self.table(&h, &r, &em, align, caption, false);
    }

    /// The column specification and heading row of a table.
    fn spec_and_head(head: &[String], cols: usize, align: &[char]) -> (String, String) {
        let spec: String = (0..cols).map(|k| align.get(k).copied().filter(|a| "lcr".contains(*a)).unwrap_or('l')).collect();
        let h: Vec<String> = (0..cols).map(|k| head.get(k).map_or(String::new(), |c| format!("\\textbf{{{c}}}"))).collect();
        (spec, if head.is_empty() { String::new() } else { format!("{} \\\\\n\\hline\n", h.join(" & ")) })
    }

    fn body_rows(rows: &[Vec<String>], cols: usize) -> String {
        let mut o = String::new();
        for r in rows {
            let cells: Vec<&str> = (0..cols).map(|k| r.get(k).map_or("", String::as_str)).collect();
            let _ = writeln!(o, "{} \\\\", cells.join(" & "));
        }
        o
    }

    /// A `tabular` (it does not break over pages) and the size command it is set in.
    fn tabular(&mut self, head: &[String], rows: &[Vec<String>], em: &[f64], align: &[char]) -> (String, &'static str) {
        let (base, sizes, width, _) = self.page();
        let f = tables::fit(em, 0.55, base, width, None);
        let cols = em.len().max(1);
        let (spec, h) = Self::spec_and_head(head, cols, align);
        (format!("\\begin{{tabular}}{{{spec}}}\n\\hline\n{h}{}\\hline\n\\end{{tabular}}", Self::body_rows(rows, cols)), size_command(sizes, f.size))
    }

    /// A table: a `longtable` that breaks over pages with its heading repeated, set smaller
    /// when wide or on a landscape page when very wide; left-aligned for output. With two
    /// columns (where longtable cannot go) a `tabular`, across both columns when wide.
    /// `caption` is the table's number and its `\caption` (with label).
    fn table(&mut self, head: &[String], rows: &[Vec<String>], em: &[f64], align: &[char], caption: Option<(usize, String)>, left: bool) {
        let (base, sizes, width, turned) = self.page();
        let cols = em.len().max(1);
        let f = tables::fit(em, 0.55, base, width, Some(turned));
        let size = size_command(sizes, f.size);
        let (spec, h) = Self::spec_and_head(head, cols, align);
        let body = Self::body_rows(rows, cols);
        if self.template == Template::TwoColumn {
            let env = if f.turn { "table*" } else { "table" };
            let place = if f.turn { "t" } else { "H" };
            let cap = caption.map(|(n, c)| format!("\\setcounter{{table}}{{{}}}\n{c}\n", n - 1)).unwrap_or_default();
            let _ = writeln!(self.out, "\\begin{{{env}}}[{place}]\n\\centering\n{cap}{size}\n\\begin{{tabular}}{{{spec}}}\n\\hline\n{h}{body}\\hline\n\\end{{tabular}}\n\\end{{{env}}}\n");
            return;
        }
        self.packages.insert("longtable");
        self.turn |= f.turn;
        let pos = if left { "[l]" } else { "" };
        // our own number: the counter is set before the table, \caption must come first in its row
        let (counter, first) = match caption {
            Some((n, c)) => (format!("\\setcounter{{table}}{{{}}}\n", n - 1), format!("{c}\\\\\n\\hline\n{h}\\endfirsthead\n\\hline\n{h}\\endhead\n")),
            None => (String::new(), format!("\\hline\n{h}\\endhead\n")),
        };
        let _ = writeln!(self.out, "{counter}\\begingroup{size}\n\\begin{{longtable}}{pos}{{{spec}}}\n{first}\\hline\n\\endfoot\n{body}\\end{{longtable}}\n\\endgroup\n");
    }

    fn blocks(&mut self, blocks: &[Block]) -> Result<(), String> {
        for b in blocks {
            self.block(b)?;
        }
        Ok(())
    }

    fn block(&mut self, b: &Block) -> Result<(), String> {
        match b {
            Block::Heading(level, inl) => {
                let _ = writeln!(self.out, "\\{}{{{}}}\n", self.heading(*level), self.inlines(inl));
            }
            Block::Para(inl) => {
                let t = self.inlines(inl);
                if !t.trim().is_empty() {
                    let _ = writeln!(self.out, "{}\n", t.trim());
                }
            }
            Block::Math(src) if src.trim().is_empty() => {}
            Block::Math(src) => {
                let _ = writeln!(self.out, "\\[\n{}\n\\]\n", src.trim());
            }
            Block::Equation { tex, number, id } => {
                let l = id.as_ref().map(|id| format!("\\label{{{}}}", label(id))).unwrap_or_default();
                let _ = writeln!(self.out, "\\begin{{equation}}\n{}\n\\tag{{{number}}}{l}\n\\end{{equation}}\n", tex.trim());
            }
            Block::Code(c) | Block::Listing(c) => self.verbatim("numeracode", c),
            Block::Output(c) => self.output(c, None),
            Block::Error(c) => self.verbatim("numeraerror", c),
            Block::Figure(f) => self.figure(f)?,
            Block::List { ordered, start, items } => {
                let env = if *ordered { "enumerate" } else { "itemize" };
                let opt = if *ordered && *start != 1 { format!("[start={start}]") } else { String::new() };
                let _ = writeln!(self.out, "\\begin{{{env}}}{opt}");
                for it in items {
                    self.out.push_str("\\item ");
                    self.blocks(it)?;
                }
                let _ = writeln!(self.out, "\\end{{{env}}}\n");
            }
            Block::Quote(inner) => {
                self.out.push_str("\\begin{quote}\n");
                self.blocks(inner)?;
                self.out.push_str("\\end{quote}\n\n");
            }
            Block::Rule => self.out.push_str("\\par\\noindent\\rule{\\linewidth}{0.4pt}\\par\n\n"),
            Block::Captioned { caption: c, body } => {
                // our own number, as for figures; the caption above the table
                let mut cap = format!("\\caption{{{}}}", self.inlines(&c.text));
                if let Some(id) = &c.id {
                    let _ = write!(cap, "\\label{{{}}}", label(id));
                }
                let cap = (c.number, cap);
                let long = self.template != Template::TwoColumn;
                match &**body {
                    // a long table: the caption in its first heading, so that it can break over pages
                    Block::Table { head, rows, align } if long => self.md_table(head, rows, align, Some(cap)),
                    Block::Output(o) if long && tables::output_parts(o).iter().any(|p| matches!(p, tables::OutPart::Table(_))) => self.output(o, Some(cap)),
                    _ => {
                        let _ = writeln!(self.out, "\\begin{{table}}[H]\n\\centering\n\\setcounter{{table}}{{{}}}\n{}", cap.0 - 1, cap.1);
                        if let Block::Table { head, rows, align } = &**body {
                            let (h, r, em) = self.md_cells(head, rows);
                            let (t, size) = self.tabular(&h, &r, &em, align);
                            let _ = writeln!(self.out, "{size}\n{t}");
                        } else {
                            // a printed table: left-aligned text in the float
                            self.out.push_str("\\raggedright\n");
                            self.block(body)?;
                        }
                        self.out.push_str("\\end{table}\n\n");
                    }
                }
            }
            Block::Table { head, rows, align } => self.md_table(head, rows, align, None),
        }
        Ok(())
    }

    /// The reference list of a document with citations, in the order and form of its
    /// citation style, each entry a link target for its citations.
    fn references(&mut self, doc: &Document) {
        let Some(bibl) = doc.bib.as_ref().filter(|b| !b.cited.is_empty()) else { return };
        if self.citations == Citations::Biblatex {
            let _ = writeln!(self.out, "\\printbibliography[title={{{}}}]\n", escape(&bibl.title));
            return;
        }
        if self.citations == Citations::Bibtex {
            // natbib's heading is \refname (article) or \bibname (report)
            let name = if self.template == Template::Report { "bibname" } else { "refname" };
            let style = if bib::Numbering::new(bibl, &bibl.cited).is_author_year() { "plainnat" } else { "unsrtnat" };
            let _ = writeln!(self.out, "\\renewcommand{{\\{name}}}{{{}}}\n\\bibliographystyle{{{style}}}\n\\bibliography{{{}}}\n", escape(&bibl.title), self.stem);
            return;
        }
        let mut numbering = bib::Numbering::new(bibl, &bibl.cited);
        numbering.order = bibl.cited.clone();
        let heading = if self.template == Template::Report { "chapter*" } else { "section" };
        let _ = writeln!(self.out, "\\{heading}{{{}}}\n", escape(&bibl.title));
        for key in numbering.reference_order(bibl) {
            let Some((before, runs)) = numbering.reference(&key, bibl) else { continue };
            let mut line = escape(before.trim_end());
            if !line.is_empty() {
                line.push(' ');
            }
            for r in runs {
                match r {
                    bib::Run::Plain(t) => line.push_str(&escape(&t)),
                    bib::Run::Italic(t) => {
                        let _ = write!(line, "\\emph{{{}}}", escape(&t));
                    }
                    bib::Run::Link(u) if crate::safe_url(&u).is_some() => {
                        let _ = write!(line, "\\url{{{}}}", url(&u));
                    }
                    bib::Run::Link(u) => line.push_str(&escape(&u)),
                }
            }
            let _ = writeln!(self.out, "\\par\\noindent\\hangindent=2em\\hypertarget{{{}}}{{}}{}\n", anchor(&key), line.trim());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pdf::tests::{paper, xref_doc};

    fn tex_of(doc: &Document) -> (String, Vec<(String, Vec<u8>)>) {
        tex_with(doc, LatexOptions::default())
    }

    fn tex_with(doc: &Document, opts: LatexOptions) -> (String, Vec<(String, Vec<u8>)>) {
        let mut files = to_latex_with(doc, "paper", opts).unwrap();
        let tex = String::from_utf8(files.remove(0).1).unwrap();
        (tex, files)
    }

    #[test]
    fn escapes_text_and_keeps_math() {
        assert_eq!(escape("50% of $5 & a_b {x} ~ ^ \\ <>"), r"50\% of \$5 \& a\_b \{x\} \textasciitilde{} \textasciicircum{} \textbackslash{} \textless{}\textgreater{}");
        let doc = Document {
            title: "T".into(),
            blocks: vec![
                Block::Heading(1, vec![Inline::Text("Intro #1".into())]),
                Block::Para(vec![Inline::Text("cost 5 Ω, ".into()), Inline::Math("x^2".into()), Inline::Code("a{1}".into())]),
                Block::Math("\\frac{a}{b}".into()),
                Block::Output("T = 2×1 table\n    v (km/h)\n    ────────\n   50\n\\end{numeraoutput}".into()),
            ],
            ..Default::default()
        };
        let (tex, _) = tex_of(&doc);
        assert!(tex.contains("\\section{Intro \\#1}") && tex.contains("\\setcounter{secnumdepth}{0}"), "{tex}");
        assert!(tex.contains("cost 5 Ω, $x^2$\\texttt{a\\{1\\}}"), "{tex}");
        assert!(tex.contains("\\[\n\\frac{a}{b}\n\\]"), "{tex}");
        assert!(tex.contains("\\begin{numeraoutput}\nT = 2×1 table\n    v (km/h)\n    ────────\n   50\n\\end {numeraoutput}\n\\end{numeraoutput}"), "{tex}");
        // only the characters the document uses are declared
        assert!(tex.contains("\\newunicodechar{Ω}{\\ensuremath{\\Omega}}") && tex.contains("\\newunicodechar{─}{-}") && tex.contains("\\newunicodechar{×}"), "{tex}");
        assert!(!tex.contains("\\newunicodechar{α}"), "{tex}");
        assert!(tex.starts_with("% Exported from Numera") && tex.contains("\\documentclass[11pt,a4paper]{article}") && tex.trim_end().ends_with("\\end{document}"));
    }

    #[test]
    fn figures_tables_equations_and_references() {
        let doc = xref_doc();
        let (tex, files) = tex_of(&doc);
        assert!(tex.contains("\\hyperref[eq:newton]{Equation (1)}"), "{tex}");
        assert!(tex.contains("energy \\hyperref[eq:energy]{(2)}"), "{tex}");
        assert!(tex.contains("\\begin{equation}\nF = m a\n\\tag{1}\\label{eq:newton}\n\\end{equation}"), "{tex}");
        assert!(tex.contains("\\tag{3}\\label{eq:law}"), "{tex}");
        assert!(tex.contains("\\setcounter{figure}{0}\n\\caption{Step response of $G$}\n\\label{fig:step}"), "{tex}");
        assert!(tex.contains("\\setcounter{figure}{1}\n\\caption{A Bode plot}\n\\end{figure}"), "{tex}");
        assert!(tex.contains("\\textcolor[HTML]{B00020}{@"), "an unknown label is red: {tex}");
        assert!(tex.contains("Gains in \\hyperref[tbl:gains]{Table 2} and \\hyperref[tbl:out]{1}"), "{tex}");
        // a table from the text breaks over pages, the caption in its first heading
        assert!(tex.contains("\\setcounter{table}{1}\n\\begingroup\n\\begin{longtable}{ll}\n\\caption{Controller \\emph{gains}}\\label{tbl:gains}\\\\\n\\hline\n\\textbf{K} & \\textbf{Ti} \\\\\n\\hline\n\\endfirsthead"), "{tex}");
        assert!(tex.contains("\\usepackage{longtable}") && !tex.contains("pdflscape"), "{tex}");
        assert!(tex.contains("\\setcounter{table}{0}\n\\caption{The table as printed}\\label{tbl:out}\n\\raggedright\n\\begin{numeraoutput}\nt ="), "{tex}");
        assert!(tex.contains("\\caption{Measured}\\label{tbl:last}"), "{tex}");
        assert!(tex.contains("\\begin{numeracode}\nstep(G)\n\\end{numeracode}"), "code without the %| lines: {tex}");
        // the plots become PDF files next to the .tex
        assert_eq!(files.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), ["paper-fig1.pdf", "paper-fig2.pdf", "paper-fig3.pdf"]);
        assert!(files.iter().all(|(_, d)| d.starts_with(b"%PDF")));
        assert!(tex.contains("\\includegraphics[width=0.42\\linewidth,alt={Step response of G}]{paper-fig1.pdf}"), "{tex}");
        compile_if_possible(&tex, &files, "xref");
    }

    #[test]
    fn templates_citations_and_the_reference_list() {
        for t in [Template::Article, Template::Report, Template::TwoColumn] {
            let doc = paper(Some(t));
            let (tex, files) = tex_with(&doc, LatexOptions { citations: Citations::Text });
            assert!(!tex.contains("natbib") && !files.iter().any(|(n, _)| n.ends_with(".bib")));
            assert!(tex.contains("{\\LARGE\\bfseries Damping of a $2$-mass system\\par}"), "{t:?}: {tex}");
            assert!(tex.contains("Ada Lovelace\\quad Charles Babbage"), "{tex}");
            assert!(tex.contains("\\textbf{Abstract.} We study the step response $y(t)$"), "{tex}");
            assert!(tex.contains("pdftitle={Damping of a 2-mass system},pdfauthor={Ada Lovelace, Charles Babbage},pdflang={en}"), "{tex}");
            // citations as the style writes them, linked to the reference list
            assert!(tex.contains("\\hyperlink{ref-kalman1960}{R. E. Kalman [1]}"), "{tex}");
            assert!(tex.contains("\\hyperlink{ref-astrom2008}{[2, ch. 5], [3]}"), "{tex}");
            assert!(tex.contains("\\hypertarget{ref-doe-2020}{}[3] J. Doe and J. Roe"), "{tex}");
            match t {
                Template::Report => assert!(tex.contains("\\documentclass[11pt,a4paper]{report}") && tex.contains("\\chapter{Introduction}") && tex.contains("\\section{Model}") && tex.contains("\\chapter*{References}")),
                Template::TwoColumn => assert!(tex.contains("twocolumn]{article}") && tex.contains("\\twocolumn[{\\begin{center}") && tex.contains("\\section{Introduction}")),
                Template::Article => assert!(tex.contains("\\section{Introduction}") && tex.contains("\\subsection{Model}") && tex.contains("\\section{References}")),
            }
            compile_if_possible(&tex, &files, t.name());
        }
    }

    #[test]
    fn citations_with_bibtex() {
        for t in [Template::Article, Template::Report] {
            let doc = paper(Some(t));
            let (tex, files) = tex_of(&doc);
            // natbib commands, one per citation with a locator
            assert!(tex.contains("\\usepackage[numbers,square]{natbib}\n"), "{tex}");
            assert!(tex.find("{natbib}").unwrap() < tex.find("{hyperref}").unwrap(), "natbib before hyperref");
            assert!(tex.contains("\\citet{kalman1960}"), "{tex}");
            assert!(tex.contains("\\citep[ch.~5]{astrom2008}, \\citep{doe:2020}"), "{tex}");
            assert!(!tex.contains("\\hypertarget{ref-"), "no typeset reference list: {tex}");
            // the reference list from BibTeX, in order of first citation, under the document's heading
            let refname = if t == Template::Report { "bibname" } else { "refname" };
            assert!(tex.contains(&format!("\\renewcommand{{\\{refname}}}{{References}}\n\\bibliographystyle{{unsrtnat}}\n\\bibliography{{paper}}\n")), "{tex}");
            // the .bib file is written beside the .tex, as the document has it
            let bib = files.iter().find(|(n, _)| n == "paper.bib").expect("paper.bib");
            assert_eq!(bib.1, doc.bib.as_ref().unwrap().source.as_bytes());
            compile_if_possible(&tex, &files, &format!("bibtex-{}", t.name()));
        }
        // an author-year style: (Author, year) with plainnat
        let mut doc = paper(None);
        doc.bib.as_mut().unwrap().style = Some("apa".into());
        let (tex, _) = tex_of(&doc);
        assert!(tex.contains("\\usepackage[round,authoryear]{natbib}") && tex.contains("\\bibliographystyle{plainnat}"), "{tex}");
        // several keys without locators share one command
        let cites = |keys: &[&str]| keys.iter().map(|k| bib::Citation { key: k.to_string(), supplement: None, prose: false }).collect::<Vec<_>>();
        assert_eq!(cite_commands(&cites(&["a", "b"]), false), "\\citep{a,b}");
        assert_eq!(cite_commands(&cites(&["a", "b"]), true), "\\parencite{a,b}");
        // a document without citations has no natbib and no .bib
        let (tex, files) = tex_of(&xref_doc());
        assert!(!tex.contains("natbib") && !files.iter().any(|(n, _)| n.ends_with(".bib")));
    }

    #[test]
    fn citations_with_biblatex() {
        let doc = paper(Some(Template::Article));
        let (tex, files) = tex_with(&doc, LatexOptions { citations: Citations::Biblatex });
        assert!(tex.contains("\\usepackage[backend=biber,style=numeric-comp,sorting=none]{biblatex}\n\\addbibresource{paper.bib}\n"), "{tex}");
        assert!(tex.find("{biblatex}").unwrap() < tex.find("{hyperref}").unwrap());
        assert!(tex.contains("\\textcite{kalman1960}") && tex.contains("\\parencite[ch.~5]{astrom2008}, \\parencite{doe:2020}"), "{tex}");
        assert!(tex.contains("\\printbibliography[title={References}]"), "{tex}");
        assert!(!tex.contains("natbib") && !tex.contains("\\bibliography{"), "{tex}");
        assert!(tex.starts_with("% Exported from Numera") && tex.contains("biber, then pdflatex"));
        assert!(files.iter().any(|(n, _)| n == "paper.bib"));
        compile_if_possible(&tex, &files, "biblatex");
        let mut apa = paper(None);
        apa.bib.as_mut().unwrap().style = Some("apa".into());
        let (tex, _) = tex_with(&apa, LatexOptions { citations: Citations::Biblatex });
        assert!(tex.contains("style=authoryear]{biblatex}"), "{tex}");
        assert_eq!(Citations::parse("Biber"), Some(Citations::Biblatex));
        assert_eq!(Citations::parse("none"), Some(Citations::Text));
        assert_eq!(Citations::parse("cite"), None);
    }

    #[test]
    fn a_zip_for_overleaf() {
        let zip = to_latex_zip(&xref_doc(), "xref").unwrap();
        let mut z = zip::ZipArchive::new(std::io::Cursor::new(zip)).unwrap();
        let names: Vec<String> = (0..z.len()).map(|i| z.by_index(i).unwrap().name().unwrap().to_string()).collect();
        assert_eq!(names, ["xref.tex", "xref-fig1.pdf", "xref-fig2.pdf", "xref-fig3.pdf"]);
        assert_eq!(file_stem("Damping: a $2$-mass system!"), "Damping-a-2-mass-system");
        assert_eq!(file_stem("  "), "notebook");
    }

    /// Compile with lualatex or pdflatex when one is installed (twice, for the references);
    /// skipped otherwise. NUMERA_DOC_OUT keeps the PDFs.
    fn compile_if_possible(tex: &str, files: &[(String, Vec<u8>)], name: &str) {
        let engines: Vec<&str> = ["pdflatex", "lualatex"].into_iter().filter(|e| std::process::Command::new(e).arg("--version").output().is_ok_and(|o| o.status.success())).collect();
        if engines.is_empty() {
            eprintln!("no TeX engine installed: the LaTeX export of {name} was not compiled");
            return;
        }
        for engine in engines {
            let dir = std::env::temp_dir().join(format!("numera-latex-{name}-{engine}-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("paper.tex"), tex).unwrap();
            for (n, d) in files {
                std::fs::write(dir.join(n), d).unwrap();
            }
            let run = || {
                let out = std::process::Command::new(engine).args(["-interaction=nonstopmode", "-halt-on-error", "paper.tex"]).current_dir(&dir).output().unwrap();
                assert!(out.status.success(), "{engine} failed on {name}:\n{}", String::from_utf8_lossy(&out.stdout));
            };
            run();
            // with a .bib file: bibtex or biber, then twice more for the citations
            let tool = if tex.contains("\\bibliography{") { Some("bibtex") } else if tex.contains("\\addbibresource{") { Some("biber") } else { None };
            if let Some(tool) = tool {
                match std::process::Command::new(tool).arg("paper").current_dir(&dir).output() {
                    Ok(out) => assert!(out.status.success(), "{tool} failed on {name}:\n{}", String::from_utf8_lossy(&out.stdout)),
                    Err(_) => eprintln!("{tool} is not installed: the citations of {name} were not resolved"),
                }
                run();
            }
            run();
            let pdf = std::fs::read(dir.join("paper.pdf")).unwrap();
            assert!(pdf.starts_with(b"%PDF"));
            if let Some(o) = std::env::var_os("NUMERA_DOC_OUT") {
                std::fs::write(std::path::Path::new(&o).join(format!("latex-{name}-{engine}.pdf")), &pdf).unwrap();
            }
            std::fs::remove_dir_all(&dir).ok();
        }
    }
}
