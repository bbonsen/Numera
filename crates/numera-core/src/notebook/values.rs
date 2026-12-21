//! Values in text cells: `{{name}}` in the Markdown of a notebook shows the value of a
//! workspace variable as typeset math.
//!
//! - In running text, `{{x}}` becomes the inline formula `$…$` of the value.
//! - Inside math (`$…$` or `$$…$$`) it is replaced by the value's LaTeX, so
//!   `$$ f'(x) = {{df}} $$` is a display equation with the derivative in it.
//! - `{{ans}}` is the last result; `{{s.gain}}` reads a struct field.
//! - In code spans and fenced code blocks nothing is replaced; `\{{x}}` keeps the braces.
//!
//! Symbolic values use the symbolic engine's LaTeX, numbers four decimals like the command
//! window (`1.5 \times 10^{-6}` for small and large ones), matrices a `bmatrix`, transfer
//! functions a fraction in `s` or `z`, text `\text{…}`.

use crate::value::Value;
use crate::Interpreter;

/// Around a name that could not be shown, outside math, when rendering for the app; the kernel
/// turns it into a hint. (Private-use characters: they never occur in written text.)
pub const HINT_OPEN: char = '\u{E000}';
pub const HINT_CLOSE: char = '\u{E001}';

/// Matrices larger than this are not written out.
const MAX_CELLS: usize = 400;

/// How a name that cannot be shown appears.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// In the app: outside math wrapped in [`HINT_OPEN`]/[`HINT_CLOSE`], inside math in red.
    App,
    /// In exported files: left as written (`{{x}}`), inside math as `\text{?x}`.
    Export,
}

/// A `{{…}}` that could not be shown, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub name: String,
    pub message: String,
}

/// Whether `md` contains a `{{…}}` at all (cheap check before substituting).
pub fn has_values(md: &str) -> bool {
    md.contains("{{")
}

/// Replace every `{{name}}` in the Markdown `md` with the value of `name` in the workspace.
pub fn substitute(md: &str, it: &Interpreter, mode: Mode) -> (String, Vec<Problem>) {
    substitute_with(md, mode, |name| lookup(it, name))
}

/// [`substitute`] with any way of finding the LaTeX of a name.
pub fn substitute_with(md: &str, mode: Mode, mut latex_of: impl FnMut(&str) -> Result<String, String>) -> (String, Vec<Problem>) {
    if !has_values(md) {
        return (md.to_string(), Vec::new());
    }
    let mut out = String::with_capacity(md.len());
    let mut problems = Vec::new();
    let mut math: Option<usize> = None; // 1 = $…$, 2 = $$…$$
    let mut fence: Option<(char, usize)> = None;
    for line in md.split_inclusive('\n') {
        let t = line.trim_start_matches(' ');
        let indent = line.len() - t.len();
        let run = |c: char| t.chars().take_while(|&x| x == c).count();
        if let Some((c, n)) = fence {
            if indent < 4 && run(c) >= n && t[run(c)..].trim().is_empty() {
                fence = None;
            }
            out.push_str(line);
            continue;
        }
        if math.is_none() && indent < 4 && (run('`') >= 3 || run('~') >= 3) {
            let c = if run('`') >= 3 { '`' } else { '~' };
            fence = Some((c, run(c)));
            out.push_str(line);
            continue;
        }
        if line.trim().is_empty() {
            // a blank line ends a paragraph, and with it an unclosed `$`
            if math == Some(1) {
                math = None;
            }
            out.push_str(line);
            continue;
        }
        scan_line(line, &mut math, &mut out, &mut problems, mode, &mut latex_of);
    }
    (out, problems)
}

