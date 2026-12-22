//! Figure and equation numbers, and references to them.
//!
//! A label names a figure or an equation:
//!
//! - a Markdown image: `![Step response](step.png){#fig:step}` (the alt text is the caption);
//! - display math: `$$E = mc^2$$ {#eq:energy}`;
//! - a code cell, with options in its first lines: `%| label: fig:step` and
//!   `%| caption: Step response`. The label and caption go to the cell's first figure; a
//!   `show()` formula labelled `eq:…` becomes a numbered equation. A caption alone also
//!   numbers the figure.
//!
//! In text, `@fig:step` becomes "Figure 1" and `@eq:energy` "Equation (1)"; `[-@eq:energy]`
//! gives the number alone, "(1)". Figures and equations are numbered separately, in document
//! order. [`Refs::scan`] finds the labels in a notebook's sources, so the app, the HTML export
//! and the PDF and ODT writers number them the same way.

use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Figure,
    Equation,
}

impl Kind {
    fn of(id: &str) -> Option<Kind> {
        match id.split_once(':')?.0 {
            "fig" => Some(Kind::Figure),
            "eq" => Some(Kind::Equation),
            _ => None,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Kind::Figure => "figure",
            Kind::Equation => "equation",
        }
    }
}

/// A numbered figure or equation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub kind: Kind,
    pub number: usize,
}

impl Target {
    /// How a reference shows it: "Figure 2", "Equation (3)".
    pub fn text(&self) -> String {
        match self.kind {
            Kind::Figure => format!("Figure {}", self.number),
            Kind::Equation => format!("Equation ({})", self.number),
        }
    }
    /// The number alone, as `[-@…]` and the equation's own tag show it: "2", "(3)".
    pub fn short(&self) -> String {
        match self.kind {
            Kind::Figure => self.number.to_string(),
            Kind::Equation => format!("({})", self.number),
        }
    }
}

/// The caption of a code cell's first figure, from its `%|` options.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeCaption {
    /// The part (cell) it belongs to, see [`Refs::scan`].
    pub part: usize,
    pub kind: Kind,
    pub number: usize,
    pub id: Option<String>,
    /// The caption text (may hold `$…$` math); empty when only a label was given.
    pub caption: String,
}

/// A part of a notebook, in order: a text cell (Markdown, where ```` ```numera ```` fences
/// count as code) or a code cell.
#[derive(Clone, Copy, Debug)]
pub enum Part<'a> {
    Markdown(&'a str),
    Code(&'a str),
}

/// Every label in a notebook with its number.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Refs {
    pub targets: HashMap<String, Target>,
    /// Captioned code cells and `numera` fences, in document order.
    pub code: Vec<CodeCaption>,
    /// Labels given twice, or not starting with `fig:` or `eq:`.
    pub problems: Vec<String>,
}

