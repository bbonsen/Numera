//! Recursive-descent parser producing [`Stmt`]s.

use crate::ast::*;
use crate::error::{Error, Result};
use crate::lexer::{tokenize, Tok, Token};
use std::rc::Rc;

/// Parse source into statements.
pub fn parse(src: &str) -> Result<Vec<Stmt>> {
    parse_inner(src, false, false)
}

/// Parse a file from the search path, with positions. In a function file (one that starts
/// with `function`) the functions may leave out their closing `end`: each then ends at the
/// next `function` or at the end of the file, as in MATLAB. Scripts and typed code still
/// need the `end`, so the console can wait for it.
pub fn parse_file(src: &str) -> Result<Vec<Stmt>> {
    // a classdef file's own functions need their `end`, so it is not a function file
    let function_file = tokenize(src)?.iter().find(|t| t.tok != Tok::Newline).is_some_and(|t| t.tok == Tok::Ident("function".into()));
    parse_inner(src, true, function_file)
}

/// Parse, wrapping expressions in [`Expr::At`] with their source column so runtime errors
/// can point at the failing part of a line. The interpreter uses this.
pub fn parse_with_positions(src: &str) -> Result<Vec<Stmt>> {
    parse_inner(src, true, false)
}

fn parse_inner(src: &str, positions: bool, open_functions: bool) -> Result<Vec<Stmt>> {
    let toks = tokenize(src)?;
    let mut p = Parser { toks, pos: 0, index_depth: 0, end_depth: 0, nest: 0, ops: 0, positions, open_functions };
    let mut out = Vec::new();
    loop {
        p.skip_separators();
        if p.peek() == &Tok::Eof {
            break;
        }
        if let Some(word) = p.peek_ident() {
            if is_block_end(word) {
                return Err(p.err(&format!("Unexpected `{word}` without a matching block")));
            }
        }
        out.push(p.statement()?);
    }
    Ok(out)
}

fn is_block_end(w: &str) -> bool {
    matches!(
        w,
        "end" | "else" | "elseif" | "endif" | "endfor" | "endwhile" | "endfunction" | "case" | "otherwise" | "endswitch"
            | "catch" | "end_try_catch" | "until" | "unwind_protect_cleanup" | "end_unwind_protect"
    )
}

const KEYWORDS: &[&str] = &[
    "if", "elseif", "else", "end", "for", "while", "function", "break", "continue", "return", "endif", "endfor",
    "endwhile", "endfunction", "switch", "case", "otherwise", "endswitch", "try", "catch", "end_try_catch",
    "do", "until", "unwind_protect", "unwind_protect_cleanup", "end_unwind_protect", "classdef",
];

struct Parser {
    toks: Vec<Token>,
    pos: usize,
    index_depth: usize,
    /// Depth of index brackets `x(…)`/`c{…}` around the current token, not reset by
    /// parentheses or brackets inside them: `end` is allowed when it is above 0, so
    /// `x([1 end])` and `x((end + 1) / 2)` work.
    end_depth: usize,
    /// Expressions open around the current token (parentheses, brackets, arguments,
    /// unary operators), limited to [`MAX_NEST`] so deep input cannot overflow the stack.
    nest: usize,
    /// Binary operations in the current statement, limited to [`MAX_OPS`].
    ops: usize,
    /// Wrap expressions in `Expr::At` with their column.
    positions: bool,
    /// Functions may end without `end` (a function file, see [`parse_file`]).
    open_functions: bool,
}

/// Deepest nesting of expressions the parser accepts.
const MAX_NEST: usize = 200;
/// Most binary operations in one statement (long chains are evaluated in a loop, but
/// other passes over the tree still recurse along them).
const MAX_OPS: usize = 10_000;

impl Parser {
    /// `l op r`, counted against [`MAX_OPS`].
    fn binop(&mut self, col: usize, op: BinOp, l: Expr, r: Expr) -> Result<Expr> {
        self.ops += 1;
        if self.ops > MAX_OPS {
            return Err(self.err(&format!("Expression is too long (more than {MAX_OPS} operations)")).hint("split it into several statements"));
        }
        Ok(self.at(col, Expr::Binary(op, Box::new(l), Box::new(r))))
    }
    /// Run `f` one nesting level deeper, within [`MAX_NEST`].
    fn nested<T>(&mut self, f: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        if self.nest >= MAX_NEST {
            return Err(self.err(&format!("Expression is nested too deeply (more than {MAX_NEST} levels)")).hint("split it into several statements"));
        }
        self.nest += 1;
        let r = f(self);
        self.nest -= 1;
        r
    }
    fn peek(&self) -> &Tok {
        &self.toks[self.pos].tok
    }
    fn peek_at(&self, n: usize) -> &Tok {
        &self.toks[(self.pos + n).min(self.toks.len() - 1)].tok
    }
    fn peek_ident(&self) -> Option<&str> {
        match self.peek() {
            Tok::Ident(s) => Some(s.as_str()),
            _ => None,
        }
    }
    fn line(&self) -> usize {
        self.toks[self.pos].line
    }
    fn col(&self) -> usize {
        self.toks[self.pos].col
    }
    /// Wrap `e` with its source column when positions are wanted.
    fn at(&self, col: usize, e: Expr) -> Expr {
        if self.positions {
            Expr::At(col, Box::new(e))
        } else {
            e
        }
    }
    fn next(&mut self) -> Tok {
        let t = self.toks[self.pos].tok.clone();
        if self.pos < self.toks.len() - 1 {
            self.pos += 1;
        }
        t
    }
    fn is_op(&self, op: &str) -> bool {
        matches!(self.peek(), Tok::Op(o) if *o == op)
    }
    fn eat_op(&mut self, op: &str) -> bool {
        if self.is_op(op) {
            self.next();
            true
        } else {
            false
        }
    }
    fn expect_op(&mut self, op: &str) -> Result<()> {
        if self.eat_op(op) {
            Ok(())
        } else {
            Err(self.err(&format!("Expected `{op}` but found {}", describe(self.peek()))))
        }
    }
    fn err(&self, m: &str) -> Error {
        let mut e = Error::msg(m).at_line(self.line());
        e.col = Some(self.col());
        e
    }
    fn skip_separators(&mut self) {
        while matches!(self.peek(), Tok::Newline | Tok::Op(";") | Tok::Op(",")) {
            self.next();
        }
    }
    fn ident(&mut self) -> Result<String> {
        match self.next() {
            Tok::Ident(s) if !KEYWORDS.contains(&s.as_str()) => Ok(s),
            t => Err(self.err(&format!("Expected a name but found {}", describe(&t)))),
        }
    }

