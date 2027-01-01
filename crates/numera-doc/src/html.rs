//! Pieces for the HTML export (which the kernel renders from Markdown itself): the title
//! block from the front matter, citations in rendered HTML and the reference list.

use crate::bib::{self, Bibliography, Numbering};
use crate::front::Meta;
use std::fmt::Write;

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Text with `$…$` math as HTML: math in `<span class="math math-inline">` for KaTeX.
fn text_html(s: &str) -> String {
    numera_core::tex::split_math(s).into_iter().map(|(m, t)| if m { format!("<span class=\"math math-inline\">{}</span>", esc(&t)) } else { esc(&t) }).collect()
}

/// A cell's text output as HTML: text in `<pre class="out">`, the tables printed in it as
/// tables (headed columns, numbers aligned right), which screen readers can move through.
pub fn output_html(text: &str, class: &str) -> String {
    let mut o = String::new();
    for p in crate::tables::output_parts(text) {
        match p {
            crate::tables::OutPart::Text(t) => {
                let _ = writeln!(o, "<pre class=\"{class}\">{}</pre>", esc(&t));
            }
            crate::tables::OutPart::Table(t) => {
                let cell = |k: usize| if t.right.get(k) == Some(&true) { " class=\"num\"" } else { "" };
                o.push_str("<div class=\"out-table\"><table>\n<thead><tr>");
                for (k, h) in t.head.iter().enumerate() {
                    let _ = write!(o, "<th scope=\"col\"{}>{}</th>", cell(k), esc(h));
                }
                o.push_str("</tr></thead>\n<tbody>\n");
                for r in &t.rows {
                    o.push_str("<tr>");
                    for (k, c) in r.iter().enumerate() {
                        let _ = write!(o, "<td{}>{}</td>", cell(k), esc(c));
                    }
                    o.push_str("</tr>\n");
                }
                o.push_str("</tbody></table></div>\n");
            }
        }
    }
    o
}

/// An SVG figure with a name for screen readers (`role="img"` and `aria-label`): its own
/// title, else `fallback` (a caption).
pub fn named_svg(svg: &str, fallback: &str) -> String {
    let Some(open) = svg.find("<svg") else { return svg.to_string() };
    let head_end = open + svg[open..].find('>').unwrap_or(0);
    if svg[open..head_end].contains("role=") {
        return svg.to_string();
    }
    let name = crate::svg_title(svg).unwrap_or_else(|| if fallback.trim().is_empty() { "Figure".into() } else { fallback.trim().to_string() });
    format!("{} role=\"img\" aria-label=\"{}\"{}", &svg[..open + 4], esc(&name), &svg[open + 4..])
}

/// The title block: title, subtitle, authors, date and abstract. Citations in the abstract
/// are numbered first, as in the other exports.
pub fn title_block(meta: &Meta, bib: Option<&Bibliography>, n: &mut Numbering) -> String {
    if !meta.has_title_block() {
        return String::new();
    }
    let mut o = String::from("<header class=\"title-block\">\n");
    if let Some(t) = &meta.title {
        let _ = writeln!(o, "<h1 class=\"title\">{}</h1>", text_html(t));
    }
    if let Some(t) = &meta.subtitle {
        let _ = writeln!(o, "<p class=\"subtitle\">{}</p>", text_html(t));
    }
    if !meta.authors.is_empty() {
        let _ = writeln!(o, "<p class=\"authors\">{}</p>", meta.authors.iter().map(|a| esc(a)).collect::<Vec<_>>().join(", "));
    }
    if let Some(d) = &meta.date {
        let _ = writeln!(o, "<p class=\"date\">{}</p>", esc(d));
    }
    if let Some(a) = &meta.abstract_text {
        for (k, p) in a.split("\n\n").enumerate() {
            let mut body = text_html(p.trim());
            if let Some(b) = bib {
                body = cite(&body, b, n);
            }
            let lead = if k == 0 { "<strong>Abstract.</strong> " } else { "" };
            let _ = writeln!(o, "<p class=\"abstract\">{lead}{body}</p>");
        }
    }
    o.push_str("</header>\n");
    o
}

/// Citations in rendered HTML (outside code and math) as numbered links to the references.
pub fn cite(html: &str, bib: &Bibliography, n: &mut Numbering) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    let mut skip_until: Option<&str> = None;
    while !rest.is_empty() {
        if let Some(end) = skip_until {
            match rest.find(end) {
                Some(i) => {
                    out.push_str(&rest[..i + end.len()]);
                    rest = &rest[i + end.len()..];
                    skip_until = None;
                    continue;
                }
                None => {
                    out.push_str(rest);
                    break;
                }
            }
        }
        if rest.starts_with('<') {
            let close = rest.find('>').map_or(rest.len(), |i| i + 1);
            let tag = &rest[..close];
            if tag.starts_with("<code") {
                skip_until = Some("</code>");
            } else if tag.starts_with("<pre") {
                skip_until = Some("</pre>");
            } else if tag.starts_with("<span class=\"math") {
                skip_until = Some("</span>");
            }
            out.push_str(tag);
            rest = &rest[close..];
            continue;
        }
        let end = rest.find('<').unwrap_or(rest.len());
        let text = &rest[..end];
        if text.contains('@') {
            for part in bib::split_citations(text, &|k| bib.has(k)) {
                match part {
                    bib::Part::Text(t) => out.push_str(&t),
                    bib::Part::Cite(cites) => {
                        let label = n.text(&cites, bib);
                        let _ = write!(out, "<a class=\"cite\" href=\"#ref-{}\">{}</a>", esc(&cites[0].key), esc(&label));
                    }
                }
            }
        } else {
            out.push_str(text);
        }
        rest = &rest[end..];
    }
    out
}

