//! Printing expressions as readable text (`x^2 + 2*x + 1`, `sin(x)/x`) and as LaTeX.

use crate::expr::{Const, Expr, Func, Node};
use crate::num::Num;
use std::fmt;

const P_EQ: u8 = 0;
const P_ADD: u8 = 1;
const P_MUL: u8 = 2;
const P_POW: u8 = 3;
const P_ATOM: u8 = 4;

/// Total polynomial degree of a term, used to print sums highest degree first.
fn degree(e: &Expr) -> f64 {
    match e.node() {
        Node::Num(_) | Node::Const(_) | Node::Big(_) => 0.0,
        Node::Sym(_) | Node::Fun(..) => 1.0,
        Node::Pow(b, x) => match x.as_num() {
            Some(n) => n.to_f64() * degree(b).max(if b.is_constant() { 0.0 } else { 1.0 }),
            None => 1.0,
        },
        Node::Mul(v) => v.iter().map(degree).sum(),
        Node::Add(v) => v.iter().map(degree).fold(0.0, f64::max),
        Node::Eq(..) | Node::Rel(..) => 0.0,
        Node::Ufun(..) | Node::Pfun(..) => 1.0,
    }
}

/// Degree of a term in one symbol.
fn degree_in(e: &Expr, s: &Expr) -> f64 {
    e.factors()
        .iter()
        .map(|f| {
            let (b, x) = f.base_exp();
            if b == *s {
                x.as_num().map_or(1.0, |n| n.to_f64())
            } else {
                0.0
            }
        })
        .sum()
}

/// Terms of a sum in display order: highest total degree first, then by powers of the
/// symbols in alphabetical order (`x^3 + 3*x^2*y + 3*x*y^2 + y^3`), numbers last.
pub fn display_terms(e: &Expr) -> Vec<Expr> {
    let mut t = e.terms();
    let mut syms = e.symbols();
    // the main variable (a one-letter name closest to x, as MATLAB's symvar picks it)
    // decides the order first: s^2 + 2*zeta*omega*s + omega^2
    // (only a symbol that occurs squared or higher counts, so a + b stays a + b)
    let main = syms
        .iter()
        .filter(|s| s.as_sym().is_some_and(|n| n.len() == 1 && n.chars().all(|c| c.is_ascii_lowercase())))
        .filter(|s| t.iter().any(|x| degree_in(x, s) >= 2.0))
        .min_by_key(|s| {
            let c = s.as_sym().unwrap().chars().next().unwrap() as i32;
            ((c - 'x' as i32).abs(), c < 'x' as i32)
        })
        .cloned();
    if let Some(m) = &main {
        syms.retain(|s| s != m);
        syms.insert(0, m.clone());
    }
    let main_deg = |x: &Expr| main.as_ref().map_or(0.0, |m| degree_in(x, m));
    t.sort_by(|a, b| {
        let by_main = main_deg(b).partial_cmp(&main_deg(a)).unwrap_or(std::cmp::Ordering::Equal);
        by_main.then_with(|| degree(b).partial_cmp(&degree(a)).unwrap_or(std::cmp::Ordering::Equal)).then_with(|| {
            for s in &syms {
                let (da, db) = (degree_in(a, s), degree_in(b, s));
                if da != db {
                    return db.partial_cmp(&da).unwrap_or(std::cmp::Ordering::Equal);
                }
            }
            // y''(t) + 3*y'(t) + 2*y(t): higher derivatives first
            let (oa, ob) = (ufun_order(a), ufun_order(b));
            if oa != ob {
                return ob.cmp(&oa);
            }
            // exp(-t)/2 - exp(-2*t) + exp(-3*t)/2: larger exponential rates first
            if let (Some(ra), Some(rb)) = (exp_rate(a), exp_rate(b)) {
                if ra != rb {
                    return rb.partial_cmp(&ra).unwrap_or(std::cmp::Ordering::Equal);
                }
            }
            a.cmp(b)
        })
    });
    // `1 - x` reads better than `-x + 1`, and `a - b` better than `-b + a`
    if t.first().is_some_and(|f| f.is_negative_term()) && t.len() == 2 {
        if let Some(i) = t.iter().position(|x| !x.is_negative_term()) {
            let p = t.remove(i);
            t.insert(0, p);
        }
    }
    t
}