    fn block(&mut self, terms: &[&str]) -> Result<Vec<Stmt>> {
        let mut out = Vec::new();
        loop {
            self.skip_separators();
            if let Some(w) = self.peek_ident() {
                if terms.contains(&w) {
                    return Ok(out);
                }
            }
            if self.peek() == &Tok::Eof {
                return Err(self.err(&format!("Missing `{}` to close the block", terms[0])));
            }
            out.push(self.statement()?);
        }
    }

    fn end_block(&mut self, alt: &str) -> Result<()> {
        match self.peek_ident() {
            Some(w) if w == "end" || w == alt => {
                self.next();
                Ok(())
            }
            _ => Err(self.err("Expected `end`")),
        }
    }

    /// Statement terminator: `;` suppresses output.
    fn terminator(&mut self) -> bool {
        match self.peek() {
            Tok::Op(";") => {
                self.next();
                false
            }
            Tok::Op(",") | Tok::Newline => {
                self.next();
                true
            }
            _ => true,
        }
    }

    fn statement(&mut self) -> Result<Stmt> {
        let line = self.line();
        self.ops = 0;
        let kind = match self.peek_ident() {
            Some("if") => {
                self.next();
                let mut arms = Vec::new();
                let cond = self.expr()?;
                let body = self.block(&["end", "endif", "else", "elseif"])?;
                arms.push((cond, body));
                let mut els = None;
                loop {
                    match self.peek_ident() {
                        Some("elseif") => {
                            self.next();
                            let c = self.expr()?;
                            let b = self.block(&["end", "endif", "else", "elseif"])?;
                            arms.push((c, b));
                        }
                        Some("else") => {
                            self.next();
                            els = Some(self.block(&["end", "endif"])?);
                        }
                        _ => break,
                    }
                }
                self.end_block("endif")?;
                StmtKind::If(arms, els)
            }
            Some("for") => {
                self.next();
                let paren = self.is_op("(") && matches!(self.peek_at(2), Tok::Op("="));
                if paren {
                    self.next();
                }
                let var = self.ident()?;
                self.expect_op("=")?;
                let range = self.expr()?;
                if paren {
                    self.expect_op(")")?;
                }
                let body = self.block(&["end", "endfor"])?;
                self.end_block("endfor")?;
                StmtKind::For(var, range, body)
            }
            Some("switch") => {
                self.next();
                let subject = self.expr()?;
                let mut cases = Vec::new();
                let mut otherwise = None;
                loop {
                    self.skip_separators();
                    match self.peek_ident() {
                        Some("case") => {
                            self.next();
                            let v = self.expr()?;
                            let body = self.block(&["end", "endswitch", "case", "otherwise"])?;
                            cases.push((v, body));
                        }
                        Some("otherwise") if otherwise.is_none() => {
                            self.next();
                            otherwise = Some(self.block(&["end", "endswitch", "case", "otherwise"])?);
                        }
                        Some("end" | "endswitch") => break,
                        _ => return Err(self.err("Expected `case`, `otherwise` or `end` in a switch")
                            .hint("write: switch x, case 1, …, otherwise, …, end")),
                    }
                }
                self.end_block("endswitch")?;
                StmtKind::Switch(subject, cases, otherwise)
            }
            Some("try") => {
                self.next();
                let body = self.block(&["catch", "end", "end_try_catch"])?;
                let mut var = None;
                let mut handler = Vec::new();
                if self.peek_ident() == Some("catch") {
                    let catch_line = self.line();
                    self.next();
                    // `catch err` names the error, if the name is on the same line
                    if let Tok::Ident(n) = self.peek().clone() {
                        if self.line() == catch_line
                            && !KEYWORDS.contains(&n.as_str())
                            && matches!(self.peek_at(1), Tok::Newline | Tok::Eof | Tok::Op(";") | Tok::Op(","))
                        {
                            self.next();
                            var = Some(n);
                        }
                    }
                    handler = self.block(&["end", "end_try_catch"])?;
                }
                self.end_block("end_try_catch")?;
                StmtKind::Try(body, var, handler)
            }
            // `do` starts a loop unless it is used as a name (`do = 1`, `do(2)`)
            Some("do") if !matches!(self.peek_at(1), Tok::Op("=" | "(" | "." | "{")) => {
                self.next();
                let body = self.block(&["until"])?;
                self.next();
                let cond = self.expr()?;
                StmtKind::DoUntil(body, cond)
            }
            Some("unwind_protect") => {
                self.next();
                let body = self.block(&["unwind_protect_cleanup", "end_unwind_protect", "end"])?;
                let cleanup = if self.peek_ident() == Some("unwind_protect_cleanup") {
                    self.next();
                    self.block(&["end_unwind_protect", "end"])?
                } else {
                    Vec::new()
                };
                self.end_block("end_unwind_protect")?;
                StmtKind::Unwind(body, cleanup)
            }
            Some("while") => {
                self.next();
                let cond = self.expr()?;
                let body = self.block(&["end", "endwhile"])?;
                self.end_block("endwhile")?;
                StmtKind::While(cond, body)
            }
            // command syntax: `syms x y` means syms("x", "y")
            Some("syms") if matches!(self.peek_at(1), Tok::Ident(_)) => {
                self.next();
                let mut names = Vec::new();
                while let Tok::Ident(s) = self.peek().clone() {
                    self.next();
                    let mut word = s;
                    // syms y(t): a symbolic function
                    if self.eat_op("(") {
                        word.push('(');
                        let mut first = true;
                        while let Tok::Ident(v) = self.peek().clone() {
                            self.next();
                            if !first {
                                word.push(',');
                            }
                            word.push_str(&v);
                            first = false;
                            self.eat_op(",");
                        }
                        if !self.eat_op(")") {
                            return Err(self.err("Expected `)` in a symbolic function declaration such as syms y(t)"));
                        }
                        word.push(')');
                    }
                    names.push(Expr::Str(word));
                }
                StmtKind::Expr(Expr::Call(Box::new(Expr::Ident("syms".into())), names))
            }
            Some("break") => {
                self.next();
                StmtKind::Break
            }
            Some("continue") => {
                self.next();
                StmtKind::Continue
            }
            Some("return") => {
                self.next();
                StmtKind::Return
            }
            Some("function") => {
                self.next();
                StmtKind::Function(Rc::new(self.function()?))
            }
            Some("classdef") => {
                self.next();
                StmtKind::Classdef(Rc::new(self.classdef()?))
            }
            _ => match self.command_syntax() {
                Some(k) => k,
                None => self.simple_statement()?,
            },
        };
        let print = self.terminator();
        Ok(Stmt { kind, line, print })
    }

