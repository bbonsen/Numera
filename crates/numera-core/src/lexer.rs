//! Tokenizer for the m-style language.

use crate::error::{Error, Result};

#[derive(Clone, Debug, PartialEq)]
pub enum Tok {
    Num(f64),
    /// Imaginary literal: `4i` or `2.5j`.
    Imag(f64),
    Str(String),
    /// Double-quoted string literal (makes string arrays in `[...]`).
    DStr(String),
    Ident(String),
    Op(&'static str),
    Newline,
    Eof,
}

#[derive(Clone, Debug)]
pub struct Token {
    pub tok: Tok,
    pub line: usize,
    /// 1-based column (in characters) where the token starts.
    pub col: usize,
}

const OPS: &[&str] = &[
    "...", ".*", "./", ".\\", ".^", ".'", "==", "~=", "!=", "<=", ">=", "&&", "||", "+", "-", "*", "/", "\\",
    "^", "'", "<", ">", "&", "|", "!", "~", "=", ":", "(", ")", "[", "]", "{", "}", ",", ";", "@", "?", ".",
];

/// Commands whose arguments are raw words (`print -dpng plot.png`, `pkg install ../tools.zip`),
/// not expressions: paths may contain `/`, `.` and `-`.
const RAW_COMMANDS: &[&str] = &["print", "pkg", "addpath", "rmpath", "cd", "dir", "ls", "type", "what", "mkdir", "rmdir", "delete", "copyfile", "movefile", "fileattrib"];

fn ends_value(t: Option<&Token>) -> bool {
    matches!(
        t.map(|t| &t.tok),
        Some(Tok::Num(_) | Tok::Imag(_) | Tok::Str(_) | Tok::DStr(_) | Tok::Ident(_) | Tok::Op(")" | "]" | "}" | "'" | ".'"))
    )
}

pub fn tokenize(src: &str) -> Result<Vec<Token>> {
    let chars: Vec<char> = src.chars().collect();
    let mut toks: Vec<Token> = Vec::new();
    let mut i = 0;
    let mut line = 1;
    let mut line_start = 0;
    // Stack of open brackets: '[' / '{' make whitespace and newlines significant.
    let mut brackets: Vec<char> = Vec::new();
    let in_matrix = |b: &Vec<char>| matches!(b.last(), Some('[') | Some('{'));
    // Index of the `)` that closes an anonymous function's parameters (`@(v)`): the space
    // after it, as in `{1, @(v) v+1}`, starts the body and does not separate elements.
    let mut anon_close: Option<usize> = None;

    while i < chars.len() {
        let c = chars[i];
        let col = i + 1 - line_start;
        // Whitespace (not newline)
        if c == ' ' || c == '\t' || c == '\r' {
            let start = i;
            while i < chars.len() && matches!(chars[i], ' ' | '\t' | '\r') {
                i += 1;
            }
            let after_anon_params = anon_close.is_some_and(|k| k + 1 == toks.len());
            if in_matrix(&brackets) && ends_value(toks.last()) && !after_anon_params && i < chars.len() {
                let n = chars[i];
                let next2 = chars.get(i + 1).copied().unwrap_or(' ');
                let starts_value = n.is_ascii_alphanumeric()
                    || matches!(n, '_' | '(' | '[' | '{' | '\'' | '"' | '@' | '?')
                    || (n == '.' && next2.is_ascii_digit())
                    || (matches!(n, '+' | '-') && !matches!(next2, ' ' | '\t' | '='))
                    || (matches!(n, '!' | '~') && next2 != '=');
                if starts_value && start < i {
                    toks.push(Token { tok: Tok::Op(","), line, col });
                }
            }
            continue;
        }
        // Block comments: `%{` alone on a line up to a matching `%}` alone on a line (nested)
        if (c == '%' || c == '#') && block_mark(&chars, line_start, i) == Some('{') {
            let mut depth = 0;
            loop {
                // at the start of a line inside the comment
                let start = i;
                while i < chars.len() && chars[i] != '\n' {
                    i += 1;
                }
                let first = chars[start..i].iter().position(|ch| !ch.is_whitespace()).map(|k| start + k);
                match first.and_then(|f| block_mark(&chars, start, f)) {
                    Some('{') => depth += 1,
                    Some(_) => depth -= 1,
                    None => {}
                }
                if depth == 0 || i >= chars.len() {
                    break;
                }
                i += 1;
                line += 1;
                line_start = i;
            }
            continue;
        }
        // Comments
        if c == '%' || c == '#' {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if c == '\n' {
            if in_matrix(&brackets) {
                toks.push(Token { tok: Tok::Op(";"), line, col });
            } else if brackets.is_empty() {
                toks.push(Token { tok: Tok::Newline, line, col });
            }
            line += 1;
            i += 1;
            line_start = i;
            continue;
        }
        // Numbers
        if c.is_ascii_digit() || (c == '.' && chars.get(i + 1).is_some_and(|d| d.is_ascii_digit())) {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
                // stop before element-wise operators like `1.*x`
                if chars[i] == '.' && matches!(chars.get(i + 1), Some('*' | '/' | '\\' | '^' | '\'')) {
                    break;
                }
                i += 1;
            }
            if i < chars.len() && matches!(chars[i], 'e' | 'E') {
                let save = i;
                i += 1;
                if i < chars.len() && matches!(chars[i], '+' | '-') {
                    i += 1;
                }
                if i < chars.len() && chars[i].is_ascii_digit() {
                    while i < chars.len() && chars[i].is_ascii_digit() {
                        i += 1;
                    }
                } else {
                    i = save;
                }
            }
            let s: String = chars[start..i].iter().collect();
            let v: f64 = s.parse().map_err(|_| Error::msg(format!("Invalid number `{s}`")).at_line(line))?;
            // `4i`, `2.5j`: an imaginary literal, unless the letter starts a longer name
            if matches!(chars.get(i), Some('i' | 'j')) && !chars.get(i + 1).is_some_and(|c| c.is_alphanumeric() || *c == '_') {
                i += 1;
                toks.push(Token { tok: Tok::Imag(v), line, col });
                continue;
            }
            toks.push(Token { tok: Tok::Num(v), line, col });
            continue;
        }
        // Identifiers
        if c.is_alphabetic() || c == '_' {
            let start = i;
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            let word: String = chars[start..i].iter().collect();
            let at_statement_start = brackets.is_empty() && matches!(toks.last().map(|t| &t.tok), None | Some(Tok::Newline | Tok::Op(";" | ",")));
            toks.push(Token { tok: Tok::Ident(word.clone()), line, col });
            // `print -dpng plot.png`: the rest of the line is words (command syntax),
            // passed on as identifiers for the parser's command-syntax rule
            if at_statement_start && RAW_COMMANDS.contains(&word.as_str()) && matches!(chars.get(i), Some(' ' | '\t')) {
                let mut j = i;
                while matches!(chars.get(j), Some(' ' | '\t')) {
                    j += 1;
                }
                if chars.get(j).is_some_and(|&c| c == '-' || c.is_alphanumeric() || c == '.' || c == '/' || c == '_' || c == '*' || c == '~') && chars.get(j + 1) != Some(&'=') {
                    i = j;
                    while i < chars.len() && !matches!(chars[i], '\n' | ';' | ',' | '%' | '#') {
                        let s = i;
                        while i < chars.len() && !matches!(chars[i], ' ' | '\t' | '\r' | '\n' | ';' | ',' | '%' | '#') {
                            i += 1;
                        }
                        if i > s {
                            toks.push(Token { tok: Tok::Ident(chars[s..i].iter().collect()), line, col: s - line_start + 1 });
                        }
                        while matches!(chars.get(i), Some(' ' | '\t' | '\r')) {
                            i += 1;
                        }
                    }
                }
            }
            continue;
        }
        // Strings: "..." always; '...' unless it is a transpose
        let prev_ws = i > 0 && matches!(chars[i - 1], ' ' | '\t');
        // after a keyword such as `case` or `switch`, a quote starts text, not a transpose
        let after_keyword = matches!(toks.last().map(|t| &t.tok), Some(Tok::Ident(k)) if matches!(k.as_str(), "case" | "switch" | "if" | "elseif" | "while" | "until" | "return"));
        let is_transpose = c == '\'' && ends_value(toks.last()) && !after_keyword && !(prev_ws && in_matrix(&brackets));
        if c == '"' || (c == '\'' && !is_transpose) {
            let q = c;
            i += 1;
            let math = if q == '"' { math_spans(&chars, i) } else { Vec::new() };
            let mut s = String::new();
            loop {
                match chars.get(i) {
                    None | Some('\n') => return Err(Error::msg("Unterminated string").at_line(line)),
                    Some(&ch) if ch == q => {
                        if chars.get(i + 1) == Some(&q) {
                            s.push(q);
                            i += 2;
                        } else {
                            i += 1;
                            break;
                        }
                    }
                    Some('\\') if q == '"' && !(math.iter().any(|&(a, b)| a <= i && i < b) && chars.get(i + 1) != Some(&'"')) => {
                        let e = chars.get(i + 1).copied().unwrap_or('\\');
                        // TeX in plot text: `"\alpha"`, `"\theta"` and `"\nu"` stay as written, as in MATLAB
                        let word: String = chars[i + 1..].iter().take_while(|c| c.is_ascii_alphabetic()).collect();
                        if e.is_ascii_alphabetic() && (!matches!(e, 'n' | 't') || crate::tex::is_command(&word)) {
                            s.push('\\');
                            i += 1;
                            continue;
                        }
                        s.push(match e {
                            'n' => '\n',
                            't' => '\t',
                            other => other,
                        });
                        i += 2;
                    }
                    Some(&ch) => {
                        s.push(ch);
                        i += 1;
                    }
                }
            }
            toks.push(Token { tok: if q == '"' { Tok::DStr(s) } else { Tok::Str(s) }, line, col });
            continue;
        }
        // Operators
        let rest: String = chars[i..chars.len().min(i + 3)].iter().collect();
        let op = OPS
            .iter()
            .find(|op| rest.starts_with(**op))
            .ok_or_else(|| Error::msg(format!("Unexpected character `{c}`")).at_line(line))?;
        if *op == "..." {
            // line continuation
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            i += 1;
            line += 1;
            line_start = i;
            continue;
        }
        match *op {
            // '@' marks the parentheses of an anonymous function's parameter list
            "(" if matches!(toks.last().map(|t| &t.tok), Some(Tok::Op("@"))) => brackets.push('@'),
            "(" | "[" | "{" => brackets.push(c),
            // (the guard pops the bracket for both arms)
            ")" | "]" | "}" if brackets.pop() == Some('@') => anon_close = Some(toks.len()),
            ")" | "]" | "}" => {}
            _ => {}
        }
        // A `;` immediately followed by newline inside a matrix: avoid an empty row later
        toks.push(Token { tok: Tok::Op(op), line, col });
        i += op.len();
    }
    let col = i + 1 - line_start;
    toks.push(Token { tok: Tok::Newline, line, col });
    toks.push(Token { tok: Tok::Eof, line, col });
    Ok(toks)
}

/// `{` or `}` when the line from `line_start` holds only `%{`/`#{` or `%}`/`#}` (with
/// spaces), the comment sign being at `at`: a block comment's opening or closing line.
fn block_mark(chars: &[char], line_start: usize, at: usize) -> Option<char> {
    let blank = |r: &[char]| r.iter().all(|c| matches!(c, ' ' | '\t' | '\r'));
    let mark = *chars.get(at + 1)?;
    if !matches!(chars[at], '%' | '#') || !matches!(mark, '{' | '}') || !blank(&chars[line_start..at]) {
        return None;
    }
    let end = chars[at..].iter().position(|&c| c == '\n').map_or(chars.len(), |k| at + k);
    blank(&chars[at + 2..end]).then_some(mark)
}

/// Ranges of `$…$` math in a double-quoted string starting at `start`, as (open, close)
/// char indices. Inside them backslashes are kept as written, so LaTeX such as `"$\theta$"`
/// is not read as the escape `\t`. A `$` without a partner, or written `\$`, is not math.
fn math_spans(chars: &[char], start: usize) -> Vec<(usize, usize)> {
    let mut dollars = Vec::new();
    let mut i = start;
    while i < chars.len() {
        match chars[i] {
            '\\' => i += 2,
            '"' if chars.get(i + 1) == Some(&'"') => i += 2,
            '"' | '\n' => break,
            '$' => {
                dollars.push(i);
                i += if chars.get(i + 1) == Some(&'$') { 2 } else { 1 };
            }
            _ => i += 1,
        }
    }
    dollars.as_chunks::<2>().0.iter().map(|&[a, b]| (a, b)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn kinds(s: &str) -> Vec<Tok> {
        tokenize(s).unwrap().into_iter().map(|t| t.tok).collect()
    }
    #[test]
    fn matrix_whitespace() {
        let k = kinds("[1 -2]");
        assert_eq!(k[..5], [Tok::Op("["), Tok::Num(1.0), Tok::Op(","), Tok::Op("-"), Tok::Num(2.0)]);
        let k = kinds("[1 - 2]");
        assert_eq!(k[..5], [Tok::Op("["), Tok::Num(1.0), Tok::Op("-"), Tok::Num(2.0), Tok::Op("]")]);
    }
    #[test]
    fn transpose_vs_string() {
        let k = kinds("a' + 'x'");
        assert_eq!(k[..4], [Tok::Ident("a".into()), Tok::Op("'"), Tok::Op("+"), Tok::Str("x".into())]);
    }
}
