//! Front matter: a block of `key: value` lines between `---` lines at the very start of a
//! notebook, as in Pandoc and Jupyter Book. It gives the export a title block and chooses the
//! page layout and the bibliography:
//!
//! ```text
//! ---
//! title: Step response of a mass-spring-damper
//! author: [Ada Lovelace, Charles Babbage]
//! date: 22 December 2026
//! abstract: |
//!   We compute the step response and compare it with measurements.
//! template: two-column        # article (default), report or two-column
//! bibliography: refs.bib
//! citation-style: ieee        # any style Typst knows, e.g. apa (ODT and HTML: numbered or author-year)
//! ---
//! ```
//!
//! Only this small part of YAML is read: plain or quoted values, lists as `[a, b]` or as
//! `- a` lines (also `- name: a`), and `|` or `>` blocks for long text. Other keys are ignored.

/// The page layout of an export.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Template {
    /// A title block above the text, one column (the default).
    #[default]
    Article,
    /// A title page, a table of contents and numbered sections.
    Report,
    /// A title block across the page, then the text in two columns.
    TwoColumn,
}

impl Template {
    pub fn parse(s: &str) -> Option<Template> {
        match s.trim().to_ascii_lowercase().replace(['_', ' '], "-").as_str() {
            "article" | "default" | "" => Some(Template::Article),
            "report" | "title-page" => Some(Template::Report),
            "two-column" | "twocolumn" | "2-column" | "two-columns" | "columns" => Some(Template::TwoColumn),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Template::Article => "article",
            Template::Report => "report",
            Template::TwoColumn => "two-column",
        }
    }
}

/// What the front matter says.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Meta {
    pub title: Option<String>,
    pub subtitle: Option<String>,
    pub authors: Vec<String>,
    pub date: Option<String>,
    pub abstract_text: Option<String>,
    pub template: Option<Template>,
    /// Path of a `.bib` file, relative to the notebook.
    pub bibliography: Option<String>,
    pub citation_style: Option<String>,
    /// Heading of the reference list (default "References").
    pub references_title: Option<String>,
    /// The language of the text, a BCP 47 tag such as `en`, `en-GB` or `nl` (`lang:`).
    pub lang: Option<String>,
    /// Keys that were not understood, such as a misspelled template.
    pub problems: Vec<String>,
}

impl Meta {
    /// Whether there is anything for a title block.
    pub fn has_title_block(&self) -> bool {
        self.title.is_some() || !self.authors.is_empty() || self.date.is_some() || self.abstract_text.is_some()
    }
}

/// The front matter at the start of `md` and the Markdown after it. Without front matter the
/// result is `None` and all of `md`.
pub fn split(md: &str) -> (Option<Meta>, &str) {
    let body = md.trim_start_matches('\u{feff}');
    let Some(rest) = body.strip_prefix("---").filter(|r| r.starts_with('\n') || r.starts_with("\r\n")) else { return (None, md) };
    let rest = rest.trim_start_matches(['\r', '\n']);
    // the closing line: --- or ...
    let mut offset = 0;
    for line in rest.split_inclusive('\n') {
        let t = line.trim_end();
        if t == "---" || t == "..." {
            let yaml = &rest[..offset];
            if !looks_like_yaml(yaml) {
                return (None, md);
            }
            let after = &rest[offset + line.len()..];
            return (Some(parse(yaml)), after);
        }
        offset += line.len();
    }
    (None, md)
}

/// Every top-level line is `key: …` (so a text between two rules is not taken for front
/// matter), and there is at least one.
fn looks_like_yaml(yaml: &str) -> bool {
    let mut keys = 0;
    for line in yaml.lines() {
        if line.trim().is_empty() || line.trim_start().starts_with('#') || line.starts_with([' ', '\t']) {
            continue;
        }
        let Some((key, _)) = line.split_once(':') else { return false };
        if key.is_empty() || !key.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
            return false;
        }
        keys += 1;
    }
    keys > 0
}

/// Whether text starts with front matter (so the app can show it as a title block).
pub fn has_front_matter(md: &str) -> bool {
    split(md).0.is_some()
}