    fn function(&mut self) -> Result<FuncDef> {
        // function [a, b] = name(x, y)  |  function a = name(x)  |  function name(x)
        let mut outputs = Vec::new();
        let name;
        if self.eat_op("[") {
            while !self.eat_op("]") {
                outputs.push(self.ident()?);
                self.eat_op(",");
            }
            self.expect_op("=")?;
            name = self.ident()?;
        } else {
            let first = self.ident()?;
            if self.eat_op("=") {
                outputs.push(first);
                name = self.ident()?;
            } else {
                name = first;
            }
        }
        // a property's get or set method: get.x, set.x
        let name = if matches!(name.as_str(), "get" | "set") && self.is_op(".") && matches!(self.peek_at(1), Tok::Ident(_)) {
            self.next();
            format!("{name}.{}", self.ident()?)
        } else {
            name
        };
        let mut params = Vec::new();
        if self.eat_op("(") {
            while !self.eat_op(")") {
                params.push(self.ident()?);
                self.eat_op(",");
            }
        }
        // a function file may leave its functions open: each then ends at the next
        // `function` or at the end of the file
        let mut body = Vec::new();
        let start = self.pos;
        loop {
            self.skip_separators();
            match self.peek_ident() {
                Some("end" | "endfunction") => {
                    self.next();
                    break;
                }
                Some("function") if self.open_functions => break,
                _ if self.peek() == &Tok::Eof && self.open_functions => break,
                _ if self.peek() == &Tok::Eof => return Err(self.err("Missing `end` to close the block")),
                _ => body.push(self.statement()?),
            }
        }
        let uses_inputname = self.toks[start..self.pos].iter().any(|t| matches!(&t.tok, Tok::Ident(n) if n == "inputname"));
        Ok(FuncDef { name, params, outputs, body, uses_inputname })
    }

