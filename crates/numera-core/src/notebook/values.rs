//! Values in text cells: `{{name}}` in the Markdown of a notebook shows the value of a
//! workspace variable as typeset math.
//!
//! - In running text, `{{x}}` becomes the inline formula `$…$` of the value.
//! - Inside math (`$…$` or `$$…$$`) it is replaced by the value's LaTeX, so
//!   `$$ f'(x) = {{df}} $$` is a display equation with the derivative in it.
//! - `{{ans}}` is the last result; `{{s.gain}}` reads a struct field.
//! - A number format may follow a colon: `{{g:.3f}}`, `{{x:.4g}}`, `{{x:%.2e}}`, `{{P:eng}}`,
//!   `{{R:si Ω}}` (an SI prefix and a unit), see [`NumFmt`].
//! - In code spans and fenced code blocks nothing is replaced; `\{{x}}` keeps the braces.
//!
//! [`value_latex_fmt`] is the one place that turns a value into LaTeX: `show`, `latex`,
//! `sprintf`'s `%tex` and `typeset on` (typeset results) use it too. Symbolic values use the
//! symbolic engine's LaTeX, numbers four decimals like the command window (`1.5 \times 10^{-6}`
//! for small and large ones) unless a format says otherwise, matrices a `bmatrix`, structs a
//! brace of `field = value` lines, cell arrays a braced grid, tables a grid under bold names,
//! transfer functions a fraction in `s` or `z`, zero-pole-gain models in factors, state-space
//! models as their equations, text `\text{…}`.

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

/// `name` or `name.field.field`, MATLAB identifiers, optionally followed by `:format`.
fn is_reference(s: &str) -> bool {
    let (name, spec) = s.split_once(':').unwrap_or((s, ""));
    !name.is_empty()
        && name.trim_end().split('.').all(|p| {
            let mut c = p.chars();
            c.next().is_some_and(|f| f.is_ascii_alphabetic()) && c.all(|x| x.is_ascii_alphanumeric() || x == '_')
        })
        && !spec.contains(['{', '}', '$', '\\', '`', '<', '>', '&', '"', '\n'])
}

/// The LaTeX of the variable (or field) `name` in the workspace. A number format may follow
/// a colon: `x:.3f`, `R:si Ω` (see [`NumFmt::parse`]).
pub fn lookup(it: &Interpreter, name: &str) -> Result<String, String> {
    let (name, fmt) = match name.split_once(':') {
        Some((n, spec)) => (n.trim(), NumFmt::parse(spec)?),
        None => (name, NumFmt::default()),
    };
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
    value_latex_fmt(v, &fmt).map_err(|e| format!("{path}: {e}"))
}

// ---------------------------------------------------------------- number formats

/// How numbers are written: the command window's short form, or a format such as `.3f`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Style {
    /// Up to four decimals, powers of ten for small and large numbers (`1.5 \times 10^{-6}`).
    #[default]
    Short,
    /// `f`: this many decimals.
    Fixed(usize),
    /// `e`: scientific, this many decimals in the mantissa.
    Sci(usize),
    /// `g` (or just `.N`): this many significant digits, scientific only when needed.
    Sig(usize),
    /// `eng`: a power of ten that is a multiple of three; `Some(n)` decimals, or up to three.
    Eng(Option<usize>),
    /// `si`: an SI prefix (k, M, µ, …) instead of the power of ten.
    Si(Option<usize>),
    /// `d`: rounded to a whole number.
    Int,
}

/// A number format with an optional unit, as written after the colon in `{{x:.3f}}` or given
/// to `show`, `latex` and `%tex`.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct NumFmt {
    pub style: Style,
    /// Written after the value in upright text (`\,\text{m/s}`); with `si` after the prefix.
    pub unit: Option<String>,
}

const FORMAT_HELP: &str = "use a format such as .3f (decimals), .4g (significant digits), .2e (scientific), eng, si or d, optionally followed by a unit: .1f mm";

