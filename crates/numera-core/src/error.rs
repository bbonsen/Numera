use std::fmt;

/// A user-facing error with an optional hint, position and source line.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Error {
    pub message: String,
    pub hint: Option<String>,
    /// 1-based line of the statement that failed.
    pub line: Option<usize>,
    /// 1-based column (in characters) of the failing part of that line; `Some(0)` means
    /// "show the line without a caret".
    pub col: Option<usize>,
    /// Where the error came from beyond line and column (boxed to keep `Error` small).
    pub info: Box<ErrorInfo>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct ErrorInfo {
    /// Text of the failing line, for the caret display.
    pub source: Option<String>,
    /// File the line belongs to, when it is not the code being run (function files).
    pub file: Option<String>,
    /// Message identifier, e.g. `"myPkg:badInput"` from `error("myPkg:badInput", …)`.
    pub identifier: Option<String>,
    /// Functions the error passed through, innermost first.
    pub stack: Vec<String>,
}

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub fn msg(m: impl Into<String>) -> Self {
        Error { message: m.into(), ..Default::default() }
    }
    pub fn hint(mut self, h: impl Into<String>) -> Self {
        self.hint = Some(h.into());
        self
    }
    pub fn at_line(mut self, line: usize) -> Self {
        if self.line.is_none() {
            self.line = Some(line);
        }
        self
    }
    /// Record the column of the innermost failing expression. Ignored once the error has a
    /// line, so a column from a caller never lands on a line inside the called function.
    pub fn at_col(mut self, col: usize) -> Self {
        if self.line.is_none() && self.col.is_none() {
            self.col = Some(col);
        }
        self
    }
    /// Attach the source text of the failing line, taken from `src`.
    pub fn with_source(mut self, src: &str) -> Self {
        if self.info.source.is_none() {
            if let Some(l) = self.line {
                self.info.source = src.lines().nth(l.saturating_sub(1)).map(str::to_string);
            }
        }
        self
    }
    /// The message with the function context: `in f: in g: message`. Deep recursion is
    /// written once with a count: `in d (256 times): message`, `in a, b (128 times): …`.
    pub fn full_message(&self) -> String {
        let names: Vec<&str> = self.info.stack.iter().rev().map(String::as_str).collect();
        let mut s = String::new();
        let mut i = 0;
        while i < names.len() {
            // the shortest cycle of up to 4 functions that repeats here, and how often
            let (p, times) = (1..=4)
                .filter(|&p| i + 2 * p <= names.len())
                .map(|p| (p, 1 + (1..).take_while(|r| i + (r + 1) * p <= names.len() && names[i + r * p..i + (r + 1) * p] == names[i..i + p]).count()))
                .find(|&(_, times)| times > 2)
                .unwrap_or((1, 1));
            s.push_str("in ");
            s.push_str(&names[i..i + p].join(", "));
            if times > 1 {
                s.push_str(&format!(" ({times} times)"));
            }
            s.push_str(": ");
            i += p * times;
        }
        s.push_str(&self.message);
        s
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "error: {}", self.full_message())?;
        match (self.line, &self.info.file) {
            (Some(l), Some(file)) => write!(f, " (line {l} of {file})")?,
            (Some(l), None) => write!(f, " (line {l})")?,
            _ => {}
        }
        if let Some(src) = &self.info.source {
            let text: String = src.chars().map(|c| if c == '\t' { ' ' } else { c }).collect();
            let indent = text.chars().take_while(|c| *c == ' ').count();
            let shown = text.trim();
            if !shown.is_empty() {
                write!(f, "\n  {shown}")?;
                if let Some(c) = self.col.filter(|&c| c > indent && c - indent <= shown.chars().count() + 1) {
                    write!(f, "\n  {}^", " ".repeat(c - 1 - indent))?;
                }
            }
        }
        if let Some(h) = &self.hint {
            write!(f, "\n  hint: {h}")?;
        }
        Ok(())
    }
}

impl std::error::Error for Error {}