    /// `classdef Name < handle`, then `properties`, `methods` and `methods (Static)` blocks,
    /// each closed by `end`; the methods' functions need their own `end`.
    fn classdef(&mut self) -> Result<ClassDef> {
        let attrs = self.attributes()?;
        let abstract_class = attrs.iter().any(|(a, v)| a == "Abstract" && v == "true");
        let sealed = attrs.iter().any(|(a, v)| a == "Sealed" && v == "true");
        let name = self.ident()?;
        let mut supers = Vec::new();
        if self.eat_op("<") {
            loop {
                let mut s = self.ident()?;
                // a package-qualified class: matlab.mixin.Copyable
                while self.eat_op(".") {
                    s.push('.');
                    s.push_str(&self.ident()?);
                }
                supers.push(s);
                if !self.eat_op("&") {
                    break;
                }
            }
        }
        let mut class = ClassDef { name, supers, props: Vec::new(), methods: Vec::new(), statics: Vec::new(), method_access: Vec::new(), enums: Vec::new(), declared_static: Vec::new(), events: Vec::new(), abstract_class, abstract_methods: Vec::new(), sealed, sealed_methods: Vec::new() };
        // functions inside a class always end with `end`
        let open = std::mem::replace(&mut self.open_functions, false);
        let r = self.class_body(&mut class);
        self.open_functions = open;
        r?;
        Ok(class)
    }

    fn class_body(&mut self, class: &mut ClassDef) -> Result<()> {
        loop {
            self.skip_separators();
            match self.peek_ident() {
                Some("end") => {
                    self.next();
                    return Ok(());
                }
                Some("properties") => {
                    self.next();
                    let attrs = self.attributes()?;
                    let on = |n: &str| attrs.iter().any(|(a, v)| a == n && v == "true");
                    let access = |n: &str| attrs.iter().filter(|(a, _)| a == n || a == "Access").map(|(_, v)| access_of(v)).next_back().unwrap_or_default();
                    let (constant, dependent) = (on("Constant"), on("Dependent"));
                    let (get_access, set_access) = (access("GetAccess"), access("SetAccess"));
                    let (set_observable, get_observable, hidden) = (on("SetObservable"), on("GetObservable"), on("Hidden"));
                    loop {
                        self.skip_separators();
                        if self.peek_ident() == Some("end") {
                            self.next();
                            break;
                        }
                        if self.peek() == &Tok::Eof {
                            return Err(self.err("Missing `end` to close the properties block"));
                        }
                        let name = self.ident()?;
                        // validation: `(1,3) double {mustBePositive, mustBeLessThan(x, 10)}`
                        let mut size = None;
                        if self.eat_op("(") {
                            let mut dims = Vec::new();
                            loop {
                                match self.next() {
                                    Tok::Num(n) if n >= 0.0 && n.fract() == 0.0 => dims.push(Some(n as usize)),
                                    Tok::Op(":") => dims.push(None),
                                    Tok::Op(",") => {}
                                    Tok::Op(")") => break,
                                    _ => return Err(self.err("A property size is a list of whole numbers and `:`, e.g. (1,:)")),
                                }
                            }
                            size = Some(dims);
                        }
                        let mut prop_class = None;
                        if let Tok::Ident(c) = self.peek().clone() {
                            self.next();
                            let mut c = c;
                            while self.is_op(".") && matches!(self.peek_at(1), Tok::Ident(_)) {
                                self.next();
                                c.push('.');
                                c.push_str(&self.ident()?);
                            }
                            prop_class = Some(c);
                        }
                        let mut validators = Vec::new();
                        if self.eat_op("{") {
                            while !self.eat_op("}") {
                                validators.push(self.expr()?);
                                self.eat_op(",");
                            }
                        }
                        let default = if self.eat_op("=") { Some(self.expr()?) } else { None };
                        class.props.push(PropDef { name, default, constant, dependent, get_access, set_access, size, class: prop_class, validators, set_observable, get_observable, hidden });
                    }
                }
                Some("methods") => {
                    self.next();
                    let attrs = self.attributes()?;
                    let is_static = attrs.iter().any(|(a, v)| a == "Static" && v == "true");
                    let is_abstract = attrs.iter().any(|(a, v)| a == "Abstract" && v == "true");
                    let is_sealed = attrs.iter().any(|(a, v)| a == "Sealed" && v == "true");
                    let access = attrs.iter().filter(|(a, _)| a == "Access").map(|(_, v)| access_of(v)).next_back().unwrap_or_default();
                    loop {
                        self.skip_separators();
                        match self.peek_ident() {
                            Some("end") => {
                                self.next();
                                break;
                            }
                            Some("function") => {
                                self.next();
                                let f = Rc::new(self.function()?);
                                if is_sealed {
                                    class.sealed_methods.push(f.name.clone());
                                }
                                if access != Visibility::Public {
                                    class.method_access.push((f.name.clone(), access));
                                }
                                if is_static { class.statics.push(f) } else { class.methods.push(f) }
                            }
                            _ if self.peek() == &Tok::Eof => return Err(self.err("Missing `end` to close the methods block")),
                            // a signature (`r = area(obj)`) of a method in its own file in an @Name folder
                            _ => {
                                let mut name = None;
                                while !matches!(self.peek(), Tok::Newline | Tok::Eof | Tok::Op(";")) {
                                    if let (Tok::Ident(n), Tok::Op("(") | Tok::Newline | Tok::Eof | Tok::Op(";")) = (self.peek().clone(), self.peek_at(1).clone()) {
                                        name.get_or_insert(n);
                                    }
                                    self.next();
                                }
                                if let Some(n) = name {
                                    if is_abstract {
                                        class.abstract_methods.push(n.clone());
                                    }
                                    if is_sealed {
                                        class.sealed_methods.push(n.clone());
                                    }
                                    if is_static {
                                        class.declared_static.push(n.clone());
                                    }
                                    if access != Visibility::Public {
                                        class.method_access.push((n, access));
                                    }
                                }
                            }
                        }
                    }
                }
                Some("enumeration") => {
                    self.next();
                    loop {
                        self.skip_separators();
                        if self.peek_ident() == Some("end") {
                            self.next();
                            break;
                        }
                        if self.peek() == &Tok::Eof {
                            return Err(self.err("Missing `end` to close the enumeration block"));
                        }
                        let name = self.ident()?;
                        let args = if self.eat_op("(") { self.index_args(")")? } else { Vec::new() };
                        class.enums.push((name, args));
                    }
                }
                Some("events") => {
                    self.next();
                    self.attributes()?;
                    loop {
                        self.skip_separators();
                        if self.peek_ident() == Some("end") {
                            self.next();
                            break;
                        }
                        if self.peek() == &Tok::Eof {
                            return Err(self.err("Missing `end` to close the events block"));
                        }
                        let name = self.ident()?;
                        class.events.push(name);
                    }
                }
                _ if self.peek() == &Tok::Eof => return Err(self.err("Missing `end` to close the classdef")),
                _ => return Err(self.err("A classdef holds properties and methods blocks").hint("e.g. properties, x = 0, end")),
            }
        }
    }

