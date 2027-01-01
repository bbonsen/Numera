//! Tables in exports. A table printed in a cell's output (a heading line, a rule of `─` and
//! aligned rows, as Numera prints tables) becomes a real table, so that it can break over
//! pages with its heading repeated; and a table too wide for the text is fitted: set in a
//! smaller font, or on a page turned sideways when even that is not enough.

/// A piece of a cell's text output.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum OutPart {
    Text(String),
    Table(OutTable),
}

impl OutTable {
    /// Each column's alignment, `l` or `r`.
    pub fn align(&self) -> Vec<char> {
        self.right.iter().map(|r| if *r { 'r' } else { 'l' }).collect()
    }
}

/// A table read from printed output.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct OutTable {
    pub head: Vec<String>,
    pub rows: Vec<Vec<String>>,
    /// Columns printed right-aligned (numbers, times).
    pub right: Vec<bool>,
}

fn is_rule(line: &str) -> bool {
    line.contains('─') && line.chars().all(|c| c == '─' || c == ' ')
}

/// The runs of `─` in a rule line, as char ranges.
fn spans(rule: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut start = None;
    for (i, c) in rule.chars().chain([' ']).enumerate() {
        match (c == '─', start) {
            (true, None) => start = Some(i),
            (false, Some(s)) => {
                out.push((s, i));
                start = None;
            }
            _ => {}
        }
    }
    out
}

/// A line split at the column spans, or `None` if some text lies outside them.
fn split_line(line: &str, spans: &[(usize, usize)]) -> Option<Vec<String>> {
    let chars: Vec<char> = line.chars().collect();
    for (i, c) in chars.iter().enumerate() {
        if *c != ' ' && !spans.iter().any(|&(a, b)| i >= a && i < b) {
            return None;
        }
    }
    Some(spans.iter().map(|&(a, b)| chars.get(a..b.min(chars.len())).unwrap_or(&[]).iter().collect::<String>()).collect())
}

/// A cell's text output split into text and the tables printed in it. Output without such a
/// table is one text part.
pub(crate) fn output_parts(text: &str) -> Vec<OutPart> {
    let lines: Vec<&str> = text.split('\n').collect();
    let mut parts = Vec::new();
    let mut from = 0;
    let mut r = 1;
    while r < lines.len() {
        let head_line = lines[r - 1];
        if !is_rule(lines[r]) || head_line.trim().is_empty() || is_rule(head_line) {
            r += 1;
            continue;
        }
        let sp = spans(lines[r]);
        let Some(head) = split_line(head_line, &sp) else {
            r += 1;
            continue;
        };
        let mut raw_rows = Vec::new();
        let mut end = r + 1;
        while end < lines.len() && !lines[end].trim().is_empty() {
            match split_line(lines[end], &sp) {
                Some(cells) => raw_rows.push(cells),
                None => break,
            }
            end += 1;
        }
        if raw_rows.is_empty() {
            r += 1;
            continue;
        }
        let before = lines[from..r - 1].join("\n");
        if !before.trim().is_empty() {
            parts.push(OutPart::Text(before.trim_end().to_string()));
        }
        // right-aligned: padded on the left somewhere and never on the right
        let right = (0..sp.len())
            .map(|k| {
                let left_pad = raw_rows.iter().any(|row| row[k].starts_with(' ') && !row[k].trim().is_empty());
                let width = sp[k].1 - sp[k].0;
                let right_pad = raw_rows.iter().any(|row| !row[k].trim().is_empty() && (row[k].ends_with(' ') || row[k].chars().count() < width));
                left_pad && !right_pad
            })
            .collect();
        let trim = |v: Vec<String>| v.into_iter().map(|c| c.trim().to_string()).collect::<Vec<_>>();
        parts.push(OutPart::Table(OutTable { head: trim(head), rows: raw_rows.into_iter().map(trim).collect(), right }));
        from = end;
        r = end + 1;
    }
    let rest = lines[from.min(lines.len())..].join("\n");
    if !rest.trim().is_empty() {
        // the blank line after a table is the table's
        parts.push(OutPart::Text(rest.trim_matches('\n').trim_end().to_string()));
    }
    parts
}

/// The width of a text in em, as set in a proportional serif font (an estimate: good enough
/// to choose a font size).
pub(crate) fn text_em(s: &str) -> f64 {
    s.chars()
        .map(|c| match c {
            '0'..='9' => 0.5,
            '.' | ',' | ':' | ';' | '\'' | '!' | '|' => 0.28,
            ' ' => 0.33,
            'i' | 'j' | 'l' | 't' | 'f' | 'r' | 'I' | '(' | ')' | '[' | ']' => 0.34,
            'm' | 'w' => 0.8,
            'M' | 'W' => 0.95,
            c if c.is_ascii_lowercase() => 0.5,
            c if c.is_ascii_uppercase() => 0.72,
            '-' | '−' | '+' | '=' | '<' | '>' | '×' => 0.6,
            c if c.len_utf8() >= 3 && !c.is_alphabetic() => 0.8,
            c if c.len_utf8() >= 3 => 1.0,
            _ => 0.6,
        })
        .sum()
}