/// The highest derivative order of an undefined function in a term (-1 if none).
fn ufun_order(term: &Expr) -> i64 {
    term.factors()
        .iter()
        .map(|f| match f.base_exp().0.node() {
            Node::Ufun(_, _, k) => *k as i64,
            _ => -1,
        })
        .max()
        .unwrap_or(-1)
}

/// The numeric rate `k` of an `exp(k*u)` factor in a term.
fn exp_rate(term: &Expr) -> Option<f64> {
    term.factors().iter().find_map(|f| match f.node() {
        Node::Pow(b, u) if matches!(b.node(), Node::Const(Const::E)) => Some(u.split_coeff().0.to_f64()),
        _ => None,
    })
}

/// A product split into sign, numerator and denominator: `-3x/(2y) → (true, [3, x], [2, y])`.
struct Frac {
    neg: bool,
    num: Vec<Expr>,
    den: Vec<Expr>,
}

fn split_frac(e: &Expr) -> Frac {
    let mut f = Frac { neg: false, num: vec![], den: vec![] };
    let mut fs = e.factors();
    fs.sort_by(|a, b| {
        let (ba, bb) = (a.base_exp().0, b.base_exp().0);
        let key = |x: &Expr| match x.node() {
            Node::Num(_) | Node::Big(_) => 0,
            Node::Const(Const::I) => 4,
            Node::Const(Const::E) | Node::Fun(..) => 2,
            Node::Const(_) | Node::Sym(_) => 1,
            _ => 3,
        };
        key(&ba).cmp(&key(&bb)).then_with(|| ba.cmp(&bb))
    });
    for x in fs {
        match x.node() {
            Node::Num(n) => {
                if n.is_negative() {
                    f.neg = !f.neg;
                }
                let a = n.abs();
                match a {
                    Num::Rat(p, q) => {
                        if p != 1 {
                            f.num.insert(0, Expr::int(p));
                        }
                        if q != 1 {
                            f.den.insert(0, Expr::int(q));
                        }
                    }
                    Num::Big(_) => {
                        let (p, q) = (a.numer(), a.denom());
                        if !p.is_one() {
                            f.num.insert(0, Expr::num(p));
                        }
                        if !q.is_one() {
                            f.den.insert(0, Expr::num(q));
                        }
                    }
                    Num::Float(_) => {
                        if !a.is_one() {
                            f.num.insert(0, Expr::num(a))
                        }
                    }
                }
            }
            Node::Big(b) => {
                if b.is_negative() {
                    f.neg = !f.neg;
                }
                f.num.insert(0, Expr::big(b.abs()));
            }
            Node::Pow(b, ex) if ex.is_negative_term() && !matches!(b.node(), Node::Const(Const::E)) => {
                f.den.push(Expr::pow(b.clone(), ex.neg()));
            }
            _ => f.num.push(x),
        }
    }
    f
}

pub fn fmt_float(x: f64) -> String {
    if x.is_nan() {
        return "NaN".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "Inf".into() } else { "-Inf".into() };
    }
    if x == x.trunc() && x.abs() < 1e15 {
        return format!("{x:.1}");
    }
    let a = x.abs();
    if !(1e-4..1e15).contains(&a) {
        let s = format!("{x:.10e}");
        let (m, e) = s.split_once('e').unwrap();
        let m = m.trim_end_matches('0').trim_end_matches('.');
        return format!("{m}e{e}");
    }
    let s = format!("{x:.12}");
    let s = s.trim_end_matches('0').trim_end_matches('.').to_string();
    // keep about 12 significant digits
    s
}

// ------------------------------------------------------------------ plain text

fn text(e: &Expr, prec: u8) -> String {
    let (s, p) = text_p(e);
    if p < prec {
        format!("({s})")
    } else {
        s
    }
}

