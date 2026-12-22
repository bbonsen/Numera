//! Bibliographies: a BibTeX (`.bib`) file named in the notebook's front matter, citations
//! in text cells, and a reference list at the end of the export.
//!
//! Citations use Pandoc's syntax: `[@key]`, `[@key, p. 12]`, `[@a; @b]` in brackets, and
//! `@key` in running text ("as @smith2020 shows"). Only keys found in the bibliography count,
//! so an e-mail address or a stray `@` is left alone; an unknown key in brackets is shown as
//! written with a question mark.
//!
//! The PDF export hands the `.bib` file to Typst, which formats citations and the reference
//! list in a citation style (IEEE by default, or any style Typst knows, such as `apa`). The
//! ODT and HTML exports format them here, close to the PDF: numbered in order of first
//! citation, IEEE-like, for numbered styles; "(Kalman, 1960)" with an alphabetical, APA-like
//! reference list for author-year styles ([`is_author_year`]).

use std::collections::HashMap;

/// One entry of a `.bib` file.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Entry {
    pub kind: String,
    pub key: String,
    /// Field names in lower case, values with braces and simple LaTeX accents resolved.
    pub fields: HashMap<String, String>,
}

impl Entry {
    pub fn get(&self, field: &str) -> Option<&str> {
        self.fields.get(field).map(String::as_str).filter(|s| !s.is_empty())
    }
}

/// A bibliography: the `.bib` source (for Typst) and its parsed entries.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Bibliography {
    /// File name the PDF export gives the source, e.g. `refs.bib`.
    pub file_name: String,
    pub source: String,
    pub entries: Vec<Entry>,
    /// Citation style for the PDF (a Typst style name such as `ieee` or `apa`).
    pub style: Option<String>,
    /// Heading of the reference list.
    pub title: String,
    /// Keys cited in the document, in order of first citation (set by the document).
    pub cited: Vec<String>,
}

/// One citation: a key, an optional locator such as `p. 12`, and whether it is part of the
/// sentence (`@key`: "Smith [1]") rather than in brackets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Citation {
    pub key: String,
    pub supplement: Option<String>,
    pub prose: bool,
}

impl Bibliography {
    /// Parse BibTeX text. Entries that cannot be read are skipped.
    pub fn parse(file_name: &str, source: &str) -> Bibliography {
        Bibliography { file_name: file_name.to_string(), source: source.to_string(), entries: parse_bibtex(source), style: None, title: "References".into(), cited: Vec::new() }
    }

    pub fn entry(&self, key: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.key == key)
    }

    pub fn has(&self, key: &str) -> bool {
        self.entry(key).is_some()
    }
}

// ---------------------------------------------------------------- BibTeX

fn parse_bibtex(src: &str) -> Vec<Entry> {
    let c: Vec<char> = src.chars().collect();
    let mut strings: HashMap<String, String> = HashMap::new();
    let mut out = Vec::new();
    let mut i = 0;
    while i < c.len() {
        if c[i] != '@' {
            i += 1;
            continue;
        }
        i += 1;
        let start = i;
        while i < c.len() && c[i].is_alphanumeric() {
            i += 1;
        }
        let kind: String = c[start..i].iter().collect::<String>().to_lowercase();
        while i < c.len() && c[i].is_whitespace() {
            i += 1;
        }
        let Some(&open) = c.get(i) else { break };
        if open != '{' && open != '(' {
            continue;
        }
        let close = if open == '{' { '}' } else { ')' };
        i += 1;
        // the body up to the matching close
        let mut depth = 0;
        let body_start = i;
        while i < c.len() {
            match c[i] {
                '{' => depth += 1,
                '}' if depth > 0 => depth -= 1,
                ch if ch == close && depth == 0 => break,
                _ => {}
            }
            i += 1;
        }
        let body: String = c[body_start..i.min(c.len())].iter().collect();
        i += 1;
        match kind.as_str() {
            "comment" | "preamble" => {}
            "string" => {
                for (k, v) in fields(&body, &strings) {
                    strings.insert(k, v);
                }
            }
            _ => {
                let (key, rest) = body.split_once(',').unwrap_or((&body, ""));
                let key = key.trim().to_string();
                if key.is_empty() {
                    continue;
                }
                out.push(Entry { kind, key, fields: fields(rest, &strings).into_iter().collect() });
            }
        }
    }
    out
}

