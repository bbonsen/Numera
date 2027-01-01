//! `.nmd` notebooks: Markdown with fenced ```numera code cells.
//!
//! Running a notebook executes every cell in one session and writes a Markdown document
//! with each cell's output and figures inserted below it, ready to render or convert
//! to a paper.

use crate::Interpreter;

pub mod values;
use std::fmt::Write;
use std::path::Path;

const OUT_START: &str = "<!-- numera:output -->";
const OUT_END: &str = "<!-- /numera:output -->";

fn is_code_fence(info: &str) -> bool {
    matches!(info.trim(), "numera" | "nm" | "{numera}")
}

/// Remove output blocks from a previous run, so a rendered notebook can be re-run.
pub fn strip_outputs(src: &str) -> String {
    let mut out = String::new();
    let mut skipping = false;
    for line in src.lines() {
        if line.trim() == OUT_START {
            skipping = true;
            continue;
        }
        if line.trim() == OUT_END {
            skipping = false;
            continue;
        }
        if !skipping {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

pub struct RunReport {
    pub markdown: String,
    pub cells: usize,
    pub failed: Option<usize>,
}

/// Execute a notebook. Figures are written to `fig_dir` and linked as `fig_link/figN.svg`.
pub fn run(src: &str, interp: &mut Interpreter, fig_dir: &Path, fig_link: &str) -> std::io::Result<RunReport> {
    let src = strip_outputs(src);
    let mut out = String::new();
    let mut lines = src.lines().peekable();
    let mut cells = 0;
    let mut failed = None;
    let mut fig_n = 0;
    // text since the last fence: `{{name}}` in it shows the values computed above it
    let mut text = String::new();
    while let Some(line) = lines.next() {
        let trimmed = line.trim_start();
        let Some(info) = trimmed.strip_prefix("```") else {
            text.push_str(line);
            text.push('\n');
            continue;
        };
        flush_text(&mut out, &mut text, interp);
        out.push_str(line);
        out.push('\n');
        let fence_is_code = is_code_fence(info);
        // copy the fenced block verbatim, collecting code if it is a cell
        let mut code = String::new();
        for l in lines.by_ref() {
            out.push_str(l);
            out.push('\n');
            if l.trim_start().starts_with("```") {
                break;
            }
            code.push_str(l);
            code.push('\n');
        }
        if !fence_is_code {
            continue;
        }
        cells += 1;
        let mut block = String::new();
        if failed.is_some() {
            block.push_str("> *Not run: an earlier cell failed.*\n");
        } else {
            let (text, err) = interp.run(&code);
            let mut text = text;
            if let Some(e) = &err {
                text.push_str(&e.to_string());
                text.push('\n');
                failed = Some(cells);
            }
            if !text.trim().is_empty() {
                let _ = write!(block, "```text\n{}\n```\n", text.trim_end());
            }
            for fig in interp.take_figures() {
                fig_n += 1;
                std::fs::create_dir_all(fig_dir)?;
                std::fs::write(fig_dir.join(format!("fig{fig_n}.svg")), fig.to_svg_export())?;
                // alternative text: the plot's title (or its axes, or what an animation ends with)
                let alt = fig.accessible_name().or_else(|| fig.math.clone()).unwrap_or_else(|| format!("Figure {fig_n}")).replace(['[', ']'], "");
                let _ = writeln!(block, "\n![{alt}]({fig_link}/fig{fig_n}.svg)");
            }
        }
        if !block.is_empty() {
            let _ = write!(out, "{OUT_START}\n{block}{OUT_END}\n");
        }
    }
    flush_text(&mut out, &mut text, interp);
    Ok(RunReport { markdown: out, cells, failed })
}

/// Append the text collected so far to `out`, with the values of `{{name}}` as they are now.
fn flush_text(out: &mut String, text: &mut String, interp: &Interpreter) {
    let (t, _) = values::substitute(text, interp, values::Mode::Export);
    out.push_str(&t);
    text.clear();
}

/// One notebook cell, as the desktop app edits it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cell {
    Markdown(String),
    Code(String),
}

const CELL_BREAK: &str = "<!-- numera:cell -->";

/// Split a notebook into cells. Output blocks from earlier runs are dropped;
/// consecutive Markdown is one cell unless separated by a cell-break comment.
pub fn parse_cells(src: &str) -> Vec<Cell> {
    let src = strip_outputs(src);
    let mut cells = Vec::new();
    let mut md = String::new();
    let flush = |md: &mut String, cells: &mut Vec<Cell>| {
        let t = md.trim_matches('\n');
        if !t.trim().is_empty() {
            cells.push(Cell::Markdown(t.to_string()));
        }
        md.clear();
    };
    let mut lines = src.lines();
    while let Some(line) = lines.next() {
        if line.trim() == CELL_BREAK {
            flush(&mut md, &mut cells);
            continue;
        }
        if let Some(info) = line.trim_start().strip_prefix("```") {
            if is_code_fence(info) {
                flush(&mut md, &mut cells);
                let mut code = Vec::new();
                for l in lines.by_ref() {
                    if l.trim_start().starts_with("```") {
                        break;
                    }
                    code.push(l);
                }
                cells.push(Cell::Code(code.join("\n")));
                continue;
            }
            // a non-Numera fence (e.g. ```python) stays inside the Markdown
            md.push_str(line);
            md.push('\n');
            for l in lines.by_ref() {
                md.push_str(l);
                md.push('\n');
                if l.trim_start().starts_with("```") {
                    break;
                }
            }
            continue;
        }
        md.push_str(line);
        md.push('\n');
    }
    flush(&mut md, &mut cells);
    cells
}

/// Write cells back to `.nmd` text (sources only; outputs are not stored).
pub fn serialize_cells(cells: &[Cell]) -> String {
    let mut out = String::new();
    let mut prev_md = false;
    for c in cells {
        match c {
            Cell::Markdown(m) => {
                if prev_md {
                    out.push_str(CELL_BREAK);
                    out.push_str("\n\n");
                }
                out.push_str(m.trim_end());
                out.push_str("\n\n");
                prev_md = true;
            }
            Cell::Code(code) => {
                out.push_str("```numera\n");
                out.push_str(code.trim_end());
                out.push_str("\n```\n\n");
                prev_md = false;
            }
        }
    }
    let trimmed = out.trim_end().len();
    out.truncate(trimmed);
    out.push('\n');
    out
}

/// True for code-only script files (`.nm`, and MATLAB/Octave `.m`).
pub fn is_script_path(path: &str) -> bool {
    let p = path.to_ascii_lowercase();
    p.ends_with(".nm") || p.ends_with(".m")
}

fn is_section_marker(line: &str) -> bool {
    let t = line.trim_start();
    t.starts_with("%%") || t.starts_with("##")
}

/// Split a script into code sections. A line starting with `%%` (or `##`) begins a new
/// section, as in MATLAB's cell mode; the marker line stays at the top of its section.
pub fn parse_script(src: &str) -> Vec<Cell> {
    let mut cells = Vec::new();
    let mut cur: Vec<&str> = Vec::new();
    for line in src.lines() {
        if is_section_marker(line) && cur.iter().any(|l| !l.trim().is_empty()) {
            cells.push(Cell::Code(cur.join("\n").trim_end().to_string()));
            cur.clear();
        }
        cur.push(line);
    }
    let last = cur.join("\n");
    if !last.trim().is_empty() || cells.is_empty() {
        cells.push(Cell::Code(last.trim_end().to_string()));
    }
    cells
}

/// Write cells as a plain script. Sections are joined with `%%` markers (added where a
/// section does not start with one); text cells become `%` comment lines.
pub fn serialize_script(cells: &[Cell]) -> String {
    let mut parts: Vec<String> = Vec::new();
    for c in cells {
        let body = match c {
            Cell::Code(code) => code.trim_end().to_string(),
            Cell::Markdown(md) => md.trim_end().lines().map(|l| if l.is_empty() { "%".to_string() } else { format!("% {l}") }).collect::<Vec<_>>().join("\n"),
        };
        if body.trim().is_empty() {
            continue;
        }
        let needs_marker = !parts.is_empty() && !body.lines().next().is_some_and(is_section_marker);
        parts.push(if needs_marker { format!("%%\n{body}") } else { body });
    }
    let mut out = parts.join("\n\n");
    out.push('\n');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_cells_and_reruns_cleanly() {
        let src = "# Title\n\nSome $x^2$ math.\n\n```numera\nx = 2 + 3\n```\n\n```python\nnot run\n```\n\n```numera\ny = x * 2;\ndisp(y)\n```\n";
        let dir = std::env::temp_dir().join(format!("nmd_test_{}", std::process::id()));
        let mut it = Interpreter::new();
        let r = run(src, &mut it, &dir, "figs").unwrap();
        assert_eq!(r.cells, 2);
        assert!(r.failed.is_none());
        assert!(r.markdown.contains("x = 5"));
        assert!(r.markdown.contains("```text\n10\n```"));
        // running the output again gives the same document
        let mut it2 = Interpreter::new();
        let r2 = run(&r.markdown, &mut it2, &dir, "figs").unwrap();
        assert_eq!(r.markdown, r2.markdown);
    }

    #[test]
    fn text_shows_values_computed_above_it() {
        let src = "Before: {{k}}.\n\n```numera\nk = 0.5;\n```\n\nGain $$K = {{k}}$$\n\n```numera\nk = [1 2];\n```\n\nNow {{k}}, `{{k}}`.\n";
        let dir = std::env::temp_dir().join(format!("nmd_values_{}", std::process::id()));
        let r = run(src, &mut Interpreter::new(), &dir, "figs").unwrap();
        assert!(r.markdown.starts_with("Before: {{k}}.\n"), "{}", r.markdown);
        assert!(r.markdown.contains("Gain $$K = 0.5$$\n"), "{}", r.markdown);
        assert!(r.markdown.contains("Now $\\begin{bmatrix} 1 & 2 \\end{bmatrix}$, `{{k}}`."), "{}", r.markdown);
        assert!(r.markdown.contains("```numera\nk = 0.5;\n```"));
    }

    #[test]
    fn scripts_split_on_section_markers() {
        let src = "% setup\nx = 1;\n\n%% Plot\nplot(x, x)\n%% Done\ndisp(x)\n";
        let cells = parse_script(src);
        assert_eq!(
            cells,
            vec![
                Cell::Code("% setup\nx = 1;".into()),
                Cell::Code("%% Plot\nplot(x, x)".into()),
                Cell::Code("%% Done\ndisp(x)".into()),
            ]
        );
        assert_eq!(serialize_script(&cells), "% setup\nx = 1;\n\n%% Plot\nplot(x, x)\n\n%% Done\ndisp(x)\n");
        assert_eq!(parse_script(&serialize_script(&cells)), cells);
        assert_eq!(parse_script(""), vec![Cell::Code(String::new())]);
        assert!(is_script_path("a/b.NM") && is_script_path("x.m") && !is_script_path("p.nmd"));
    }

    #[test]
    fn notebook_saved_as_script_keeps_text_as_comments() {
        let cells = vec![Cell::Markdown("# Title\n\nSome text".into()), Cell::Code("a = 1".into()), Cell::Code("b = 2".into())];
        assert_eq!(serialize_script(&cells), "% # Title\n%\n% Some text\n\n%%\na = 1\n\n%%\nb = 2\n");
    }

    #[test]
    fn cells_round_trip() {
        let cells = vec![
            Cell::Markdown("# Title\n\nText with $x$.\n\n```python\nprint(1)\n```".into()),
            Cell::Markdown("Second text cell".into()),
            Cell::Code("x = 1\ny = 2".into()),
            Cell::Code("disp(x)".into()),
            Cell::Markdown("End.".into()),
        ];
        let text = serialize_cells(&cells);
        assert_eq!(parse_cells(&text), cells);
        assert_eq!(serialize_cells(&parse_cells(&text)), text);
    }
}