fn text_p(e: &Expr) -> (String, u8) {
    match e.node() {
        Node::Num(Num::Rat(p, 1)) => (p.to_string(), if *p < 0 { P_MUL } else { P_ATOM }),
        Node::Num(Num::Rat(p, q)) => (format!("{p}/{q}"), P_MUL),
        Node::Num(n @ Num::Big(r)) => (n.to_string(), if r.is_integer() && !n.is_negative() { P_ATOM } else { P_MUL }),
        Node::Num(Num::Float(x)) => (fmt_float(*x), if *x < 0.0 { P_MUL } else { P_ATOM }),
        Node::Big(b) => (b.to_string(), if b.is_negative() { P_MUL } else { P_ATOM }),
        Node::Sym(s) => (s.to_string(), P_ATOM),
        Node::Const(Const::Pi) => ("pi".into(), P_ATOM),
        Node::Const(Const::E) => ("exp(1)".into(), P_ATOM),
        Node::Const(Const::I) => ("1i".into(), P_ATOM),
        Node::Eq(a, b) => (format!("{} == {}", text(a, P_ADD), text(b, P_ADD)), P_EQ),
        Node::Rel(o, a, b) => (format!("{} {} {}", text(a, P_ADD), o.op(), text(b, P_ADD)), P_EQ),
        Node::Ufun(f, a, k) => (ufun_text(f, a, *k, &text(a, P_EQ)), P_ATOM),
        // conditions joined by `all_of`
        Node::Pfun(f, a, _) if &**f == "&" => (a.iter().map(|x| text(x, P_EQ)).collect::<Vec<_>>().join(" & "), P_EQ),
        Node::Pfun(f, a, _) if &**f == "|" => (a.iter().map(|x| text(x, P_EQ)).collect::<Vec<_>>().join(" | "), P_EQ),
        Node::Pfun(f, a, k) => (pfun_text(f, a, k, &|x| text(x, P_EQ)), P_ATOM),
        Node::Add(_) => {
            let mut s = String::new();
            for (i, t) in display_terms(e).iter().enumerate() {
                if i == 0 {
                    s += &text(t, P_ADD);
                } else if t.is_negative_term() {
                    s += " - ";
                    s += &text(&t.neg(), P_MUL);
                } else {
                    s += " + ";
                    s += &text(t, P_MUL);
                }
            }
            (s, P_ADD)
        }
        Node::Mul(_) | Node::Pow(..) => {
            if let Node::Pow(b, x) = e.node() {
                if !x.is_negative_term() || matches!(b.node(), Node::Const(Const::E)) {
                    return text_pow(b, x);
                }
            }
            let f = split_frac(e);
            // 3i and -2i read better than 3*1i
            if f.den.is_empty() && f.num.len() == 2 && f.num[1] == Expr::i() && f.num[0].as_num().is_some() {
                let s = format!("{}i", text(&f.num[0], P_ATOM));
                return (if f.neg { format!("-{s}") } else { s }, P_MUL);
            }
            let join = |v: &[Expr]| v.iter().map(|x| text(x, P_POW)).collect::<Vec<_>>().join("*");
            let mut s = if f.num.is_empty() { "1".to_string() } else { join(&f.num) };
            if f.num.len() == 1 && f.den.is_empty() {
                s = text(&f.num[0], P_MUL);
            }
            if !f.den.is_empty() {
                let d = if f.den.len() == 1 { text(&f.den[0], P_POW) } else { format!("({})", join(&f.den)) };
                s = format!("{s}/{d}");
            }
            (if f.neg { format!("-{s}") } else { s }, P_MUL)
        }
        // kroneckerDelta(m − n) as MATLAB's kroneckerDelta(m, n) when both sides have symbols
        Node::Fun(Func::KroneckerDelta, a) if delta_sides(a).is_some() => {
            let (l, r) = delta_sides(a).unwrap();
            (format!("kroneckerDelta({}, {})", text(&l, P_EQ), text(&r, P_EQ)), P_ATOM)
        }
        Node::Fun(f, a) => (format!("{}({})", f.name(), text(a, P_EQ)), P_ATOM),
    }
}

/// `f(x, y)`, and partial derivatives as MATLAB prints them: `diff(f(x, y), x, y)` (the
/// variables listed once per order; arguments that are not symbols use their position).
fn pfun_text(f: &str, a: &[Expr], k: &[u32], show: &dyn Fn(&Expr) -> String) -> String {
    if a.is_empty() {
        return f.to_string();
    }
    let call = format!("{f}({})", a.iter().map(show).collect::<Vec<_>>().join(", "));
    if k.iter().all(|&o| o == 0) {
        return call;
    }
    let mut vars = Vec::new();
    for (i, &o) in k.iter().enumerate() {
        let name = if a[i].as_sym().is_some() { show(&a[i]) } else { format!("#{}", i + 1) };
        for _ in 0..o {
            vars.push(name.clone());
        }
    }
    format!("diff({call}, {})", vars.join(", "))
}