/// `name = {value} # "more", name2 = 2020` as (name, value) pairs.
fn fields(body: &str, strings: &HashMap<String, String>) -> Vec<(String, String)> {
    let c: Vec<char> = body.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    loop {
        while i < c.len() && (c[i].is_whitespace() || c[i] == ',') {
            i += 1;
        }
        let start = i;
        while i < c.len() && c[i] != '=' && c[i] != ',' {
            i += 1;
        }
        if i >= c.len() || c[i] != '=' {
            break;
        }
        let name = c[start..i].iter().collect::<String>().trim().to_lowercase();
        i += 1;
        let mut value = String::new();
        loop {
            while i < c.len() && c[i].is_whitespace() {
                i += 1;
            }
            match c.get(i) {
                Some('{') => {
                    let mut depth = 0;
                    let s = i + 1;
                    while i < c.len() {
                        match c[i] {
                            '{' => depth += 1,
                            '}' => {
                                depth -= 1;
                                if depth == 0 {
                                    break;
                                }
                            }
                            _ => {}
                        }
                        i += 1;
                    }
                    value.push_str(&c[s..i.min(c.len())].iter().collect::<String>());
                    i += 1;
                }
                Some('"') => {
                    let s = i + 1;
                    i += 1;
                    let mut depth = 0;
                    while i < c.len() && !(c[i] == '"' && depth == 0) {
                        match c[i] {
                            '{' => depth += 1,
                            '}' => depth -= 1,
                            _ => {}
                        }
                        i += 1;
                    }
                    value.push_str(&c[s..i.min(c.len())].iter().collect::<String>());
                    i += 1;
                }
                Some(_) => {
                    let s = i;
                    while i < c.len() && !c[i].is_whitespace() && c[i] != ',' && c[i] != '#' {
                        i += 1;
                    }
                    let word: String = c[s..i].iter().collect();
                    value.push_str(strings.get(&word.to_lowercase()).map_or(word.as_str(), String::as_str));
                }
                None => break,
            }
            while i < c.len() && c[i].is_whitespace() {
                i += 1;
            }
            if c.get(i) == Some(&'#') {
                i += 1;
                continue;
            }
            break;
        }
        if !name.is_empty() {
            out.push((name, clean(&value)));
        }
    }
    out
}

/// A BibTeX value as plain text: braces dropped, common accents and escapes resolved.
fn clean(v: &str) -> String {
    let mut s = v.split_whitespace().collect::<Vec<_>>().join(" ");
    for (from, to) in [("--", "–"), ("~", "\u{a0}"), ("\\&", "&"), ("\\%", "%"), ("\\_", "_"), ("\\$", "$"), ("\\#", "#")] {
        s = s.replace(from, to);
    }
    let accents: [(char, &[(char, char)]); 6] = [
        ('"', &[('a', 'ä'), ('o', 'ö'), ('u', 'ü'), ('e', 'ë'), ('i', 'ï'), ('A', 'Ä'), ('O', 'Ö'), ('U', 'Ü')]),
        ('\'', &[('a', 'á'), ('e', 'é'), ('i', 'í'), ('o', 'ó'), ('u', 'ú'), ('E', 'É'), ('c', 'ć'), ('n', 'ń'), ('s', 'ś')]),
        ('`', &[('a', 'à'), ('e', 'è'), ('i', 'ì'), ('o', 'ò'), ('u', 'ù')]),
        ('^', &[('a', 'â'), ('e', 'ê'), ('i', 'î'), ('o', 'ô'), ('u', 'û')]),
        ('~', &[('n', 'ñ'), ('a', 'ã'), ('o', 'õ'), ('N', 'Ñ')]),
        ('c', &[('c', 'ç'), ('C', 'Ç')]),
    ];
    let c: Vec<char> = s.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < c.len() {
        if c[i] == '\\' && i + 1 < c.len() {
            if let Some((_, table)) = accents.iter().find(|(a, _)| *a == c[i + 1]) {
                // \"o, \"{o}, {\"o}, \c{c}
                let mut j = i + 2;
                while j < c.len() && (c[j] == '{' || c[j] == ' ') {
                    j += 1;
                }
                if let Some(&(_, to)) = c.get(j).and_then(|l| table.iter().find(|(f, _)| f == l)) {
                    out.push(to);
                    i = j + 1;
                    while i < c.len() && c[i] == '}' {
                        i += 1;
                    }
                    continue;
                }
            }
            match c[i + 1..].iter().take_while(|x| x.is_ascii_alphabetic()).collect::<String>().as_str() {
                "ss" => out.push('ß'),
                "o" => out.push('ø'),
                "O" => out.push('Ø'),
                "aa" => out.push('å'),
                "AA" => out.push('Å'),
                "ae" => out.push('æ'),
                "AE" => out.push('Æ'),
                "oe" => out.push('œ'),
                "l" => out.push('ł'),
                _ => {
                    // another command: keep its argument, drop the command
                    i += 1;
                    while i < c.len() && c[i].is_ascii_alphabetic() {
                        i += 1;
                    }
                    continue;
                }
            }
            i += 1;
            while i < c.len() && c[i].is_ascii_alphabetic() {
                i += 1;
            }
            continue;
        }
        if c[i] != '{' && c[i] != '}' {
            out.push(c[i]);
        }
        i += 1;
    }
    out.trim().to_string()
}

