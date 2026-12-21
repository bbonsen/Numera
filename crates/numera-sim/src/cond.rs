//! Conditions of the `if` block: small expressions of the inputs `u1`, `u2`, …
//!
//! Numbers, `u1`…`un`, `+ - * /`, comparisons `< <= > >= == ~= !=`, logic `&& || ! ~` (also
//! `&`, `|`), parentheses and `abs(x)`, `min(a, b)`, `max(a, b)`, `floor(x)`, `ceil(x)`,
//! `round(x)`. True is any nonzero value. The same expression is evaluated by the simulator
//! and written as C by the code generator; its comparisons give the zero-crossing functions
//! that locate the instants where the result can change.

#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    Num(f64),
    /// Input p (0-based).
    In(usize),
    Neg(Box<Expr>),
    Not(Box<Expr>),
    Bin(Op, Box<Expr>, Box<Expr>),
    Call(Fun, Vec<Expr>),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Op {
    Add,
    Sub,
    Mul,
    Div,
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    Ne,
    And,
    Or,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fun {
    Abs,
    Min,
    Max,
    Floor,
    Ceil,
    Round,
}

impl Op {
    fn is_compare(self) -> bool {
        matches!(self, Op::Lt | Op::Le | Op::Gt | Op::Ge | Op::Eq | Op::Ne)
    }
    fn c(self) -> &'static str {
        match self {
            Op::Add => "+",
            Op::Sub => "-",
            Op::Mul => "*",
            Op::Div => "/",
            Op::Lt => "<",
            Op::Le => "<=",
            Op::Gt => ">",
            Op::Ge => ">=",
            Op::Eq => "==",
            Op::Ne => "!=",
            Op::And => "&&",
            Op::Or => "||",
        }
    }
}

fn b(v: bool) -> f64 {
    if v { 1.0 } else { 0.0 }
}

impl Expr {
    /// The value for inputs `u`.
    pub fn eval(&self, u: &dyn Fn(usize) -> f64) -> f64 {
        match self {
            Expr::Num(v) => *v,
            Expr::In(p) => u(*p),
            Expr::Neg(e) => -e.eval(u),
            Expr::Not(e) => b(e.eval(u) == 0.0),
            Expr::Bin(op, l, r) => {
                let l = l.eval(u);
                // logic short-circuits like C
                match op {
                    Op::And => return b(l != 0.0 && r.eval(u) != 0.0),
                    Op::Or => return b(l != 0.0 || r.eval(u) != 0.0),
                    _ => {}
                }
                let r = r.eval(u);
                match op {
                    Op::Add => l + r,
                    Op::Sub => l - r,
                    Op::Mul => l * r,
                    Op::Div => l / r,
                    Op::Lt => b(l < r),
                    Op::Le => b(l <= r),
                    Op::Gt => b(l > r),
                    Op::Ge => b(l >= r),
                    Op::Eq => b(l == r),
                    Op::Ne => b(l != r),
                    Op::And | Op::Or => unreachable!(),
                }
            }
            Expr::Call(f, a) => {
                let x = a[0].eval(u);
                match f {
                    Fun::Abs => x.abs(),
                    Fun::Floor => x.floor(),
                    Fun::Ceil => x.ceil(),
                    Fun::Round => x.round(),
                    Fun::Min => x.min(a[1].eval(u)),
                    Fun::Max => x.max(a[1].eval(u)),
                }
            }
        }
    }

    /// The expression in C; `u(p)` gives the C expression of input p.
    pub fn c(&self, u: &dyn Fn(usize) -> String) -> String {
        match self {
            Expr::Num(v) => crate::codegen::c_num(*v),
            Expr::In(p) => u(*p),
            Expr::Neg(e) => format!("(-{})", e.c(u)),
            Expr::Not(e) => format!("({} == 0.0 ? 1.0 : 0.0)", e.c(u)),
            Expr::Bin(op, l, r) if op.is_compare() || matches!(op, Op::And | Op::Or) => {
                let (l, r) = (l.c(u), r.c(u));
                let (l, r) = if matches!(op, Op::And | Op::Or) { (format!("({l} != 0.0)"), format!("({r} != 0.0)")) } else { (l, r) };
                format!("({l} {} {r} ? 1.0 : 0.0)", op.c())
            }
            Expr::Bin(op, l, r) => format!("({} {} {})", l.c(u), op.c(), r.c(u)),
            Expr::Call(f, a) => {
                let x = a[0].c(u);
                match f {
                    Fun::Abs => format!("fabs({x})"),
                    Fun::Floor => format!("floor({x})"),
                    Fun::Ceil => format!("ceil({x})"),
                    Fun::Round => format!("round({x})"),
                    Fun::Min => format!("fmin({x}, {})", a[1].c(u)),
                    Fun::Max => format!("fmax({x}, {})", a[1].c(u)),
                }
            }
        }
    }