/// `y(t)`, `diff(y(t), t, 2)` style is reserved for derivatives in the function's own
/// variable, which the caller cannot see here; derivatives print with primes: `y''(t)`,
/// `y'(0)`. Derivatives of the delta print as MATLAB does: `dirac(1, t)`.
fn ufun_text(f: &str, _a: &Expr, k: u32, arg: &str) -> String {
    if f == "dirac" {
        return format!("dirac({k}, {arg})");
    }
    let primes = if k <= 3 { "'".repeat(k as usize) } else { format!("^({k})") };
    format!("{f}{primes}({arg})")
}

fn text_pow(b: &Expr, x: &Expr) -> (String, u8) {
    if matches!(b.node(), Node::Const(Const::E)) {
        return (format!("exp({})", text(x, P_EQ)), P_ATOM);
    }
    if let Some(n) = x.as_num() {
        if n == Num::rat(1, 2) {
            return (format!("sqrt({})", text(b, P_EQ)), P_ATOM);
        }
    }
    let base = match b.node() {
        Node::Num(Num::Rat(p, 1)) if *p >= 0 => p.to_string(),
        _ => text(b, P_ATOM),
    };
    let ex = match x.node() {
        Node::Num(Num::Rat(p, 1)) if *p >= 0 => p.to_string(),
        _ => text(x, P_ATOM),
    };
    (format!("{base}^{ex}"), P_POW)
}

impl fmt::Display for Expr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&text(self, P_EQ))
    }
}

// ------------------------------------------------------------------ LaTeX

const GREEK: &[&str] = &[
    "alpha", "beta", "gamma", "delta", "epsilon", "varepsilon", "zeta", "eta", "theta", "vartheta", "iota", "kappa",
    "lambda", "mu", "nu", "xi", "rho", "sigma", "tau", "upsilon", "phi", "varphi", "chi", "psi", "omega", "Gamma",
    "Delta", "Theta", "Lambda", "Xi", "Pi", "Sigma", "Phi", "Psi", "Omega",
];

/// LaTeX for a symbol name: `omega_n → \omega_{n}`, `x1 → x_{1}`, `Kp → \mathrm{Kp}`.
pub fn latex_name(s: &str) -> String {
    let base_of = |b: &str| -> String {
        if GREEK.contains(&b) {
            format!("\\{b}")
        } else if b.chars().count() <= 1 {
            b.to_string()
        } else {
            format!("\\mathrm{{{b}}}")
        }
    };
    if let Some((b, sub)) = s.split_once('_') {
        if !b.is_empty() && !sub.is_empty() {
            return format!("{}_{{{}}}", base_of(b), latex_name(sub));
        }
    }
    let digits = s.chars().rev().take_while(|c| c.is_ascii_digit()).count();
    if digits > 0 && digits < s.len() {
        let (b, d) = s.split_at(s.len() - digits);
        return format!("{}_{{{d}}}", base_of(b));
    }
    base_of(s)
}

fn latex_fun(f: Func) -> &'static str {
    match f {
        Func::Sin => "\\sin",
        Func::Cos => "\\cos",
        Func::Tan => "\\tan",
        Func::Asin => "\\arcsin",
        Func::Acos => "\\arccos",
        Func::Atan => "\\arctan",
        Func::Sinh => "\\sinh",
        Func::Cosh => "\\cosh",
        Func::Tanh => "\\tanh",
        Func::Log => "\\ln",
        Func::Abs => "",
        Func::Sign => "\\operatorname{sign}",
        Func::Heaviside => "\\operatorname{H}",
        Func::Dirac => "\\delta",
        Func::KroneckerDelta => "\\delta",
        Func::Erf => "\\operatorname{erf}",
        Func::SinInt => "\\operatorname{Si}",
        Func::CosInt => "\\operatorname{Ci}",
    }
}

fn paren(s: &str) -> String {
    format!("\\left({s}\\right)")
}

fn tex(e: &Expr, prec: u8) -> String {
    let (s, p) = tex_p(e);
    if p < prec {
        paren(&s)
    } else {
        s
    }
}