// ---------------------------------------------------------------- citations in text

/// A citation key: letters, digits and `_-:./+` (as BibTeX allows), not ending in punctuation.
fn key_at(c: &[char], i: usize) -> usize {
    let mut j = i;
    while j < c.len() && (c[j].is_alphanumeric() || "_-:./+".contains(c[j])) {
        j += 1;
    }
    while j > i && ".:-/+".contains(c[j - 1]) {
        j -= 1;
    }
    j
}

/// A piece of text: plain, or citations.
#[derive(Clone, Debug, PartialEq)]
pub enum Part {
    Text(String),
    Cite(Vec<Citation>),
}

/// Split text into plain parts and citations whose keys `known` accepts. A bracketed
/// citation with an unknown key stays text, with `?` after the key.
pub fn split_citations(text: &str, known: &dyn Fn(&str) -> bool) -> Vec<Part> {
    let c: Vec<char> = text.chars().collect();
    let mut parts = Vec::new();
    let mut plain = String::new();
    let mut i = 0;
    while i < c.len() {
        // [@a, p. 4; @b]
        if c[i] == '[' && c.get(i + 1) == Some(&'@') {
            if let Some(close) = c[i..].iter().position(|&x| x == ']').map(|p| p + i) {
                let inner: String = c[i + 1..close].iter().collect();
                let mut cites = Vec::new();
                let mut ok = true;
                for item in inner.split(';') {
                    let item = item.trim();
                    let Some(rest) = item.strip_prefix('@') else {
                        ok = false;
                        break;
                    };
                    let rc: Vec<char> = rest.chars().collect();
                    let end = key_at(&rc, 0);
                    let key: String = rc[..end].iter().collect();
                    let sup = rc[end..].iter().collect::<String>();
                    let sup = sup.trim_start_matches(',').trim();
                    if key.is_empty() {
                        ok = false;
                        break;
                    }
                    cites.push(Citation { key, supplement: (!sup.is_empty()).then(|| sup.to_string()), prose: false });
                }
                if ok && !cites.is_empty() {
                    if cites.iter().all(|ct| known(&ct.key)) {
                        if !plain.is_empty() {
                            parts.push(Part::Text(std::mem::take(&mut plain)));
                        }
                        parts.push(Part::Cite(cites));
                    } else {
                        let shown: Vec<String> = cites.iter().map(|ct| if known(&ct.key) { format!("@{}", ct.key) } else { format!("@{}?", ct.key) }).collect();
                        plain.push_str(&format!("[{}]", shown.join("; ")));
                    }
                    i = close + 1;
                    continue;
                }
            }
        }
        // @key in running text, not inside a word (so e-mail addresses stay)
        if c[i] == '@' && (i == 0 || !c[i - 1].is_alphanumeric()) {
            let end = key_at(&c, i + 1);
            let key: String = c[i + 1..end].iter().collect();
            if !key.is_empty() && known(&key) {
                if !plain.is_empty() {
                    parts.push(Part::Text(std::mem::take(&mut plain)));
                }
                parts.push(Part::Cite(vec![Citation { key, supplement: None, prose: true }]));
                i = end;
                continue;
            }
        }
        plain.push(c[i]);
        i += 1;
    }
    if !plain.is_empty() {
        parts.push(Part::Text(plain));
    }
    parts
}

// ---------------------------------------------------------------- formatting

/// Text with emphasis, for a formatted reference.
#[derive(Clone, Debug, PartialEq)]
pub enum Run {
    Plain(String),
    Italic(String),
    Link(String),
}

/// "A. B. Smith" from "Smith, Alice Beth" or "Alice Beth Smith".
fn short_name(name: &str) -> String {
    let name = name.trim();
    let (first, last) = match name.split_once(',') {
        Some((last, first)) => (first.trim().to_string(), last.trim().to_string()),
        None => {
            let words: Vec<&str> = name.split_whitespace().collect();
            match words.split_last() {
                Some((last, first)) => (first.join(" "), last.to_string()),
                None => return String::new(),
            }
        }
    };
    let initials: Vec<String> = first
        .split(|c: char| c.is_whitespace() || c == '-')
        .filter(|w| !w.is_empty())
        .map(|w| if w.ends_with('.') && w.chars().count() <= 3 { w.to_string() } else { format!("{}.", w.chars().next().unwrap()) })
        .collect();
    if initials.is_empty() { last } else { format!("{} {last}", initials.join(" ")) }
}

