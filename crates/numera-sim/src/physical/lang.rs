//! The component language: a subset of Modelica.
//!
//! ```text
//! connector Pin "Electrical pin"
//!   Real v(unit = "V");
//!   flow Real i(unit = "A");
//! end Pin;
//!
//! model Resistor "Ideal linear resistor"
//!   extends OnePort;
//!   parameter Real R(unit = "Ohm") = 1 "Resistance";
//! equation
//!   v = R * i;
//!   annotation(icon = "resistor", label = R);
//! end Resistor;
//! ```
//!
//! Classes are `model`, `partial model` and `connector`. Elements are `Real` variables (with
//! the prefixes `parameter`, `flow`, `input` and `output`), connector instances (`Pin p, n;`)
//! and `extends`. Modifiers give `unit`, `start` and `fixed`. Equations are `expr = expr;`
//! with `+ - * / ^`, `der(x)`, `time` and the elementary functions. `annotation(...)` items
//! are kept for the editor.
//!
//! Events (M4): `Boolean` and `Integer` variables hold their value between events and are
//! given by one equation each (`off = s < 0;`), which may use relations (`< <= > >= == <>`),
//! `and`, `or`, `not`, `if … then … elseif … else …` and `pre(x)` (the value before the
//! event). Equations use if-expressions (`v = s * (if off then 1 else Ron)`) and
//! if-equations (`if c then a = b; else c = d; end if;`, the same number of equations in
//! each branch).

use std::fmt;

/// An expression as written.
#[derive(Clone, Debug, PartialEq)]
pub enum Ex {
    Num(f64),
    /// A name, with dots for connector variables: `p.v`.
    Name(String),
    Neg(Box<Ex>),
    Bin(char, Box<Ex>, Box<Ex>),
    Call(String, Vec<Ex>),
    /// `if c then a else b` (`elseif` nests in the else branch).
    If(Box<Ex>, Box<Ex>, Box<Ex>),
    /// A relation: `<`, `<=`, `>`, `>=`, `==` or `<>`.
    Rel(&'static str, Box<Ex>, Box<Ex>),
    And(Box<Ex>, Box<Ex>),
    Or(Box<Ex>, Box<Ex>),
    Not(Box<Ex>),
    Bool(bool),
}

impl fmt::Display for Ex {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Ex::Num(x) => write!(f, "{x}"),
            Ex::Name(n) => f.write_str(n),
            Ex::Neg(a) => write!(f, "-({a})"),
            Ex::Bin(op, a, b) => write!(f, "({a} {op} {b})"),
            Ex::Call(n, args) => {
                write!(f, "{n}(")?;
                for (k, a) in args.iter().enumerate() {
                    if k > 0 {
                        f.write_str(", ")?;
                    }
                    write!(f, "{a}")?;
                }
                f.write_str(")")
            }
            Ex::If(c, a, b) => write!(f, "(if {c} then {a} else {b})"),
            Ex::Rel(op, a, b) => write!(f, "({a} {op} {b})"),
            Ex::And(a, b) => write!(f, "({a} and {b})"),
            Ex::Or(a, b) => write!(f, "({a} or {b})"),
            Ex::Not(a) => write!(f, "(not {a})"),
            Ex::Bool(b) => write!(f, "{b}"),
        }
    }
}