fn tex_num(n: Num) -> (String, u8) {
    match n {
        Num::Rat(p, 1) => (p.to_string(), if p < 0 { P_MUL } else { P_ATOM }),
        Num::Rat(p, q) if p < 0 => (format!("-\\frac{{{}}}{{{q}}}", -p), P_MUL),
        Num::Rat(p, q) => (format!("\\frac{{{p}}}{{{q}}}"), P_MUL),
        Num::Big(r) if r.is_integer() => (r.num.to_string(), if r.num.is_negative() { P_MUL } else { P_ATOM }),
        Num::Big(r) if r.num.is_negative() => (format!("-\\frac{{{}}}{{{}}}", r.num.neg(), r.den), P_MUL),
        Num::Big(r) => (format!("\\frac{{{}}}{{{}}}", r.num, r.den), P_MUL),
        Num::Float(x) => {
            let s = fmt_float(x);
            let s = match s.split_once('e') {
                Some((m, e)) => format!("{m} \\times 10^{{{}}}", e.trim_start_matches('+').parse::<i32>().unwrap_or(0)),
                None => s,
            };
            if s == "Inf" {
                ("\\infty".into(), P_ATOM)
            } else {
                (s, if x < 0.0 { P_MUL } else { P_ATOM })
            }
        }
    }
}

/// Join factors of a product: a thin space, or `\cdot` between two numbers.
fn tex_product(v: &[Expr]) -> String {
    let mut s = String::new();
    for (i, x) in v.iter().enumerate() {
        let t = tex(x, P_POW);
        if i > 0 {
            let prev_num = v[i - 1].as_num().is_some();
            let starts_digit = t.starts_with(|c: char| c.is_ascii_digit()) || x.as_num().is_some();
            s += if prev_num && starts_digit || starts_digit { " \\cdot " } else { " " };
        }
        s += &t;
    }
    s
}