/// The width each column needs, in em: its widest cell, or the widest word of its heading
/// (headings may wrap at spaces; they are bold).
pub(crate) fn column_em(head: &[String], rows: &[Vec<String>]) -> Vec<f64> {
    let cols = head.len().max(rows.iter().map(Vec::len).max().unwrap_or(0));
    (0..cols)
        .map(|k| {
            let h = head.get(k).map_or(0.0, |h| h.split_whitespace().map(text_em).fold(0.0, f64::max) * 1.1);
            rows.iter().filter_map(|r| r.get(k)).map(|c| text_em(c)).fold(h, f64::max)
        })
        .collect()
}

/// How a table is set: its font size in points, and whether it goes on a page turned
/// sideways.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Fit {
    pub size: f64,
    pub turn: bool,
}

/// The smallest font a table is set in before its page is turned.
const MIN_PT: f64 = 7.0;
/// The smallest font a table is ever set in; a table wider than that wraps its cells.
const FLOOR_PT: f64 = 6.0;

/// The font size (and page) for columns `cols_em` wide plus `pad_em` of padding on each side
/// of each cell, set at `base` points in a text `width` points wide; `turned` is the width of
/// a page turned sideways, if the table may go on one.
pub(crate) fn fit(cols_em: &[f64], pad_em: f64, base: f64, width: f64, turned: Option<f64>) -> Fit {
    // a little room for rules and rounding
    let total = (cols_em.iter().sum::<f64>() + cols_em.len() as f64 * 2.0 * pad_em) * 1.04;
    if total * base <= width || total <= 0.0 {
        return Fit { size: base, turn: false };
    }
    let s = (width / total * 2.0).floor() / 2.0;
    if s >= MIN_PT {
        return Fit { size: s, turn: false };
    }
    match turned {
        Some(tw) => Fit { size: ((tw / total * 2.0).floor() / 2.0).clamp(FLOOR_PT, base), turn: true },
        None => Fit { size: s.max(FLOOR_PT), turn: false },
    }
}