impl Ex {
    /// Whether any name in it satisfies `pred`.
    pub fn uses(&self, pred: &dyn Fn(&str) -> bool) -> bool {
        match self {
            Ex::Num(_) | Ex::Bool(_) => false,
            Ex::Name(n) => pred(n),
            Ex::Neg(a) | Ex::Not(a) => a.uses(pred),
            Ex::Bin(_, a, b) | Ex::Rel(_, a, b) | Ex::And(a, b) | Ex::Or(a, b) => a.uses(pred) || b.uses(pred),
            Ex::If(c, a, b) => c.uses(pred) || a.uses(pred) || b.uses(pred),
            Ex::Call(_, args) => args.iter().any(|a| a.uses(pred)),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Prefix {
    None,
    Parameter,
    /// A parameter with a fixed value, not shown or set (a unit scale, say).
    Constant,
    Flow,
    Input,
    Output,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ModVal {
    Expr(Ex),
    Str(String),
    Bool(bool),
}

/// One declared element: a variable, a parameter or a connector instance.
#[derive(Clone, Debug, PartialEq)]
pub struct Elem {
    pub name: String,
    pub prefix: Prefix,
    /// `Real` or the name of a connector class.
    pub ty: String,
    pub mods: Vec<(String, ModVal)>,
    /// `= value` (a parameter's default).
    pub value: Option<Ex>,
    pub doc: String,
    pub line: usize,
}

impl Elem {
    pub fn modifier(&self, name: &str) -> Option<&ModVal> {
        self.mods.iter().find(|(n, _)| n == name).map(|(_, v)| v)
    }
    pub fn unit(&self) -> Option<&str> {
        match self.modifier("unit") {
            Some(ModVal::Str(s)) => Some(s),
            _ => None,
        }
    }
}

/// Modifiers of one inherited element: `v(start = v0)`.
pub type ElemMods = (String, Vec<(String, ModVal)>);

#[derive(Clone, Debug, PartialEq)]
pub struct Equation {
    pub lhs: Ex,
    pub rhs: Ex,
    pub line: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClassKind {
    Model,
    Connector,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Class {
    pub name: String,
    pub kind: ClassKind,
    pub partial: bool,
    pub doc: String,
    /// Base classes, each with modifiers of its elements: `extends OnePort(v(start = v0))`.
    pub extends: Vec<(String, Vec<ElemMods>)>,
    pub elems: Vec<Elem>,
    pub equations: Vec<Equation>,
    pub initial_equations: Vec<Equation>,
    /// `name = value` items of `annotation(...)`: strings without their quotes, other values
    /// as their text (`ports(p = left, n = right)` is the item `ports` = `p = left , n = right`).
    pub annotation: Vec<(String, String)>,
    pub line: usize,
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Ident(String),
    Num(f64),
    Str(String),
    Sym(&'static str),
}

const SYMS: &[&str] = &["==", "<=", ">=", "<>", "(", ")", ",", ";", "=", "+", "-", "*", "/", "^", ".", "<", ">", "[", "]", "{", "}", ":"];

fn lex(src: &str) -> Result<Vec<(Tok, usize)>, String> {
    let b = src.as_bytes();
    let (mut i, mut line) = (0, 1);
    let mut out = Vec::new();
    while i < b.len() {
        let c = b[i] as char;
        if c == '\n' {
            line += 1;
            i += 1;
        } else if c.is_whitespace() {
            i += 1;
        } else if src[i..].starts_with("//") {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
        } else if src[i..].starts_with("/*") {
            let end = src[i + 2..].find("*/").ok_or(format!("line {line}: a /* comment is not closed"))?;
            line += src[i..i + 2 + end].matches('\n').count();
            i += end + 4;
        } else if c.is_ascii_alphabetic() || c == '_' {
            let s = i;
            while i < b.len() && ((b[i] as char).is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            out.push((Tok::Ident(src[s..i].to_string()), line));
        } else if c.is_ascii_digit() || (c == '.' && b.get(i + 1).is_some_and(|d| d.is_ascii_digit())) {
            let s = i;
            while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'.') {
                i += 1;
            }
            if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
                let mut j = i + 1;
                if j < b.len() && (b[j] == b'+' || b[j] == b'-') {
                    j += 1;
                }
                if j < b.len() && b[j].is_ascii_digit() {
                    i = j;
                    while i < b.len() && b[i].is_ascii_digit() {
                        i += 1;
                    }
                }
            }
            let x = src[s..i].parse::<f64>().map_err(|_| format!("line {line}: `{}` is not a number", &src[s..i]))?;
            out.push((Tok::Num(x), line));
        } else if c == '"' {
            let s = i + 1;
            i += 1;
            while i < b.len() && b[i] != b'"' {
                if b[i] == b'\\' {
                    i += 1;
                }
                if i < b.len() && b[i] == b'\n' {
                    line += 1;
                }
                i += 1;
            }
            if i >= b.len() {
                return Err(format!("line {line}: a string is not closed"));
            }
            out.push((Tok::Str(src[s..i].replace("\\\"", "\"")), line));
            i += 1;
        } else if let Some(sym) = SYMS.iter().find(|s| src[i..].starts_with(**s)) {
            out.push((Tok::Sym(sym), line));
            i += sym.len();
        } else {
            return Err(format!("line {line}: unexpected character `{c}`"));
        }
    }
    Ok(out)
}

struct Parser {
    toks: Vec<(Tok, usize)>,
    at: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.at).map(|t| &t.0)
    }
    fn line(&self) -> usize {
        self.toks.get(self.at).or(self.toks.last()).map_or(0, |t| t.1)
    }
    fn err<T>(&self, msg: impl fmt::Display) -> Result<T, String> {
        Err(format!("line {}: {msg}", self.line()))
    }
    fn next(&mut self) -> Option<Tok> {
        let t = self.toks.get(self.at).map(|t| t.0.clone());
        self.at += 1;
        t
    }
    fn is_sym(&self, s: &str) -> bool {
        matches!(self.peek(), Some(Tok::Sym(x)) if *x == s)
    }
    fn is_word(&self, w: &str) -> bool {
        matches!(self.peek(), Some(Tok::Ident(x)) if x == w)
    }
    fn eat_sym(&mut self, s: &str) -> bool {
        let y = self.is_sym(s);
        if y {
            self.at += 1;
        }
        y
    }
    fn eat_word(&mut self, w: &str) -> bool {
        let y = self.is_word(w);
        if y {
            self.at += 1;
        }
        y
    }
    fn expect_sym(&mut self, s: &str) -> Result<(), String> {
        if self.eat_sym(s) {
            Ok(())
        } else {
            self.err(format!("expected `{s}`{}", self.found()))
        }
    }
    fn found(&self) -> String {
        match self.peek() {
            Some(Tok::Ident(x)) => format!(", found `{x}`"),
            Some(Tok::Num(x)) => format!(", found `{x}`"),
            Some(Tok::Str(_)) => ", found a string".into(),
            Some(Tok::Sym(x)) => format!(", found `{x}`"),
            None => " at the end of the text".into(),
        }
    }
    fn ident(&mut self) -> Result<String, String> {
        match self.peek() {
            Some(Tok::Ident(x)) => {
                let x = x.clone();
                self.at += 1;
                Ok(x)
            }
            _ => self.err(format!("expected a name{}", self.found())),
        }
    }
    fn doc(&mut self) -> String {
        if let Some(Tok::Str(s)) = self.peek() {
            let s = s.clone();
            self.at += 1;
            s
        } else {
            String::new()
        }
    }

    fn class(&mut self) -> Result<Class, String> {
        let line = self.line();
        let partial = self.eat_word("partial");
        let kind = if self.eat_word("model") {
            ClassKind::Model
        } else if self.eat_word("connector") {
            ClassKind::Connector
        } else {
            return self.err(format!("expected `model` or `connector`{}", self.found()));
        };
        let name = self.ident()?;
        let doc = self.doc();
        let mut c = Class { name, kind, partial, doc, extends: vec![], elems: vec![], equations: vec![], initial_equations: vec![], annotation: vec![], line };
        // declarations
        loop {
            if self.is_word("equation") || self.is_word("initial") || self.is_word("end") || self.peek().is_none() {
                break;
            }
            if self.is_word("annotation") {
                c.annotation = self.annotation()?;
                continue;
            }
            if self.eat_word("extends") {
                let base = self.ident()?;
                let mut mods = Vec::new();
                if self.eat_sym("(") {
                    loop {
                        let elem = self.ident()?;
                        if !self.is_sym("(") {
                            return self.err(format!("a modifier of `extends {base}` is `element(name = value)`{}", self.found()));
                        }
                        mods.push((elem, self.modifiers()?));
                        if !self.eat_sym(",") {
                            break;
                        }
                    }
                    self.expect_sym(")")?;
                }
                c.extends.push((base, mods));
                self.expect_sym(";")?;
                continue;
            }
            self.declaration(&mut c.elems)?;
        }
        loop {
            let initial = if self.is_word("initial") {
                self.at += 1;
                if !self.eat_word("equation") {
                    return self.err("expected `equation` after `initial`");
                }
                true
            } else if self.eat_word("equation") {
                false
            } else {
                break;
            };
            while !(self.is_word("end") || self.is_word("initial") || self.is_word("equation") || self.peek().is_none()) {
                if self.is_word("annotation") {
                    c.annotation = self.annotation()?;
                    continue;
                }
                let eqs = self.equation()?;
                if initial { c.initial_equations.extend(eqs) } else { c.equations.extend(eqs) }
            }
        }
        if !self.eat_word("end") {
            return self.err(format!("expected `end {}`{}", c.name, self.found()));
        }
        let end = self.ident()?;
        if end != c.name {
            return self.err(format!("`end {end}` closes `{}`", c.name));
        }
        self.expect_sym(";")?;
        Ok(c)
    }

    /// One equation, or the equations of an if-equation as `if c then a1 - b1 else a2 - b2 = 0`.
    fn equation(&mut self) -> Result<Vec<Equation>, String> {
        let line = self.line();
        if self.is_word("when") {
            return self.err("`when` is not supported yet: use a Boolean variable and an if-expression");
        }
        if self.eat_word("if") {
            let mut branches: Vec<(Option<Ex>, Vec<Equation>)> = Vec::new();
            let mut cond = Some(self.expr()?);
            loop {
                if !self.eat_word("then") && cond.is_some() {
                    return self.err(format!("expected `then`{}", self.found()));
                }
                let mut body = Vec::new();
                while !(self.is_word("elseif") || self.is_word("else") || self.is_word("end") || self.peek().is_none()) {
                    body.extend(self.equation()?);
                }
                branches.push((cond.take(), body));
                if self.eat_word("elseif") {
                    cond = Some(self.expr()?);
                } else if self.eat_word("else") {
                    if branches.last().is_some_and(|b| b.0.is_none()) {
                        return self.err("an if-equation has one `else`");
                    }
                    cond = None;
                    let mut body = Vec::new();
                    while !(self.is_word("end") || self.peek().is_none()) {
                        body.extend(self.equation()?);
                    }
                    branches.push((None, body));
                } else {
                    break;
                }
                if branches.last().is_some_and(|b| b.0.is_none()) {
                    break;
                }
            }
            if !(self.eat_word("end") && self.eat_word("if")) {
                return self.err(format!("expected `end if`{}", self.found()));
            }
            self.expect_sym(";")?;
            let Some((None, _)) = branches.last() else {
                return Err(format!("line {line}: an if-equation needs an `else` branch with the same number of equations"));
            };
            let n = branches[0].1.len();
            if branches.iter().any(|b| b.1.len() != n) {
                return Err(format!("line {line}: every branch of an if-equation needs the same number of equations"));
            }
            let res = |e: &Equation| Ex::Bin('-', Box::new(e.lhs.clone()), Box::new(e.rhs.clone()));
            let mut out = Vec::new();
            for k in 0..n {
                let (_, last) = branches.last().unwrap();
                let mut acc = res(&last[k]);
                for (c, body) in branches.iter().rev().skip(1) {
                    acc = Ex::If(Box::new(c.clone().unwrap()), Box::new(res(&body[k])), Box::new(acc));
                }
                out.push(Equation { lhs: acc, rhs: Ex::Num(0.0), line });
            }
            return Ok(out);
        }
        let lhs = self.expr()?;
        if !self.eat_sym("=") {
            return self.err(format!("expected `=` in the equation{}", self.found()));
        }
        let rhs = self.expr()?;
        self.expect_sym(";")?;
        Ok(vec![Equation { lhs, rhs, line }])
    }

    /// `annotation(name = value, ...)`; nested parentheses are kept in the value's text.
    fn annotation(&mut self) -> Result<Vec<(String, String)>, String> {
        self.at += 1;
        self.expect_sym("(")?;
        let mut parts: Vec<Vec<Tok>> = vec![vec![]];
        let mut depth = 1;
        loop {
            let t = match self.next() {
                Some(t) => t,
                None => return self.err("`annotation(` is not closed"),
            };
            match &t {
                Tok::Sym("(") => depth += 1,
                Tok::Sym(")") => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                Tok::Sym(",") if depth == 1 => {
                    parts.push(vec![]);
                    continue;
                }
                _ => {}
            }
            parts.last_mut().unwrap().push(t);
        }
        self.expect_sym(";")?;
        let text = |ts: &[Tok]| {
            ts.iter()
                .map(|t| match t {
                    Tok::Ident(x) => x.clone(),
                    Tok::Num(x) => x.to_string(),
                    Tok::Str(s) => format!("\"{s}\""),
                    Tok::Sym(s) => s.to_string(),
                })
                .collect::<Vec<_>>()
                .join(" ")
        };
        let mut items = Vec::new();
        for p in parts.iter().filter(|p| !p.is_empty()) {
            match p.as_slice() {
                [Tok::Ident(n), Tok::Sym("="), Tok::Str(v)] => items.push((n.clone(), v.clone())),
                [Tok::Ident(n), Tok::Sym("="), rest @ ..] => items.push((n.clone(), text(rest))),
                [Tok::Ident(n), Tok::Sym("("), rest @ .., Tok::Sym(")")] => items.push((n.clone(), text(rest))),
                _ => return self.err(format!("an annotation item is `name = value`, not `{}`", text(p))),
            }
        }
        Ok(items)
    }

    fn declaration(&mut self, elems: &mut Vec<Elem>) -> Result<(), String> {
        let prefix = if self.eat_word("parameter") {
            Prefix::Parameter
        } else if self.eat_word("constant") {
            Prefix::Constant
        } else if self.eat_word("flow") {
            Prefix::Flow
        } else if self.eat_word("input") {
            Prefix::Input
        } else if self.eat_word("output") {
            Prefix::Output
        } else {
            Prefix::None
        };
        let ty = self.ident()?;
        loop {
            let line = self.line();
            let name = self.ident()?;
            let mods = if self.is_sym("(") { self.modifiers()? } else { vec![] };
            let value = if self.eat_sym("=") { Some(self.expr()?) } else { None };
            let doc = self.doc();
            elems.push(Elem { name, prefix, ty: ty.clone(), mods, value, doc, line });
            if !self.eat_sym(",") {
                break;
            }
        }
        if self.is_word("annotation") {
            self.annotation()?;
            return Ok(());
        }
        self.expect_sym(";")
    }

    fn modifiers(&mut self) -> Result<Vec<(String, ModVal)>, String> {
        self.expect_sym("(")?;
        let mut out = Vec::new();
        loop {
            let name = self.ident()?;
            self.expect_sym("=")?;
            let v = match self.peek() {
                Some(Tok::Str(s)) => {
                    let s = s.clone();
                    self.at += 1;
                    ModVal::Str(s)
                }
                Some(Tok::Ident(w)) if w == "true" || w == "false" => {
                    let b = w == "true";
                    self.at += 1;
                    ModVal::Bool(b)
                }
                _ => ModVal::Expr(self.expr()?),
            };
            out.push((name, v));
            if !self.eat_sym(",") {
                break;
            }
        }
        self.expect_sym(")")?;
        Ok(out)
    }

    /// An expression: an if-expression or a logical expression.
    fn expr(&mut self) -> Result<Ex, String> {
        if self.eat_word("if") {
            let c = self.expr()?;
            if !self.eat_word("then") {
                return self.err(format!("expected `then`{}", self.found()));
            }
            let a = self.expr()?;
            let b = if self.eat_word("elseif") {
                self.at -= 1;
                // `elseif` is `else if`
                self.toks[self.at].0 = Tok::Ident("if".into());
                self.expr()?
            } else if self.eat_word("else") {
                self.expr()?
            } else {
                return self.err(format!("an if-expression needs `else`{}", self.found()));
            };
            return Ok(Ex::If(Box::new(c), Box::new(a), Box::new(b)));
        }
        let mut a = self.and_expr()?;
        while self.eat_word("or") {
            a = Ex::Or(Box::new(a), Box::new(self.and_expr()?));
        }
        Ok(a)
    }
    fn and_expr(&mut self) -> Result<Ex, String> {
        let mut a = self.not_expr()?;
        while self.eat_word("and") {
            a = Ex::And(Box::new(a), Box::new(self.not_expr()?));
        }
        Ok(a)
    }
    fn not_expr(&mut self) -> Result<Ex, String> {
        if self.eat_word("not") {
            return Ok(Ex::Not(Box::new(self.not_expr()?)));
        }
        let a = self.arith()?;
        for op in ["<=", ">=", "<>", "==", "<", ">"] {
            if self.eat_sym(op) {
                return Ok(Ex::Rel(op, Box::new(a), Box::new(self.arith()?)));
            }
        }
        Ok(a)
    }
    fn arith(&mut self) -> Result<Ex, String> {
        let mut a = self.term()?;
        loop {
            let op = if self.eat_sym("+") {
                '+'
            } else if self.eat_sym("-") {
                '-'
            } else {
                return Ok(a);
            };
            let b = self.term()?;
            a = Ex::Bin(op, Box::new(a), Box::new(b));
        }
    }
    fn term(&mut self) -> Result<Ex, String> {
        let mut a = self.unary()?;
        loop {
            let op = if self.eat_sym("*") {
                '*'
            } else if self.eat_sym("/") {
                '/'
            } else {
                return Ok(a);
            };
            let b = self.unary()?;
            a = Ex::Bin(op, Box::new(a), Box::new(b));
        }
    }
    fn unary(&mut self) -> Result<Ex, String> {
        if self.eat_sym("-") {
            return Ok(Ex::Neg(Box::new(self.unary()?)));
        }
        if self.eat_sym("+") {
            return self.unary();
        }
        self.power()
    }
    fn power(&mut self) -> Result<Ex, String> {
        let base = self.primary()?;
        if self.eat_sym("^") {
            let e = self.unary()?;
            return Ok(Ex::Bin('^', Box::new(base), Box::new(e)));
        }
        Ok(base)
    }
    fn primary(&mut self) -> Result<Ex, String> {
        match self.peek().cloned() {
            Some(Tok::Num(x)) => {
                self.at += 1;
                Ok(Ex::Num(x))
            }
            Some(Tok::Sym("(")) => {
                self.at += 1;
                let e = self.expr()?;
                self.expect_sym(")")?;
                Ok(e)
            }
            Some(Tok::Ident(w)) => {
                if w == "if" {
                    return self.expr();
                }
                if w == "true" || w == "false" {
                    self.at += 1;
                    return Ok(Ex::Bool(w == "true"));
                }
                if matches!(w.as_str(), "then" | "else" | "elseif" | "and" | "or" | "not" | "end" | "when") {
                    return self.err(format!("expected a value, found `{w}`"));
                }
                self.at += 1;
                if self.eat_sym("(") {
                    let mut args = Vec::new();
                    if !self.is_sym(")") {
                        loop {
                            args.push(self.expr()?);
                            if !self.eat_sym(",") {
                                break;
                            }
                        }
                    }
                    self.expect_sym(")")?;
                    return Ok(Ex::Call(w, args));
                }
                let mut name = w;
                while self.is_sym(".") {
                    self.at += 1;
                    name.push('.');
                    name.push_str(&self.ident()?);
                }
                Ok(Ex::Name(name))
            }
            _ => self.err(format!("expected a value{}", self.found())),
        }
    }
}

/// Parse a file of classes.
pub fn parse(src: &str) -> Result<Vec<Class>, String> {
    let mut p = Parser { toks: lex(src)?, at: 0 };
    let mut out = Vec::new();
    while p.peek().is_some() {
        if p.eat_word("within") {
            while !p.eat_sym(";") {
                if p.next().is_none() {
                    break;
                }
            }
            continue;
        }
        out.push(p.class()?);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_connectors_models_and_equations() {
        let src = r#"
            connector Pin "pin" Real v(unit="V"); flow Real i(unit="A"); end Pin;
            partial model OnePort Pin p, n; Real v(unit="V"), i(unit="A");
            equation v = p.v - n.v; 0 = p.i + n.i; i = p.i; end OnePort;
            model Capacitor "C" extends OnePort;
              parameter Real C(unit="F") = 1e-6 "Capacitance";
            equation C * der(v) = i; annotation(icon = "capacitor", label = C); end Capacitor;
        "#;
        let cs = parse(src).unwrap();
        assert_eq!(cs.len(), 3);
        assert_eq!(cs[0].kind, ClassKind::Connector);
        assert_eq!(cs[0].elems[1].prefix, Prefix::Flow);
        assert!(cs[1].partial);
        assert_eq!(cs[1].elems.len(), 4);
        assert_eq!(cs[2].extends, vec![("OnePort".to_string(), vec![])]);
        let e = &parse("model A extends B(v(start = v0, fixed = true)); end A;").unwrap()[0].extends[0];
        assert_eq!(e.1[0].0, "v");
        assert_eq!(e.1[0].1[1], ("fixed".to_string(), ModVal::Bool(true)));
        assert_eq!(cs[2].elems[0].value, Some(Ex::Num(1e-6)));
        assert_eq!(cs[2].elems[0].unit(), Some("F"));
        assert_eq!(cs[2].equations[0].lhs.to_string(), "(C * der(v))");
        assert_eq!(cs[2].annotation, vec![("icon".to_string(), "capacitor".to_string()), ("label".to_string(), "C".to_string())]);
    }

    #[test]
    fn parses_conditions_and_if_equations() {
        let c = &parse(
            "model D Boolean off(start = true); Integer m; equation off = s < 0 and not (x >= 1 or y == 2);
             m = if pre(m) == 0 then 1 elseif s > 1 then -1 else 0;
             v = s * (if off then 1 else Ron);
             if off then i = 0; else v = 0; end if; end D;",
        )
        .unwrap()[0];
        assert_eq!(c.elems[0].ty, "Boolean");
        assert_eq!(c.equations[0].rhs.to_string(), "((s < 0) and (not ((x >= 1) or (y == 2))))");
        assert_eq!(c.equations[1].rhs.to_string(), "(if (pre(m) == 0) then 1 else (if (s > 1) then -(1) else 0))");
        assert_eq!(c.equations[2].rhs.to_string(), "(s * (if off then 1 else Ron))");
        assert_eq!(c.equations[3].lhs.to_string(), "(if off then (i - 0) else (v - 0))");
        assert_eq!(c.equations[3].rhs, Ex::Num(0.0));
    }

    #[test]
    fn reports_errors_with_lines() {
        let e = parse("model A\n Real x;\nequation\n x = ;\nend A;").unwrap_err();
        assert!(e.starts_with("line 4:"), "{e}");
        let e = parse("model A equation when x > 0 then y = 1; end when; end A;").unwrap_err();
        assert!(e.contains("not supported yet"), "{e}");
        let e = parse("model A equation if c then x = 1; y = 2; else x = 0; end if; end A;").unwrap_err();
        assert!(e.contains("same number"), "{e}");
        assert!(parse("model A end B;").unwrap_err().contains("closes"));
    }
}