fn scan_line(
    line: &str,
    math: &mut Option<usize>,
    out: &mut String,
    problems: &mut Vec<Problem>,
    mode: Mode,
    latex_of: &mut impl FnMut(&str) -> Result<String, String>,
) {
    let b = line.as_bytes();
    let mut i = 0;
    let mut copied = 0;
    while i < b.len() {
        match b[i] {
            b'\\' => i += 2, // an escaped character, in text and in math
            b'`' if math.is_none() => {
                // a code span: skip to the closing run of as many backticks
                let n = b[i..].iter().take_while(|&&c| c == b'`').count();
                let mut j = i + n;
                let mut end = None;
                while j < b.len() {
                    if b[j] == b'`' {
                        let m = b[j..].iter().take_while(|&&c| c == b'`').count();
                        if m == n {
                            end = Some(j + m);
                            break;
                        }
                        j += m;
                    } else {
                        j += 1;
                    }
                }
                i = end.unwrap_or(i + n);
            }
            b'$' => {
                let n = if b.get(i + 1) == Some(&b'$') { 2 } else { 1 };
                match *math {
                    None => *math = Some(n),
                    Some(m) if m == n => *math = None,
                    Some(_) => {}
                }
                i += n;
            }
            b'{' if b.get(i + 1) == Some(&b'{') => {
                let Some(len) = line[i + 2..].find("}}") else {
                    i += 2;
                    continue;
                };
                let inner = line[i + 2..i + 2 + len].trim();
                if !is_reference(inner) {
                    i += 2;
                    continue;
                }
                out.push_str(&line[copied..i]);
                let in_math = math.is_some();
                match latex_of(inner) {
                    Ok(tex) if in_math => out.push_str(&tex),
                    Ok(tex) => {
                        out.push('$');
                        out.push_str(&tex);
                        out.push('$');
                    }
                    Err(message) => {
                        problems.push(Problem { name: inner.to_string(), message });
                        let tex_name = inner.replace('_', "\\_");
                        match (mode, in_math) {
                            (Mode::App, true) => out.push_str(&format!("\\textcolor{{#c62828}}{{\\text{{?{tex_name}}}}}")),
                            (Mode::Export, true) => out.push_str(&format!("\\text{{?{tex_name}}}")),
                            (Mode::App, false) => {
                                out.push(HINT_OPEN);
                                out.push_str(inner);
                                out.push(HINT_CLOSE);
                            }
                            (Mode::Export, false) => out.push_str(&format!("{{{{{inner}}}}}")),
                        }
                    }
                }
                i += 2 + len + 2;
                copied = i;
            }
            _ => i += 1,
        }
    }
    out.push_str(&line[copied.min(line.len())..]);
}

/// `name` or `name.field.field`, MATLAB identifiers.
fn is_reference(s: &str) -> bool {
    !s.is_empty()
        && s.split('.').all(|p| {
            let mut c = p.chars();
            c.next().is_some_and(|f| f.is_ascii_alphabetic()) && c.all(|x| x.is_ascii_alphanumeric() || x == '_')
        })
}

/// The LaTeX of the variable (or field) `name` in the workspace.
pub fn lookup(it: &Interpreter, name: &str) -> Result<String, String> {
    let mut parts = name.split('.');
    let first = parts.next().unwrap_or_default();
    let mut v = it.get_var(first).ok_or_else(|| {
        if first == "ans" {
            "ans is not defined: run a cell whose result is not assigned to a name".to_string()
        } else {
            format!("{first} is not defined: run the cell that computes it")
        }
    })?;
    let mut path = first.to_string();
    for f in parts {
        v = match v {
            Value::Struct(s) if s.numel() == 1 => s.get(0, f).ok_or_else(|| format!("{path} has no field {f}"))?,
            _ => return Err(format!("{path} is not a struct, so it has no field {f}")),
        };
        path = format!("{path}.{f}");
    }
    value_latex(v).map_err(|e| format!("{path}: {e}"))
}

/// LaTeX for a value: symbolic expressions, numbers, matrices, complex numbers, transfer
/// functions and text.
pub fn value_latex(v: &Value) -> Result<String, String> {
    use crate::tex::{latex_matrix, latex_poly};
    let too_big = |n: usize| if n > MAX_CELLS { Err(format!("{n} elements are too many to write out; show a part, e.g. x(1:5)")) } else { Ok(()) };
    match v {
        Value::Sym(m) => {
            too_big(m.numel())?;
            Ok(crate::symbolic::latex(m))
        }
        Value::Num(m) | Value::Bool(m) if m.is_nd() => Err("an N-d array cannot be typeset; show a page, e.g. A(:,:,1)".into()),
        Value::Num(m) | Value::Bool(m) => {
            too_big(m.numel())?;
            Ok(latex_matrix(m))
        }
        Value::Typed(t) => {
            too_big(t.m.numel())?;
            Ok(latex_matrix(&t.m))
        }
        Value::Complex(z) => {
            too_big(z.re.numel())?;
            let c = |k: usize| complex_latex(z.re.data[k], z.im.data[k]);
            let (rows, cols) = (z.re.rows, z.re.cols);
            if rows * cols == 1 {
                return Ok(c(0));
            }
            let body: Vec<String> = (0..rows).map(|r| (0..cols).map(|j| c(j * rows + r)).collect::<Vec<_>>().join(" & ")).collect();
            Ok(format!("\\begin{{bmatrix}} {} \\end{{bmatrix}}", body.join(" \\\\ ")))
        }
        Value::Str(s) | Value::Char(s) => Ok(format!("\\text{{{}}}", tex_text(s))),
        Value::Sys(s) if s.is_siso() => {
            let (num, den) = s.tf_data().map_err(|e| e.to_string())?;
            let var = s.var();
            Ok(format!("\\frac{{{}}}{{{}}}", latex_poly(&num, var), latex_poly(&den, var)))
        }
        Value::Sys(_) => Err("a system with several inputs or outputs cannot be typeset; show one channel, e.g. G(1,1)".into()),
        other => Err(format!("a {} cannot be typeset; use a number, matrix, symbolic expression or text", other.type_name())),
    }
}