/// The reference list for the cited entries, numbered as cited.
pub fn references(bib: &Bibliography, n: &Numbering) -> String {
    if n.order.is_empty() {
        return String::new();
    }
    let mut o = format!("<section class=\"references\">\n<h2>{}</h2>\n", esc(&bib.title));
    for key in n.reference_order(bib) {
        let Some((before, runs)) = n.reference(&key, bib) else { continue };
        let body: String = runs
            .into_iter()
            .map(|r| match r {
                bib::Run::Plain(t) => esc(&t),
                bib::Run::Italic(t) => format!("<em>{}</em>", esc(&t)),
                bib::Run::Link(u) if crate::safe_url(&u).is_some() => format!("<a href=\"{0}\">{0}</a>", esc(&u)),
                bib::Run::Link(u) => esc(&u),
            })
            .collect();
        let _ = writeln!(o, "<p id=\"ref-{}\" class=\"reference\">{}{body}</p>", esc(&key), esc(&before));
    }
    o.push_str("</section>\n");
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_citations_and_references() {
        let bib = Bibliography::parse("refs.bib", crate::pdf::tests::BIB);
        let mut n = Numbering::default();
        let (meta, _) = crate::front::split(crate::pdf::tests::PAPER);
        let head = title_block(&meta.unwrap(), Some(&bib), &mut n);
        assert!(head.contains("<h1 class=\"title\">Damping of a <span class=\"math math-inline\">2</span>-mass system</h1>"), "{head}");
        assert!(head.contains("results <a class=\"cite\" href=\"#ref-kalman1960\">[1]</a>."), "{head}");
        let html = "<p>See [@astrom2008, p. 3] and @kalman1960, not <code>[@astrom2008]</code> or <span class=\"math math-inline\">@x</span>.</p>";
        let out = cite(html, &bib, &mut n);
        assert_eq!(
            out,
            "<p>See <a class=\"cite\" href=\"#ref-astrom2008\">[2, p. 3]</a> and <a class=\"cite\" href=\"#ref-kalman1960\">R. E. Kalman [1]</a>, not <code>[@astrom2008]</code> or <span class=\"math math-inline\">@x</span>.</p>"
        );
        let refs = references(&bib, &n);
        assert!(refs.contains("<p id=\"ref-astrom2008\" class=\"reference\">[2] K. J. Åström and R. M. Murray, <em>Feedback Systems</em>."), "{refs}");
    }

    #[test]
    fn author_year_citations() {
        let src = format!("{}@article{{kalman1960b, author = {{Kalman, R. E.}}, title = {{Contributions to the theory of optimal control}}, journal = {{Bol. Soc. Mat. Mexicana}}, volume = 5, pages = {{102--119}}, year = 1960}}\n@techreport{{nasa, title = {{Apollo Guidance}}, institution = {{NASA}}, number = {{TR-1}}, year = 1969}}\n", crate::pdf::tests::BIB);
        let mut bib = Bibliography::parse("refs.bib", &src);
        bib.style = Some("apa".into());
        let cited: Vec<String> = ["kalman1960", "astrom2008", "doe:2020", "kalman1960b", "nasa"].map(String::from).to_vec();
        let mut n = Numbering::new(&bib, &cited);
        assert!(n.is_author_year());
        let html = "<p>As @kalman1960 showed [@astrom2008, p. 3; @doe:2020], and [@kalman1960b; @nasa].</p>";
        let out = cite(html, &bib, &mut n);
        assert_eq!(
            out,
            "<p>As <a class=\"cite\" href=\"#ref-kalman1960\">Kalman (1960a)</a> showed <a class=\"cite\" href=\"#ref-astrom2008\">(Åström &amp; Murray, 2008, p. 3; Doe &amp; Roe, 2020)</a>, and <a class=\"cite\" href=\"#ref-kalman1960b\">(Kalman, 1960b; Apollo Guidance, 1969)</a>.</p>"
        );
        let refs = references(&bib, &n);
        let order: Vec<&str> = refs.lines().filter_map(|l| l.strip_prefix("<p id=\"ref-")).map(|l| &l[..l.find('"').unwrap()]).collect();
        assert_eq!(order, ["nasa", "astrom2008", "doe:2020", "kalman1960", "kalman1960b"]);
        assert!(refs.contains("class=\"reference\">Kalman, R. E. (1960a). A New Approach to Linear Filtering and Prediction Problems. <em>Journal of Basic Engineering</em>, <em>82</em>(1), 35–45.</p>"), "{refs}");
        assert!(refs.contains("class=\"reference\">Åström, K. J., &amp; Murray, R. M. (2008). <em>Feedback Systems</em>. Princeton University Press.</p>"), "{refs}");
        assert!(refs.contains("class=\"reference\">Doe, J., &amp; Roe, J. (2020). On PID Tuning. In <em>Proc. Control Workshop</em> (pp. 1–8).</p>"), "{refs}");
        assert!(refs.contains("class=\"reference\"><em>Apollo Guidance</em> (Report No. TR-1). (1969). NASA.</p>"), "{refs}");
        assert!(!crate::bib::is_author_year(Some("ieee")) && crate::bib::is_author_year(Some("chicago-author-date")));
    }
}