/// The font size for preformatted text whose longest line is `chars` characters, set in a
/// monospace font (0.6 em a character) at `base` points in `width` points; never below 5.5
/// points (longer lines wrap).
pub(crate) fn mono_size(text: &str, base: f64, width: f64) -> f64 {
    let chars = text.lines().map(|l| l.chars().count()).max().unwrap_or(0) as f64;
    if chars * 0.6 * base <= width {
        return base;
    }
    ((width / (chars * 0.6) * 4.0).floor() / 4.0).max(5.5)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_printed_tables() {
        let out = "T = 3×3 table\n\n    n    name    half\n    ─    ────    ────\n    1    a b      0.5\n    2    c          1\n    3    d        1.5\n\nx = 3";
        let parts = output_parts(out);
        assert_eq!(parts.len(), 3, "{parts:?}");
        assert_eq!(parts[0], OutPart::Text("T = 3×3 table".into()));
        let OutPart::Table(t) = &parts[1] else { panic!("{parts:?}") };
        assert_eq!(t.head, ["n", "name", "half"]);
        assert_eq!(t.rows[0], ["1", "a b", "0.5"]);
        assert_eq!(t.right, [false, false, true], "one-digit n is full width, so not known to be right-aligned");
        assert_eq!(parts[2], OutPart::Text("x = 3".into()));
        // text outside the columns: not a table
        let odd = "    a    b\n    ─    ─\n    1  2 3\n";
        assert_eq!(output_parts(odd), vec![OutPart::Text(odd.trim_end().into())]);
        assert_eq!(output_parts("x = 1"), vec![OutPart::Text("x = 1".into())]);
    }

    #[test]
    fn reads_the_table_numera_prints() {
        let mut it = numera_core::Interpreter::new();
        let out = it.eval("n = (1:30)'; T = table(n, n.^2, \"VariableNames\", [\"n\" \"sq\"])").unwrap();
        let parts = output_parts(&out);
        let OutPart::Table(t) = &parts[1] else { panic!("{parts:?}") };
        assert_eq!(t.head, ["n", "sq"]);
        assert_eq!(t.rows.len(), 10);
        assert_eq!(t.rows[9], ["10", "100"]);
        assert_eq!(t.right, [true, true]);
        assert_eq!(parts[2], OutPart::Text("    … 20 more rows".into()));
    }

    #[test]
    fn fits_wide_tables() {
        assert_eq!(fit(&[3.0, 3.0], 0.6, 10.0, 400.0, Some(700.0)), Fit { size: 10.0, turn: false });
        // a bit too wide: a smaller font
        let f = fit(&[4.0; 10], 0.6, 10.0, 465.0, Some(711.0));
        assert!(!f.turn && f.size >= 7.0 && f.size < 10.0, "{f:?}");
        // far too wide: turned, and no larger than the text
        let f = fit(&[4.0; 16], 0.6, 10.0, 465.0, Some(711.0));
        assert!(f.turn && f.size <= 10.0, "{f:?}");
        assert_eq!(fit(&[4.0; 40], 0.6, 10.0, 465.0, None), Fit { size: 6.0, turn: false });
        assert_eq!(mono_size("short", 8.5, 400.0), 8.5);
        assert!(mono_size(&"x".repeat(120), 8.5, 455.0) < 7.0);
    }

    /// A notebook with a long table, a wide one, a printed one and a titled plot, in Dutch
    /// (Belgium): every export breaks the long table with its heading repeated, turns the
    /// wide ones, names the figure and says the language.
    #[test]
    fn exports_fit_tables_and_say_the_language() {
        use crate::{Document, ExportCell};
        let long: String = (1..=60).map(|k| format!("| {k} | {} |\n", k * k)).collect();
        let wide_head: Vec<String> = (1..=16).map(|k| format!("Column{k}")).collect();
        let wide = format!("| {} |\n|{}\n| {} |\n", wide_head.join(" | "), "---|".repeat(16), (1..=16).map(|k| (k * 100_001).to_string()).collect::<Vec<_>>().join(" | "));
        let md = format!("---\nlang: nl_be\n---\n# Tabellen\n\n| n | kwadraat |\n|---:|---:|\n{long}\n{wide}");
        let mut it = numera_core::Interpreter::new();
        let printed = it.eval("W = array2table(reshape(1:48, 3, 16) * 1000.5)").unwrap();
        it.eval("plot(1:3, [1 4 9]); title(\"Kwadraten\")").unwrap();
        let figures = it.take_figures().iter().map(|f| f.to_svg_export()).collect();
        let cells = vec![
            ExportCell { markdown: true, source: md, ..Default::default() },
            ExportCell { source: "W = array2table(reshape(1:48, 3, 16) * 1000.5)".into(), output: printed, ..Default::default() },
            ExportCell { source: "plot(1:3, [1 4 9]); title(\"Kwadraten\")".into(), figures, ..Default::default() },
        ];
        let doc = Document::from_cells("Tabellen", &cells);
        assert_eq!(doc.language(), ("nl-BE".to_string(), "nl".to_string(), Some("BE".to_string())));

        let (typst, _) = crate::pdf::to_typst(&doc);
        assert!(typst.contains("#set text(lang: \"nl\", region: \"BE\")"), "{typst}");
        assert!(typst.contains("table.header(") && typst.contains("#page(flipped: true"), "{typst}");
        assert!(typst.contains("alt: \"Kwadraten\""), "{typst}");
        let pdf = crate::pdf::to_pdf(&doc).unwrap();
        assert!(pdf.windows(5).any(|w| w == b"/Lang"), "a PDF that says its language");

        let odt = crate::odt::to_odt(&doc).unwrap();
        let mut z = zip::ZipArchive::new(std::io::Cursor::new(odt)).unwrap();
        let mut read = |n: &str| {
            let mut s = String::new();
            std::io::Read::read_to_string(&mut z.by_name(n).unwrap(), &mut s).unwrap();
            s
        };
        let (content, styles, meta) = (read("content.xml"), read("styles.xml"), read("meta.xml"));
        assert!(content.contains("<table:table-header-rows>") && content.contains(r#"<text:p text:style-name="P_landscape"/>"#), "{content}");
        assert!(content.contains("<svg:title>Kwadraten</svg:title>"), "{content}");
        assert!(styles.contains(r#"fo:language="nl" fo:country="BE""#) && styles.contains(r#"style:name="Landscape""#));
        assert!(meta.contains("<dc:language>nl-BE</dc:language>"), "{meta}");

        let tex = String::from_utf8(crate::latex::to_latex(&doc, "paper").unwrap().remove(0).1).unwrap();
        assert!(tex.contains("\\begin{longtable}") && tex.contains("\\endhead") && tex.contains("\\begin{landscape}"), "{tex}");
        assert!(tex.contains("\\usepackage{pdflscape}") && tex.contains("pdflang={nl-BE}") && tex.contains("alt={Kwadraten}"), "{tex}");
        // the printed table is a table, not lines of text
        assert!(tex.contains("\\textbf{Var16}") && !tex.contains("────"), "{tex}");
    }

    #[test]
    fn html_tables_and_named_figures() {
        let html = crate::html::output_html("T = 2×2 table\n\n    val    b\n    ───    ─\n      1    x\n     10    y", "out");
        assert!(html.contains("<pre class=\"out\">T = 2×2 table</pre>"), "{html}");
        assert!(html.contains("<th scope=\"col\" class=\"num\">val</th>") && html.contains("<td class=\"num\">10</td>") && html.contains("<td>x</td>"), "{html}");
        let svg = crate::html::named_svg("<svg viewBox=\"0 0 1 1\"><title>A &amp; B</title></svg>", "caption");
        assert!(svg.starts_with("<svg role=\"img\" aria-label=\"A &amp; B\""), "{svg}");
        assert!(crate::html::named_svg("<svg></svg>", "").contains("aria-label=\"Figure\""));
        assert_eq!(crate::svg_title("<svg x=\"1\"><title>a &lt; b</title><g/></svg>").as_deref(), Some("a < b"));
    }
}