fn complex_latex(re: f64, im: f64) -> String {
    use crate::tex::latex_number;
    if im == 0.0 {
        return latex_number(re);
    }
    let imag = if im.abs() == 1.0 { String::new() } else { latex_number(im.abs()) };
    if re == 0.0 {
        return format!("{}{imag}i", if im < 0.0 { "-" } else { "" });
    }
    format!("{} {} {imag}i", latex_number(re), if im < 0.0 { '-' } else { '+' })
}

/// Text for `\text{…}`, with LaTeX's special characters escaped.
fn tex_text(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\backslash "),
            '{' | '}' | '$' | '&' | '#' | '_' | '%' => {
                out.push('\\');
                out.push(c);
            }
            '\n' => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sub(md: &str) -> (String, Vec<Problem>) {
        substitute_with(md, Mode::Export, |n| match n {
            "x" => Ok("\\frac{1}{2}".into()),
            "s.k" => Ok("3".into()),
            _ => Err(format!("{n} is not defined")),
        })
    }

    #[test]
    fn inline_math_and_display() {
        assert_eq!(sub("half is {{x}}.").0, "half is $\\frac{1}{2}$.");
        assert_eq!(sub("$$ y = {{ x }} $$").0, "$$ y = \\frac{1}{2} $$");
        assert_eq!(sub("$y = {{x}}$ and {{s.k}}").0, "$y = \\frac{1}{2}$ and $3$");
        assert_eq!(sub("$$\ny = {{x}}\n$$\n").0, "$$\ny = \\frac{1}{2}\n$$\n");
    }

    #[test]
    fn code_escapes_and_other_braces_are_kept() {
        for s in ["`{{x}}`", "``a `{{x}}` b``", "\\{{x}}", "{{ 1 + x }}", "{{}}", "{{x", "$\\{{x}}$"] {
            assert_eq!(sub(s).0, s, "{s}");
        }
        let fenced = "```numera\ny = {{x}}\n```\nthen {{x}}\n";
        assert_eq!(sub(fenced).0, "```numera\ny = {{x}}\n```\nthen $\\frac{1}{2}$\n");
        // a stray `$` does not swallow the next paragraph
        assert_eq!(sub("costs $5\n\nthen {{x}}").0, "costs $5\n\nthen $\\frac{1}{2}$");
    }

    #[test]
    fn missing_names() {
        let (s, p) = sub("a {{q}} b $c = {{q_1}}$");
        assert_eq!(s, "a {{q}} b $c = \\text{?q\\_1}$");
        assert_eq!(p.len(), 2);
        assert_eq!(p[0].name, "q");
        let (s, _) = substitute_with("a {{q}}", Mode::App, |_| Err(String::new()));
        assert_eq!(s, format!("a {HINT_OPEN}q{HINT_CLOSE}"));
    }

    #[test]
    fn values_in_the_workspace() {
        let mut it = Interpreter::new();
        let (_, e) = it.run("a = 0.5; B = [1 2; 3 4]; z = 2 - 1i; t = 'gain'; s.k = 1e-6; 7;");
        assert!(e.is_none(), "{e:?}");
        assert_eq!(lookup(&it, "a").unwrap(), "0.5");
        assert_eq!(lookup(&it, "B").unwrap(), "\\begin{bmatrix} 1 & 2 \\\\ 3 & 4 \\end{bmatrix}");
        assert_eq!(lookup(&it, "z").unwrap(), "2 - i");
        assert_eq!(lookup(&it, "t").unwrap(), "\\text{gain}");
        assert_eq!(lookup(&it, "s.k").unwrap(), "10^{-6}");
        assert!(lookup(&it, "s.q").unwrap_err().contains("no field q"));
        assert!(lookup(&it, "nope").unwrap_err().contains("not defined"));
        let (md, p) = substitute("A = {{B}}, {{ans}}", &it, Mode::Export);
        assert!(md.starts_with("A = $\\begin{bmatrix}"), "{md}");
        assert!(p.is_empty() || p[0].name == "ans");
    }
}