    /// `(Static)`, `(Access = private, Constant)`: each attribute with its value (`true`
    /// for a name alone; a list such as `{?A}` gives "list").
    fn attributes(&mut self) -> Result<Vec<(String, String)>> {
        let mut out = Vec::new();
        if !self.eat_op("(") {
            return Ok(out);
        }
        loop {
            match self.next() {
                Tok::Op(")") => return Ok(out),
                Tok::Ident(a) => {
                    let v = if self.eat_op("=") {
                        match self.next() {
                            Tok::Ident(v) => v,
                            Tok::Str(v) | Tok::DStr(v) => v,
                            Tok::Op("{") => {
                                while !matches!(self.next(), Tok::Op("}") | Tok::Eof) {}
                                "list".into()
                            }
                            _ => String::new(),
                        }
                    } else {
                        "true".into()
                    };
                    out.push((a, v));
                }
                Tok::Eof | Tok::Newline => return Err(self.err("Missing `)` after the attributes")),
                _ => {}
            }
        }
    }

    /// Command syntax: `hold on`, `axis equal`, `grid off` — a name followed by bare
    /// words up to the end of the statement is a call with the words as strings.
    fn command_syntax(&mut self) -> Option<StmtKind> {
        let word = |t: &Tok| matches!(t, Tok::Ident(s) if !KEYWORDS.contains(&s.as_str()));
        if !word(self.peek()) || !word(self.peek_at(1)) {
            return None;
        }
        let mut n = 1;
        while word(self.peek_at(n)) {
            n += 1;
        }
        if !matches!(self.peek_at(n), Tok::Newline | Tok::Eof | Tok::Op(";") | Tok::Op(",")) {
            return None;
        }
        let Tok::Ident(name) = self.next() else { return None };
        let args = (1..n)
            .map(|_| match self.next() {
                Tok::Ident(w) => Expr::Str(w),
                _ => unreachable!(),
            })
            .collect();
        Some(StmtKind::Expr(Expr::Call(Box::new(Expr::Ident(name)), args)))
    }

    fn simple_statement(&mut self) -> Result<StmtKind> {
        // Multi-assignment: [a, b] = f(...)
        if self.is_op("[") {
            let save = self.pos;
            if let Some(lvs) = self.try_lvalue_list() {
                if self.is_op("=") {
                    self.next();
                    let rhs = self.expr()?;
                    return Ok(StmtKind::Assign(lvs, rhs));
                }
            }
            self.pos = save;
        }
        if let Some(k) = self.compound_assignment()? {
            return Ok(k);
        }
        let e = self.expr()?;
        if self.is_op("=") {
            let lv = to_lvalue(&e).ok_or_else(|| self.err("Invalid assignment target").hint("use `==` to compare values"))?;
            self.next();
            let rhs = self.expr()?;
            return Ok(StmtKind::Assign(vec![lv], rhs));
        }
        Ok(StmtKind::Expr(e))
    }