fn unquote(v: &str) -> String {
    let v = v.trim();
    // a comment after a plain value
    let v = if v.starts_with(['"', '\'']) { v } else { v.split(" #").next().unwrap_or(v).trim() };
    for q in ['"', '\''] {
        if v.len() >= 2 && v.starts_with(q) && v.ends_with(q) {
            let inner = &v[1..v.len() - 1];
            return if q == '"' { inner.replace("\\\"", "\"").replace("\\n", "\n") } else { inner.replace("''", "'") };
        }
    }
    v.to_string()
}

/// `[a, "b, c"]` as items.
fn flow_list(v: &str) -> Vec<String> {
    let inner = v.trim().trim_start_matches('[').trim_end_matches(']');
    let mut items = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    for c in inner.chars() {
        match (c, quote) {
            ('"' | '\'', None) => {
                quote = Some(c);
                cur.push(c);
            }
            (q, Some(open)) if q == open => {
                quote = None;
                cur.push(c);
            }
            (',', None) => items.push(unquote(&std::mem::take(&mut cur))),
            _ => cur.push(c),
        }
    }
    items.push(unquote(&cur));
    items.retain(|s| !s.is_empty());
    items
}

fn parse(yaml: &str) -> Meta {
    let lines: Vec<&str> = yaml.lines().collect();
    let mut meta = Meta::default();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        i += 1;
        if line.trim().is_empty() || line.trim_start().starts_with('#') || line.starts_with([' ', '\t']) {
            continue;
        }
        let Some((key, value)) = line.split_once(':') else { continue };
        let key = key.trim().to_ascii_lowercase();
        let value = value.trim();
        // the indented lines that belong to this key
        let mut block: Vec<&str> = Vec::new();
        while i < lines.len() && (lines[i].starts_with([' ', '\t']) || lines[i].trim().is_empty()) {
            block.push(lines[i]);
            i += 1;
        }
        while block.last().is_some_and(|l| l.trim().is_empty()) {
            block.pop();
        }
        let text = if value.starts_with('|') || value.starts_with('>') {
            let lines: Vec<&str> = block.iter().map(|l| l.trim()).collect();
            if value.starts_with('|') {
                lines.join("\n")
            } else {
                // folded: lines join with spaces, blank lines stay paragraph breaks
                lines.join("\n").split("\n\n").map(|p| p.split('\n').collect::<Vec<_>>().join(" ")).collect::<Vec<_>>().join("\n\n")
            }
        } else if value.is_empty() {
            block.iter().map(|l| l.trim()).collect::<Vec<_>>().join(" ")
        } else {
            unquote(value)
        };
        let list = || -> Vec<String> {
            if value.starts_with('[') {
                return flow_list(value);
            }
            if !value.is_empty() {
                // "A and B" or "A; B"
                let v = unquote(value);
                return v.split(" and ").flat_map(|s| s.split(';')).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
            }
            block
                .iter()
                .filter_map(|l| l.trim().strip_prefix('-'))
                .map(|item| {
                    let item = item.trim();
                    unquote(item.strip_prefix("name:").unwrap_or(item))
                })
                .filter(|s| !s.is_empty())
                .collect()
        };
        let some = |s: String| (!s.trim().is_empty()).then(|| s.trim().to_string());
        match key.as_str() {
            "title" => meta.title = some(text),
            "subtitle" => meta.subtitle = some(text),
            "author" | "authors" => meta.authors = list(),
            "date" => meta.date = some(text),
            "abstract" => meta.abstract_text = some(text),
            "template" | "layout" => match Template::parse(&text) {
                Some(t) => meta.template = Some(t),
                None => meta.problems.push(format!("unknown template `{text}`: use article, report or two-column")),
            },
            "bibliography" => meta.bibliography = some(text),
            "citation-style" | "csl" => meta.citation_style = some(text),
            "reference-section-title" | "references-title" => meta.references_title = some(text),
            "lang" | "language" => match language_tag(&text) {
                Some(l) => meta.lang = Some(l),
                None => meta.problems.push(format!("`{text}` is not a language tag: use one such as en, en-GB or de")),
            },
            _ => {}
        }
    }
    meta
}