impl NumFmt {
    /// Parse a format: Python style (`.3f`, `.4g`, `.2e`, `.5`), C style (`%.3f`, `%g`),
    /// `eng` and `si` (with optional decimals: `.2eng`, `.1si`) and `d`, then optionally a unit
    /// after a space: `.1f mm`, `si Hz`.
    pub fn parse(spec: &str) -> Result<NumFmt, String> {
        let spec = spec.trim();
        let (token, unit) = match spec.split_once(char::is_whitespace) {
            Some((t, u)) => (t, u.trim()),
            None => (spec, ""),
        };
        let unit = (!unit.is_empty()).then(|| unit.to_string());
        if token.is_empty() {
            return Ok(NumFmt { style: Style::Short, unit });
        }
        let t = token.strip_prefix('%').unwrap_or(token);
        // flags and a width are accepted as in printf, and ignored: math has no columns
        let t = t.trim_start_matches(['-', '+', ' ', '#', '0']);
        let t = t.trim_start_matches(|c: char| c.is_ascii_digit());
        let (prec, kind) = match t.strip_prefix('.') {
            Some(r) => {
                let digits = r.chars().take_while(char::is_ascii_digit).count();
                if digits == 0 {
                    return Err(format!("`{token}` is not a number format: {FORMAT_HELP}"));
                }
                (Some(r[..digits].parse::<usize>().map_err(|e| e.to_string())?.min(17)), &r[digits..])
            }
            None => (None, t),
        };
        let style = match kind {
            "f" | "F" => Style::Fixed(prec.unwrap_or(6)),
            "e" | "E" => Style::Sci(prec.unwrap_or(6)),
            "g" | "G" | "" if !kind.is_empty() || prec.is_some() => Style::Sig(prec.unwrap_or(6).max(1)),
            "eng" => Style::Eng(prec),
            "si" => Style::Si(prec),
            "d" | "i" | "u" if prec.is_none() => Style::Int,
            // a unit alone: `{{v:km/h}}` converts a quantity, keeps the number short
            _ if crate::units::Unit::parse(spec).is_ok() => return Ok(NumFmt { style: Style::Short, unit: Some(spec.to_string()) }),
            _ => return Err(format!("`{token}` is not a number format: {FORMAT_HELP}")),
        };
        Ok(NumFmt { style, unit })
    }

    /// The LaTeX for one number, without the unit (except with `si`, where the unit follows the prefix).
    pub fn number(&self, x: f64) -> String {
        if !x.is_finite() || self.style == Style::Short {
            return crate::tex::latex_number(x);
        }
        let x = if x == 0.0 { 0.0 } else { x }; // no -0
        match self.style {
            Style::Short => unreachable!(),
            Style::Fixed(p) => format!("{x:.p$}"),
            Style::Int => format!("{:.0}", x.round()),
            Style::Sci(p) => {
                let (m, e) = sci_parts(x, p);
                times_ten(&m, e, true)
            }
            Style::Sig(p) => {
                if x == 0.0 {
                    return "0".into();
                }
                let (m, e) = sci_parts(x, p - 1);
                if e < -4 || e >= p as i32 {
                    times_ten(&trim_zeros(&m), e, false)
                } else {
                    trim_zeros(&format!("{x:.*}", (p as i32 - 1 - e).max(0) as usize))
                }
            }
            Style::Eng(p) => {
                let (m, e) = eng_parts(x, p);
                times_ten(&m, e, false)
            }
            Style::Si(p) => {
                let (m, e) = eng_parts(x, p);
                let unit = self.unit.as_deref().unwrap_or("");
                match si_prefix(e) {
                    Some(pre) if pre.is_empty() && unit.is_empty() => m,
                    Some(pre) => format!("{m}\\,\\mathrm{{{pre}{}}}", unit_tex(unit)),
                    None if unit.is_empty() => times_ten(&m, e, false),
                    None => format!("{}\\,\\mathrm{{{}}}", times_ten(&m, e, false), unit_tex(unit)),
                }
            }
        }
    }

    /// `tex` with the unit after it (nothing to add for `si`, whose numbers carry it).
    fn with_unit(&self, tex: String) -> String {
        match (&self.unit, self.style) {
            (Some(u), s) if !matches!(s, Style::Si(_)) => format!("{tex}\\,\\mathrm{{{}}}", unit_tex(u)),
            _ => tex,
        }
    }
}

/// A unit for `\\mathrm{…}`: `m/s^2`, `kg m^2` (a space becomes a thin space).
fn unit_tex(u: &str) -> String {
    let mut out = String::new();
    for c in u.chars() {
        match c {
            '%' | '#' | '&' => {
                out.push('\\');
                out.push(c);
            }
            c if c.is_whitespace() => {
                if !out.ends_with("\\,") {
                    out.push_str("\\,");
                }
            }
            c => out.push(c),
        }
    }
    out
}

/// Mantissa with `p` decimals and the exponent: 12345 → ("1.23", 4) for p = 2.
fn sci_parts(x: f64, p: usize) -> (String, i32) {
    let s = format!("{x:.p$e}");
    let (m, e) = s.split_once('e').unwrap_or((&s, "0"));
    (m.to_string(), e.parse().unwrap_or(0))
}

/// Mantissa between 1 and 1000 and an exponent that is a multiple of three.
fn eng_parts(x: f64, p: Option<usize>) -> (String, i32) {
    if x == 0.0 {
        return (p.map_or("0".to_string(), |p| format!("{:.p$}", 0.0)), 0);
    }
    let mut e = (x.abs().log10().floor() as i32).div_euclid(3) * 3;
    let fmt = |m: f64| match p {
        Some(p) => format!("{m:.p$}"),
        None => trim_zeros(&format!("{m:.3}")),
    };
    let mut m = fmt(x / 10f64.powi(e));
    // rounding may give 1000.0: move to the next power
    if m.trim_start_matches('-').split('.').next().is_some_and(|i| i.len() > 3) {
        e += 3;
        m = fmt(x / 10f64.powi(e));
    }
    (m, e)
}

