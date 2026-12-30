//! TeX-style math, typeset straight to SVG.
//!
//! Text in plot titles, axis labels and legends may contain math between `$…$`, for example
//! `title('Step response of $G(s) = \frac{\omega_n^2}{s^2 + 2\zeta\omega_n s + \omega_n^2}$')`,
//! and `show()` typesets a formula on its own. The layout follows TeX's rules in simplified
//! form (atom classes and spacing, scripts, fractions, radicals, growing delimiters, matrices)
//! using estimated glyph widths. Strokes such as fraction bars, radicals, brackets and accents
//! are drawn as SVG shapes, so the result needs no LaTeX, browser or special font at render
//! time and looks the same in the app, in HTML and in exported files.
//!
//! Unknown commands are shown as written instead of failing, so a typo in a label never
//! stops a plot.

use crate::matrix::Matrix;
use std::fmt::Write;

const MATH_FONT: &str = "'STIX Two Math','Cambria Math','Latin Modern Math','Times New Roman',Times,serif";
const TEXT_FONT: &str = "system-ui,-apple-system,'Segoe UI',Helvetica,Arial,sans-serif";

/// Horizontal alignment of a label around its origin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anchor {
    Start,
    Middle,
    End,
}

// ============================================================ parsing

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Style {
    Italic,
    Upright,
    Bold,
    /// Ordinary text outside `$…$` (sans-serif, from the surrounding font).
    Plain,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Class {
    Ord,
    Bin,
    Rel,
    Open,
    Close,
    Punct,
    Op,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mark {
    Hat,
    Tilde,
    Dot,
    Ddot,
    Vec,
    Bar,
    Under,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ArrayKind {
    Matrix,
    Cases,
    Aligned,
}

#[derive(Clone, Debug)]
enum Node {
    Sym { s: String, style: Style, class: Class },
    /// Named operator (`\sin`, `\lim`) or large operator (`\sum`, `\int`).
    Op { s: String, big: bool, limits: bool },
    Group(Vec<Node>),
    Scripts { base: Box<Node>, sup: Option<Box<Node>>, sub: Option<Box<Node>> },
    Frac { num: Box<Node>, den: Box<Node>, bar: bool },
    Sqrt { index: Option<Box<Node>>, body: Box<Node> },
    Space(f64),
    Accent { body: Box<Node>, mark: Mark },
    Delim { left: char, right: char, body: Box<Node> },
    Array { rows: Vec<Vec<Node>>, left: char, right: char, kind: ArrayKind },
}

fn sym(s: &str, style: Style, class: Class) -> Node {
    Node::Sym { s: s.to_string(), style, class }
}

fn is_rel_char(c: char) -> bool {
    "=<>:≤≥≠≈≡∼≃≅∝≪≫∈∉∋⊂⊆⊃⊇→←↔⇒⇐⇔⟶⟹⟺↦⊥∥∣≔≐≜↑↓".contains(c)
}
fn is_bin_char(c: char) -> bool {
    "+−±∓×÷⋅∗⋆∘∙⊕⊗∪∩∧∨∖".contains(c)
}

fn char_node(c: char) -> Node {
    let (s, class) = match c {
        '-' => ("−".to_string(), Class::Bin),
        '*' => ("∗".to_string(), Class::Bin),
        ',' | ';' => (c.to_string(), Class::Punct),
        '(' | '[' | '⟨' | '⌊' | '⌈' => (c.to_string(), Class::Open),
        ')' | ']' | '⟩' | '⌋' | '⌉' | '!' | '?' => (c.to_string(), Class::Close),
        '\'' => ("′".to_string(), Class::Ord),
        _ if is_rel_char(c) => (c.to_string(), Class::Rel),
        _ if is_bin_char(c) => (c.to_string(), Class::Bin),
        _ => (c.to_string(), Class::Ord),
    };
    let upright_greek = ('Α'..='Ω').contains(&c);
    let style = if c.is_alphabetic() && !upright_greek { Style::Italic } else { Style::Upright };
    Node::Sym { s, style, class }
}

fn greek(name: &str) -> Option<(&'static str, Style)> {
    let lower = [
        ("alpha", "α"), ("beta", "β"), ("gamma", "γ"), ("delta", "δ"), ("epsilon", "ϵ"), ("varepsilon", "ε"),
        ("zeta", "ζ"), ("eta", "η"), ("theta", "θ"), ("vartheta", "ϑ"), ("iota", "ι"), ("kappa", "κ"),
        ("lambda", "λ"), ("mu", "μ"), ("nu", "ν"), ("xi", "ξ"), ("omicron", "ο"), ("pi", "π"), ("varpi", "ϖ"),
        ("rho", "ρ"), ("varrho", "ϱ"), ("sigma", "σ"), ("varsigma", "ς"), ("tau", "τ"), ("upsilon", "υ"),
        ("phi", "ϕ"), ("varphi", "φ"), ("chi", "χ"), ("psi", "ψ"), ("omega", "ω"),
    ];
    let upper = [
        ("Gamma", "Γ"), ("Delta", "Δ"), ("Theta", "Θ"), ("Lambda", "Λ"), ("Xi", "Ξ"), ("Pi", "Π"),
        ("Sigma", "Σ"), ("Upsilon", "Υ"), ("Phi", "Φ"), ("Psi", "Ψ"), ("Omega", "Ω"),
    ];
    if let Some((_, s)) = lower.iter().find(|(n, _)| *n == name) {
        return Some((s, Style::Italic));
    }
    upper.iter().find(|(n, _)| *n == name).map(|(_, s)| (*s, Style::Upright))
}

fn symbol(name: &str) -> Option<(&'static str, Class)> {
    use Class::*;
    const TABLE: &[(&str, &str, Class)] = &[
        // binary operators
        ("pm", "±", Bin), ("mp", "∓", Bin), ("times", "×", Bin), ("div", "÷", Bin), ("cdot", "⋅", Bin),
        ("ast", "∗", Bin), ("star", "⋆", Bin), ("circ", "∘", Bin), ("bullet", "∙", Bin), ("oplus", "⊕", Bin),
        ("otimes", "⊗", Bin), ("cup", "∪", Bin), ("cap", "∩", Bin), ("wedge", "∧", Bin), ("land", "∧", Bin),
        ("vee", "∨", Bin), ("lor", "∨", Bin), ("setminus", "∖", Bin),
        // relations and arrows
        ("le", "≤", Rel), ("leq", "≤", Rel), ("ge", "≥", Rel), ("geq", "≥", Rel), ("ne", "≠", Rel),
        ("neq", "≠", Rel), ("approx", "≈", Rel), ("equiv", "≡", Rel), ("sim", "∼", Rel), ("simeq", "≃", Rel),
        ("cong", "≅", Rel), ("propto", "∝", Rel), ("ll", "≪", Rel), ("gg", "≫", Rel), ("in", "∈", Rel),
        ("notin", "∉", Rel), ("ni", "∋", Rel), ("subset", "⊂", Rel), ("subseteq", "⊆", Rel),
        ("supset", "⊃", Rel), ("supseteq", "⊇", Rel), ("to", "→", Rel), ("rightarrow", "→", Rel),
        ("leftarrow", "←", Rel), ("gets", "←", Rel), ("leftrightarrow", "↔", Rel), ("Rightarrow", "⇒", Rel),
        ("Leftarrow", "⇐", Rel), ("Leftrightarrow", "⇔", Rel), ("iff", "⟺", Rel), ("implies", "⟹", Rel),
        ("longrightarrow", "⟶", Rel), ("mapsto", "↦", Rel), ("perp", "⊥", Rel), ("parallel", "∥", Rel),
        ("mid", "∣", Rel), ("coloneqq", "≔", Rel), ("doteq", "≐", Rel), ("triangleq", "≜", Rel),
        ("uparrow", "↑", Rel), ("downarrow", "↓", Rel),
        // ordinary symbols
        ("infty", "∞", Ord), ("partial", "∂", Ord), ("nabla", "∇", Ord), ("forall", "∀", Ord),
        ("exists", "∃", Ord), ("neg", "¬", Ord), ("lnot", "¬", Ord), ("emptyset", "∅", Ord),
        ("varnothing", "∅", Ord), ("hbar", "ℏ", Ord), ("ell", "ℓ", Ord), ("Re", "ℜ", Ord), ("Im", "ℑ", Ord),
        ("aleph", "ℵ", Ord), ("angle", "∠", Ord), ("triangle", "△", Ord), ("degree", "°", Ord),
        ("prime", "′", Ord), ("ldots", "…", Ord), ("dots", "…", Ord), ("cdots", "⋯", Ord), ("vdots", "⋮", Ord),
        ("ddots", "⋱", Ord), ("dagger", "†", Ord), ("top", "⊤", Ord), ("bot", "⊥", Ord), ("square", "□", Ord),
        ("checkmark", "✓", Ord),
        // delimiters used without \left
        ("langle", "⟨", Open), ("rangle", "⟩", Close), ("lfloor", "⌊", Open), ("rfloor", "⌋", Close),
        ("lceil", "⌈", Open), ("rceil", "⌉", Close), ("lvert", "|", Open), ("rvert", "|", Close),
        ("vert", "|", Ord), ("Vert", "‖", Ord), ("colon", ":", Punct),
    ];
    TABLE.iter().find(|(n, _, _)| *n == name).map(|(_, s, c)| (*s, *c))
}

const FUNCTIONS: &[&str] = &[
    "sin", "cos", "tan", "cot", "sec", "csc", "arcsin", "arccos", "arctan", "sinh", "cosh", "tanh", "coth",
    "exp", "log", "ln", "lg", "arg", "deg", "dim", "ker", "hom", "mod", "bmod",
];
const LIMIT_FUNCTIONS: &[&str] = &["lim", "liminf", "limsup", "max", "min", "sup", "inf", "det", "Pr", "gcd", "argmax", "argmin"];

fn big_operator(name: &str) -> Option<(&'static str, bool)> {
    const TABLE: &[(&str, &str, bool)] = &[
        ("sum", "∑", true), ("prod", "∏", true), ("coprod", "∐", true), ("bigcup", "⋃", true),
        ("bigcap", "⋂", true), ("bigoplus", "⨁", true), ("bigotimes", "⨂", true), ("int", "∫", false),
        ("iint", "∬", false), ("iiint", "∭", false), ("oint", "∮", false),
    ];
    TABLE.iter().find(|(n, _, _)| *n == name).map(|(_, s, l)| (*s, *l))
}

fn attach(base: Node, is_sup: bool, arg: Node) -> Node {
    match base {
        Node::Scripts { base, sup, sub } if (is_sup && sup.is_none()) || (!is_sup && sub.is_none()) => {
            if is_sup {
                Node::Scripts { base, sup: Some(Box::new(arg)), sub }
            } else {
                Node::Scripts { base, sup, sub: Some(Box::new(arg)) }
            }
        }
        other => {
            let (sup, sub) = if is_sup { (Some(Box::new(arg)), None) } else { (None, Some(Box::new(arg))) };
            Node::Scripts { base: Box::new(other), sup, sub }
        }
    }
}

struct Parser {
    c: Vec<char>,
    i: usize,
}

impl Parser {
    fn peek(&self) -> Option<char> {
        self.c.get(self.i).copied()
    }

    fn skip_ws(&mut self) {
        while self.peek().is_some_and(char::is_whitespace) {
            self.i += 1;
        }
    }

    /// True if the input is at `\name` (and the command name ends there).
    fn at_cmd(&self, name: &str) -> bool {
        if self.peek() != Some('\\') {
            return false;
        }
        let n: Vec<char> = name.chars().collect();
        let end = self.i + 1 + n.len();
        self.c.get(self.i + 1..end) == Some(&n[..]) && !self.c.get(end).is_some_and(|c| c.is_ascii_alphabetic())
    }

    fn at_stop(&self) -> bool {
        match self.peek() {
            None | Some('}') | Some('&') => true,
            Some('\\') => self.c.get(self.i + 1) == Some(&'\\') || self.at_cmd("end") || self.at_cmd("right"),
            _ => false,
        }
    }

    /// Reads `\name` (or `\` plus one symbol) and returns the name.
    fn cmd_name(&mut self) -> String {
        self.i += 1; // backslash
        let start = self.i;
        while self.peek().is_some_and(|c| c.is_ascii_alphabetic()) {
            self.i += 1;
        }
        if self.i == start && self.peek().is_some() {
            self.i += 1;
        }
        self.c[start..self.i].iter().collect()
    }

    /// `{raw text}` or a single character, without parsing.
    fn brace_raw(&mut self) -> String {
        self.skip_ws();
        if self.peek() != Some('{') {
            return self.peek().map(|c| {
                self.i += 1;
                c.to_string()
            }).unwrap_or_default();
        }
        self.i += 1;
        let mut depth = 1;
        let mut out = String::new();
        while let Some(c) = self.peek() {
            self.i += 1;
            match c {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                _ => {}
            }
            out.push(c);
        }
        out
    }

    fn list(&mut self) -> Vec<Node> {
        let mut out = Vec::new();
        loop {
            self.skip_ws();
            if self.at_stop() {
                break;
            }
            let c = self.peek().unwrap_or(' ');
            if c == '^' || c == '_' {
                self.i += 1;
                let arg = self.arg();
                let base = out.pop().unwrap_or(Node::Group(vec![]));
                out.push(attach(base, c == '^', arg));
                continue;
            }
            out.push(self.atom());
        }
        out
    }

    /// The argument of a command or script: `{group}`, `\command` or one character.
    fn arg(&mut self) -> Node {
        self.skip_ws();
        match self.peek() {
            None => Node::Group(vec![]),
            Some('{') | Some('\\') => self.atom(),
            Some(c) => {
                self.i += 1;
                char_node(c)
            }
        }
    }

    fn atom(&mut self) -> Node {
        let c = self.peek().unwrap_or(' ');
        match c {
            '{' => {
                self.i += 1;
                let l = self.list();
                if self.peek() == Some('}') {
                    self.i += 1;
                }
                Node::Group(l)
            }
            '\\' => self.command(),
            '~' => {
                self.i += 1;
                Node::Space(0.33)
            }
            '0'..='9' | '.' => {
                let start = self.i;
                while matches!(self.peek(), Some('0'..='9' | '.')) {
                    self.i += 1;
                }
                let s: String = self.c[start..self.i].iter().collect();
                sym(&s, Style::Upright, Class::Ord)
            }
            _ => {
                self.i += 1;
                char_node(c)
            }
        }
    }

    fn delim(&mut self) -> char {
        self.skip_ws();
        match self.peek() {
            Some('\\') => match self.cmd_name().as_str() {
                "{" | "lbrace" => '{',
                "}" | "rbrace" => '}',
                "|" | "Vert" => '‖',
                "vert" | "lvert" | "rvert" => '|',
                "langle" => '⟨',
                "rangle" => '⟩',
                "lfloor" => '⌊',
                "rfloor" => '⌋',
                "lceil" => '⌈',
                "rceil" => '⌉',
                _ => ' ',
            },
            Some('.') | None => {
                self.i += 1;
                ' '
            }
            Some(c) => {
                self.i += 1;
                c
            }
        }
    }

    fn command(&mut self) -> Node {
        let name = self.cmd_name();
        match name.as_str() {
            "frac" | "dfrac" | "tfrac" | "cfrac" => {
                let num = self.arg();
                let den = self.arg();
                Node::Frac { num: Box::new(num), den: Box::new(den), bar: true }
            }
            "binom" | "dbinom" | "tbinom" => {
                let num = self.arg();
                let den = self.arg();
                let f = Node::Frac { num: Box::new(num), den: Box::new(den), bar: false };
                Node::Delim { left: '(', right: ')', body: Box::new(f) }
            }
            "sqrt" => {
                self.skip_ws();
                let index = if self.peek() == Some('[') {
                    self.i += 1;
                    let start = self.i;
                    while self.peek().is_some_and(|c| c != ']') {
                        self.i += 1;
                    }
                    let src: String = self.c[start..self.i].iter().collect();
                    self.i += 1;
                    Some(Box::new(Node::Group(parse_math(&src))))
                } else {
                    None
                };
                let body = self.arg();
                Node::Sqrt { index, body: Box::new(body) }
            }
            "text" | "textrm" | "mbox" | "textnormal" | "textup" => sym(&self.brace_raw(), Style::Upright, Class::Ord),
            "textit" | "emph" => sym(&self.brace_raw(), Style::Italic, Class::Ord),
            "textbf" => sym(&self.brace_raw(), Style::Bold, Class::Ord),
            "mathrm" | "mathsf" | "mathtt" | "mathit" | "mathbf" | "boldsymbol" | "bm" | "mathbb" | "mathcal"
            | "mathscr" | "mathfrak" | "operatorname" => {
                let mut a = self.arg();
                restyle(&mut a, &name);
                if name == "operatorname" {
                    let s = flat_text(&a);
                    return Node::Op { s, big: false, limits: false };
                }
                a
            }
            "left" => {
                let left = self.delim();
                let body = self.list();
                let right = if self.at_cmd("right") {
                    self.cmd_name();
                    self.delim()
                } else {
                    ' '
                };
                Node::Delim { left, right, body: Box::new(Node::Group(body)) }
            }
            "begin" => {
                let env = self.brace_raw();
                self.array(&env)
            }
            "hat" | "widehat" => self.accent(Mark::Hat),
            "tilde" | "widetilde" => self.accent(Mark::Tilde),
            "dot" => self.accent(Mark::Dot),
            "ddot" => self.accent(Mark::Ddot),
            "vec" | "overrightarrow" => self.accent(Mark::Vec),
            "bar" | "overline" => self.accent(Mark::Bar),
            "underline" => self.accent(Mark::Under),
            "," | "thinspace" => Node::Space(0.167),
            ":" | ">" | "medspace" => Node::Space(0.222),
            ";" | "thickspace" => Node::Space(0.278),
            "!" => Node::Space(-0.167),
            " " => Node::Space(0.28),
            "quad" => Node::Space(1.0),
            "qquad" => Node::Space(2.0),
            "{" | "lbrace" => sym("{", Style::Upright, Class::Open),
            "}" | "rbrace" => sym("}", Style::Upright, Class::Close),
            "|" => sym("‖", Style::Upright, Class::Ord),
            "%" | "$" | "&" | "#" | "_" => sym(&name, Style::Upright, Class::Ord),
            "displaystyle" | "textstyle" | "scriptstyle" | "limits" | "nolimits" | "left." | "right." => Node::Space(0.0),
            _ => {
                if let Some((s, style)) = greek(&name) {
                    return sym(s, style, Class::Ord);
                }
                if let Some((s, class)) = symbol(&name) {
                    return sym(s, Style::Upright, class);
                }
                if FUNCTIONS.contains(&name.as_str()) {
                    return Node::Op { s: name, big: false, limits: false };
                }
                if LIMIT_FUNCTIONS.contains(&name.as_str()) {
                    let s = match name.as_str() {
                        "liminf" => "lim inf".to_string(),
                        "limsup" => "lim sup".to_string(),
                        "argmax" => "arg max".to_string(),
                        "argmin" => "arg min".to_string(),
                        _ => name,
                    };
                    return Node::Op { s, big: false, limits: true };
                }
                if let Some((s, limits)) = big_operator(&name) {
                    return Node::Op { s: s.to_string(), big: true, limits };
                }
                // Unknown: show it as written.
                sym(&format!("\\{name}"), Style::Upright, Class::Ord)
            }
        }
    }

    fn accent(&mut self, mark: Mark) -> Node {
        let body = self.arg();
        Node::Accent { body: Box::new(body), mark }
    }

    fn array(&mut self, env: &str) -> Node {
        if env == "array" {
            self.brace_raw(); // column spec
        }
        let mut rows: Vec<Vec<Node>> = Vec::new();
        let mut row: Vec<Node> = Vec::new();
        loop {
            let cell = self.list();
            row.push(Node::Group(cell));
            match self.peek() {
                Some('&') => self.i += 1,
                Some('\\') if self.c.get(self.i + 1) == Some(&'\\') => {
                    self.i += 2;
                    rows.push(std::mem::take(&mut row));
                }
                Some('\\') if self.at_cmd("end") => {
                    self.cmd_name();
                    self.brace_raw();
                    break;
                }
                Some('\\') => {
                    self.cmd_name(); // a stray \right
                }
                Some(_) => self.i += 1, // a stray }
                None => break,
            }
        }
        let empty = |r: &Vec<Node>| r.iter().all(|n| matches!(n, Node::Group(g) if g.is_empty()));
        if !row.is_empty() && !empty(&row) {
            rows.push(row);
        }
        while rows.last().is_some_and(empty) {
            rows.pop();
        }
        let (left, right, kind) = match env {
            "pmatrix" => ('(', ')', ArrayKind::Matrix),
            "bmatrix" => ('[', ']', ArrayKind::Matrix),
            "Bmatrix" => ('{', '}', ArrayKind::Matrix),
            "vmatrix" => ('|', '|', ArrayKind::Matrix),
            "Vmatrix" => ('‖', '‖', ArrayKind::Matrix),
            "cases" => ('{', ' ', ArrayKind::Cases),
            "aligned" | "align" | "align*" | "split" | "alignat" | "eqnarray" => (' ', ' ', ArrayKind::Aligned),
            _ => (' ', ' ', ArrayKind::Matrix),
        };
        Node::Array { rows, left, right, kind }
    }
}

fn restyle(n: &mut Node, how: &str) {
    match n {
        Node::Sym { s, style, .. } => {
            *style = match how {
                "mathit" => Style::Italic,
                "mathbf" | "boldsymbol" | "bm" | "mathfrak" => Style::Bold,
                _ => Style::Upright,
            };
            if how == "mathbb" {
                *s = s.chars().map(double_struck).collect();
            } else if how == "mathcal" || how == "mathscr" {
                *s = s.chars().map(calligraphic).collect();
            }
        }
        Node::Group(v) => v.iter_mut().for_each(|x| restyle(x, how)),
        Node::Scripts { base, .. } => restyle(base, how),
        Node::Accent { body, .. } => restyle(body, how),
        _ => {}
    }
}

fn double_struck(c: char) -> char {
    match c {
        'R' => 'ℝ', 'C' => 'ℂ', 'N' => 'ℕ', 'Z' => 'ℤ', 'Q' => 'ℚ', 'P' => 'ℙ', 'H' => 'ℍ',
        'A'..='Z' => char::from_u32(0x1D538 + (c as u32 - 'A' as u32)).unwrap_or(c),
        _ => c,
    }
}

fn calligraphic(c: char) -> char {
    match c {
        'B' => 'ℬ', 'E' => 'ℰ', 'F' => 'ℱ', 'H' => 'ℋ', 'I' => 'ℐ', 'L' => 'ℒ', 'M' => 'ℳ', 'R' => 'ℛ',
        'A'..='Z' => char::from_u32(0x1D49C + (c as u32 - 'A' as u32)).unwrap_or(c),
        _ => c,
    }
}

fn flat_text(n: &Node) -> String {
    match n {
        Node::Sym { s, .. } | Node::Op { s, .. } => s.clone(),
        Node::Group(v) => v.iter().map(flat_text).collect(),
        _ => String::new(),
    }
}

fn parse_math(src: &str) -> Vec<Node> {
    let mut p = Parser { c: src.chars().collect(), i: 0 };
    let mut out = Vec::new();
    loop {
        out.extend(p.list());
        match p.peek() {
            None => break,
            Some('}') => {
                p.i += 1;
                out.push(sym("}", Style::Upright, Class::Close));
            }
            Some('&') => {
                p.i += 1;
                out.push(Node::Space(1.0));
            }
            Some(_) => {
                if p.c.get(p.i + 1) == Some(&'\\') {
                    p.i += 2;
                    out.push(Node::Space(1.0));
                } else {
                    let name = p.cmd_name();
                    if name == "right" {
                        let d = p.delim();
                        if d != ' ' {
                            out.push(char_node(d));
                        }
                    } else {
                        p.brace_raw(); // stray \end{...}
                    }
                }
            }
        }
    }
    out
}

/// Splits text into (is_math, content) runs at unescaped `$` (or `$$`) pairs.
/// An unmatched `$` is kept as literal text, and `\$` is a literal dollar sign.
fn split_dollars(s: &str) -> Vec<(bool, String)> {
    let c: Vec<char> = s.chars().collect();
    // positions of delimiters
    let mut delims: Vec<(usize, usize)> = Vec::new();
    let mut i = 0;
    while i < c.len() {
        if c[i] == '\\' && c.get(i + 1) == Some(&'$') {
            i += 2;
            continue;
        }
        if c[i] == '$' {
            let len = if c.get(i + 1) == Some(&'$') { 2 } else { 1 };
            delims.push((i, len));
            i += len;
            continue;
        }
        i += 1;
    }
    if delims.len() % 2 == 1 {
        delims.pop();
    }
    let unescape = |t: &[char], math: bool| -> String {
        if math {
            t.iter().collect()
        } else {
            t.iter().collect::<String>().replace("\\$", "$")
        }
    };
    let mut out = Vec::new();
    let mut pos = 0;
    for pair in delims.chunks(2) {
        let (open, olen) = pair[0];
        let (close, clen) = pair[1];
        if open > pos {
            out.push((false, unescape(&c[pos..open], false)));
        }
        out.push((true, unescape(&c[open + olen..close], true)));
        pos = close + clen;
    }
    if pos < c.len() {
        out.push((false, unescape(&c[pos..], false)));
    }
    out
}

/// Splits text into (is_math, content) runs at `$…$` pairs, as labels and `show()` read them.
pub fn split_math(s: &str) -> Vec<(bool, String)> {
    split_dollars(s)
}

/// True if `s` contains a `$…$` math span.
pub fn has_math(s: &str) -> bool {
    split_dollars(s).iter().any(|(m, _)| *m)
}

/// Splits `s` at `sep`, except inside `$…$` and `{…}` (for comma-separated legends).
pub fn split_outside_math(s: &str, sep: char) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let (mut math, mut depth, mut prev) = (false, 0i32, ' ');
    for c in s.chars() {
        match c {
            '$' if prev != '\\' => math = !math,
            '{' => depth += 1,
            '}' => depth -= 1,
            _ => {}
        }
        if c == sep && !math && depth <= 0 {
            out.push(std::mem::take(&mut cur));
        } else {
            cur.push(c);
        }
        prev = c;
    }
    out.push(cur);
    out
}

// ============================================================ layout

#[derive(Clone, Copy, Debug)]
struct Env {
    size: f64,
    level: u8,
    display: bool,
}

impl Env {
    fn script(self) -> Env {
        let f = if self.level == 0 { 0.7 } else { 0.8 };
        Env { size: self.size * f, level: self.level + 1, display: false }
    }
    fn frac_part(self) -> Env {
        if self.display {
            Env { display: false, ..self }
        } else {
            Env { size: self.size * 0.8, level: self.level + 1, display: false }
        }
    }
    fn stroke(self) -> f64 {
        (0.055 * self.size).max(0.8)
    }
}

#[derive(Clone, Debug)]
enum Item {
    /// `look` is set for TeX text runs (bold, italic or coloured plain text).
    Text { x: f64, y: f64, s: String, size: f64, style: Style, w: f64, look: Option<Box<Look>> },
    /// Filled rectangle; `y` is the bottom edge.
    Rule { x: f64, y: f64, w: f64, h: f64 },
    Line { pts: Vec<(f64, f64)>, width: f64 },
    Dot { x: f64, y: f64, r: f64 },
}

/// A laid-out box: width, ascent and descent; items are relative to the left end of the
/// baseline, with y pointing up.
#[derive(Clone, Debug, Default)]
struct Bx {
    w: f64,
    a: f64,
    d: f64,
    items: Vec<Item>,
}

impl Bx {
    fn place(&mut self, child: Bx, dx: f64, dy: f64) {
        self.a = self.a.max(child.a + dy);
        self.d = self.d.max(child.d - dy);
        for mut it in child.items {
            match &mut it {
                Item::Text { x, y, .. } | Item::Rule { x, y, .. } | Item::Dot { x, y, .. } => {
                    *x += dx;
                    *y += dy;
                }
                Item::Line { pts, .. } => pts.iter_mut().for_each(|p| {
                    p.0 += dx;
                    p.1 += dy;
                }),
            }
            self.items.push(it);
        }
    }
    fn append(&mut self, child: Bx) {
        let (w, x) = (child.w, self.w);
        self.place(child, x, 0.0);
        self.w += w;
    }
}

fn glyph_w(c: char, style: Style) -> f64 {
    if style == Style::Plain {
        return match c {
            'i' | 'j' | 'l' | '\'' | '.' | ',' | ':' | ';' | '|' | '!' => 0.24,
            'f' | 't' | 'r' | 'I' | '(' | ')' | '[' | ']' | '-' | '/' => 0.33,
            ' ' => 0.28,
            'm' | 'M' => 0.83,
            'w' => 0.72,
            'W' => 0.94,
            'A'..='Z' => 0.68,
            'a'..='z' => 0.55,
            '0'..='9' => 0.56,
            _ => 0.6,
        };
    }
    let w = match c {
        '\u{300}'..='\u{36f}' => 0.0,
        'i' | 'j' | 'l' | '!' | '|' | '.' | ',' | ';' | ':' | '\'' | '′' | '∣' => 0.28,
        'f' | 't' | 'r' | 'I' | 'J' | '(' | ')' | '[' | ']' | '{' | '}' | '/' | ' ' | '⟨' | '⟩' | '⌊' | '⌋' | '⌈' | '⌉' => 0.34,
        '∫' | '∬' | '∭' | '∮' => 0.45,
        'm' | 'M' | 'W' | 'w' | '…' | '⋯' | '∞' | '%' | '@' => 0.82,
        'A'..='Z' => 0.67,
        '0'..='9' | '#' | '$' | '?' | 'a'..='z' => 0.5,
        '→' | '←' | '↔' | '⇒' | '⇐' | '⇔' | '⟶' | '⟹' | '⟺' | '↦' => 1.0,
        '⋅' | '∙' | '∘' => 0.3,
        'α'..='ω' | 'ϑ' | 'ϕ' | 'ϵ' | 'ϱ' | 'ϖ' => 0.55,
        'Α'..='Ω' => 0.68,
        c if is_rel_char(c) || is_bin_char(c) => 0.7,
        _ => 0.62,
    };
    if style == Style::Bold { w * 1.08 } else { w }
}

/// (ascent, descent) of a character in em.
fn glyph_ad(c: char) -> (f64, f64) {
    let a = if c.is_ascii_lowercase() && !"bdfhklt".contains(c) || "αγεϵικνοπρσςτυχω".contains(c) {
        0.46
    } else if is_rel_char(c) || is_bin_char(c) {
        0.55
    } else {
        0.7
    };
    let d = if "gjpqy(),;[]{}|/∫βζξφϕψμηρχς⟨⟩∣‖".contains(c) { 0.21 } else { 0.0 };
    (a, d)
}

fn text_box(s: &str, size: f64, style: Style) -> Bx {
    let (mut w, mut a, mut d) = (0.0, 0.0f64, 0.0f64);
    for c in s.chars() {
        w += glyph_w(c, style);
        let (ca, cd) = glyph_ad(c);
        a = a.max(ca);
        d = d.max(cd);
    }
    let w = w * size;
    Bx {
        w,
        a: a * size,
        d: d * size,
        items: vec![Item::Text { x: 0.0, y: 0.0, s: s.to_string(), size, style, w, look: None }],
    }
}

fn class_of(n: &Node) -> Option<Class> {
    match n {
        Node::Space(_) => None,
        Node::Sym { class, .. } => Some(*class),
        Node::Op { .. } => Some(Class::Op),
        Node::Scripts { base, .. } => class_of(base).or(Some(Class::Ord)),
        _ => Some(Class::Ord),
    }
}

fn spacing(prev: Option<Class>, cur: Class, script: bool) -> f64 {
    use Class::*;
    let Some(prev) = prev else { return 0.0 };
    match (prev, cur) {
        (Rel, Rel) | (Open, _) | (_, Close) | (_, Punct) => 0.0,
        (Rel, _) | (_, Rel) if !script => 0.278,
        (Bin, _) | (_, Bin) if !script => 0.222,
        (Punct, _) => 0.167,
        (Op, Ord) | (Ord, Op) | (Close, Op) | (Op, Op) => 0.167,
        _ => 0.0,
    }
}

fn hlist(nodes: &[Node], env: Env) -> Bx {
    let mut out = Bx::default();
    let mut prev: Option<Class> = None;
    let mut prev_italic = false;
    for (k, n) in nodes.iter().enumerate() {
        if let Node::Space(em) = n {
            out.w += em * env.size;
            continue;
        }
        let mut cls = class_of(n).unwrap_or(Class::Ord);
        if cls == Class::Bin {
            let next = nodes[k + 1..].iter().find_map(class_of);
            let unary = matches!(prev, None | Some(Class::Bin | Class::Rel | Class::Open | Class::Punct | Class::Op));
            if unary || matches!(next, None | Some(Class::Rel | Class::Close | Class::Punct)) {
                cls = Class::Ord;
            }
        }
        out.w += spacing(prev, cls, env.level > 0) * env.size;
        // italic correction: a slanted letter leans into an upright glyph after it
        if prev_italic && !starts_italic(n) {
            out.w += 0.07 * env.size;
        }
        out.append(layout(n, env));
        prev = Some(cls);
        prev_italic = is_single_italic(n) && cls != Class::Op;
    }
    out
}

fn starts_italic(n: &Node) -> bool {
    match n {
        Node::Sym { style, .. } => *style == Style::Italic,
        Node::Group(v) => v.first().is_some_and(starts_italic),
        Node::Scripts { base, .. } => starts_italic(base),
        _ => false,
    }
}

fn is_single_italic(n: &Node) -> bool {
    match n {
        Node::Sym { s, style, .. } => *style == Style::Italic && s.chars().count() == 1,
        Node::Group(v) => v.len() == 1 && is_single_italic(&v[0]),
        _ => false,
    }
}

fn layout(n: &Node, env: Env) -> Bx {
    let s = env.size;
    match n {
        Node::Sym { s: text, style, .. } => text_box(text, s, *style),
        Node::Space(em) => Bx { w: em * s, ..Default::default() },
        Node::Group(v) => hlist(v, env),
        Node::Op { s: text, big, .. } => {
            if !*big {
                return text_box(text, s, Style::Upright);
            }
            let gs = s * if env.display { 1.6 } else { 1.3 };
            let axis = 0.25 * s;
            let base_y = axis - 0.3 * gs;
            let mut g = text_box(text, gs, Style::Upright);
            g.a = 0.0;
            g.d = 0.0;
            let mut out = Bx { w: g.w, a: base_y + 0.8 * gs, d: -(base_y - 0.22 * gs), items: vec![] };
            out.place(g, 0.0, base_y);
            out
        }
        Node::Scripts { base, sup, sub } => {
            let b = layout(base, env);
            let limits = env.display && matches!(**base, Node::Op { limits: true, .. });
            let se = env.script();
            let sp = sup.as_ref().map(|x| layout(x, se));
            let sb = sub.as_ref().map(|x| layout(x, se));
            if limits {
                let w = b.w.max(sp.as_ref().map_or(0.0, |x| x.w)).max(sb.as_ref().map_or(0.0, |x| x.w));
                let (ba, bd) = (b.a, b.d);
                let mut out = Bx { w, ..Default::default() };
                out.place(b.clone(), (w - b.w) / 2.0, 0.0);
                if let Some(p) = sp {
                    let y = ba + 0.12 * s + p.d;
                    out.place(p.clone(), (w - p.w) / 2.0, y);
                }
                if let Some(q) = sb {
                    let y = -(bd + 0.12 * s + q.a);
                    out.place(q.clone(), (w - q.w) / 2.0, y);
                }
                return out;
            }
            // italic correction: scripts on a slanted glyph start further right
            let ic = match &**base {
                Node::Op { big: true, .. } => 0.3 * s,
                b if is_single_italic(b) => 0.06 * s,
                _ => 0.0,
            };
            let mut u = (0.42 * s).max(b.a - 0.3 * s);
            let mut v = (0.2 * s).max(b.d + 0.05 * s);
            if let (Some(p), Some(q)) = (&sp, &sb) {
                v = v.max(0.25 * s);
                let gap = (u - p.d) - (q.a - v);
                if gap < 0.12 * s {
                    u += 0.12 * s - gap;
                }
            }
            let x0 = b.w;
            let mut out = b;
            let mut extra: f64 = 0.0;
            if let Some(p) = sp {
                extra = extra.max(p.w + ic);
                out.place(p, x0 + ic, u);
            }
            if let Some(q) = sb {
                extra = extra.max(q.w);
                out.place(q, x0, -v);
            }
            out.w = x0 + extra + 0.04 * s;
            out
        }
        Node::Frac { num, den, bar } => {
            let pe = env.frac_part();
            let nb = layout(num, pe);
            let db = layout(den, pe);
            let axis = 0.25 * s;
            let t = env.stroke();
            let gap = if env.display { 0.18 * s } else { 0.12 * s };
            let pad = 0.12 * s;
            let w = nb.w.max(db.w) + 2.0 * pad;
            let yn = axis + t / 2.0 + gap + nb.d;
            let yd = axis - t / 2.0 - gap - db.a;
            let mut out = Bx { w, ..Default::default() };
            let (nw, dw) = (nb.w, db.w);
            out.place(nb, (w - nw) / 2.0, yn);
            out.place(db, (w - dw) / 2.0, yd);
            if *bar {
                out.items.push(Item::Rule { x: pad * 0.5, y: axis - t / 2.0, w: w - pad, h: t });
            }
            out
        }
        Node::Sqrt { index, body } => {
            let b = layout(body, env);
            let t = env.stroke();
            let gap = 0.12 * s;
            let top = b.a.max(0.62 * s) + gap;
            let bot = -(b.d.max(0.12 * s));
            let h = top - bot;
            let idx = index.as_ref().map(|x| layout(x, Env { size: s * 0.55, level: env.level + 2, display: false }));
            let shift = idx.as_ref().map_or(0.0, |i| (i.w - 0.25 * s).max(0.0));
            let rw = 0.55 * s;
            let x = shift;
            let pts = vec![
                (x + 0.02 * s, bot + 0.45 * h),
                (x + 0.13 * s, bot + 0.52 * h),
                (x + 0.3 * s, bot),
                (x + rw, top),
                (x + rw + b.w + 0.1 * s, top),
            ];
            let bw = b.w;
            let mut out = Bx { w: x + rw + bw + 0.16 * s, a: top + t, d: -bot, items: vec![Item::Line { pts, width: t }] };
            out.place(b, x + rw + 0.05 * s, 0.0);
            if let Some(i) = idx {
                let y = bot + 0.6 * h + i.d;
                out.place(i, 0.0, y);
            }
            out
        }
        Node::Accent { body, mark } => {
            let b = layout(body, env);
            let t = env.stroke();
            let single = is_single_italic(body) || matches!(&**body, Node::Sym { s, .. } if s.chars().count() == 1);
            let skew = if is_single_italic(body) { 0.08 * s } else { 0.0 };
            let cx = b.w / 2.0 + skew;
            let y0 = b.a.max(0.46 * s) + 0.1 * s;
            let half = if single { 0.18 * s } else { (b.w / 2.0 - 0.03 * s).max(0.18 * s) };
            let (bw, bd) = (b.w, b.d);
            let mut out = b;
            let mut top = y0 + 0.22 * s;
            match mark {
                Mark::Bar => {
                    let (x, w) = if single { (cx - 0.22 * s, 0.44 * s) } else { (0.02 * s, bw - 0.04 * s) };
                    out.items.push(Item::Rule { x, y: y0, w, h: t });
                    top = y0 + t + 0.05 * s;
                }
                Mark::Under => {
                    out.items.push(Item::Rule { x: 0.0, y: -bd - 0.1 * s - t, w: bw, h: t });
                    out.d = bd + 0.15 * s + t;
                }
                Mark::Hat => out.items.push(Item::Line { pts: vec![(cx - half, y0), (cx, y0 + 0.16 * s), (cx + half, y0)], width: t }),
                Mark::Tilde => {
                    let pts = (0..=12)
                        .map(|k| {
                            let u = k as f64 / 12.0;
                            (cx - half + 2.0 * half * u, y0 + 0.07 * s + 0.05 * s * (2.0 * std::f64::consts::PI * u).sin())
                        })
                        .collect();
                    out.items.push(Item::Line { pts, width: t });
                }
                Mark::Dot => out.items.push(Item::Dot { x: cx, y: y0 + 0.06 * s, r: 0.07 * s }),
                Mark::Ddot => {
                    out.items.push(Item::Dot { x: cx - 0.12 * s, y: y0 + 0.06 * s, r: 0.065 * s });
                    out.items.push(Item::Dot { x: cx + 0.12 * s, y: y0 + 0.06 * s, r: 0.065 * s });
                }
                Mark::Vec => {
                    let y = y0 + 0.08 * s;
                    let (l, r) = (cx - half, cx + half);
                    out.items.push(Item::Line { pts: vec![(l, y), (r, y)], width: t });
                    out.items.push(Item::Line { pts: vec![(r - 0.1 * s, y + 0.07 * s), (r, y), (r - 0.1 * s, y - 0.07 * s)], width: t });
                }
            }
            if *mark != Mark::Under {
                out.a = out.a.max(top);
            }
            out
        }
        Node::Delim { left, right, body } => {
            let b = layout(body, env);
            let axis = 0.25 * s;
            let half = (b.a - axis).max(b.d + axis).max(0.5 * s) + 0.08 * s;
            wrap_delims(b, *left, *right, axis - half, axis + half, env)
        }
        Node::Array { rows, left, right, kind } => {
            let cell_env = Env { display: false, ..env };
            let cells: Vec<Vec<Bx>> = rows
                .iter()
                .map(|r| {
                    r.iter()
                        .enumerate()
                        .map(|(c, n)| {
                            if *kind == ArrayKind::Aligned && !c.is_multiple_of(2) {
                                // a leading empty atom gives a relation its spacing, as in TeX
                                hlist(&[Node::Group(vec![]), n.clone()], cell_env)
                            } else {
                                layout(n, cell_env)
                            }
                        })
                        .collect()
                })
                .collect();
            let ncols = cells.iter().map(Vec::len).max().unwrap_or(0);
            let mut colw = vec![0.0f64; ncols];
            for r in &cells {
                for (c, b) in r.iter().enumerate() {
                    colw[c] = colw[c].max(b.w);
                }
            }
            let sep = |c: usize| match kind {
                ArrayKind::Matrix => 0.9 * s,
                ArrayKind::Cases => 1.2 * s,
                ArrayKind::Aligned => {
                    if c.is_multiple_of(2) { 0.0 } else { 1.5 * s }
                }
            };
            let row_gap = if *kind == ArrayKind::Aligned { 0.3 * s } else { 0.35 * s };
            let heights: Vec<(f64, f64)> =
                cells.iter().map(|r| r.iter().fold((0.7 * s, 0.25 * s), |(a, d), b| (a.max(b.a), d.max(b.d)))).collect();
            let total: f64 = heights.iter().map(|(a, d)| a + d).sum::<f64>() + row_gap * (heights.len().saturating_sub(1)) as f64;
            let axis = 0.25 * s;
            let mut inner = Bx::default();
            let mut top = axis + total / 2.0;
            for (r, row) in cells.into_iter().enumerate() {
                let (ra, rd) = heights[r];
                let base = top - ra;
                let mut x = 0.0;
                for (c, b) in row.into_iter().enumerate() {
                    let free = colw[c] - b.w;
                    let dx = match kind {
                        ArrayKind::Matrix => free / 2.0,
                        ArrayKind::Cases => 0.0,
                        ArrayKind::Aligned => {
                            if c.is_multiple_of(2) { free } else { 0.0 }
                        }
                    };
                    inner.place(b, x + dx, base);
                    x += colw[c] + sep(c);
                }
                top = base - rd - row_gap;
            }
            inner.w = colw.iter().sum::<f64>() + (0..ncols.saturating_sub(1)).map(sep).sum::<f64>();
            inner.a = inner.a.max(axis + total / 2.0);
            inner.d = inner.d.max(total / 2.0 - axis);
            let pad = 0.1 * s;
            wrap_delims(inner, *left, *right, axis - total / 2.0 - pad, axis + total / 2.0 + pad, env)
        }
    }
}

/// Puts growing delimiters around a box, spanning `lo..hi` (y up).
fn wrap_delims(body: Bx, left: char, right: char, lo: f64, hi: f64, env: Env) -> Bx {
    let s = env.size;
    let t = env.stroke();
    let h = hi - lo;
    let dw = |c: char| match c {
        ' ' => 0.0,
        '|' => 0.3 * s,
        '‖' => 0.45 * s,
        _ => (0.08 * h + 0.25 * s).min(0.6 * s),
    };
    let (wl, wr) = (dw(left), dw(right));
    let mut out = Bx { a: hi, d: -lo, ..Default::default() };
    out.items.extend(delim_shape(left, 0.0, wl, lo, hi, t, true));
    let bw = body.w;
    let pad = if left == ' ' { 0.0 } else { 0.05 * s };
    out.place(body, wl + pad, 0.0);
    let xr = wl + pad + bw + if right == ' ' { 0.0 } else { 0.05 * s };
    out.items.extend(delim_shape(right, xr, wr, lo, hi, t, false));
    out.w = xr + wr;
    out
}

fn delim_shape(c: char, x: f64, w: f64, lo: f64, hi: f64, t: f64, is_left: bool) -> Vec<Item> {
    if c == ' ' || w == 0.0 {
        return vec![];
    }
    let mid = (lo + hi) / 2.0;
    let h = hi - lo;
    // inner (towards the content) and outer x for a left delimiter; mirrored for right
    let (xi, xo) = if is_left { (x + w * 0.85, x + w * 0.2) } else { (x + w * 0.15, x + w * 0.8) };
    let line = |pts: Vec<(f64, f64)>| Item::Line { pts, width: t };
    match c {
        '(' | ')' => {
            let pts = (0..=20)
                .map(|k| {
                    let u = k as f64 / 10.0 - 1.0;
                    (xi + (xo - xi) * (1.0 - u * u), mid + u * h / 2.0)
                })
                .collect();
            vec![line(pts)]
        }
        '[' | ']' => vec![line(vec![(xi, hi), (xo, hi), (xo, lo), (xi, lo)])],
        '⌊' | '⌋' => vec![line(vec![(xo, hi), (xo, lo), (xi, lo)])],
        '⌈' | '⌉' => vec![line(vec![(xi, hi), (xo, hi), (xo, lo)])],
        '|' => vec![line(vec![(x + w / 2.0, hi), (x + w / 2.0, lo)])],
        '‖' => vec![line(vec![(x + w * 0.3, hi), (x + w * 0.3, lo)]), line(vec![(x + w * 0.7, hi), (x + w * 0.7, lo)])],
        '⟨' | '⟩' => vec![line(vec![(xi, hi), (xo, mid), (xi, lo)])],
        '{' | '}' => {
            let xm = (xi + xo) / 2.0;
            let q = (0.08 * h).min(w);
            vec![line(vec![
                (xi, hi),
                (xm + (xi - xm) * 0.3, hi - q * 0.4),
                (xm, hi - q),
                (xm, mid + q),
                (xm + (xo - xm) * 0.3, mid + q * 0.35),
                (xo, mid),
                (xm + (xo - xm) * 0.3, mid - q * 0.35),
                (xm, mid - q),
                (xm, lo + q),
                (xm + (xi - xm) * 0.3, lo + q * 0.4),
                (xi, lo),
            ])]
        }
        other => {
            let size = h * 0.85;
            let b = text_box(&other.to_string(), size, Style::Upright);
            match b.items.into_iter().next() {
                Some(Item::Text { s, size, style, w: tw, .. }) => vec![Item::Text { x, y: mid - 0.3 * size, s, size, style, w: tw, look: None }],
                _ => vec![],
            }
        }
    }
}

/// Text with `$…$` math spans, as one box.
fn layout_mixed(src: &str, env: Env) -> Bx {
    let mut out = Bx::default();
    for (math, part) in split_dollars(src) {
        if math {
            out.append(hlist(&parse_math(&part), env));
            continue;
        }
        let lead = part.len() - part.trim_start().len();
        let trail = part.len() - part.trim_end().len();
        let body = part.split_whitespace().collect::<Vec<_>>().join(" ");
        out.w += lead.min(1) as f64 * glyph_w(' ', Style::Plain) * env.size;
        if !body.is_empty() {
            out.append(text_box(&body, env.size, Style::Plain));
        }
        if !body.is_empty() || lead == 0 {
            out.w += trail.min(1) as f64 * glyph_w(' ', Style::Plain) * env.size;
        }
    }
    out
}

// ============================================================ TeX text (MATLAB's default interpreter)

/// How plot text is read, as MATLAB's `"Interpreter"` option: `tex` (the default) typesets
/// `x^2`, `v_{max}`, `\alpha`, `\bf` and friends, and `$…$` as math; `latex` only `$…$`;
/// `none` shows the text as typed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Interp {
    Tex,
    Latex,
    None,
}

/// Invisible marks at the start of stored plot text that name its interpreter (no mark: TeX).
const NONE_MARK: char = '\u{E000}';
const LATEX_MARK: char = '\u{E001}';

impl Interp {
    pub fn parse(s: &str) -> Option<Interp> {
        match s.trim().to_ascii_lowercase().as_str() {
            "tex" => Some(Interp::Tex),
            "latex" => Some(Interp::Latex),
            "none" => Some(Interp::None),
            _ => None,
        }
    }
}

/// Plot text as stored, with the mark of its interpreter (any earlier mark is replaced).
pub fn with_interpreter(text: &str, mode: Interp) -> String {
    let t = interpreter_of(text).1;
    match mode {
        Interp::Tex => t.to_string(),
        Interp::Latex => format!("{LATEX_MARK}{t}"),
        Interp::None => format!("{NONE_MARK}{t}"),
    }
}

/// The interpreter of stored plot text, and the text without its mark.
pub fn interpreter_of(text: &str) -> (Interp, &str) {
    if let Some(t) = text.strip_prefix(NONE_MARK) {
        (Interp::None, t)
    } else if let Some(t) = text.strip_prefix(LATEX_MARK) {
        (Interp::Latex, t)
    } else {
        (Interp::Tex, text)
    }
}

/// Stored plot text as it was typed, without the mark of its interpreter: for whatever shows
/// or saves the text itself (dialogs, data files).
pub fn typed(text: &str) -> &str {
    interpreter_of(text).1
}

/// Plot text as one line of plain characters, for readouts and widths: TeX symbols become
/// their characters, scripts and braces go, `$…$` math stays as written.
pub fn plain_text(text: &str) -> String {
    let (mode, t) = interpreter_of(text);
    match mode {
        Interp::None => t.to_string(),
        Interp::Latex => t.replace("\\$", "$"),
        Interp::Tex => split_dollars(t)
            .into_iter()
            .map(|(m, part)| if m { format!("${part}$") } else if is_tex(&part) { tex_runs(&part, 1.0).into_iter().map(|r| r.s).collect() } else { part })
            .collect(),
    }
}

/// Roughly how many characters wide plot text is when drawn (for margins and legend widths).
pub fn visible_len(text: &str) -> usize {
    let (mode, t) = interpreter_of(text);
    match mode {
        Interp::None => t.chars().count(),
        _ => split_dollars(t)
            .into_iter()
            .map(|(m, part)| {
                if m {
                    part.chars().filter(|c| !"\\{}^_".contains(*c)).count()
                } else if mode == Interp::Tex && is_tex(&part) {
                    tex_runs(&part, 1.0).iter().map(|r| (r.s.chars().count() as f64 * r.size).ceil() as usize).sum()
                } else {
                    part.chars().count()
                }
            })
            .sum(),
    }
}

/// Is `name` a TeX command of plot text (`theta`, `bf`, `color`, …)?
pub fn is_command(name: &str) -> bool {
    matches!(name, "bf" | "it" | "sl" | "rm" | "fontname" | "fontsize" | "color")
        || tex_symbol(name).is_some()
        || greek(name).is_some()
        || symbol(name).is_some()
        || big_operator(name).is_some()
}

/// Is stored plot text drawn as it is written (no marks, TeX or math)?
pub fn is_plain(text: &str) -> bool {
    !text.starts_with([NONE_MARK, LATEX_MARK]) && !is_tex(text) && !has_math(text)
}

/// Does text need the TeX reader (scripts, braces or a backslash)?
fn is_tex(s: &str) -> bool {
    s.replace("\\$", "").contains(['^', '_', '\\', '{', '}'])
}

/// Bold, italic and colour of a TeX text run.
#[derive(Clone, Debug, Default, PartialEq)]
struct Look {
    bold: bool,
    italic: bool,
    fill: Option<String>,
}

impl Look {
    fn attrs(&self) -> String {
        let mut a = String::new();
        if self.bold {
            a.push_str(r#" font-weight="bold""#);
        }
        if self.italic {
            a.push_str(r#" font-style="italic""#);
        }
        if let Some(c) = &self.fill {
            let _ = write!(a, r#" fill="{c}""#);
        }
        a
    }
}

/// A piece of TeX text in one look: `size` in pixels (or relative to 1 for [`plain_text`]),
/// `rise` of its baseline in pixels (superscripts up, subscripts down).
#[derive(Clone, Debug)]
struct Run {
    s: String,
    size: f64,
    rise: f64,
    look: Look,
}

#[derive(Clone)]
struct TexState {
    size: f64,
    rise: f64,
    look: Look,
}

/// MATLAB's TeX symbols that LaTeX math names differently or lacks.
fn tex_symbol(name: &str) -> Option<&'static str> {
    const TABLE: &[(&str, &str)] = &[
        ("degree", "°"), ("copyright", "©"), ("surd", "√"), ("wp", "℘"), ("oslash", "⊘"),
        ("o", "ø"), ("0", "∅"), ("clubsuit", "♣"), ("diamondsuit", "♦"), ("heartsuit", "♥"),
        ("spadesuit", "♠"), ("lceil", "⌈"), ("rceil", "⌉"), ("lfloor", "⌊"), ("rfloor", "⌋"),
        ("langle", "⟨"), ("rangle", "⟩"), ("mid", "|"), ("int", "∫"), ("sum", "∑"), ("prod", "∏"),
        ("sqrt", "√"), ("cdot", "·"), ("bullet", "•"), ("ldots", "…"), ("prime", "′"),
    ];
    TABLE.iter().find(|(n, _)| *n == name).map(|(_, s)| *s)
}

/// A TeX `\color` argument: a name, `#rrggbb`, or `[rgb]{r g b}` with parts from 0 to 1.
fn tex_color(name: &str, rgb: bool) -> Option<String> {
    if rgb {
        let v: Vec<f64> = name.split(|c: char| c == ',' || c.is_whitespace()).filter(|p| !p.is_empty()).filter_map(|p| p.parse().ok()).collect();
        if v.len() != 3 {
            return None;
        }
        let b = |x: f64| (x.clamp(0.0, 1.0) * 255.0).round() as u8;
        return Some(format!("#{:02x}{:02x}{:02x}", b(v[0]), b(v[1]), b(v[2])));
    }
    crate::plot::parse_color(name)
}

/// TeX text as runs of one look each.
fn tex_runs(src: &str, size: f64) -> Vec<Run> {
    let c: Vec<char> = src.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    tex_list(&c, &mut i, TexState { size, rise: 0.0, look: Look::default() }, &mut out, false);
    out
}

fn push_text(out: &mut Vec<Run>, st: &TexState, s: &str) {
    if let Some(last) = out.last_mut() {
        if last.size == st.size && last.rise == st.rise && last.look == st.look {
            last.s.push_str(s);
            return;
        }
    }
    out.push(Run { s: s.to_string(), size: st.size, rise: st.rise, look: st.look.clone() });
}

/// A `{…}` argument right after a command (`\fontsize{14}`), or None.
fn brace_arg(c: &[char], i: &mut usize) -> Option<String> {
    let mut j = *i;
    while c.get(j) == Some(&' ') {
        j += 1;
    }
    if c.get(j) != Some(&'{') {
        return None;
    }
    let end = c[j..].iter().position(|&ch| ch == '}')? + j;
    *i = end + 1;
    Some(c[j + 1..end].iter().collect())
}

/// Reads TeX text up to the end, or to the `}` that closes this group.
fn tex_list(c: &[char], i: &mut usize, mut st: TexState, out: &mut Vec<Run>, group: bool) {
    while *i < c.len() {
        let ch = c[*i];
        match ch {
            '}' if group => {
                *i += 1;
                return;
            }
            '{' => {
                *i += 1;
                tex_list(c, i, st.clone(), out, true);
            }
            '^' | '_' if *i + 1 < c.len() => {
                *i += 1;
                let up = ch == '^';
                let sub = TexState { size: st.size * 0.72, rise: st.rise + if up { 0.42 } else { -0.2 } * st.size, look: st.look.clone() };
                tex_atom(c, i, sub, out);
            }
            '\\' => tex_command(c, i, &mut st, out),
            _ => {
                push_text(out, &st, &ch.to_string());
                *i += 1;
            }
        }
    }
}

/// One script argument: a group, a command or one character.
fn tex_atom(c: &[char], i: &mut usize, st: TexState, out: &mut Vec<Run>) {
    match c.get(*i) {
        Some('{') => {
            *i += 1;
            tex_list(c, i, st, out, true);
        }
        Some('\\') => {
            let mut st = st;
            tex_command(c, i, &mut st, out);
        }
        Some(&ch) => {
            push_text(out, &st, &ch.to_string());
            *i += 1;
        }
        None => {}
    }
}

/// A command at `c[*i] == '\\'`: a symbol, a change of look, or an escaped character.
fn tex_command(c: &[char], i: &mut usize, st: &mut TexState, out: &mut Vec<Run>) {
    let start = *i;
    *i += 1;
    let Some(&first) = c.get(*i) else {
        push_text(out, st, "\\");
        return;
    };
    if !first.is_ascii_alphabetic() && !first.is_ascii_digit() {
        // \_ \^ \{ \} \\ \$: the character itself
        push_text(out, st, &first.to_string());
        *i += 1;
        return;
    }
    let mut name = String::new();
    if first.is_ascii_digit() {
        name.push(first);
        *i += 1;
    } else {
        while let Some(&ch) = c.get(*i).filter(|ch| ch.is_ascii_alphabetic()) {
            name.push(ch);
            *i += 1;
        }
    }
    let eat_space = |i: &mut usize| {
        if c.get(*i) == Some(&' ') {
            *i += 1;
        }
    };
    match name.as_str() {
        "bf" => st.look.bold = true,
        "it" | "sl" => st.look.italic = true,
        "rm" => (st.look.bold, st.look.italic) = (false, false),
        "fontname" => {
            brace_arg(c, i);
            return;
        }
        "fontsize" => {
            if let Some(n) = brace_arg(c, i).and_then(|a| a.trim().parse::<f64>().ok()).filter(|n| *n > 0.0) {
                st.size = n.min(200.0) * 1.1;
            }
            return;
        }
        "color" => {
            let rgb = c.get(*i) == Some(&'[');
            if rgb {
                if let Some(end) = c[*i..].iter().position(|&ch| ch == ']') {
                    *i += end + 1;
                }
            }
            if let Some(col) = brace_arg(c, i).and_then(|a| tex_color(&a, rgb)) {
                st.look.fill = Some(col);
            }
            return;
        }
        _ => {
            let lookup = |n: &str| tex_symbol(n).or_else(|| greek(n).map(|g| g.0)).or_else(|| symbol(n).map(|g| g.0)).or_else(|| big_operator(n).map(|g| g.0));
            // as MATLAB: the longest name it knows, the rest is text (`^\circC` is °C)
            let found = (1..=name.len()).rev().find_map(|k| lookup(&name[..k]).map(|s| (k, s)));
            match found {
                Some((k, s)) => {
                    push_text(out, st, s);
                    *i = start + 1 + k;
                }
                // unknown: shown as written
                None => push_text(out, st, &c[start..*i].iter().collect::<String>()),
            }
            return;
        }
    }
    eat_space(i);
}

/// TeX runs as `<tspan>`s inside one `<text>` of font size `base`.
fn tex_tspans(runs: &[Run], base: f64) -> String {
    let mut s = String::new();
    let mut rise = 0.0;
    for r in runs {
        s.push_str("<tspan");
        let dy = rise - r.rise;
        if dy.abs() > 1e-9 {
            let _ = write!(s, r#" dy="{dy:.2}""#);
        }
        rise = r.rise;
        if (r.size - base).abs() > 1e-9 {
            let _ = write!(s, r#" font-size="{:.2}""#, r.size);
        }
        s.push_str(&r.look.attrs());
        let _ = write!(s, ">{}</tspan>", esc(&r.s));
    }
    s
}

/// TeX text with `$…$` math spans, as one box.
fn layout_mixed_tex(src: &str, env: Env) -> Bx {
    let mut out = Bx::default();
    for (math, part) in split_dollars(src) {
        if math {
            out.append(hlist(&parse_math(&part), env));
            continue;
        }
        for r in tex_runs(&part, env.size) {
            // spaces at the ends of a run are advances: SVG drops them from a <text>
            let space = glyph_w(' ', Style::Plain) * r.size;
            let body = r.s.trim();
            if r.s.starts_with(char::is_whitespace) {
                out.w += space;
            }
            if body.is_empty() {
                continue;
            }
            let mut b = text_box(body, r.size, Style::Plain);
            if r.look != Look::default() {
                for it in &mut b.items {
                    if let Item::Text { look, .. } = it {
                        *look = Some(Box::new(r.look.clone()));
                    }
                }
            }
            let (w, x) = (b.w, out.w);
            out.place(b, x, r.rise);
            out.w += w;
            if r.s.ends_with(char::is_whitespace) {
                out.w += space;
            }
        }
    }
    out
}

// ============================================================ SVG output

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn render(b: &Bx, ox: f64, color: &str) -> String {
    let mut math = String::new();
    let mut plain = String::new();
    let mut shapes = String::new();
    for it in &b.items {
        match it {
            Item::Text { x, y, s, size, style, w, look } => {
                let out = if *style == Style::Plain { &mut plain } else { &mut math };
                let _ = write!(out, r#"<text x="{:.2}" y="{:.2}" font-size="{:.2}""#, x + ox, -y, size);
                match style {
                    Style::Italic => out.push_str(r#" font-style="italic""#),
                    Style::Bold => out.push_str(r#" font-weight="bold""#),
                    _ => {}
                }
                if let Some(l) = look {
                    out.push_str(&l.attrs());
                }
                if s.chars().count() > 1 {
                    let _ = write!(out, r#" textLength="{w:.2}" lengthAdjust="spacing""#);
                }
                let _ = write!(out, ">{}</text>", esc(s));
            }
            Item::Rule { x, y, w, h } => {
                let _ = write!(shapes, r#"<rect x="{:.2}" y="{:.2}" width="{w:.2}" height="{h:.2}"/>"#, x + ox, -(y + h));
            }
            Item::Line { pts, width } => {
                let p: Vec<String> = pts.iter().map(|(x, y)| format!("{:.2},{:.2}", x + ox, -y)).collect();
                let _ = write!(
                    shapes,
                    r#"<polyline points="{}" fill="none" stroke="{color}" stroke-width="{width:.2}" stroke-linecap="round" stroke-linejoin="round"/>"#,
                    p.join(" ")
                );
            }
            Item::Dot { x, y, r } => {
                let _ = write!(shapes, r#"<circle cx="{:.2}" cy="{:.2}" r="{r:.2}"/>"#, x + ox, -y);
            }
        }
    }
    let mut s = plain;
    if !math.is_empty() {
        let _ = write!(s, r#"<g font-family="{MATH_FONT}" font-weight="normal">{math}</g>"#);
    }
    s.push_str(&shapes);
    s
}

/// An SVG label. `transform` places its origin (the anchor point on the baseline);
/// `attrs` are extra attributes such as ` font-weight="600"`. The text is read as its
/// interpreter says ([`Interp`], TeX unless marked otherwise): plain text becomes one
/// `<text>` element, TeX scripts and symbols `<tspan>`s in it, and text with `$…$` math
/// is typeset into a group.
pub fn svg_label(text: &str, transform: &str, size: f64, anchor: Anchor, color: &str, attrs: &str) -> String {
    let (mode, text) = interpreter_of(text);
    let a = match anchor {
        Anchor::Start => "start",
        Anchor::Middle => "middle",
        Anchor::End => "end",
    };
    let element = |body: String| format!(r#"<text transform="{transform}" text-anchor="{a}" font-size="{size}" fill="{color}"{attrs}>{body}</text>"#);
    let math = mode != Interp::None && has_math(text);
    if !math {
        return match mode {
            Interp::Tex if is_tex(text) => element(tex_tspans(&tex_runs(text, size), size)),
            Interp::None => element(esc(text)),
            _ => element(esc(&text.replace("\\$", "$"))),
        };
    }
    let env = Env { size, level: 0, display: false };
    let b = if mode == Interp::Tex { layout_mixed_tex(text, env) } else { layout_mixed(text, env) };
    let ox = match anchor {
        Anchor::Start => 0.0,
        Anchor::Middle => -b.w / 2.0,
        Anchor::End => -b.w,
    };
    format!(r#"<g transform="{transform}" fill="{color}" font-size="{size}"{attrs}>{}</g>"#, render(&b, ox, color))
}

/// A standalone SVG with a typeset formula, as made by `show()`. The source is LaTeX math,
/// or text with `$…$` math spans. It uses `currentColor`, so it follows the page's text colour.
pub fn display_svg(src: &str) -> String {
    let size = 20.0;
    let env = Env { size, level: 0, display: true };
    let b = if has_math(src) { layout_mixed(src, env) } else { hlist(&parse_math(src), env) };
    let pad = 6.0;
    let (w, h) = (b.w + 2.0 * pad, b.a + b.d + 2.0 * pad);
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" class="math" viewBox="0 0 {w:.1} {h:.1}" width="{w:.1}" height="{h:.1}" font-family="{TEXT_FONT}" font-size="{size}" role="img" aria-label="{label}"><title>{label}</title><g transform="translate({pad} {:.2})" fill="currentColor">{}</g></svg>
"#,
        pad + b.a,
        render(&b, 0.0, "currentColor"),
        label = esc(src)
    )
}

// ============================================================ other math formats

/// Size of typeset math in pixels at `size`: (width, ascent, descent). Used to size formula
/// frames in exported documents.
pub fn measure(src: &str, size: f64, display: bool) -> (f64, f64, f64) {
    let b = hlist(&parse_math(src), Env { size, level: 0, display });
    (b.w, b.a, b.d)
}

/// Typst math markup (without the `$`) for LaTeX math, from the same parser that draws it,
/// so a formula means the same in the app and in a PDF.
pub fn latex_to_typst(src: &str) -> String {
    typst_list(&parse_math(src))
}

fn typst_list(nodes: &[Node]) -> String {
    nodes.iter().map(typst_node).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ")
}

fn typst_str(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

fn typst_sym(s: &str, style: Style) -> String {
    let mut esc = String::new();
    for c in s.chars() {
        if "\\/_^&$#\",;@[]{}`".contains(c) {
            esc.push('\\');
        }
        esc.push(c);
    }
    let n = s.chars().count();
    let letters = s.chars().all(char::is_alphabetic);
    match style {
        Style::Bold => format!("upright(bold({}))", if n == 1 { esc } else { typst_str(s) }),
        Style::Italic if n > 1 => format!("italic({})", typst_str(s)),
        Style::Upright | Style::Plain if s.contains(' ') || (n > 1 && letters) => typst_str(s),
        Style::Upright if n == 1 && s.chars().all(|c| c.is_ascii_alphabetic()) => format!("upright({esc})"),
        _ if n > 1 && !s.chars().all(|c| c.is_ascii_digit() || c == '.') => typst_str(s),
        _ => esc,
    }
}

fn typst_delim(c: char) -> String {
    match c {
        '{' | '}' | '[' | ']' | '|' => format!("\\{c}"),
        other => other.to_string(),
    }
}

fn typst_node(n: &Node) -> String {
    match n {
        Node::Sym { s, style, .. } => typst_sym(s, *style),
        Node::Op { s, big: true, .. } => s.clone(),
        Node::Op { s, limits, .. } => {
            if *limits {
                format!("op({}, limits: #true)", typst_str(s))
            } else {
                format!("op({})", typst_str(s))
            }
        }
        Node::Group(v) => typst_list(v),
        Node::Space(em) => match (em * 1000.0).round() as i64 {
            0 => String::new(),
            167 => "thin".into(),
            222 => "med".into(),
            278 | 280 => "thick".into(),
            330 => "space".into(),
            1000 => "quad".into(),
            2000 => "wide".into(),
            _ => format!("#h({em:.3}em)"),
        },
        Node::Scripts { base, sup, sub } => {
            let b = typst_node(base);
            if matches!(&**base, Node::Group(v) if v.len() > 1) {
                // a multi-atom base stays together
                let mut args = vec![b];
                if let Some(x) = sub {
                    args.push(format!("b: {}", typst_node(x)));
                }
                if let Some(x) = sup {
                    args.push(format!("t: {}", typst_node(x)));
                }
                return format!("attach({})", args.join(", "));
            }
            let mut out = if b.is_empty() { "\"\"".to_string() } else { b };
            if let Some(x) = sub {
                out.push_str(&format!("_({})", typst_node(x)));
            }
            if let Some(x) = sup {
                out.push_str(&format!("^({})", typst_node(x)));
            }
            out
        }
        Node::Frac { num, den, bar: true } => format!("frac({}, {})", typst_node(num), typst_node(den)),
        Node::Frac { num, den, bar: false } => format!("mat(delim: #none, {}; {})", typst_node(num), typst_node(den)),
        Node::Sqrt { index: None, body } => format!("sqrt({})", typst_node(body)),
        Node::Sqrt { index: Some(i), body } => format!("root({}, {})", typst_node(i), typst_node(body)),
        Node::Accent { body, mark } => {
            let single = matches!(&**body, Node::Sym { s, .. } if s.chars().count() == 1);
            let f = match mark {
                Mark::Hat => "hat",
                Mark::Tilde => "tilde",
                Mark::Dot => "dot",
                Mark::Ddot => "dot.double",
                Mark::Vec => "arrow",
                Mark::Bar if single => "macron",
                Mark::Bar => "overline",
                Mark::Under => "underline",
            };
            format!("{f}({})", typst_node(body))
        }
        Node::Delim { left: '(', right: ')', body } if matches!(&**body, Node::Frac { bar: false, .. }) => match &**body {
            Node::Frac { num, den, .. } => format!("binom({}, {})", typst_node(num), typst_node(den)),
            _ => unreachable!(),
        },
        Node::Delim { left, right, body } => {
            let inner = typst_node(body);
            match (*left, *right) {
                (' ', ' ') => inner,
                (l, ' ') => format!("{} {inner}", typst_delim(l)),
                (' ', r) => format!("{inner} {}", typst_delim(r)),
                (l, r) => format!("lr({} {inner} {})", typst_delim(l), typst_delim(r)),
            }
        }
        Node::Array { rows, left, right, kind } => {
            let cells = |sep: &str| -> Vec<String> { rows.iter().map(|r| r.iter().map(typst_node).collect::<Vec<_>>().join(sep)).collect() };
            match kind {
                ArrayKind::Matrix => {
                    let delim = match left {
                        '(' => "\"(\"",
                        '[' => "\"[\"",
                        '{' => "\"{\"",
                        '|' => "\"|\"",
                        '‖' => "\"||\"",
                        _ => "#none",
                    };
                    let _ = right;
                    format!("mat(delim: {delim}, {})", cells(", ").join("; "))
                }
                ArrayKind::Cases => format!("cases({})", cells(" & ").join(", ")),
                ArrayKind::Aligned => cells(" & ").join(" \\ "),
            }
        }
    }
}

/// Presentation MathML for LaTeX math, with the LaTeX source kept as an annotation.
pub fn latex_to_mathml(src: &str, display: bool) -> String {
    let body = mathml_list(&parse_math(src));
    format!(
        r#"<math xmlns="http://www.w3.org/1998/Math/MathML" display="{}"><semantics><mrow>{body}</mrow><annotation encoding="application/x-tex">{}</annotation></semantics></math>"#,
        if display { "block" } else { "inline" },
        esc(src)
    )
}

fn mathml_list(nodes: &[Node]) -> String {
    nodes.iter().map(mathml_node).collect()
}

/// A node as one MathML element (groups are already an `<mrow>`).
fn mrow(n: &Node) -> String {
    match n {
        Node::Group(_) => mathml_node(n),
        _ => format!("<mrow>{}</mrow>", mathml_node(n)),
    }
}

fn mathml_node(n: &Node) -> String {
    match n {
        Node::Sym { s, style, class } => {
            let t = esc(s);
            let numeric = s.chars().all(|c| c.is_ascii_digit() || c == '.') && !s.is_empty();
            let variant = match style {
                Style::Bold => r#" mathvariant="bold""#,
                Style::Italic if s.chars().count() > 1 => r#" mathvariant="italic""#,
                Style::Upright | Style::Plain if s.chars().count() == 1 && s.chars().all(char::is_alphabetic) => r#" mathvariant="normal""#,
                _ => "",
            };
            if numeric {
                format!("<mn>{t}</mn>")
            } else if s.contains(' ') || (s.chars().count() > 1 && *style != Style::Italic && s.chars().all(|c| !c.is_ascii_punctuation())) && *class == Class::Ord && !s.starts_with('\\') {
                format!("<mtext>{t}</mtext>")
            } else if matches!(class, Class::Bin | Class::Rel | Class::Punct) {
                format!("<mo>{t}</mo>")
            } else if matches!(class, Class::Open | Class::Close) {
                format!(r#"<mo stretchy="false">{t}</mo>"#)
            } else {
                format!("<mi{variant}>{t}</mi>")
            }
        }
        Node::Op { s, big: true, limits } => {
            format!(r#"<mo largeop="true" movablelimits="{limits}">{}</mo>"#, esc(s))
        }
        Node::Op { s, .. } => format!("<mi>{}</mi><mo>&#x2061;</mo>", esc(s)),
        Node::Group(v) => format!("<mrow>{}</mrow>", mathml_list(v)),
        Node::Space(em) => format!(r#"<mspace width="{em:.3}em"/>"#),
        Node::Scripts { base, sup, sub } => {
            let under = matches!(**base, Node::Op { limits: true, .. });
            let b = match &**base {
                Node::Op { s, big: false, .. } => format!("<mi>{}</mi>", esc(s)),
                other => mrow(other),
            };
            let (t, u) = (sup.as_ref().map(|x| mrow(x)), sub.as_ref().map(|x| mrow(x)));
            let s = match (u, t, under) {
                (Some(u), Some(t), true) => format!("<munderover>{b}{u}{t}</munderover>"),
                (Some(u), None, true) => format!("<munder>{b}{u}</munder>"),
                (None, Some(t), true) => format!("<mover>{b}{t}</mover>"),
                (Some(u), Some(t), false) => format!("<msubsup>{b}{u}{t}</msubsup>"),
                (Some(u), None, false) => format!("<msub>{b}{u}</msub>"),
                (None, Some(t), false) => format!("<msup>{b}{t}</msup>"),
                (None, None, _) => b,
            };
            if matches!(&**base, Node::Op { big: false, .. }) {
                format!("{s}<mo>&#x2061;</mo>")
            } else {
                s
            }
        }
        Node::Frac { num, den, bar } => {
            let lt = if *bar { "" } else { r#" linethickness="0""# };
            format!("<mfrac{lt}>{}{}</mfrac>", mrow(num), mrow(den))
        }
        Node::Sqrt { index: None, body } => format!("<msqrt>{}</msqrt>", mathml_node(body)),
        Node::Sqrt { index: Some(i), body } => format!("<mroot>{}{}</mroot>", mrow(body), mrow(i)),
        Node::Accent { body, mark } => {
            let (tag, ch) = match mark {
                Mark::Hat => ("mover", "^"),
                Mark::Tilde => ("mover", "~"),
                Mark::Dot => ("mover", "&#x2D9;"),
                Mark::Ddot => ("mover", "&#xA8;"),
                Mark::Vec => ("mover", "&#x2192;"),
                Mark::Bar => ("mover", "&#xAF;"),
                Mark::Under => ("munder", "_"),
            };
            let attr = if tag == "mover" { "accent" } else { "accentunder" };
            format!(r#"<{tag} {attr}="true">{}<mo>{ch}</mo></{tag}>"#, mrow(body))
        }
        Node::Delim { left, right, body } => {
            let d = |c: char| if c == ' ' { String::new() } else { format!(r#"<mo fence="true" stretchy="true">{}</mo>"#, esc(&c.to_string())) };
            format!("<mrow>{}{}{}</mrow>", d(*left), mathml_node(body), d(*right))
        }
        Node::Array { rows, left, right, kind } => {
            let align = match kind {
                ArrayKind::Matrix => "",
                ArrayKind::Cases => r#" columnalign="left""#,
                ArrayKind::Aligned => r#" columnalign="right left" columnspacing="0""#,
            };
            let mut t = format!("<mtable{align}>");
            for r in rows {
                t.push_str("<mtr>");
                for (c, cell) in r.iter().enumerate() {
                    if *kind == ArrayKind::Aligned && !c.is_multiple_of(2) {
                        t.push_str(&format!("<mtd><mrow><mi></mi>{}</mrow></mtd>", mathml_node(cell)));
                    } else {
                        t.push_str(&format!("<mtd>{}</mtd>", mathml_node(cell)));
                    }
                }
                t.push_str("</mtr>");
            }
            t.push_str("</mtable>");
            let d = |c: char| if c == ' ' { String::new() } else { format!(r#"<mo fence="true" stretchy="true">{}</mo>"#, esc(&c.to_string())) };
            format!("<mrow>{}{t}{}</mrow>", d(*left), d(*right))
        }
    }
}

// ============================================================ LaTeX source from values

fn trim_zeros(s: &str) -> String {
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        s.to_string()
    }
}

/// LaTeX for a number, e.g. `1.5 \times 10^{-6}`.
pub fn latex_number(x: f64) -> String {
    if x.is_nan() {
        return "\\mathrm{NaN}".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "\\infty".into() } else { "-\\infty".into() };
    }
    let s = crate::value::fmt_num(x);
    match s.split_once('e') {
        Some((m, e)) => {
            let m = trim_zeros(m);
            let e: i32 = e.parse().unwrap_or(0);
            match m.as_str() {
                "1" => format!("10^{{{e}}}"),
                "-1" => format!("-10^{{{e}}}"),
                _ => format!("{m} \\times 10^{{{e}}}"),
            }
        }
        None => trim_zeros(&s),
    }
}

/// LaTeX for a matrix: a number for 1×1, otherwise a `bmatrix`.
pub fn latex_matrix(m: &Matrix) -> String {
    if m.rows == 1 && m.cols == 1 {
        return latex_number(m.data[0]);
    }
    if m.is_empty() {
        return "[\\,]".into();
    }
    let rows: Vec<String> =
        (0..m.rows).map(|r| (0..m.cols).map(|c| latex_number(m.get(r, c))).collect::<Vec<_>>().join(" & ")).collect();
    format!("\\begin{{bmatrix}} {} \\end{{bmatrix}}", rows.join(" \\\\ "))
}

/// LaTeX for a polynomial with coefficients `p` (highest power first) in `var`.
pub fn latex_poly(p: &[f64], var: &str) -> String {
    let n = p.len();
    let mut out = String::new();
    for (k, &c) in p.iter().enumerate() {
        if c == 0.0 {
            continue;
        }
        let power = n - 1 - k;
        let mag = c.abs();
        let coef = if mag == 1.0 && power > 0 { String::new() } else { latex_number(mag) };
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

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(b: &Bx) -> Vec<(String, f64, f64, f64)> {
        b.items
            .iter()
            .filter_map(|i| match i {
                Item::Text { x, y, s, size, .. } => Some((s.clone(), *x, *y, *size)),
                _ => None,
            })
            .collect()
    }

    fn math(src: &str) -> Bx {
        hlist(&parse_math(src), Env { size: 12.0, level: 0, display: false })
    }

    #[test]
    fn dollars_split_and_escape() {
        assert!(has_math("$x$"));
        assert!(!has_math("costs \\$5"));
        assert!(!has_math("a $ b"));
        assert_eq!(split_dollars("a $x$ b $$y$$"), vec![(false, "a ".into()), (true, "x".into()), (false, " b ".into()), (true, "y".into())]);
        assert_eq!(split_outside_math("$x_{1,2}$, b, c", ','), vec!["$x_{1,2}$", " b", " c"]);
    }

    #[test]
    fn scripts_are_raised_lowered_and_smaller() {
        let b = math("x^2_i");
        let t = texts(&b);
        let two = t.iter().find(|x| x.0 == "2").unwrap();
        let i = t.iter().find(|x| x.0 == "i").unwrap();
        assert!(two.2 > 3.0 && two.3 < 12.0);
        assert!(i.2 < 0.0 && i.3 < 12.0);
    }

    #[test]
    fn greek_operators_and_spacing() {
        let t = texts(&math("\\alpha + \\beta \\le \\Omega"));
        let names: Vec<&str> = t.iter().map(|x| x.0.as_str()).collect();
        assert_eq!(names, ["α", "+", "β", "≤", "Ω"]);
        // binary + gets space on both sides: gap after α bigger than α's width alone
        let alpha_end = t[0].1 + 0.55 * 12.0;
        assert!(t[1].1 - alpha_end > 2.0);
        // leading minus is unary: no space
        let t = texts(&math("-x"));
        assert!(t[1].1 - t[0].1 < 0.75 * 12.0);
    }

    #[test]
    fn fractions_roots_matrices_draw_shapes() {
        let b = math("\\frac{a}{b}");
        assert!(b.items.iter().any(|i| matches!(i, Item::Rule { .. })));
        let t = texts(&b);
        assert!(t[0].2 > 0.0 && t[1].2 < 0.0, "numerator above, denominator below");
        assert!(math("\\sqrt{x}").items.iter().any(|i| matches!(i, Item::Line { .. })));
        let m = math("\\begin{bmatrix} 1 & 2 \\\\ 3 & 4 \\end{bmatrix}");
        assert_eq!(texts(&m).len(), 4);
        assert_eq!(m.items.iter().filter(|i| matches!(i, Item::Line { .. })).count(), 2);
        let c = math("f(x) = \\begin{cases} 1 & x > 0 \\\\ 0 & \\text{otherwise} \\end{cases}");
        assert!(texts(&c).iter().any(|x| x.0 == "otherwise"));
    }

    #[test]
    fn malformed_input_never_panics() {
        for src in [
            "\\frac{1}{", "}{", "x^", "_", "\\left( x", "\\right)", "\\begin{bmatrix}1&2", "\\end{x}", "&&\\\\",
            "\\sqrt[3", "\\unknowncmd{x}", "\\", "{{{", "a''", "\\hat{}", "\\mathbb", "\\sum_{i=1}^{n}",
        ] {
            let _ = math(src);
            let _ = svg_label(&format!("t ${src}$ u"), "translate(0 0)", 12.0, Anchor::Middle, "#000", "");
            let _ = display_svg(src);
        }
        assert!(texts(&math("\\foo")).iter().any(|x| x.0 == "\\foo"));
    }

    #[test]
    fn labels_plain_and_math() {
        let p = svg_label("time [s]", "translate(10 20)", 12.0, Anchor::Middle, "#111", "");
        assert_eq!(p, r##"<text transform="translate(10 20)" text-anchor="middle" font-size="12" fill="#111">time [s]</text>"##);
        let m = svg_label("Gain $\\omega_n^2$", "translate(10 20)", 12.0, Anchor::Middle, "#111", "");
        assert!(m.starts_with("<g") && m.contains("ω") && m.contains("font-style=\"italic\"") && m.contains(">Gain<"));
        let d = display_svg("\\int_0^\\infty e^{-x^2} dx = \\frac{\\sqrt{\\pi}}{2}");
        assert!(d.starts_with("<svg") && d.contains("∫") && d.contains("polyline") && d.contains("currentColor"));
    }

    #[test]
    fn typst_and_mathml_conversion() {
        assert_eq!(latex_to_typst("x^2 + \\alpha_i"), "x^(2) + α_(i)");
        assert_eq!(latex_to_typst("\\frac{a}{b} \\le \\sqrt[3]{x}"), "frac(a, b) ≤ root(3, x)");
        assert_eq!(latex_to_typst("\\text{if } x, y"), "\"if \" x \\, y");
        assert_eq!(latex_to_typst("\\sin\\theta"), "op(\"sin\") θ");
        assert_eq!(latex_to_typst("\\lim_{x\\to 0}"), "op(\"lim\", limits: #true)_(x → 0)");
        assert_eq!(latex_to_typst("\\begin{bmatrix} 1 & 2 \\\\ 3 & 4 \\end{bmatrix}"), "mat(delim: \"[\", 1, 2; 3, 4)");
        assert_eq!(latex_to_typst("\\left( \\frac{1}{2} \\right)"), "lr(( frac(1, 2) ))");
        assert_eq!(latex_to_typst("\\binom{n}{k} \\hat{x} \\mathbf{v} \\mathrm{d}t"), "binom(n, k) hat(x) upright(bold(v)) upright(d) t");
        let m = latex_to_mathml("\\frac{1}{x^2}", true);
        assert!(m.contains("<mfrac><mrow><mn>1</mn></mrow><mrow><msup>") && m.contains("display=\"block\""));
        assert!(m.contains("<annotation encoding=\"application/x-tex\">\\frac{1}{x^2}</annotation>"));
        assert!(latex_to_mathml("\\sum_{k=1}^n k", false).contains("<munderover><mrow><mo largeop"));
        let (w, a, d) = measure("\\frac{a}{b}", 12.0, false);
        assert!(w > 5.0 && a > 6.0 && d > 2.0);
    }

    #[test]
    fn latex_source_from_values() {
        assert_eq!(latex_number(0.5), "0.5");
        assert_eq!(latex_number(3.0), "3");
        assert_eq!(latex_number(1.5e-6), "1.5 \\times 10^{-6}");
        assert_eq!(latex_number(-1e-7), "-10^{-7}");
        assert_eq!(latex_number(-1e7), "-10000000");
        assert_eq!(latex_poly(&[1.0, 3.0, 2.0], "s"), "s^{2} + 3 s + 2");
        assert_eq!(latex_poly(&[-1.0, 0.0, 1.0], "x"), "-x^{2} + 1");
        assert_eq!(latex_poly(&[0.0, 0.0], "s"), "0");
        let m = Matrix::from_rows(&[vec![1.0, 2.0], vec![3.0, 4.5]]);
        assert_eq!(latex_matrix(&m), "\\begin{bmatrix} 1 & 2 \\\\ 3 & 4.5 \\end{bmatrix}");
    }
}