fn tex_p(e: &Expr) -> (String, u8) {
    match e.node() {
        Node::Num(n) => tex_num(n.clone()),
        Node::Big(b) => {
            let s = b.to_string();
            let s = match s.split_once('e') {
                Some((m, e)) => format!("{m} \\cdot 10^{{{}}}", e.trim_start_matches('+')),
                None => s,
            };
            (s, if b.is_negative() { P_MUL } else { P_ATOM })
        }
        Node::Sym(s) => (latex_name(s), P_ATOM),
        Node::Const(Const::Pi) => ("\\pi".into(), P_ATOM),
        Node::Const(Const::E) => ("e".into(), P_ATOM),
        Node::Const(Const::I) => ("i".into(), P_ATOM),
        Node::Eq(a, b) => (format!("{} = {}", tex(a, P_ADD), tex(b, P_ADD)), P_EQ),
        Node::Rel(o, a, b) => {
            let op = match o {
                crate::expr::Cmp::Lt => "<",
                crate::expr::Cmp::Le => "\\le",
                crate::expr::Cmp::Gt => ">",
                crate::expr::Cmp::Ge => "\\ge",
                crate::expr::Cmp::Ne => "\\ne",
            };
            (format!("{} {op} {}", tex(a, P_ADD), tex(b, P_ADD)), P_EQ)
        }
        Node::Pfun(f, a, _) if &**f == "&" => (a.iter().map(|x| tex(x, P_EQ)).collect::<Vec<_>>().join(" \\land "), P_EQ),
        Node::Pfun(f, a, _) if &**f == "|" => (a.iter().map(|x| tex(x, P_EQ)).collect::<Vec<_>>().join(" \\lor "), P_EQ),
        Node::Pfun(f, a, _) if &**f == "eulergamma" && a.is_empty() => ("\\gamma".to_string(), P_ATOM),
        Node::Pfun(f, a, k) if &**f == "gamma" && a.len() == 1 && k[0] == 0 => (format!("\\Gamma\\left({}\\right)", tex(&a[0], P_EQ)), P_ATOM),
        Node::Pfun(f, a, k) if crate::special::is_bessel(f) && k.iter().all(|&o| o == 0) => {
            (format!("{}_{{{}}}{}", crate::special::bessel_letter(f), tex(&a[0], P_EQ), paren(&tex(&a[1], P_EQ))), P_ATOM)
        }
        Node::Pfun(f, a, k) if crate::sum::is_rootsum(f, a, k) => (
            format!("\\sum_{{{}:\\,{}=0}} {}", tex(&a[1], P_EQ), tex(&a[0], P_EQ), tex(&a[2], P_MUL)),
            P_ADD,
        ),
        Node::Pfun(f, a, k) if crate::sum::is_symsum(f, a, k) => (
            format!("\\sum_{{{}={}}}^{{{}}} {}", tex(&a[1], P_EQ), tex(&a[2], P_EQ), tex(&a[3], P_EQ), tex(&a[0], P_MUL)),
            P_ADD,
        ),
        Node::Pfun(f, a, k) => {
            let call = format!("{}{}", latex_name(f), paren(&a.iter().map(|x| tex(x, P_EQ)).collect::<Vec<_>>().join(", ")));
            let n: u32 = k.iter().sum();
            if n == 0 {
                return (call, P_ATOM);
            }
            let mut den = String::new();
            for (i, &o) in k.iter().enumerate() {
                if o > 0 {
                    den += &format!("\\partial {}{}", tex(&a[i], P_POW), if o > 1 { format!("^{{{o}}}") } else { String::new() });
                }
            }
            let top = if n > 1 { format!("\\partial^{{{n}}}") } else { "\\partial".to_string() };
            (format!("\\frac{{{top}}}{{{den}}}{call}"), P_ATOM)
        }
        Node::Ufun(f, a, k) => {
            if &**f == "dirac" {
                return (format!("\\delta^{{({k})}}{}", paren(&tex(a, P_EQ))), P_ATOM);
            }
            let primes = if *k <= 3 { "'".repeat(*k as usize) } else { format!("^{{({k})}}") };
            (format!("{}{primes}{}", latex_name(f), paren(&tex(a, P_EQ))), P_ATOM)
        }
        Node::Add(_) => {
            let mut s = String::new();
            for (i, t) in display_terms(e).iter().enumerate() {
                if i == 0 {
                    s += &tex(t, P_ADD);
                } else if t.is_negative_term() {
                    s += " - ";
                    s += &tex(&t.neg(), P_MUL);
                } else {
                    s += " + ";
                    s += &tex(t, P_MUL);
                }
            }
            (s, P_ADD)
        }
        Node::Mul(_) | Node::Pow(..) => {
            if let Node::Pow(b, x) = e.node() {
                if !x.is_negative_term() || matches!(b.node(), Node::Const(Const::E)) {
                    return tex_pow(b, x);
                }
            }
            let f = split_frac(e);
            let num = if f.num.is_empty() {
                "1".to_string()
            } else if f.num.len() == 1 && f.den.is_empty() {
                tex(&f.num[0], P_MUL)
            } else {
                tex_product(&f.num)
            };
            let s = if f.den.is_empty() {
                num
            } else {
                let den = if f.den.len() == 1 { tex(&f.den[0], P_ADD) } else { tex_product(&f.den) };
                let num = if f.num.len() == 1 { tex(&f.num[0], P_ADD) } else { num };
                format!("\\frac{{{num}}}{{{den}}}")
            };
            (if f.neg { format!("-{s}") } else { s }, P_MUL)
        }
        Node::Fun(Func::Abs, a) => (format!("\\left|{}\\right|", tex(a, P_EQ)), P_ATOM),
        // kroneckerDelta(n - c) as δ_{n,c}, apart from dirac's δ(x)
        Node::Fun(Func::KroneckerDelta, a) => {
            let (l, r) = match a.node() {
                _ if delta_sides(a).is_some() => delta_sides(a).unwrap(),
                Node::Add(v) if v.len() == 2 && v[1].is_constant() => (v[0].clone(), v[1].neg()),
                Node::Add(v) if v.len() == 2 && v[0].is_constant() => (v[1].clone(), v[0].neg()),
                _ => (a.clone(), Expr::zero()),
            };
            (format!("\\delta_{{{},{}}}", tex(&l, P_EQ), tex(&r, P_EQ)), P_ATOM)
        }
        Node::Fun(f, a) => (format!("{}{}", latex_fun(*f), paren(&tex(a, P_EQ))), P_ATOM),
    }
}

/// The two sides `(m, n)` of `kroneckerDelta(m − n)` when the argument has terms with
/// symbols of both signs: the positive ones on the left, the negative ones and the
/// constant on the right (`m − n − 1 → (m, n + 1)`). None otherwise.
fn delta_sides(a: &Expr) -> Option<(Expr, Expr)> {
    let Node::Add(v) = a.node() else { return None };
    let (mut pos, mut neg, mut c) = (Vec::new(), Vec::new(), Expr::zero());
    for t in v {
        if t.is_constant() {
            c = c + t.clone();
        } else if t.is_negative_term() {
            neg.push(t.neg());
        } else {
            pos.push(t.clone());
        }
    }
    if pos.is_empty() || neg.is_empty() {
        return None;
    }
    Some((Expr::add(pos), Expr::add(neg) - c))
}