fn si_prefix(e: i32) -> Option<&'static str> {
    const P: [&str; 17] = ["y", "z", "a", "f", "p", "n", "µ", "m", "", "k", "M", "G", "T", "P", "E", "Z", "Y"];
    let i = e / 3 + 8;
    (e % 3 == 0 && (0..17).contains(&i)).then(|| P[i as usize])
}

/// `m \times 10^{e}`; with `keep` the power is written even when it is 10^0.
fn times_ten(m: &str, e: i32, keep: bool) -> String {
    if e == 0 && !keep {
        return m.to_string();
    }
    match m {
        "1" => format!("10^{{{e}}}"),
        "-1" => format!("-10^{{{e}}}"),
        _ => format!("{m} \\times 10^{{{e}}}"),
    }
}

fn trim_zeros(s: &str) -> String {
    if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s.to_string() }
}

// ---------------------------------------------------------------- values

/// LaTeX for a value, numbers written the short way. See [`value_latex_fmt`].
pub fn value_latex(v: &Value) -> Result<String, String> {
    value_latex_fmt(v, &NumFmt::default())
}

/// LaTeX for a value: symbolic expressions, numbers (real, complex, integer, logical, sparse),
/// matrices, text and string arrays, structs, cell arrays, tables, dates and durations, and
/// linear systems (transfer functions, zero-pole-gain, state space, PID). Numbers follow `fmt`.
pub fn value_latex_fmt(v: &Value, fmt: &NumFmt) -> Result<String, String> {
    if let Value::Quantity(q) = v {
        return crate::units::latex(q, fmt, |m, num| number_matrix(m, num));
    }
    let tex = inner_latex(v, fmt, 0)?;
    Ok(match v {
        // a unit belongs after numbers, not after text or a whole struct
        Value::Num(_) | Value::Bool(_) | Value::Typed(_) | Value::Complex(_) | Value::Sparse(_) => fmt.with_unit(tex),
        _ => tex,
    })
}

fn too_big(n: usize) -> Result<(), String> {
    if n > MAX_CELLS { Err(format!("{n} elements are too many to write out; show a part, e.g. x(1:5)")) } else { Ok(()) }
}

/// A grid of LaTeX cells (column-major, as values are stored) as a matrix environment.
fn grid(env: &str, rows: usize, cols: usize, cell: impl Fn(usize) -> String) -> String {
    let body: Vec<String> = (0..rows).map(|r| (0..cols).map(|c| cell(c * rows + r)).collect::<Vec<_>>().join(" & ")).collect();
    format!("\\begin{{{env}}} {} \\end{{{env}}}", body.join(" \\\\ "))
}

fn number_matrix(m: &crate::Matrix, num: impl Fn(f64) -> String) -> Result<String, String> {
    if m.is_nd() {
        return Err("an N-d array cannot be typeset; show a page, e.g. A(:,:,1)".into());
    }
    too_big(m.numel())?;
    Ok(match (m.rows, m.cols) {
        (1, 1) => num(m.data[0]),
        _ if m.is_empty() => "[\\,]".into(),
        (r, c) => grid("bmatrix", r, c, |k| num(m.data[k])),
    })
}

/// LaTeX for a value inside another one (`depth` > 0): what cannot be typeset there is shown
/// by its summary, as in the command window, instead of failing the whole value.
fn nested(v: &Value, fmt: &NumFmt, depth: usize) -> String {
    if depth > 3 {
        return format!("\\text{{{}}}", tex_text(&crate::containers::summary(v)));
    }
    inner_latex(v, fmt, depth + 1).unwrap_or_else(|_| format!("\\text{{{}}}", tex_text(&crate::containers::summary(v))))
}