    /// Octave's `x += e`, `x -= e`, `x *= e`, `x /= e`, `x ^= e`, `x++` and `x--`, also on
    /// indexed targets (`x(i) += 1`, `s.f -= 2`), as the plain assignment `x = x + (e)`.
    /// Only written without a space inside the operator (`+=`, `++`), and `++`/`--` only
    /// at the end of a statement: none of these is valid MATLAB, so no MATLAB code changes
    /// meaning (`a ++b` stays `a + +b`). Leaves the position unchanged when it is not one.
    fn compound_assignment(&mut self) -> Result<Option<StmtKind>> {
        if !matches!(self.peek(), Tok::Ident(_)) {
            return Ok(None);
        }
        let save = self.pos;
        let Ok(target) = self.postfix() else {
            self.pos = save;
            return Ok(None);
        };
        let adjacent = |p: &Parser, k: usize| {
            let (a, b) = (&p.toks[p.pos + k], &p.toks[(p.pos + k + 1).min(p.toks.len() - 1)]);
            a.line == b.line && b.col == a.col + 1
        };
        let op = match (self.peek(), self.peek_at(1)) {
            (Tok::Op(o @ ("+" | "-" | "*" | "/" | "^")), Tok::Op("=")) if adjacent(self, 0) => Some(*o),
            (Tok::Op(o @ ("+" | "-")), Tok::Op(o2))
                if o == o2 && adjacent(self, 0) && matches!(self.peek_at(2), Tok::Newline | Tok::Eof | Tok::Op(";" | ",")) =>
            {
                Some(if *o == "+" { "++" } else { "--" })
            }
            _ => None,
        };
        let (Some(op), Some(lv)) = (op, to_lvalue(&target)) else {
            self.pos = save;
            return Ok(None);
        };
        let col = self.col();
        self.next();
        self.next();
        let (bin, rhs) = match op {
            "++" => (BinOp::Add, Expr::Num(1.0)),
            "--" => (BinOp::Sub, Expr::Num(1.0)),
            o => {
                let bin = match o {
                    "+" => BinOp::Add,
                    "-" => BinOp::Sub,
                    "*" => BinOp::MatMul,
                    "/" => BinOp::MatDiv,
                    _ => BinOp::MatPow,
                };
                (bin, self.expr()?)
            }
        };
        let value = self.at(col, Expr::Binary(bin, Box::new(target), Box::new(rhs)));
        Ok(Some(StmtKind::OpAssign(lv, value)))
    }

    fn try_lvalue_list(&mut self) -> Option<Vec<LValue>> {
        self.next(); // [
        let mut out = Vec::new();
        loop {
            match self.peek() {
                Tok::Op("~") => {
                    self.next();
                    out.push(LValue::Ignore);
                }
                Tok::Op("]") => {
                    self.next();
                    return Some(out);
                }
                Tok::Ident(_) => out.push(to_lvalue(&self.postfix().ok()?)?),
                _ => return None,
            }
            match self.next() {
                Tok::Op(",") => {}
                Tok::Op("]") => return Some(out),
                _ => return None,
            }
        }
    }

    // ---------------- expressions ----------------

    pub fn expr(&mut self) -> Result<Expr> {
        self.nested(|p| p.binary_level(0))
    }