/// The authors (or editors) of an entry: "A. Smith, B. Jones, and C. Lee".
pub fn authors(e: &Entry) -> String {
    let Some(list) = e.get("author").or_else(|| e.get("editor")) else { return String::new() };
    let names: Vec<String> = list.split(" and ").map(short_name).filter(|n| !n.is_empty()).collect();
    match names.len() {
        0 => String::new(),
        1 => names[0].clone(),
        2 => format!("{} and {}", names[0], names[1]),
        n if n > 6 => format!("{} et al.", names[0]),
        n => format!("{}, and {}", names[..n - 1].join(", "), names[n - 1]),
    }
}

/// The surname of the first author (and the second, or "et al."): "Smith and Jones".
pub fn first_surname(e: &Entry) -> String {
    let list = e.get("author").or_else(|| e.get("editor")).unwrap_or("");
    let first = list.split(" and ").next().unwrap_or("").trim();
    let last = match first.split_once(',') {
        Some((l, _)) => l.trim().to_string(),
        None => first.split_whitespace().last().unwrap_or("").to_string(),
    };
    let n = list.split(" and ").filter(|s| !s.trim().is_empty()).count();
    match n {
        0 => e.get("title").unwrap_or(&e.key).to_string(),
        1 => last,
        2 => {
            let second = list.split(" and ").nth(1).unwrap_or("").trim();
            let l2 = second.split_once(',').map_or_else(|| second.split_whitespace().last().unwrap_or("").to_string(), |(l, _)| l.trim().to_string());
            format!("{last} and {l2}")
        }
        _ => format!("{last} et al."),
    }
}

/// An entry formatted IEEE-like: authors, "title," container, volume, number, pages, year.
pub fn format_entry(e: &Entry) -> Vec<Run> {
    let mut runs = Vec::new();
    let mut plain = String::new();
    let who = authors(e);
    if !who.is_empty() {
        plain.push_str(&who);
        plain.push_str(", ");
    }
    let title = e.get("title").unwrap_or("");
    let year = e.get("year").or_else(|| e.get("date").map(|d| d.get(..4).unwrap_or(d)));
    let flush = |plain: &mut String, runs: &mut Vec<Run>| {
        if !plain.is_empty() {
            runs.push(Run::Plain(std::mem::take(plain)));
        }
    };
    let mut tail: Vec<String> = Vec::new();
    match e.kind.as_str() {
        "book" | "manual" | "phdthesis" | "mastersthesis" | "techreport" | "report" | "thesis" => {
            flush(&mut plain, &mut runs);
            runs.push(Run::Italic(title.to_string()));
            plain.push_str(". ");
            match e.kind.as_str() {
                "phdthesis" => tail.push("Ph.D. dissertation".into()),
                "mastersthesis" => tail.push("Master's thesis".into()),
                "techreport" | "report" => tail.push(e.get("number").map_or("Tech. Rep.".into(), |n| format!("Tech. Rep. {n}"))),
                _ => {}
            }
            if let Some(ed) = e.get("edition") {
                tail.push(format!("{ed} ed."));
            }
            for f in ["school", "institution", "organization", "address", "publisher"] {
                if let Some(v) = e.get(f) {
                    tail.push(v.to_string());
                }
            }
        }
        _ => {
            if !title.is_empty() {
                plain.push_str(&format!("“{title},” "));
            }
            let container = e.get("journal").or_else(|| e.get("journaltitle")).or_else(|| e.get("booktitle"));
            if let Some(cn) = container {
                if e.kind == "inproceedings" || e.kind == "incollection" || e.kind == "conference" {
                    plain.push_str("in ");
                }
                flush(&mut plain, &mut runs);
                runs.push(Run::Italic(cn.to_string()));
                plain.push_str(", ");
            }
            if let Some(v) = e.get("volume") {
                tail.push(format!("vol. {v}"));
            }
            if let Some(n) = e.get("number").or_else(|| e.get("issue")) {
                tail.push(format!("no. {n}"));
            }
            if let Some(h) = e.get("howpublished").or_else(|| e.get("publisher")) {
                tail.push(h.to_string());
            }
            if let Some(p) = e.get("pages") {
                tail.push(if p.contains(['–', '-', ',']) { format!("pp. {p}") } else { format!("p. {p}") });
            }
        }
    }
    if let Some(y) = year {
        tail.push(y.to_string());
    }
    // drop a trailing ", " before the tail
    let joined = tail.join(", ");
    if joined.is_empty() {
        let t = plain.trim_end().trim_end_matches(',').to_string();
        plain = t;
    } else {
        plain.push_str(&joined);
    }
    if !plain.ends_with('.') {
        plain.push('.');
    }
    if let Some(doi) = e.get("doi") {
        plain.push_str(" doi: ");
        flush(&mut plain, &mut runs);
        runs.push(Run::Link(if doi.starts_with("http") { doi.to_string() } else { format!("https://doi.org/{doi}") }));
    } else if let Some(url) = e.get("url") {
        plain.push(' ');
        flush(&mut plain, &mut runs);
        runs.push(Run::Link(url.to_string()));
    }
    flush(&mut plain, &mut runs);
    runs
}