fn inner_latex(v: &Value, fmt: &NumFmt, depth: usize) -> Result<String, String> {
    let num = |x: f64| fmt.number(x);
    match v {
        Value::Sym(m) => {
            too_big(m.numel())?;
            Ok(crate::symbolic::latex(m))
        }
        Value::Num(m) | Value::Bool(m) => number_matrix(m, num),
        Value::Quantity(q) => crate::units::latex(q, fmt, |m, num| number_matrix(m, num)),
        Value::Typed(t) => {
            let int = t.class.is_int() && fmt.style == Style::Short;
            number_matrix(&t.m, |x| if int { t.class.format(x) } else { num(x) })
        }
        Value::Sparse(_) => {
            let m = v.to_matrix().map_err(|e| e.to_string())?;
            number_matrix(&m, num)
        }
        Value::Complex(z) => {
            if z.re.is_nd() {
                return Err("an N-d array cannot be typeset; show a page, e.g. A(:,:,1)".into());
            }
            too_big(z.re.numel())?;
            let c = |k: usize| complex_latex(z.re.data[k], z.im.data[k], fmt);
            let (rows, cols) = (z.re.rows, z.re.cols);
            Ok(if rows * cols == 1 { c(0) } else { grid("bmatrix", rows, cols, c) })
        }
        Value::Str(s) | Value::Char(s) => Ok(format!("\\text{{{}}}", tex_text(s))),
        Value::CharMat(m) => {
            let rows = crate::value::char_rows(m);
            Ok(format!("\\begin{{matrix}} {} \\end{{matrix}}", rows.iter().map(|r| format!("\\text{{{}}}", tex_text(r))).collect::<Vec<_>>().join(" \\\\ ")))
        }
        Value::Strs(a) => {
            too_big(a.data.len())?;
            Ok(grid("bmatrix", a.rows, a.cols, |k| format!("\\text{{{}}}", tex_text(&a.data[k]))))
        }
        Value::Time(t) => {
            too_big(t.secs.numel())?;
            let texts = crate::time::texts(t);
            let text = |k: usize| format!("\\text{{{}}}", tex_text(&texts[k]));
            Ok(if t.secs.numel() == 1 { text(0) } else { grid("bmatrix", t.secs.rows, t.secs.cols, text) })
        }
        Value::Struct(s) => {
            if s.numel() != 1 {
                return Err(format!("a {}×{} struct array cannot be typeset; show one element, e.g. s(1)", s.rows, s.cols));
            }
            if s.fields.is_empty() {
                return Ok("\\{\\,\\}".into());
            }
            too_big(s.fields.len())?;
            let rows: Vec<String> = s.fields.iter().zip(&s.elems[0]).map(|(f, x)| format!("\\text{{{}}} = {}", tex_text(f), nested(x, fmt, depth))).collect();
            Ok(format!("\\begin{{cases}} {} \\end{{cases}}", rows.join(" \\\\ ")))
        }
        Value::Cell(c) => {
            too_big(c.data.len())?;
            if c.data.is_empty() {
                return Ok("\\{\\,\\}".into());
            }
            Ok(format!("\\left\\{{ {} \\right\\}}", grid("matrix", c.rows, c.cols, |k| nested(&c.data[k], fmt, depth))))
        }
        Value::Table(t) => {
            let rows = t.cols.first().map_or(0, |c| c.len());
            too_big((rows + 1) * t.cols.len())?;
            // a column with a unit: the unit under the name's heading, "v (km/h)"
            let head = |n: &String| match t.unit(n) {
                Some(u) => format!("\\mathbf{{\\text{{{}}}}}\\;({})", tex_text(n), u.latex()),
                None => format!("\\mathbf{{\\text{{{}}}}}", tex_text(n)),
            };
            let mut lines = vec![t.names.iter().map(head).collect::<Vec<_>>().join(" & ")];
            for r in 0..rows {
                let cells: Vec<String> = t
                    .cols
                    .iter()
                    .map(|c| match c {
                        crate::data::Column::Num(v) => num(v[r]),
                        crate::data::Column::Complex(re, im) => complex_latex(re[r], im[r], fmt),
                        other => format!("\\text{{{}}}", tex_text(&other.cell(r))),
                    })
                    .collect();
                lines.push(cells.join(" & "));
            }
            Ok(format!("\\begin{{matrix}} {} \\end{{matrix}}", lines.join(" \\\\ ")))
        }
        Value::Sys(s) => sys_latex(s, fmt),
        Value::Func(f) => Ok(format!("\\text{{{}}}", tex_text(&f.describe()))),
        other => Err(format!("a {} cannot be typeset; use a number, matrix, symbolic expression or text", other.type_name())),
    }
}

fn complex_latex(re: f64, im: f64, fmt: &NumFmt) -> String {
    if im == 0.0 {
        return fmt.number(re);
    }
    let imag = if im.abs() == 1.0 && fmt.style == Style::Short { String::new() } else { fmt.number(im.abs()) };
    if re == 0.0 {
        return format!("{}{imag}i", if im < 0.0 { "-" } else { "" });
    }
    format!("{} {} {imag}i", fmt.number(re), if im < 0.0 { '-' } else { '+' })
}

/// A polynomial (highest power first) in `var`, numbers through `num`.
fn poly_latex(p: &[f64], var: &str, num: &dyn Fn(f64) -> String) -> String {
    let n = p.len();
    let mut out = String::new();
    for (k, &c) in p.iter().enumerate() {
        if c == 0.0 {
            continue;
        }
        let power = n - 1 - k;
        let mag = c.abs();
        let coef = if mag == 1.0 && power > 0 { String::new() } else { num(mag) };
        let v = match power {
            0 => String::new(),
            1 => var.to_string(),
            _ => format!("{var}^{{{power}}}"),
        };
        let term = match (coef.is_empty(), v.is_empty()) {
            (true, _) => v,
            (false, true) => coef,
            (false, false) => format!("{coef} {v}"),
        };
        if out.is_empty() {
            if c < 0.0 {
                out.push('-');
            }
        } else {
            out.push_str(if c < 0.0 { " - " } else { " + " });
        }
        out.push_str(&term);
    }
    if out.is_empty() { "0".into() } else { out }
}