    fn binary_level(&mut self, level: usize) -> Result<Expr> {
        const LEVELS: &[&[(&str, BinOp)]] = &[
            &[("||", BinOp::OrOr)],
            &[("&&", BinOp::AndAnd)],
            &[("|", BinOp::Or)],
            &[("&", BinOp::And)],
            &[
                ("==", BinOp::Eq),
                ("~=", BinOp::Ne),
                ("!=", BinOp::Ne),
                ("<=", BinOp::Le),
                (">=", BinOp::Ge),
                ("<", BinOp::Lt),
                (">", BinOp::Gt),
            ],
        ];
        if level == LEVELS.len() {
            return self.range();
        }
        let mut lhs = self.binary_level(level + 1)?;
        'outer: loop {
            for (op, b) in LEVELS[level] {
                if self.is_op(op) {
                    let col = self.col();
                    self.next();
                    let rhs = self.binary_level(level + 1)?;
                    lhs = self.binop(col, *b, lhs, rhs)?;
                    continue 'outer;
                }
            }
            return Ok(lhs);
        }
    }

    fn range(&mut self) -> Result<Expr> {
        let a = self.additive()?;
        if self.is_op(":") && !(self.index_depth > 0 && matches!(self.peek_at(1), Tok::Op(",") | Tok::Op(")") | Tok::Op("}"))) {
            let col = self.col();
            self.next();
            let b = self.additive()?;
            if self.eat_op(":") {
                let c = self.additive()?;
                return Ok(self.at(col, Expr::Range(Box::new(a), Some(Box::new(b)), Box::new(c))));
            }
            return Ok(self.at(col, Expr::Range(Box::new(a), None, Box::new(b))));
        }
        Ok(a)
    }

    fn additive(&mut self) -> Result<Expr> {
        let mut lhs = self.multiplicative()?;
        loop {
            let op = match self.peek() {
                Tok::Op("+") => BinOp::Add,
                Tok::Op("-") => BinOp::Sub,
                _ => return Ok(lhs),
            };
            let col = self.col();
            self.next();
            let rhs = self.multiplicative()?;
            lhs = self.binop(col, op, lhs, rhs)?;
        }
    }

    fn multiplicative(&mut self) -> Result<Expr> {
        let mut lhs = self.unary()?;
        loop {
            let op = match self.peek() {
                Tok::Op("*") => BinOp::MatMul,
                Tok::Op("/") => BinOp::MatDiv,
                Tok::Op("\\") => BinOp::MatLDiv,
                Tok::Op(".*") => BinOp::ElMul,
                Tok::Op("./") => BinOp::ElDiv,
                Tok::Op(".\\") => BinOp::ElLDiv,
                _ => return Ok(lhs),
            };
            let col = self.col();
            self.next();
            let rhs = self.unary()?;
            lhs = self.binop(col, op, lhs, rhs)?;
        }
    }

    fn unary(&mut self) -> Result<Expr> {
        let op = match self.peek() {
            Tok::Op("-") => UnOp::Neg,
            Tok::Op("+") => UnOp::Plus,
            Tok::Op("!") | Tok::Op("~") => UnOp::Not,
            _ => return self.power(),
        };
        self.next();
        Ok(Expr::Unary(op, Box::new(self.nested(Self::unary)?)))
    }

    fn power(&mut self) -> Result<Expr> {
        let mut base = self.postfix()?;
        loop {
            let op = match self.peek() {
                Tok::Op("^") => BinOp::MatPow,
                Tok::Op(".^") => BinOp::ElPow,
                _ => return Ok(base),
            };
            let col = self.col();
            self.next();
            // allow 2^-1
            let exp = match self.peek() {
                Tok::Op("-") => {
                    self.next();
                    Expr::Unary(UnOp::Neg, Box::new(self.postfix()?))
                }
                Tok::Op("+") => {
                    self.next();
                    self.postfix()?
                }
                _ => self.postfix()?,
            };
            base = self.binop(col, op, base, exp)?;
        }
    }

    /// Arguments of `(…)` or `{…}` after the opening bracket, up to and including `close`.
    fn index_args(&mut self, close: &'static str) -> Result<Vec<Expr>> {
        self.index_depth += 1;
        self.end_depth += 1;
        let mut args = Vec::new();
        while !self.is_op(close) {
            if self.is_op(":") && matches!(self.peek_at(1), Tok::Op(o) if *o == "," || *o == close) {
                self.next();
                args.push(Expr::Colon);
            } else {
                args.push(self.expr()?);
            }
            if !self.eat_op(",") {
                break;
            }
        }
        self.index_depth -= 1;
        self.end_depth -= 1;
        self.expect_op(close)?;
        Ok(args)
    }

    fn postfix(&mut self) -> Result<Expr> {
        let col = self.col();
        let mut e = self.primary()?;
        // obj@Super(args) (the superclass constructor) and method@Super(obj, args)
        if let (Expr::Ident(a), Tok::Op("@"), Tok::Ident(_)) = (e.strip(), self.peek(), self.peek_at(1)) {
            let mut name = format!("{a}@");
            self.next();
            name.push_str(&self.ident()?);
            while self.is_op(".") && matches!(self.peek_at(1), Tok::Ident(_)) {
                self.next();
                name.push('.');
                name.push_str(&self.ident()?);
            }
            e = self.at(col, Expr::Ident(name));
        }
        loop {
            if self.is_op("(") {
                self.next();
                let args = self.index_args(")")?;
                e = self.at(col, Expr::Call(Box::new(e), args));
            } else if self.is_op("{") {
                self.next();
                let args = self.index_args("}")?;
                e = self.at(col, Expr::CellIndex(Box::new(e), args));
            } else if self.is_op(".") && matches!(self.peek_at(1), Tok::Ident(_)) {
                self.next();
                let name = match self.next() {
                    Tok::Ident(s) => s,
                    _ => unreachable!(),
                };
                e = self.at(col, Expr::Field(Box::new(e), name));
            } else if self.is_op(".") && matches!(self.peek_at(1), Tok::Op("(")) {
                self.next();
                self.next();
                let saved = self.index_depth;
                self.index_depth = 0;
                let name = self.expr()?;
                self.index_depth = saved;
                self.expect_op(")")?;
                e = self.at(col, Expr::DynField(Box::new(e), Box::new(name)));
            } else if self.is_op("'") {
                self.next();
                e = Expr::Transpose(Box::new(e));
            } else if self.is_op(".'") {
                self.next();
                e = Expr::DotTranspose(Box::new(e));
            } else {
                return Ok(e);
            }
        }
    }

    fn primary(&mut self) -> Result<Expr> {
        let col = self.col();
        match self.next() {
            Tok::Num(v) => Ok(Expr::Num(v)),
            Tok::Imag(v) => Ok(Expr::Imag(v)),
            Tok::Str(s) => Ok(Expr::Str(s)),
            Tok::DStr(s) => Ok(Expr::DStr(s)),
            Tok::Ident(s) if s == "end" && self.end_depth > 0 => Ok(Expr::End),
            Tok::Ident(s) if KEYWORDS.contains(&s.as_str()) => {
                Err(self.err(&format!("Unexpected keyword `{s}`")))
            }
            Tok::Ident(s) => Ok(self.at(col, Expr::Ident(s))),
            Tok::Op("(") => {
                let saved = self.index_depth;
                self.index_depth = 0;
                let e = self.expr()?;
                self.index_depth = saved;
                self.expect_op(")")?;
                Ok(e)
            }
            Tok::Op("[") => {
                let rows = self.matrix("]")?;
                Ok(self.at(col, Expr::Matrix(rows)))
            }
            Tok::Op("{") => {
                let rows = self.matrix("}")?;
                Ok(self.at(col, Expr::Cell(rows)))
            }
            Tok::Op("@") => {
                if self.eat_op("(") {
                    let mut params = Vec::new();
                    while !self.eat_op(")") {
                        params.push(self.ident()?);
                        self.eat_op(",");
                    }
                    // an anonymous function's body has its own indexing: `end` there is not ours
                    let saved = (self.index_depth, self.end_depth);
                    (self.index_depth, self.end_depth) = (0, 0);
                    let body = self.expr();
                    (self.index_depth, self.end_depth) = saved;
                    let body = body?;
                    Ok(Expr::AnonFn(params, Rc::new(body)))
                } else {
                    Ok(Expr::FuncHandle(self.ident()?))
                }
            }
            // `?Name` (or `?pkg.Name`): the class's meta.class, as metaclass("Name")
            Tok::Op("?") => {
                let mut name = self.ident()?;
                while self.is_op(".") && matches!(self.peek_at(1), Tok::Ident(_)) {
                    self.next();
                    name.push('.');
                    name.push_str(&self.ident()?);
                }
                Ok(self.at(col, Expr::Call(Box::new(Expr::Ident("metaclass".into())), vec![Expr::Str(name)])))
            }
            t => Err(self.err(&format!("Unexpected {}", describe(&t)))),
        }
    }

    fn matrix(&mut self, close: &str) -> Result<Vec<Vec<Expr>>> {
        let saved = self.index_depth;
        self.index_depth = 0;
        let mut rows: Vec<Vec<Expr>> = Vec::new();
        let mut row: Vec<Expr> = Vec::new();
        loop {
            if self.eat_op(close) {
                break;
            }
            if self.eat_op(";") {
                if !row.is_empty() {
                    rows.push(std::mem::take(&mut row));
                }
                continue;
            }
            if self.eat_op(",") {
                continue;
            }
            if self.peek() == &Tok::Eof {
                return Err(self.err(&format!("Missing `{close}`")));
            }
            row.push(self.expr()?);
        }
        if !row.is_empty() {
            rows.push(row);
        }
        self.index_depth = saved;
        Ok(rows)
    }
}