/// Whether a Typst citation style cites by author and year (`apa`, `chicago-author-date`,
/// `harvard-cite-them-right`, …) rather than by number.
pub fn is_author_year(style: Option<&str>) -> bool {
    let Some(s) = style else { return false };
    let s = s.trim().to_ascii_lowercase();
    let s = s.trim_end_matches(".csl");
    matches!(
        s,
        "apa" | "american-psychological-association" | "elsevier-harvard" | "american-sociological-association" | "american-anthropological-association" | "copernicus"
    ) || s.contains("author-date")
        || s.contains("harvard")
}

/// How a citation shows an entry in an author-year style.
#[derive(Clone, Debug, PartialEq, Eq)]
struct AuthorYear {
    /// "Åström & Murray", "Doe et al." (in brackets)
    names: String,
    /// "Åström and Murray" (in the sentence)
    prose: String,
    /// "2008", "2020a", "n.d."
    year: String,
}

/// Citations as text, and the order of the reference list: numbers for cited keys in order of
/// first citation, or authors and years in an author-year style.
#[derive(Clone, Debug, Default)]
pub struct Numbering {
    /// Keys in order of first citation.
    pub order: Vec<String>,
    /// Author-year labels by key; empty for a numbered style.
    author_year: HashMap<String, AuthorYear>,
}

impl Numbering {
    /// A numbering for `bib`'s style. For an author-year style, `cited` (every key the
    /// document cites) decides which entries of the same authors and year get 2020a, 2020b.
    pub fn new(bib: &Bibliography, cited: &[String]) -> Numbering {
        let mut n = Numbering::default();
        if !is_author_year(bib.style.as_deref()) {
            return n;
        }
        let mut labels: Vec<(String, AuthorYear, String)> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for key in cited {
            let Some(e) = bib.entry(key).filter(|_| seen.insert(key.clone())) else { continue };
            let surnames = surnames(e);
            let (names, prose) = match surnames.len() {
                0 => {
                    let t = e.get("title").unwrap_or(&e.key).to_string();
                    (t.clone(), t)
                }
                1 => (surnames[0].clone(), surnames[0].clone()),
                2 => (format!("{} & {}", surnames[0], surnames[1]), format!("{} and {}", surnames[0], surnames[1])),
                _ => (format!("{} et al.", surnames[0]), format!("{} et al.", surnames[0])),
            };
            let year = year_of(e).unwrap_or_else(|| "n.d.".into());
            labels.push((key.clone(), AuthorYear { names, prose, year }, e.get("title").unwrap_or("").to_lowercase()));
        }
        // the same authors and year: 2020a, 2020b, … in the order of their titles
        let mut groups: HashMap<(String, String), Vec<usize>> = HashMap::new();
        for (i, (_, l, _)) in labels.iter().enumerate() {
            groups.entry((l.names.clone(), l.year.clone())).or_default().push(i);
        }
        for mut idx in groups.into_values().filter(|g| g.len() > 1) {
            idx.sort_by(|&a, &b| labels[a].2.cmp(&labels[b].2));
            for (k, i) in idx.into_iter().enumerate() {
                labels[i].1.year.push((b'a' + (k as u8).min(25)) as char);
            }
        }
        n.author_year = labels.into_iter().map(|(k, l, _)| (k, l)).collect();
        n
    }

    /// Whether citations show authors and years.
    pub fn is_author_year(&self) -> bool {
        !self.author_year.is_empty()
    }

    /// The cited keys in the order of the reference list: as first cited, or for an
    /// author-year style by author, year and title.
    pub fn reference_order(&self, bib: &Bibliography) -> Vec<String> {
        let mut keys = self.order.clone();
        if self.is_author_year() {
            keys.sort_by_cached_key(|k| {
                let e = bib.entry(k);
                let who = e.map(|e| surnames(e).join(" ")).filter(|s| !s.is_empty()).unwrap_or_else(|| e.and_then(|e| e.get("title")).unwrap_or(k).to_string());
                let year = self.author_year.get(k).map(|l| l.year.clone()).unwrap_or_default();
                (fold(&who), year)
            });
        }
        keys
    }