/// `\frac{num}{den}`, or just the numerator over 1.
fn fraction(n: &str, d: &str) -> String {
    if d == "1" { n.to_string() } else { format!("\\frac{{{n}}}{{{d}}}") }
}

/// A linear system as it is defined: a fraction, zeros and poles, state-space equations or a PID law.
fn sys_latex(s: &crate::control::Lti, fmt: &NumFmt) -> Result<String, String> {
    use crate::control::lti::{Model, PidForm};
    let var = s.var();
    let num = |x: f64| fmt.number(x);
    let poly = |p: &[f64]| poly_latex(p, var, &num);
    let tf = |n: &[f64], d: &[f64]| fraction(&poly(n), &poly(d));
    let discrete = s.is_discrete();
    let body = match &s.model {
        Model::Tf { num: n, den } => tf(n, den),
        Model::TfMat { rows, cols, num: n, den } => {
            too_big(rows * cols)?;
            grid("bmatrix", *rows, *cols, |k| tf(&n[k], &den[k]))
        }
        Model::Zpk { z, p, k } => {
            // real roots as (s - r), complex pairs as one quadratic factor
            let factors = |roots: &[(f64, f64)]| -> Vec<String> {
                let mut f: Vec<String> = Vec::new();
                for &(re, im) in roots {
                    let q = if im == 0.0 {
                        vec![1.0, -re]
                    } else if im > 0.0 {
                        vec![1.0, -2.0 * re, re * re + im * im]
                    } else {
                        continue;
                    };
                    let t = poly(&q);
                    f.push(if q.iter().filter(|c| **c != 0.0).count() > 1 { format!("({t})") } else { t });
                }
                f
            };
            let (zf, pf) = (factors(z), factors(p));
            let gain = if *k == 1.0 && !zf.is_empty() { String::new() } else if *k == -1.0 && !zf.is_empty() { "-".into() } else { num(*k) };
            let top = format!("{gain}{}{}", if gain.is_empty() || gain == "-" || zf.is_empty() { "" } else { " " }, zf.join(""));
            if pf.is_empty() { top } else { format!("\\frac{{{top}}}{{{}}}", pf.join("")) }
        }
        Model::Pid { kp, ki, kd, tf: tfil, form } => {
            if discrete {
                let (n, d) = s.tf_data().map_err(|e| e.to_string())?;
                tf(&n, &d)
            } else {
                let deriv = |kd: f64, tfil: f64| if tfil == 0.0 { format!("{} {var}", num(kd)) } else { format!("\\frac{{{} {var}}}{{{} {var} + 1}}", num(kd), num(tfil)) };
                match form {
                    PidForm::Standard if *kp != 0.0 => {
                        let mut parts = vec!["1".to_string()];
                        if *ki != 0.0 {
                            parts.push(format!("\\frac{{1}}{{{} {var}}}", num(kp / ki)));
                        }
                        if *kd != 0.0 {
                            parts.push(deriv(kd / kp, *tfil));
                        }
                        format!("{} \\left( {} \\right)", num(*kp), parts.join(" + "))
                    }
                    _ => {
                        let mut parts = Vec::new();
                        if *kp != 0.0 {
                            parts.push(num(*kp));
                        }
                        if *ki != 0.0 {
                            parts.push(format!("\\frac{{{}}}{{{var}}}", num(*ki)));
                        }
                        if *kd != 0.0 {
                            parts.push(deriv(*kd, *tfil));
                        }
                        if parts.is_empty() { "0".into() } else { parts.join(" + ") }
                    }
                }
            }
        }
        Model::Ss { a, b, c, d } => {
            let (x, xn, u, y) = if discrete { ("x_k", "x_{k+1}", "u_k", "y_k") } else { ("x", "\\dot{x}", "u", "y") };
            // M v + N w, leaving out zero terms and writing a 1×1 coefficient of ±1 as a sign
            let sum = |terms: &[(&crate::Matrix, &str)]| -> Result<String, String> {
                let mut out = String::new();
                for (m, v) in terms {
                    if m.data.iter().all(|e| *e == 0.0) {
                        continue;
                    }
                    let (neg, coef) = if m.is_scalar() {
                        let e = m.data[0];
                        (e < 0.0, if e.abs() == 1.0 { String::new() } else { format!("{} ", num(e.abs())) })
                    } else {
                        (false, format!("{} ", number_matrix(m, num)?))
                    };
                    match (out.is_empty(), neg) {
                        (true, true) => out.push('-'),
                        (false, true) => out.push_str(" - "),
                        (false, false) => out.push_str(" + "),
                        (true, false) => {}
                    }
                    out.push_str(&coef);
                    out.push_str(v);
                }
                Ok(if out.is_empty() { "0".into() } else { out })
            };
            if a.rows == 0 {
                format!("{y} = {}", sum(&[(d, u)])?)
            } else {
                format!("\\begin{{aligned}} {xn} &= {} \\\\ {y} &= {} \\end{{aligned}}", sum(&[(a, x), (b, u)])?, sum(&[(c, x), (d, u)])?)
            }
        }
        Model::Frd(_) => return Err("frequency-response data cannot be typeset; fit a model first, e.g. tfest(H, 2)".into()),
        Model::Lft { .. } => return Err("a system with internal delays cannot be typeset; approximate them with pade(sys, N)".into()),
        Model::Unc(_) | Model::URat { .. } => return Err("an uncertain system cannot be typeset; show its nominal model, e.g. G.NominalValue".into()),
    };
    // input and output delays
    let delay: f64 = s.in_delay.iter().chain(&s.out_delay).sum();
    if delay == 0.0 {
        return Ok(body);
    }
    if !s.is_siso() {
        return Err("a system with several inputs or outputs and time delays cannot be typeset; show one channel, e.g. G(1,1)".into());
    }
    let factor = if discrete { format!("{var}^{{-{}}}", (delay / s.ts).round()) } else { format!("e^{{-{} {var}}}", num(delay)) };
    Ok(match s.model {
        Model::Ss { .. } => format!("{body} \\quad \\text{{(delay {})}}", num(delay)),
        _ => format!("{factor} {body}"),
    })
}