impl Refs {
    /// Number the labels in `parts`, in order.
    pub fn scan(parts: &[Part]) -> Refs {
        let mut r = Refs::default();
        let mut count = [0usize; 2];
        for (k, p) in parts.iter().enumerate() {
            match p {
                Part::Code(src) => r.code_cell(k, src, &mut count),
                Part::Markdown(md) => {
                    let events: Vec<Event> = Parser::new_ext(md, md_options()).collect();
                    let mut fence: Option<String> = None;
                    for (i, ev) in events.iter().enumerate() {
                        match ev {
                            Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(lang))) if is_numera(lang) => fence = Some(String::new()),
                            Event::Text(t) if fence.is_some() => fence.as_mut().unwrap().push_str(t),
                            Event::End(TagEnd::CodeBlock) => {
                                if let Some(src) = fence.take() {
                                    r.code_cell(k, &src, &mut count);
                                }
                            }
                            Event::End(TagEnd::Image) | Event::DisplayMath(_) => {
                                if let Some(Event::Text(t)) = events.get(i + 1) {
                                    if let Some((id, _)) = label_at(t.trim_start()) {
                                        let want = if matches!(ev, Event::DisplayMath(_)) { Kind::Equation } else { Kind::Figure };
                                        r.add(id, want, &mut count);
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
        r
    }

    fn code_cell(&mut self, part: usize, src: &str, count: &mut [usize; 2]) {
        let o = cell_options(src);
        if o.label.is_none() && o.caption.is_none() {
            return;
        }
        let kind = o.label.as_deref().and_then(Kind::of).unwrap_or(Kind::Figure);
        let number = match &o.label {
            Some(id) => self.add(id, kind, count),
            None => {
                count[kind as usize] += 1;
                count[kind as usize]
            }
        };
        self.code.push(CodeCaption { part, kind, number, id: o.label.filter(|id| Kind::of(id).is_some()), caption: o.caption.unwrap_or_default() });
    }

    fn add(&mut self, id: &str, want: Kind, count: &mut [usize; 2]) -> usize {
        let kind = match Kind::of(id) {
            Some(k) if k == want => k,
            _ => {
                let p = match want {
                    Kind::Figure => "fig",
                    Kind::Equation => "eq",
                };
                self.problems.push(format!("label {id}: a {} label starts with {p}:", want.name()));
                want
            }
        };
        count[kind as usize] += 1;
        let n = count[kind as usize];
        if self.targets.contains_key(id) {
            self.problems.push(format!("label {id} is used twice"));
        } else {
            self.targets.insert(id.to_string(), Target { kind, number: n });
        }
        n
    }

    pub fn get(&self, id: &str) -> Option<&Target> {
        self.targets.get(id)
    }

    /// The captions of the code cells and fences of one part, in order.
    pub fn code_of(&self, part: usize) -> Vec<CodeCaption> {
        self.code.iter().filter(|c| c.part == part).cloned().collect()
    }

    pub fn is_empty(&self) -> bool {
        self.targets.is_empty() && self.code.is_empty()
    }
}

fn md_options() -> Options {
    Options::ENABLE_MATH | Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH
}

fn is_numera(lang: &str) -> bool {
    matches!(lang.trim(), "numera" | "nm" | "{numera}")
}

/// A label `{#fig:id}` at the start of `s`: the id and the length taken.
pub fn label_at(s: &str) -> Option<(&str, usize)> {
    let rest = s.strip_prefix("{#")?;
    let end = rest.find('}')?;
    let id = rest[..end].trim();
    let (kind, name) = id.split_once(':')?;
    if kind.is_empty() || name.is_empty() || !id.chars().all(id_char) || !kind.chars().all(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    Some((id, end + 3))
}

fn id_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | ':' | '.')
}

/// A code cell's options: `%| key: value` (or `#| …`) lines at its top.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CellOptions {
    pub label: Option<String>,
    pub caption: Option<String>,
}

pub fn cell_options(src: &str) -> CellOptions {
    let mut o = CellOptions::default();
    for line in src.lines() {
        let Some(opt) = option_line(line) else { break };
        let Some((key, value)) = opt.split_once(':') else { continue };
        let value = value.trim().trim_matches('"').trim();
        match key.trim() {
            "label" if !value.is_empty() => o.label = Some(value.to_string()),
            "caption" | "fig-cap" | "eq-cap" => o.caption = Some(value.to_string()),
            _ => {}
        }
    }
    o
}

fn option_line(line: &str) -> Option<&str> {
    let t = line.trim_start();
    t.strip_prefix("%|").or_else(|| t.strip_prefix("#|"))
}

/// A code cell without its option lines, as exports print it.
pub fn strip_options(src: &str) -> String {
    let mut lines = src.lines().peekable();
    let mut skipped = false;
    while lines.peek().is_some_and(|l| option_line(l).is_some()) {
        lines.next();
        skipped = true;
    }
    if !skipped {
        return src.to_string();
    }
    lines.collect::<Vec<_>>().join("\n")
}

/// Text split into plain text and references.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Piece {
    Text(String),
    /// A reference: the label, whether only the number is wanted (`[-@…]`), and the target
    /// (`None` when no figure or equation has that label).
    Ref { id: String, short: bool, target: Option<Target> },
}

impl Piece {
    /// The text a reference shows: "Figure 2", "(3)", or `@fig:x??` when unknown.
    pub fn shown(&self) -> String {
        match self {
            Piece::Text(t) => t.clone(),
            Piece::Ref { target: Some(t), short: true, .. } => t.short(),
            Piece::Ref { target: Some(t), .. } => t.text(),
            Piece::Ref { id, .. } => format!("@{id}??"),
        }
    }
}

/// Find `@fig:…`, `@eq:…`, `[@…]` and `[-@…]` in `text`. `None` when there are none.
pub fn split_refs(text: &str, refs: &Refs) -> Option<Vec<Piece>> {
    if !text.contains("@fig:") && !text.contains("@eq:") {
        return None;
    }
    let mut out = Vec::new();
    let mut plain = String::new();
    let mut i = 0;
    let b = text.as_bytes();
    while i < text.len() {
        let rest = &text[i..];
        // [@fig:x] or [-@fig:x]
        if rest.starts_with('[') {
            let (short, at) = if rest.starts_with("[-@") { (true, 2) } else { (false, 1) };
            if let Some((id, len)) = ref_at(&rest[at..]) {
                if rest[at + len..].starts_with(']') {
                    flush(&mut plain, &mut out);
                    out.push(Piece::Ref { id: id.to_string(), short, target: refs.get(id).cloned() });
                    i += at + len + 1;
                    continue;
                }
            }
        }
        if rest.starts_with('@') && (i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_')) {
            if let Some((id, len)) = ref_at(rest) {
                flush(&mut plain, &mut out);
                out.push(Piece::Ref { id: id.to_string(), short: false, target: refs.get(id).cloned() });
                i += len;
                continue;
            }
        }
        let c = rest.chars().next().unwrap();
        plain.push(c);
        i += c.len_utf8();
    }
    flush(&mut plain, &mut out);
    Some(out)
}

fn flush(plain: &mut String, out: &mut Vec<Piece>) {
    if !plain.is_empty() {
        out.push(Piece::Text(std::mem::take(plain)));
    }
}

/// `@fig:id` at the start of `s`: the id and the length taken (a final `.` or `:` is not part
/// of the id).
fn ref_at(s: &str) -> Option<(&str, usize)> {
    let rest = s.strip_prefix('@')?;
    if !(rest.starts_with("fig:") || rest.starts_with("eq:")) {
        return None;
    }
    let mut end = rest.find(|c: char| !id_char(c)).unwrap_or(rest.len());
    while end > 0 && matches!(rest.as_bytes()[end - 1], b'.' | b':') {
        end -= 1;
    }
    let id = &rest[..end];
    if id.ends_with(':') || !id.contains(':') || id.split_once(':').unwrap().1.is_empty() {
        return None;
    }
    Some((id, end + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_are_numbered_in_order() {
        let md = "Text.\n\n![Step](a.png){#fig:step}\n\n$$E = mc^2$$ {#eq:energy}\n\n$$x$$\n\n```numera\n%| label: eq:law\nshow('F = ma')\n```\n";
        let code = "%| caption: Bode plot of $G$\nbode(G)";
        let r = Refs::scan(&[Part::Markdown(md), Part::Code(code), Part::Markdown("![](b.png){#fig:b}"), Part::Code("%| label: fig:c\nplot(1)")]);
        assert_eq!(r.get("fig:step"), Some(&Target { kind: Kind::Figure, number: 1 }));
        assert_eq!(r.get("eq:energy"), Some(&Target { kind: Kind::Equation, number: 1 }));
        assert_eq!(r.get("eq:law"), Some(&Target { kind: Kind::Equation, number: 2 }));
        assert_eq!(r.get("fig:b").unwrap().number, 3);
        assert_eq!(r.get("fig:c").unwrap().number, 4);
        assert_eq!(r.code.len(), 3);
        assert_eq!(r.code_of(1), vec![CodeCaption { part: 1, kind: Kind::Figure, number: 2, id: None, caption: "Bode plot of $G$".into() }]);
        assert!(r.problems.is_empty());
        let r = Refs::scan(&[Part::Markdown("![](a.png){#eq:x}\n\n![](b.png){#fig:y}\n\n![](c.png){#fig:y}")]);
        assert_eq!(r.problems.len(), 2, "{:?}", r.problems);
    }

    #[test]
    fn references_in_text() {
        let r = Refs::scan(&[Part::Markdown("![](a.png){#fig:a}\n\n$$y$$ {#eq:b}")]);
        let shown = |t: &str| split_refs(t, &r).unwrap().iter().map(Piece::shown).collect::<String>();
        assert_eq!(shown("See @fig:a. Then [-@eq:b] and [@eq:b]; mail me@fig:a"), "See Figure 1. Then (1) and Equation (1); mail me@fig:a");
        assert_eq!(shown("@fig:nope, @eq:b:"), "@fig:nope??, Equation (1):");
        assert_eq!(split_refs("no refs @x", &r), None);
    }

    #[test]
    fn cell_options_and_stripping() {
        let src = "%| label: fig:step\n%| caption: \"Step response\"\nstep(G)\n%| not an option";
        assert_eq!(cell_options(src), CellOptions { label: Some("fig:step".into()), caption: Some("Step response".into()) });
        assert_eq!(strip_options(src), "step(G)\n%| not an option");
        assert_eq!(strip_options("x = 1\n"), "x = 1\n");
        assert_eq!(label_at("{#fig:a-1} rest"), Some(("fig:a-1", 10)));
        assert_eq!(label_at("{#nolabel}"), None);
    }
}