    /// An entry as the reference list shows it, with the text before it: `[n] ` in a
    /// numbered style, nothing in an author-year style.
    pub fn reference(&self, key: &str, bib: &Bibliography) -> Option<(String, Vec<Run>)> {
        let e = bib.entry(key)?;
        if self.is_author_year() {
            let year = self.author_year.get(key).map(|l| l.year.clone()).or_else(|| year_of(e)).unwrap_or_else(|| "n.d.".into());
            return Some((String::new(), format_entry_author_year(e, &year)));
        }
        let n = self.order.iter().position(|k| k == key)? + 1;
        Some((format!("[{n}] "), format_entry(e)))
    }

    pub fn number(&mut self, key: &str) -> usize {
        match self.order.iter().position(|k| k == key) {
            Some(i) => i + 1,
            None => {
                self.order.push(key.to_string());
                self.order.len()
            }
        }
    }

    /// The citation as text: `[1]`, `[1, p. 4]`, `[1], [3]`, or `Smith [1]` in prose; in an
    /// author-year style `(Smith, 2020, p. 4)`, `(Smith, 2020; Lee & Park, 2019)` or
    /// `Smith (2020)` in prose.
    pub fn text(&mut self, cites: &[Citation], bib: &Bibliography) -> String {
        if self.is_author_year() {
            return self.author_year_text(cites, bib);
        }
        let items: Vec<String> = cites
            .iter()
            .map(|ct| {
                let n = self.number(&ct.key);
                let label = match &ct.supplement {
                    Some(s) => format!("[{n}, {s}]"),
                    None => format!("[{n}]"),
                };
                if ct.prose {
                    // as Typst's numbered styles write it: "R. E. Kalman [1]"
                    let who = bib.entry(&ct.key).map(|e| if authors(e).is_empty() { first_surname(e) } else { authors(e) }).unwrap_or_default();
                    format!("{who} {label}")
                } else {
                    label
                }
            })
            .collect();
        items.join(", ")
    }

    fn author_year_text(&mut self, cites: &[Citation], bib: &Bibliography) -> String {
        let mut bracket = Vec::new();
        let mut prose = Vec::new();
        for ct in cites {
            self.number(&ct.key);
            let l = self.author_year.get(&ct.key).cloned().unwrap_or_else(|| {
                let e = bib.entry(&ct.key);
                let names = e.map(first_surname).unwrap_or_else(|| ct.key.clone());
                AuthorYear { prose: names.clone(), names, year: e.and_then(year_of).unwrap_or_else(|| "n.d.".into()) }
            });
            let sup = ct.supplement.as_ref().map(|s| format!(", {s}")).unwrap_or_default();
            if ct.prose {
                prose.push(format!("{} ({}{sup})", l.prose, l.year));
            } else {
                bracket.push(format!("{}, {}{sup}", l.names, l.year));
            }
        }
        let mut parts = prose;
        if !bracket.is_empty() {
            parts.push(format!("({})", bracket.join("; ")));
        }
        parts.join(", ")
    }
}

/// The year of an entry (its `year`, or the start of its `date`).
fn year_of(e: &Entry) -> Option<String> {
    e.get("year").or_else(|| e.get("date").map(|d| d.get(..4).unwrap_or(d))).map(str::to_string)
}

/// The surnames of the authors (or editors).
fn surnames(e: &Entry) -> Vec<String> {
    let list = e.get("author").or_else(|| e.get("editor")).unwrap_or("");
    list.split(" and ").map(str::trim).filter(|s| !s.is_empty()).map(|n| split_name(n).1).collect()
}

/// A name as (given names, surname): "Smith, Alice" or "Alice Smith".
fn split_name(name: &str) -> (String, String) {
    match name.split_once(',') {
        Some((last, first)) => (first.trim().to_string(), last.trim().to_string()),
        None => {
            let words: Vec<&str> = name.split_whitespace().collect();
            match words.split_last() {
                Some((last, first)) => (first.join(" "), last.to_string()),
                None => (String::new(), String::new()),
            }
        }
    }
}

/// Lower case without accents, for sorting names.
fn fold(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'à'..='å' | 'À'..='Å' => 'a',
            'è'..='ë' | 'È'..='Ë' => 'e',
            'ì'..='ï' | 'Ì'..='Ï' => 'i',
            'ò'..='ö' | 'ø' | 'Ò'..='Ö' | 'Ø' => 'o',
            'ù'..='ü' | 'Ù'..='Ü' => 'u',
            'ç' | 'Ç' => 'c',
            'ñ' | 'Ñ' => 'n',
            c => c.to_ascii_lowercase(),
        })
        .collect()
}