// ---------------------------------------------------------------- typeset results

const GREEK: [&str; 30] = [
    "alpha", "beta", "gamma", "delta", "epsilon", "zeta", "eta", "theta", "iota", "kappa", "lambda", "mu", "nu", "xi", "pi", "rho", "sigma", "tau",
    "upsilon", "phi", "chi", "psi", "omega", "Gamma", "Delta", "Theta", "Lambda", "Pi", "Sigma", "Omega",
];

/// A variable name as math: `x`, `K_p` → `K_{p}`, `theta` → `\theta`, `gain` → `\mathit{gain}`.
pub fn name_latex(name: &str) -> String {
    let base = |b: &str| {
        if b.chars().count() == 1 {
            b.to_string()
        } else if GREEK.contains(&b) {
            format!("\\{b}")
        } else {
            format!("\\mathit{{{}}}", b.replace('_', "\\_"))
        }
    };
    match name.split_once('_') {
        Some((b, sub)) if !b.is_empty() && !sub.is_empty() && !sub.contains('_') && (b.len() == 1 || GREEK.contains(&b)) => {
            format!("{}_{{{}}}", base(b), if GREEK.contains(&sub) { format!("\\{sub}") } else if sub.len() == 1 { sub.to_string() } else { format!("\\mathrm{{{sub}}}") })
        }
        _ => base(name),
    }
}

impl Interpreter {
    /// How a result `name = …` is shown: as text, or with `typeset on` as a typeset formula
    /// (then the text is empty). Values that cannot be typeset are always shown as text.
    pub(crate) fn display_result(&mut self, name: &str, v: &Value) -> String {
        // an object whose class has a disp method shows itself
        if let Some(r) = self.display_object(name, v) {
            return r.err().map(|e| format!("{e}\n")).unwrap_or_default();
        }
        if self.typeset_results {
            if let Ok(tex) = value_latex(v) {
                self.push_formula(format!("{} = {tex}", name_latex(name)));
                return String::new();
            }
        }
        v.display(name)
    }

    /// `typeset on`/`off`: whether results are shown as typeset formulas.
    pub fn set_typeset_results(&mut self, on: bool) {
        self.typeset_results = on;
    }

    pub fn typeset_results(&self) -> bool {
        self.typeset_results
    }
}

