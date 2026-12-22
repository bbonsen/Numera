//! Expressions back to source text, as MATLAB's `func2str` writes them: no spaces around
//! operators (`@(x)x.^2+1`) and parentheses only where the precedence needs them.

use crate::ast::{BinOp, Expr, UnOp};
use crate::value::fmt_num;

/// Binding strength, as the parser's levels: higher binds tighter.
fn prec(e: &Expr) -> u8 {
    match e.strip() {
        Expr::Binary(op, ..) => binop(*op).1,
        Expr::Range(..) => 6,
        Expr::Unary(..) => 9,
        _ => 11,
    }
}

fn binop(op: BinOp) -> (&'static str, u8) {
    match op {
        BinOp::OrOr => ("||", 1),
        BinOp::AndAnd => ("&&", 2),
        BinOp::Or => ("|", 3),
        BinOp::And => ("&", 4),
        BinOp::Eq => ("==", 5),
        BinOp::Ne => ("~=", 5),
        BinOp::Lt => ("<", 5),
        BinOp::Le => ("<=", 5),
        BinOp::Gt => (">", 5),
        BinOp::Ge => (">=", 5),
        BinOp::Add => ("+", 7),
        BinOp::Sub => ("-", 7),
        BinOp::MatMul => ("*", 8),
        BinOp::MatDiv => ("/", 8),
        BinOp::MatLDiv => ("\\", 8),
        BinOp::ElMul => (".*", 8),
        BinOp::ElDiv => ("./", 8),
        BinOp::ElLDiv => (".\\", 8),
        BinOp::MatPow => ("^", 10),
        BinOp::ElPow => (".^", 10),
    }
}

fn wrap(e: &Expr, parens: bool) -> String {
    if parens { format!("({})", expr(e)) } else { expr(e) }
}

fn list(es: &[Expr]) -> String {
    es.iter().map(expr).collect::<Vec<_>>().join(",")
}

fn rows(rs: &[Vec<Expr>]) -> String {
    rs.iter().map(|r| list(r)).collect::<Vec<_>>().join(";")
}

fn quote(s: &str, q: char) -> String {
    let doubled = format!("{q}{q}");
    format!("{q}{}{q}", s.replace(q, &doubled))
}

/// The source text of `e`.
pub fn expr(e: &Expr) -> String {
    match e {
        Expr::At(_, e) => expr(e),
        Expr::Num(x) => fmt_number(*x),
        Expr::Imag(x) => format!("{}i", fmt_number(*x)),
        Expr::Str(s) => quote(s, '\''),
        Expr::DStr(s) => quote(s, '"'),
        Expr::Ident(n) => n.clone(),
        Expr::Colon => ":".into(),
        Expr::End => "end".into(),
        Expr::Matrix(r) => format!("[{}]", rows(r)),
        Expr::Cell(r) => format!("{{{}}}", rows(r)),
        Expr::Range(a, s, b) => {
            let part = |x: &Expr| wrap(x, prec(x) <= 6);
            match s {
                Some(s) => format!("{}:{}:{}", part(a), part(s), part(b)),
                None => format!("{}:{}", part(a), part(b)),
            }
        }
        Expr::Binary(op, a, b) => {
            let (sym, p) = binop(*op);
            let right = if p == 10 { prec(b) < 9 } else { prec(b) <= p };
            format!("{}{sym}{}", wrap(a, prec(a) < p || (p == 10 && prec(a) <= 10)), wrap(b, right))
        }
        Expr::Unary(op, a) => {
            let sym = match op {
                UnOp::Neg => "-",
                UnOp::Plus => "+",
                UnOp::Not => "~",
            };
            format!("{sym}{}", wrap(a, prec(a) < 9))
        }
        Expr::Transpose(a) => format!("{}'", wrap(a, prec(a) < 11)),
        Expr::DotTranspose(a) => format!("{}.'", wrap(a, prec(a) < 11)),
        Expr::Call(f, args) => format!("{}({})", wrap(f, prec(f) < 11), list(args)),
        Expr::CellIndex(c, args) => format!("{}{{{}}}", wrap(c, prec(c) < 11), list(args)),
        Expr::Field(b, n) => format!("{}.{n}", wrap(b, prec(b) < 11)),
        Expr::DynField(b, n) => format!("{}.({})", wrap(b, prec(b) < 11), expr(n)),
        Expr::AnonFn(params, body) => format!("@({}){}", params.join(","), expr(body)),
        Expr::FuncHandle(n) => format!("@{n}"),
    }
}

/// A number as it was most likely written: whole numbers plainly, others with enough
/// digits to read back the same value.
fn fmt_number(x: f64) -> String {
    if x.fract() == 0.0 && x.abs() < 1e15 {
        return format!("{}", x as i64);
    }
    let short = fmt_num(x);
    if short.parse::<f64>().ok() == Some(x) { short } else { format!("{x}") }
}