/// A language tag as written in documents: a language of two or three letters, then
/// optional parts of letters and digits (`en`, `en-GB`, `pt-BR`, `zh-Hant`); `_` is read as `-`.
fn language_tag(s: &str) -> Option<String> {
    let s = s.trim().replace('_', "-");
    let mut parts = s.split('-');
    let lang = parts.next()?;
    if !(2..=3).contains(&lang.len()) || !lang.chars().all(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    let mut out = lang.to_ascii_lowercase();
    for (k, p) in parts.enumerate() {
        if p.is_empty() || p.len() > 8 || !p.chars().all(|c| c.is_ascii_alphanumeric()) {
            return None;
        }
        out.push('-');
        // a region in capitals (en-GB), a script in title case (zh-Hant)
        match p.len() {
            2 if k == 0 || p.chars().all(|c| c.is_ascii_alphabetic()) => out.push_str(&p.to_ascii_uppercase()),
            4 => {
                out.push_str(&p[..1].to_ascii_uppercase());
                out.push_str(&p[1..].to_ascii_lowercase());
            }
            _ => out.push_str(p),
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_front_matter() {
        let md = "---\ntitle: \"Damping: a study\"\nsubtitle: Part 1 # a comment\nauthor:\n  - name: Ada Lovelace\n  - Charles Babbage\ndate: 2026-12-22\nabstract: >\n  First line\n  continues.\n\n  Second paragraph.\ntemplate: Two column\nbibliography: refs.bib\ncsl: apa\nother: ignored\n---\n# Intro\n";
        let (meta, rest) = split(md);
        let m = meta.unwrap();
        assert_eq!(rest, "# Intro\n");
        assert_eq!(m.title.as_deref(), Some("Damping: a study"));
        assert_eq!(m.subtitle.as_deref(), Some("Part 1"));
        assert_eq!(m.authors, ["Ada Lovelace", "Charles Babbage"]);
        assert_eq!(m.date.as_deref(), Some("2026-12-22"));
        assert_eq!(m.abstract_text.as_deref(), Some("First line continues.\n\nSecond paragraph."));
        assert_eq!(m.template, Some(Template::TwoColumn));
        assert_eq!(m.bibliography.as_deref(), Some("refs.bib"));
        assert_eq!(m.citation_style.as_deref(), Some("apa"));
        assert!(m.problems.is_empty());
        for (tag, want) in [("en", Some("en")), ("en_gb", Some("en-GB")), ("zh-hant-tw", Some("zh-Hant-TW")), ("NL", Some("nl")), ("english", None), ("e1", None), ("en-", None)] {
            assert_eq!(language_tag(tag).as_deref(), want, "{tag}");
        }
        let (m, _) = split("---\nlang: de-AT\n---\n");
        assert_eq!(m.unwrap().lang.as_deref(), Some("de-AT"));
        let (m, _) = split("---\nlang: Deutsch\n---\n");
        assert_eq!(m.unwrap().problems.len(), 1);
    }

    #[test]
    fn lists_and_edge_cases() {
        let (m, _) = split("---\nauthor: [A. One, \"Two, Jr.\"]\ntemplate: poster\n---\n");
        let m = m.unwrap();
        assert_eq!(m.authors, ["A. One", "Two, Jr."]);
        assert_eq!(m.template, None);
        assert_eq!(m.problems.len(), 1);
        let (m, _) = split("---\nauthor: Ann and Bob\n...\ntext");
        assert_eq!(m.unwrap().authors, ["Ann", "Bob"]);
        // a rule in the middle, or an unclosed block, is not front matter
        for md in ["text\n---\na: b\n---\n", "---\ntitle: x\n", "----\n", "---\nSome text: with a colon, and more\n---\n", "---\n\n---\n"] {
            assert_eq!(split(md).0, None, "{md}");
            assert_eq!(split(md).1, md);
        }
    }
}