    /// Zero-crossing functions: `lhs - rhs` of every comparison, and the argument of every
    /// rounding function shifted to its next jump, in a fixed order. Collected as expressions.
    pub fn crossings(&self, out: &mut Vec<Expr>) {
        match self {
            Expr::Num(_) | Expr::In(_) => {}
            Expr::Neg(e) | Expr::Not(e) => e.crossings(out),
            Expr::Bin(op, l, r) => {
                l.crossings(out);
                r.crossings(out);
                if op.is_compare() {
                    out.push(Expr::Bin(Op::Sub, l.clone(), r.clone()));
                } else if matches!(op, Op::And | Op::Or) {
                    // a plain number used as a truth value changes where it crosses zero
                    for e in [l, r] {
                        if !e.is_boolean() {
                            out.push((**e).clone());
                        }
                    }
                }
            }
            Expr::Call(_, a) => a.iter().for_each(|e| e.crossings(out)),
        }
    }

    /// Whether the value is always 0 or 1.
    fn is_boolean(&self) -> bool {
        matches!(self, Expr::Not(_)) || matches!(self, Expr::Bin(op, ..) if op.is_compare() || matches!(op, Op::And | Op::Or))
    }
}

/// Parse a condition of an `if` block with `n` inputs.
pub fn parse(src: &str, n: usize) -> Result<Expr, String> {
    let toks = lex(src)?;
    let mut p = Parser { t: toks, at: 0, n };
    let e = p.or()?;
    if p.at < p.t.len() {
        return Err(format!("unexpected `{}` in `{src}`", p.t[p.at].text()));
    }
    Ok(e)
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Num(f64),
    Id(String),
    Sym(&'static str),
}

impl Tok {
    fn text(&self) -> String {
        match self {
            Tok::Num(v) => v.to_string(),
            Tok::Id(s) => s.clone(),
            Tok::Sym(s) => s.to_string(),
        }
    }
}

fn lex(s: &str) -> Result<Vec<Tok>, String> {
    let c: Vec<char> = s.chars().collect();
    let mut v = Vec::new();
    let mut i = 0;
    const SYMS: [&str; 20] = ["&&", "||", "<=", ">=", "==", "~=", "!=", "<", ">", "&", "|", "~", "!", "+", "-", "*", "/", "(", ")", ","];
    while i < c.len() {
        let ch = c[i];
        if ch.is_whitespace() {
            i += 1;
        } else if ch.is_ascii_digit() || (ch == '.' && c.get(i + 1).is_some_and(|d| d.is_ascii_digit())) {
            let st = i;
            while i < c.len() && (c[i].is_ascii_digit() || c[i] == '.') {
                i += 1;
            }
            if i < c.len() && (c[i] == 'e' || c[i] == 'E') {
                i += 1;
                if i < c.len() && (c[i] == '+' || c[i] == '-') {
                    i += 1;
                }
                while i < c.len() && c[i].is_ascii_digit() {
                    i += 1;
                }
            }
            let t: String = c[st..i].iter().collect();
            v.push(Tok::Num(t.parse().map_err(|_| format!("bad number `{t}`"))?));
        } else if ch.is_alphabetic() || ch == '_' {
            let st = i;
            while i < c.len() && (c[i].is_alphanumeric() || c[i] == '_') {
                i += 1;
            }
            v.push(Tok::Id(c[st..i].iter().collect()));
        } else {
            let rest: String = c[i..c.len().min(i + 2)].iter().collect();
            let sym = SYMS.iter().find(|s| rest.starts_with(**s)).ok_or_else(|| format!("unexpected `{ch}` in `{s}`"))?;
            v.push(Tok::Sym(sym));
            i += sym.chars().count();
        }
    }
    Ok(v)
}

struct Parser {
    t: Vec<Tok>,
    at: usize,
    n: usize,
}

impl Parser {
    fn eat(&mut self, syms: &[&'static str]) -> Option<&'static str> {
        match self.t.get(self.at) {
            Some(Tok::Sym(s)) if syms.contains(s) => {
                self.at += 1;
                Some(s)
            }
            _ => None,
        }
    }
    fn or(&mut self) -> Result<Expr, String> {
        let mut l = self.and()?;
        while self.eat(&["||", "|"]).is_some() {
            l = Expr::Bin(Op::Or, Box::new(l), Box::new(self.and()?));
        }
        Ok(l)
    }
    fn and(&mut self) -> Result<Expr, String> {
        let mut l = self.cmp()?;
        while self.eat(&["&&", "&"]).is_some() {
            l = Expr::Bin(Op::And, Box::new(l), Box::new(self.cmp()?));
        }
        Ok(l)
    }
    fn cmp(&mut self) -> Result<Expr, String> {
        let mut l = self.add()?;
        while let Some(s) = self.eat(&["<", "<=", ">", ">=", "==", "~=", "!="]) {
            let op = match s {
                "<" => Op::Lt,
                "<=" => Op::Le,
                ">" => Op::Gt,
                ">=" => Op::Ge,
                "==" => Op::Eq,
                _ => Op::Ne,
            };
            l = Expr::Bin(op, Box::new(l), Box::new(self.add()?));
        }
        Ok(l)
    }
    fn add(&mut self) -> Result<Expr, String> {
        let mut l = self.mul()?;
        while let Some(s) = self.eat(&["+", "-"]) {
            l = Expr::Bin(if s == "+" { Op::Add } else { Op::Sub }, Box::new(l), Box::new(self.mul()?));
        }
        Ok(l)
    }
    fn mul(&mut self) -> Result<Expr, String> {
        let mut l = self.unary()?;
        while let Some(s) = self.eat(&["*", "/"]) {
            l = Expr::Bin(if s == "*" { Op::Mul } else { Op::Div }, Box::new(l), Box::new(self.unary()?));
        }
        Ok(l)
    }
    fn unary(&mut self) -> Result<Expr, String> {
        match self.eat(&["-", "+", "!", "~"]) {
            Some("-") => Ok(Expr::Neg(Box::new(self.unary()?))),
            Some("+") => self.unary(),
            Some(_) => Ok(Expr::Not(Box::new(self.unary()?))),
            None => self.atom(),
        }
    }
    fn atom(&mut self) -> Result<Expr, String> {
        let tok = self.t.get(self.at).cloned().ok_or("the condition ends too early")?;
        self.at += 1;
        match tok {
            Tok::Num(v) => Ok(Expr::Num(v)),
            Tok::Sym("(") => {
                let e = self.or()?;
                self.eat(&[")"]).ok_or("missing `)`")?;
                Ok(e)
            }
            Tok::Id(name) => {
                if let Some(p) = name.strip_prefix('u').and_then(|d| d.parse::<usize>().ok()) {
                    if p == 0 || p > self.n {
                        return Err(format!("`{name}`: the block has {} input(s) (u1 … u{})", self.n, self.n));
                    }
                    return Ok(Expr::In(p - 1));
                }
                if name == "true" || name == "false" {
                    return Ok(Expr::Num(b(name == "true")));
                }
                let (f, nargs) = match name.as_str() {
                    "abs" => (Fun::Abs, 1),
                    "floor" => (Fun::Floor, 1),
                    "ceil" => (Fun::Ceil, 1),
                    "round" => (Fun::Round, 1),
                    "min" => (Fun::Min, 2),
                    "max" => (Fun::Max, 2),
                    _ => return Err(format!("unknown name `{name}` (inputs are u1, u2, …)")),
                };
                self.eat(&["("]).ok_or_else(|| format!("`{name}` needs (…)"))?;
                let mut args = vec![self.or()?];
                while self.eat(&[","]).is_some() {
                    args.push(self.or()?);
                }
                self.eat(&[")"]).ok_or("missing `)`")?;
                if args.len() != nargs {
                    return Err(format!("`{name}` takes {nargs} argument(s)"));
                }
                Ok(Expr::Call(f, args))
            }
            t => Err(format!("unexpected `{}`", t.text())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_evaluates() {
        let e = parse("u1 > 0 && ~(u2 <= 3) || abs(u1) == 7", 2).unwrap();
        assert_eq!(e.eval(&|p| [1.0, 4.0][p]), 1.0);
        assert_eq!(e.eval(&|p| [1.0, 2.0][p]), 0.0);
        assert_eq!(e.eval(&|p| [-7.0, 2.0][p]), 1.0);
        let mut z = Vec::new();
        e.crossings(&mut z);
        assert_eq!(z.len(), 3);
        assert!(parse("u3 > 0", 2).is_err());
        assert!(parse("u1 >", 1).is_err());
        assert_eq!(parse("-2*u1 + 1e1/5", 1).unwrap().eval(&|_| 1.0), 0.0);
    }
}