fn tex_pow(b: &Expr, x: &Expr) -> (String, u8) {
    if matches!(b.node(), Node::Const(Const::E)) {
        return (format!("e^{{{}}}", tex(x, P_EQ)), P_POW);
    }
    if let Some(Num::Rat(1, q)) = x.as_num() {
        if q == 2 {
            return (format!("\\sqrt{{{}}}", tex(b, P_EQ)), P_ATOM);
        }
        return (format!("\\sqrt[{q}]{{{}}}", tex(b, P_EQ)), P_ATOM);
    }
    // sin(x)^2 → \sin^{2}\left(x\right)
    if let (Node::Fun(f, a), Some(Num::Rat(p, 1))) = (b.node(), x.as_num()) {
        if *f != Func::Abs && p > 0 {
            return (format!("{}^{{{p}}}{}", latex_fun(*f), paren(&tex(a, P_EQ))), P_ATOM);
        }
    }
    let base = match b.node() {
        Node::Num(Num::Rat(p, 1)) if *p >= 0 => p.to_string(),
        Node::Sym(_) | Node::Const(_) => tex(b, P_ATOM),
        _ => paren(&tex(b, P_EQ)),
    };
    (format!("{base}^{{{}}}", tex(x, P_EQ)), P_POW)
}

impl Expr {
    /// LaTeX source for this expression.
    pub fn latex(&self) -> String {
        tex(self, P_EQ)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn x() -> Expr {
        Expr::sym("x")
    }

    #[test]
    fn text_output() {
        let p = x().powi(2) + Expr::int(2) * x() + Expr::one();
        assert_eq!(p.to_string(), "x^2 + 2*x + 1");
        assert_eq!((x() - Expr::one()).to_string(), "x - 1");
        assert_eq!((Expr::one() - x()).to_string(), "1 - x");
        assert_eq!((Expr::fun(Func::Sin, x()) / x()).to_string(), "sin(x)/x");
        assert_eq!((x() / (Expr::int(2) * Expr::sym("y"))).to_string(), "x/(2*y)");
        assert_eq!(x().neg().exp().to_string(), "exp(-x)");
        assert_eq!(Expr::int(2).sqrt().to_string(), "sqrt(2)");
        assert_eq!((Expr::int(3) * Expr::i()).to_string(), "3i");
        assert_eq!((Expr::one() / (x() + Expr::one())).to_string(), "1/(x + 1)");
        assert_eq!(Expr::rat(-1, 2).to_string(), "-1/2");
        assert_eq!((x().powi(-2)).to_string(), "1/x^2");
        assert_eq!((x() + Expr::one()).powi(3).to_string(), "(x + 1)^3");
    }

    #[test]
    fn latex_output() {
        assert_eq!((x().powi(2) / Expr::int(2)).latex(), "\\frac{x^{2}}{2}");
        assert_eq!(Expr::fun(Func::Sin, x()).powi(2).latex(), "\\sin^{2}\\left(x\\right)");
        assert_eq!(latex_name("omega_n"), "\\omega_{n}");
        assert_eq!(latex_name("x1"), "x_{1}");
        assert_eq!((Expr::one() / (Expr::sym("s") + Expr::one())).latex(), "\\frac{1}{s + 1}");
        assert_eq!(x().sqrt().latex(), "\\sqrt{x}");
        assert_eq!(Expr::fun(Func::KroneckerDelta, x()).latex(), "\\delta_{x,0}");
        assert_eq!(Expr::fun(Func::KroneckerDelta, x() - Expr::int(2)).latex(), "\\delta_{x,2}");
        let y = Expr::sym("y");
        let d = Expr::fun(Func::KroneckerDelta, x() - y.clone());
        assert_eq!(d.to_string(), "kroneckerDelta(x, y)");
        assert_eq!(d.latex(), "\\delta_{x,y}");
        assert_eq!(Expr::fun(Func::KroneckerDelta, y.clone() - x()).to_string(), "kroneckerDelta(y, x)");
        assert_eq!(Expr::fun(Func::KroneckerDelta, x() - y - Expr::one()).to_string(), "kroneckerDelta(x, y + 1)");
        assert_eq!(Expr::fun(Func::KroneckerDelta, x() - Expr::int(2)).to_string(), "kroneckerDelta(x - 2)");
        assert_eq!(Expr::fun(Func::Dirac, x()).latex(), "\\delta\\left(x\\right)");
    }
}