/// Initials of given names: "K. J." from "Karl Johan".
fn initials(first: &str) -> String {
    first
        .split(|c: char| c.is_whitespace() || c == '-')
        .filter(|w| !w.is_empty())
        .map(|w| if w.ends_with('.') && w.chars().count() <= 3 { w.to_string() } else { format!("{}.", w.chars().next().unwrap()) })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The authors as an APA-like reference list writes them: "Åström, K. J., & Murray, R. M.".
fn authors_apa(e: &Entry) -> String {
    let Some(list) = e.get("author").or_else(|| e.get("editor")) else { return String::new() };
    let names: Vec<String> = list
        .split(" and ")
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map(|n| {
            let (first, last) = split_name(n);
            let i = initials(&first);
            if i.is_empty() { last } else { format!("{last}, {i}") }
        })
        .collect();
    let mut s = match names.len() {
        0 => String::new(),
        1 => names[0].clone(),
        2 => format!("{}, & {}", names[0], names[1]),
        n if n > 20 => format!("{}, … {}", names[..19].join(", "), names[n - 1]),
        n => format!("{}, & {}", names[..n - 1].join(", "), names[n - 1]),
    };
    if e.get("author").is_none() && !s.is_empty() {
        s.push_str(if names.len() > 1 { " (Eds.)" } else { " (Ed.)" });
    }
    s
}

/// An entry formatted APA-like: "Authors (year). Title. *Journal*, *volume*(number), pages."
/// `year` is the citation label's year, so that 2020a matches the citations.
pub fn format_entry_author_year(e: &Entry, year: &str) -> Vec<Run> {
    let mut runs = Vec::new();
    let mut plain = String::new();
    let flush = |plain: &mut String, runs: &mut Vec<Run>| {
        if !plain.is_empty() {
            runs.push(Run::Plain(std::mem::take(plain)));
        }
    };
    let stop = |t: &str| if t.ends_with(['.', '?', '!']) { "" } else { "." };
    let title = e.get("title").unwrap_or("").to_string();
    let who = authors_apa(e);
    let container = e.get("journal").or_else(|| e.get("journaltitle")).or_else(|| e.get("booktitle"));
    let italic_title = container.is_none();
    let mut detail = String::new();
    match e.kind.as_str() {
        "phdthesis" | "mastersthesis" | "thesis" => {
            let what = if e.kind == "mastersthesis" { "Master's thesis" } else { "Doctoral dissertation" };
            detail = match e.get("school").or_else(|| e.get("institution")) {
                Some(s) => format!(" [{what}, {s}]"),
                None => format!(" [{what}]"),
            };
        }
        "techreport" | "report" => {
            if let Some(n) = e.get("number") {
                detail = format!(" (Report No. {n})");
            }
        }
        _ => {
            if let Some(ed) = e.get("edition") {
                detail = format!(" ({ed} ed.)");
            }
        }
    }
    let push_title = |plain: &mut String, runs: &mut Vec<Run>| {
        if italic_title {
            flush(plain, runs);
            runs.push(Run::Italic(title.clone()));
        } else {
            plain.push_str(&title);
        }
        plain.push_str(&detail);
        plain.push_str(if detail.is_empty() { stop(&title) } else { "." });
    };
    if who.is_empty() {
        // the title takes the authors' place
        push_title(&mut plain, &mut runs);
        plain.push_str(&format!(" ({year})."));
    } else {
        plain.push_str(&format!("{who} ({year})."));
        if !title.is_empty() {
            plain.push(' ');
            push_title(&mut plain, &mut runs);
        }
    }
    match (e.kind.as_str(), container) {
        ("inproceedings" | "incollection" | "conference" | "inbook", Some(cn)) => {
            plain.push_str(" In ");
            if let Some(ed) = e.get("editor").filter(|_| e.get("author").is_some()) {
                let eds: Vec<String> = ed.split(" and ").map(short_name).collect();
                plain.push_str(&format!("{} ({}), ", eds.join(", "), if eds.len() > 1 { "Eds." } else { "Ed." }));
            }
            flush(&mut plain, &mut runs);
            runs.push(Run::Italic(cn.to_string()));
            if let Some(p) = e.get("pages") {
                plain.push_str(&format!(" ({} {p})", if p.contains(['–', '-', ',']) { "pp." } else { "p." }));
            }
            plain.push('.');
            if let Some(p) = e.get("publisher") {
                plain.push_str(&format!(" {p}{}", stop(p)));
            }
        }
        (_, Some(cn)) => {
            plain.push(' ');
            flush(&mut plain, &mut runs);
            runs.push(Run::Italic(cn.to_string()));
            if let Some(v) = e.get("volume") {
                plain.push_str(", ");
                flush(&mut plain, &mut runs);
                runs.push(Run::Italic(v.to_string()));
            }
            if let Some(n) = e.get("number").or_else(|| e.get("issue")) {
                plain.push_str(&format!("({n})"));
            }
            if let Some(p) = e.get("pages") {
                plain.push_str(&format!(", {p}"));
            }
            plain.push('.');
        }
        _ => {
            let school = e.get("school");
            for f in ["howpublished", "institution", "organization", "publisher"] {
                if let Some(v) = e.get(f) {
                    if detail.contains(v) || school == Some(v) {
                        continue;
                    }
                    plain.push_str(&format!(" {v}{}", stop(v)));
                }
            }
        }
    }
    if let Some(doi) = e.get("doi") {
        plain.push(' ');
        flush(&mut plain, &mut runs);
        runs.push(Run::Link(if doi.starts_with("http") { doi.to_string() } else { format!("https://doi.org/{doi}") }));
    } else if let Some(url) = e.get("url") {
        plain.push(' ');
        flush(&mut plain, &mut runs);
        runs.push(Run::Link(url.to_string()));
    }
    flush(&mut plain, &mut runs);
    runs
}

#[cfg(test)]
mod tests {
    use super::*;

    const BIB: &str = r#"
@string{ieeetac = "IEEE Transactions on Automatic Control"}
@comment{ ignored }
@article{kalman1960,
  author  = {Kalman, Rudolf E.},
  title   = {A New Approach to Linear Filtering and Prediction Problems},
  journal = {Journal of Basic Engineering},
  volume  = 82, number = {1}, pages = {35--45}, year = 1960,
  doi = {10.1115/1.3662552}
}
@book{astrom2008,
  author = {{\AA}str{\"o}m, Karl Johan and Murray, Richard M.},
  title = {Feedback Systems: An Introduction for Scientists and Engineers},
  publisher = {Princeton University Press}, year = {2008}
}
@inproceedings{doe:2020,
  author = "Jane Doe and John Roe and Ann Poe",
  title = "On {PID} Tuning", booktitle = ieeetac # " Workshop", year = 2020
}
"#;

    #[test]
    fn reads_bibtex() {
        let b = Bibliography::parse("refs.bib", BIB);
        assert_eq!(b.entries.len(), 3);
        let k = b.entry("kalman1960").unwrap();
        assert_eq!(k.kind, "article");
        assert_eq!(k.get("pages"), Some("35–45"));
        assert_eq!(k.get("year"), Some("1960"));
        let a = b.entry("astrom2008").unwrap();
        assert_eq!(a.get("author"), Some("Åström, Karl Johan and Murray, Richard M."));
        assert_eq!(authors(a), "K. J. Åström and R. M. Murray");
        assert_eq!(first_surname(a), "Åström and Murray");
        let d = b.entry("doe:2020").unwrap();
        assert_eq!(d.get("title"), Some("On PID Tuning"));
        assert_eq!(authors(d), "J. Doe, J. Roe, and A. Poe");
        assert_eq!(first_surname(d), "Doe et al.");
    }

    #[test]
    fn formats_references() {
        let b = Bibliography::parse("refs.bib", BIB);
        let text = |k: &str| {
            format_entry(b.entry(k).unwrap())
                .iter()
                .map(|r| match r {
                    Run::Plain(s) => s.clone(),
                    Run::Italic(s) => format!("_{s}_"),
                    Run::Link(s) => format!("<{s}>"),
                })
                .collect::<String>()
        };
        assert_eq!(
            text("kalman1960"),
            "R. E. Kalman, “A New Approach to Linear Filtering and Prediction Problems,” _Journal of Basic Engineering_, vol. 82, no. 1, pp. 35–45, 1960. doi: <https://doi.org/10.1115/1.3662552>"
        );
        assert_eq!(text("astrom2008"), "K. J. Åström and R. M. Murray, _Feedback Systems: An Introduction for Scientists and Engineers_. Princeton University Press, 2008.");
    }

    #[test]
    fn finds_citations() {
        let known = |k: &str| ["kalman1960", "doe:2020"].contains(&k);
        let p = split_citations("see [@kalman1960, p. 36; @doe:2020] and @kalman1960. Mail me@example.com or [@nope].", &known);
        assert_eq!(p.len(), 5, "{p:?}");
        assert_eq!(
            p[1],
            Part::Cite(vec![
                Citation { key: "kalman1960".into(), supplement: Some("p. 36".into()), prose: false },
                Citation { key: "doe:2020".into(), supplement: None, prose: false }
            ])
        );
        assert_eq!(p[3], Part::Cite(vec![Citation { key: "kalman1960".into(), supplement: None, prose: true }]));
        assert_eq!(p[4], Part::Text(". Mail me@example.com or [@nope?].".into()));
        let b = Bibliography::parse("refs.bib", BIB);
        let mut n = Numbering::default();
        let Part::Cite(c) = &p[1] else { unreachable!() };
        assert_eq!(n.text(c, &b), "[1, p. 36], [2]");
        let Part::Cite(c) = &p[3] else { unreachable!() };
        assert_eq!(n.text(c, &b), "R. E. Kalman [1]");
    }
}