/// Text for `\text{…}`, with LaTeX's special characters escaped.
pub fn tex_text(s: &str) -> String {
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
    fn f(spec: &str, x: f64) -> String {
        NumFmt::parse(spec).unwrap().number(x)
    }

    #[test]
    fn number_formats() {
        assert_eq!(f(".3f", 1.23456), "1.235");
        assert_eq!(f("%.2f", -0.004), "-0.00");
        assert_eq!(f(".2e", 12345.0), "1.23 \\times 10^{4}");
        assert_eq!(f("%e", 1.0), "1.000000 \\times 10^{0}");
        assert_eq!(f(".3g", 0.000012345), "1.23 \\times 10^{-5}");
        assert_eq!(f(".3", 2.0 / 3.0), "0.667");
        assert_eq!(f("%g", 100000.0), "100000");
        assert_eq!(f("%g", 1e6), "10^{6}");
        assert_eq!(f(".4g", 1234.6), "1235");
        assert_eq!(f("eng", 12345.0), "12.345 \\times 10^{3}");
        assert_eq!(f(".1eng", 0.00047), "470.0 \\times 10^{-6}");
        assert_eq!(f("eng", 999.9999), "10^{3}");
        assert_eq!(f("si", 4700.0), "4.7\\,\\mathrm{k}");
        assert_eq!(f(".2si Ω", 4700.0), "4.70\\,\\mathrm{kΩ}");
        assert_eq!(f("si Hz", 2.5e-6), "2.5\\,\\mathrm{µHz}");
        assert_eq!(f("si", 12.0), "12");
        assert_eq!(f("d", 2.6), "3");
        assert_eq!(f(".2f", f64::INFINITY), "\\infty");
        let mm = NumFmt::parse(".1f mm").unwrap();
        assert_eq!(mm.unit.as_deref(), Some("mm"));
        for bad in ["x", ".f", "%q", ".3d", "3"] {
            assert!(NumFmt::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn formats_in_text_cells() {
        let mut it = Interpreter::new();
        let (_, e) = it.run("g = 9.80665; v = [1 2.5]; R = 4700; z = 1.5 + 2i;");
        assert!(e.is_none(), "{e:?}");
        assert_eq!(lookup(&it, "g:.2f").unwrap(), "9.81");
        assert_eq!(lookup(&it, "g:.3g m/s^2").unwrap(), "9.81\\,\\mathrm{m/s^2}");
        assert_eq!(lookup(&it, "v:.1f").unwrap(), "\\begin{bmatrix} 1.0 & 2.5 \\end{bmatrix}");
        assert_eq!(lookup(&it, "R:si Ω").unwrap(), "4.7\\,\\mathrm{kΩ}");
        assert_eq!(lookup(&it, "z:.1f").unwrap(), "1.5 + 2.0i");
        assert!(lookup(&it, "g:.q").unwrap_err().contains("not a number format"));
        let (md, p) = substitute("g is {{g:.1f}} and {{ g : .2e }}, $$a = {{R:si Ω}}$$", &it, Mode::Export);
        assert!(p.is_empty(), "{p:?}");
        assert_eq!(md, "g is $9.8$ and $9.81 \\times 10^{0}$, $$a = 4.7\\,\\mathrm{kΩ}$$");
        // a format with odd characters is not a reference
        assert_eq!(substitute("{{g:<b>}}", &it, Mode::Export).0, "{{g:<b>}}");
    }

    #[test]
    fn more_kinds_of_values() {
        let mut it = Interpreter::new();
        let (_, e) = it.run(concat!(
            "s.k = 2; s.name = 'pump'; c = {1, 'a'; [1 2], {3}}; i8 = int8([1 -2]); b = [true false];\n",
            "Z = [1+2i, 3]; S = [\"ab\" \"c\"]; T = table(\"n\", [1 2], \"w\", \"x,y\");\n",
            "G = tf([1 2], [1 3 2]); H = zpk([-1], [-2, -1+1i, -1-1i], 3); P = ss(-1, 1, 2, 0);\n",
            "M = [tf(1, [1 1]), tf(2, [1 2])]; C = pid(1, 2, 0.5); D = tf(1, [1 1], 'InputDelay', 0.5); f = @(x) x.^2;\n",
            "sp = sparse([1 0; 0 2]); E = struct('a', {1, 2});\n",
            "P2 = ss([-1 2; 0 -3], [0; 1], [1 0], 0.5); P3 = ss(4); P4 = ss(-1, 1, 1, 0, 0.1);"
        ));
        assert!(e.is_none(), "{e:?}");
        let l = |n: &str| lookup(&it, n).unwrap_or_else(|e| panic!("{n}: {e}"));
        assert_eq!(l("s"), "\\begin{cases} \\text{k} = 2 \\\\ \\text{name} = \\text{pump} \\end{cases}");
        assert_eq!(l("c"), "\\left\\{ \\begin{matrix} 1 & \\text{a} \\\\ \\begin{bmatrix} 1 & 2 \\end{bmatrix} & \\left\\{ 3 \\right\\} \\end{matrix} \\right\\}".replace("\\left\\{ 3 \\right\\}", "\\left\\{ \\begin{matrix} 3 \\end{matrix} \\right\\}"));
        assert_eq!(l("i8"), "\\begin{bmatrix} 1 & -2 \\end{bmatrix}");
        assert_eq!(l("b"), "\\begin{bmatrix} 1 & 0 \\end{bmatrix}");
        assert_eq!(l("Z"), "\\begin{bmatrix} 1 + 2i & 3 \\end{bmatrix}");
        assert_eq!(l("S"), "\\begin{bmatrix} \\text{ab} & \\text{c} \\end{bmatrix}");
        assert_eq!(l("T"), "\\begin{matrix} \\mathbf{\\text{n}} & \\mathbf{\\text{w}} \\\\ 1 & \\text{x} \\\\ 2 & \\text{y} \\end{matrix}");
        assert_eq!(l("G"), "\\frac{s + 2}{s^{2} + 3 s + 2}");
        assert_eq!(l("H"), "\\frac{3 (s + 1)}{(s^{2} + 2 s + 2)(s + 2)}");
        assert_eq!(l("P"), "\\begin{aligned} \\dot{x} &= -x + u \\\\ y &= 2 x \\end{aligned}");
        assert_eq!(
            lookup(&it, "P2").unwrap(),
            "\\begin{aligned} \\dot{x} &= \\begin{bmatrix} -1 & 2 \\\\ 0 & -3 \\end{bmatrix} x + \\begin{bmatrix} 0 \\\\ 1 \\end{bmatrix} u \\\\ y &= \\begin{bmatrix} 1 & 0 \\end{bmatrix} x + 0.5 u \\end{aligned}"
        );
        assert_eq!(lookup(&it, "P3").unwrap(), "y = 4 u");
        assert_eq!(lookup(&it, "P4").unwrap(), "\\begin{aligned} x_{k+1} &= -x_k + u_k \\\\ y_k &= x_k \\end{aligned}");
        assert_eq!(l("M"), "\\begin{bmatrix} \\frac{1}{s + 1} & \\frac{2}{s + 2} \\end{bmatrix}");
        assert_eq!(l("C"), "1 + \\frac{2}{s} + 0.5 s");
        assert_eq!(l("D"), "e^{-0.5 s} \\frac{1}{s + 1}");
        assert_eq!(l("f"), "\\text{@(x) <anonymous>}");
        assert_eq!(l("sp"), "\\begin{bmatrix} 1 & 0 \\\\ 0 & 2 \\end{bmatrix}");
        assert!(lookup(&it, "E").unwrap_err().contains("struct array"));
        assert_eq!(lookup(&it, "G:.1f").unwrap(), "\\frac{s + 2.0}{s^{2} + 3.0 s + 2.0}");
    }
    #[test]
    fn show_latex_and_sprintf_tex() {
        let mut it = Interpreter::new();
        let (_, e) = it.run(concat!(
            "s.k = 2; G = tf(1, [1 1]); A = [1 2; 3 4]; g = 9.80665;\n",
            "a = latex(G); b = latex(A, '.1f'); c = latex([1 2 3], 's'); d = latex(g, 'si m/s^2');\n",
            "t1 = sprintf('G(s) = %tex, A = %tex.', G, A); t2 = sprintf('$K = %.2tex$', g); t3 = sprintf('%d and %tex', 4, [1 2]);\n",
            "show(s); show('G', G); show(g, '.2f'); show('g', g, '.3g m/s^2');"
        ));
        assert!(e.is_none(), "{e:?}");
        let str_of = |it: &Interpreter, n: &str| it.get_var(n).unwrap().as_str().unwrap().to_string();
        assert_eq!(str_of(&it, "a"), "\\frac{1}{s + 1}");
        assert_eq!(str_of(&it, "b"), "\\begin{bmatrix} 1.0 & 2.0 \\\\ 3.0 & 4.0 \\end{bmatrix}");
        assert_eq!(str_of(&it, "c"), "s^{2} + 2 s + 3");
        assert_eq!(str_of(&it, "d"), "9.807\\,\\mathrm{m/s^2}");
        assert_eq!(str_of(&it, "t1"), "G(s) = $\\frac{1}{s + 1}$, A = $\\begin{bmatrix} 1 & 2 \\\\ 3 & 4 \\end{bmatrix}$.");
        assert_eq!(str_of(&it, "t2"), "$K = 9.81$");
        assert_eq!(str_of(&it, "t3"), "4 and $\\begin{bmatrix} 1 & 2 \\end{bmatrix}$");
        let math: Vec<String> = it.take_figures().iter().filter_map(|f| f.math.clone()).collect();
        assert_eq!(math, ["\\begin{cases} \\text{k} = 2 \\end{cases}", "G = \\frac{1}{s + 1}", "9.81", "g = 9.81\\,\\mathrm{m/s^2}"]);
        // the format is reused for each element, as with other conversions
        let (_, e) = it.run("t4 = sprintf('%tex;', 1, 2);");
        assert!(e.is_none(), "{e:?}");
        assert_eq!(str_of(&it, "t4"), "$1$;$2$;");
        let (_, e) = it.run("sprintf('%tex', containers.Map());");
        assert!(e.unwrap().message.contains("%tex"));
    }
    #[test]
    fn typeset_results() {
        assert_eq!(name_latex("x"), "x");
        assert_eq!(name_latex("K_p"), "K_{p}");
        assert_eq!(name_latex("theta_0"), "\\theta_{0}");
        assert_eq!(name_latex("x_max"), "x_{\\mathrm{max}}");
        assert_eq!(name_latex("gain"), "\\mathit{gain}");
        assert_eq!(name_latex("my_long_name"), "\\mathit{my\\_long\\_name}");
        let mut it = Interpreter::new();
        let (out, e) = it.run("typeset on\nA = [1 2]\nm = containers.Map();\nm\nB = 3;\ntypeset off\nC = 4");
        assert!(e.is_none(), "{e:?}");
        let math: Vec<String> = it.take_figures().iter().filter_map(|f| f.math.clone()).collect();
        assert_eq!(math, ["A = \\begin{bmatrix} 1 & 2 \\end{bmatrix}"]);
        assert!(!out.contains("A ="), "{out}");
        assert!(out.contains("m =") && out.contains("C = 4"), "{out}");
    }
}