/// Turn the left side of `=` into an assignment target.
fn to_lvalue(e: &Expr) -> Option<LValue> {
    fn walk(e: &Expr, path: &mut Vec<Access>) -> Option<String> {
        match e.strip() {
            Expr::Ident(n) => Some(n.clone()),
            Expr::Call(base, args) => {
                let n = walk(base, path)?;
                path.push(Access::Paren(args.clone()));
                Some(n)
            }
            Expr::CellIndex(base, args) => {
                let n = walk(base, path)?;
                path.push(Access::Brace(args.clone()));
                Some(n)
            }
            Expr::Field(base, f) => {
                let n = walk(base, path)?;
                path.push(Access::Field(f.clone()));
                Some(n)
            }
            Expr::DynField(base, f) => {
                let n = walk(base, path)?;
                path.push(Access::DynField((**f).clone()));
                Some(n)
            }
            _ => None,
        }
    }
    let mut path = Vec::new();
    let name = walk(e, &mut path)?;
    Some(if path.is_empty() { LValue::Var(name) } else { LValue::Path(name, path) })
}

fn describe(t: &Tok) -> String {
    match t {
        Tok::Num(v) => format!("number `{v}`"),
        Tok::Imag(v) => format!("number `{v}i`"),
        Tok::Str(s) | Tok::DStr(s) => format!("string \"{s}\""),
        Tok::Ident(s) => format!("`{s}`"),
        Tok::Op(o) => format!("`{o}`"),
        Tok::Newline => "end of line".into(),
        Tok::Eof => "end of input".into(),
    }
}

/// `public`, `protected`, `private`, `immutable` as a [`Visibility`] (a class list counts as
/// protected).
fn access_of(v: &str) -> Visibility {
    match v {
        "private" => Visibility::Private,
        "protected" | "list" => Visibility::Protected,
        "immutable" => Visibility::Immutable,
        _ => Visibility::Public,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_basics() {
        let s = parse("x = [1 2; 3 4];\ny = x(end, :)'\nif y(1) > 2, disp('ok'), end").unwrap();
        assert_eq!(s.len(), 3);
        assert!(!s[0].print);
        assert!(s[1].print);
    }
    #[test]
    fn fields_and_commands() {
        let s = parse("T.age = T.age + 1\nhold on\naxis equal tight;").unwrap();
        match &s[0].kind {
            StmtKind::Assign(lv, Expr::Binary(_, a, _)) => {
                assert_eq!(lv[0], LValue::Path("T".into(), vec![Access::Field("age".into())]));
                assert_eq!(**a, Expr::Field(Box::new(Expr::Ident("T".into())), "age".into()));
            }
            k => panic!("{k:?}"),
        }
        assert_eq!(s[1].kind, StmtKind::Expr(Expr::Call(Box::new(Expr::Ident("hold".into())), vec![Expr::Str("on".into())])));
        match &s[2].kind {
            StmtKind::Expr(Expr::Call(_, args)) => assert_eq!(args.len(), 2),
            k => panic!("{k:?}"),
        }
        assert!(!s[2].print);
        // element-wise operators are not field access
        assert!(parse("y = x.^2 + x.*x").is_ok());
    }
    #[test]
    fn precedence() {
        let s = parse("-2^2").unwrap();
        match &s[0].kind {
            StmtKind::Expr(Expr::Unary(UnOp::Neg, _)) => {}
            k => panic!("{k:?}"),
        }
    }
}
