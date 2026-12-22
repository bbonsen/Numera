//! Assumptions on symbols (`assume(x > 0)`, `syms x positive`) and the sign reasoning
//! built on them.
//!
//! Besides signs, a symbol can carry interval bounds (`assume(x > 3)`), used by `solve` to
//! drop roots outside them and by the sign reasoning (`abs(x - 3) → x - 3`).
//!
//! Assumptions live in a per-thread table, like the expression table; an interpreter keeps
//! its own table and installs it while it runs ([`swap_table`]). They do not change
//! how expressions are built (the constructors stay pure); [`apply`] rewrites an
//! expression with the rules they allow — `sqrt(x^2) → abs(x)` for real `x`,
//! `abs(x) → x` and `log(x*y) → log(x) + log(y)` for positive ones — and `simplify`
//! runs it first. `solve` drops solutions that contradict them.

use crate::expr::{Cmp, Const, Expr, Func, Node};
use crate::num::Num;
use std::cell::RefCell;
use std::collections::BTreeMap;

/// What is known about a symbol.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Props {
    pub real: bool,
    pub integer: bool,
    /// Which signs remain possible (only meaningful when `real`).
    pub can_neg: bool,
    pub can_zero: bool,
    pub can_pos: bool,
    /// Interval bounds (`-inf`/`inf` when none) and whether each is strict.
    pub lo: f64,
    pub lo_strict: bool,
    pub hi: f64,
    pub hi_strict: bool,
}

impl Default for Props {
    fn default() -> Self {
        Props::NONE
    }
}

impl Props {
    /// No assumption: may be any complex number.
    pub const NONE: Props = Props {
        real: false,
        integer: false,
        can_neg: true,
        can_zero: true,
        can_pos: true,
        lo: f64::NEG_INFINITY,
        lo_strict: true,
        hi: f64::INFINITY,
        hi_strict: true,
    };
    pub const REAL: Props = Props { real: true, ..Props::NONE };
    pub const POSITIVE: Props = Props { real: true, can_neg: false, can_zero: false, ..Props::NONE };

    fn is_none(&self) -> bool {
        *self == Props::NONE
    }
    /// The conditions as text, for `assumptions`.
    pub fn describe(&self, name: &str) -> Vec<String> {
        let mut out = Vec::new();
        let bounded = self.lo.is_finite() || self.hi.is_finite();
        if self.integer {
            out.push(format!("in({name}, 'integer')"));
        } else if self.real && self.can_neg && self.can_zero && self.can_pos && !bounded {
            out.push(format!("in({name}, 'real')"));
        }
        // a bound beyond 0 already says the sign
        let signs = (self.can_neg, self.can_zero, self.can_pos);
        let implied = (self.lo > 0.0 && matches!(signs, (false, _, true))) || (self.hi < 0.0 && matches!(signs, (true, _, false)));
        match if implied { (true, true, true) } else { signs } {
            (false, false, true) => out.push(format!("0 < {name}")),
            (false, true, true) => out.push(format!("0 <= {name}")),
            (true, false, false) => out.push(format!("{name} < 0")),
            (true, true, false) => out.push(format!("{name} <= 0")),
            (true, false, true) => out.push(format!("{name} ~= 0")),
            _ => {}
        }
        // bounds other than 0 (which the sign already says)
        if self.lo.is_finite() && self.lo != 0.0 {
            out.push(format!("{} {} {name}", bound_text(self.lo), if self.lo_strict { "<" } else { "<=" }));
        }
        if self.hi.is_finite() && self.hi != 0.0 {
            out.push(format!("{name} {} {}", if self.hi_strict { "<" } else { "<=" }, bound_text(self.hi)));
        }
        out
    }

    /// Whether the real number `v` lies inside the bounds (with a relative tolerance).
    pub fn in_bounds(&self, v: f64) -> bool {
        let tol = 1e-12 * (1.0 + v.abs());
        let above = if self.lo_strict { v > self.lo + tol } else { v >= self.lo - tol };
        let below = if self.hi_strict { v < self.hi - tol } else { v <= self.hi + tol };
        above && below
    }
}

fn bound_text(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < 1e15 {
        format!("{}", v as i64)
    } else {
        format!("{v}")
    }
}

thread_local! {
    static TABLE: RefCell<BTreeMap<String, Props>> = const { RefCell::new(BTreeMap::new()) };
}

/// The assumptions on `name` ([`Props::NONE`] when there are none).
pub fn get(name: &str) -> Props {
    TABLE.with(|t| t.borrow().get(name).copied().unwrap_or(Props::NONE))
}

/// Replace the assumptions on `name`.
pub fn set(name: &str, p: Props) {
    TABLE.with(|t| {
        let mut t = t.borrow_mut();
        if p.is_none() {
            t.remove(name);
        } else {
            t.insert(name.to_string(), p);
        }
    })
}

/// Forget the assumptions on `name`.
pub fn clear(name: &str) {
    set(name, Props::NONE)
}

/// The whole table.
pub type Table = BTreeMap<String, Props>;

/// Install `t` as this thread's table and return the one it replaces (an interpreter
/// installs its own table while it runs and takes it back afterwards).
pub fn swap_table(t: Table) -> Table {
    TABLE.with(|cell| std::mem::replace(&mut *cell.borrow_mut(), t))
}

/// Forget every assumption.
pub fn clear_all() {
    TABLE.with(|t| t.borrow_mut().clear())
}

/// All symbols with assumptions, by name.
pub fn list() -> Vec<(String, Props)> {
    TABLE.with(|t| t.borrow().iter().map(|(k, v)| (k.clone(), *v)).collect())
}

/// Add a condition (`x > 0`, `x >= 0`, `x < 0`, `x <= 0`, `x ~= 0`, also with a constant on
/// either side such as `x > 2`) to what is known about its symbol. With `replace`, earlier
/// assumptions on that symbol are dropped first (`assume`); otherwise they are kept
/// (`assumeAlso`).
pub fn assume_relation(rel: &Expr, replace: bool) -> Result<String, String> {
    let (op, a, b) = match rel.node() {
        Node::Rel(op, a, b) => (*op, a.clone(), b.clone()),
        _ => return Err("expected a condition such as x > 0".into()),
    };
    // normalise to `sym op const`
    let (op, s, c) = if a.as_sym().is_some() && b.is_constant() {
        (op, a, b)
    } else if b.as_sym().is_some() && a.is_constant() {
        let flipped = match op {
            Cmp::Lt => Cmp::Gt,
            Cmp::Le => Cmp::Ge,
            Cmp::Gt => Cmp::Lt,
            Cmp::Ge => Cmp::Le,
            Cmp::Ne => Cmp::Ne,
        };
        (flipped, b, a)
    } else {
        return Err(format!("cannot use {rel} as an assumption: only conditions between one symbol and a constant work"));
    };
    let cv = crate::eval::eval_const(&c).map_err(|_| format!("cannot use {rel} as an assumption"))?;
    if cv.im != 0.0 {
        return Err(format!("cannot use {rel} as an assumption: the bound is not real"));
    }
    let c = cv.re;
    let name = s.as_sym().unwrap().to_string();
    let mut p = if replace { Props::NONE } else { get(&name) };
    p.real = true;
    // the sign range implied by `s op c`
    let (neg, zero, pos) = match op {
        Cmp::Gt if c >= 0.0 => (false, false, true),
        Cmp::Ge if c > 0.0 => (false, false, true),
        Cmp::Ge if c == 0.0 => (false, true, true),
        Cmp::Lt if c <= 0.0 => (true, false, false),
        Cmp::Le if c < 0.0 => (true, false, false),
        Cmp::Le if c == 0.0 => (true, true, false),
        Cmp::Ne if c == 0.0 => (true, false, true),
        // a bound that says nothing about the sign (x > -1) only makes x real
        _ => (true, true, true),
    };
    p.can_neg &= neg;
    p.can_zero &= zero;
    p.can_pos &= pos;
    match op {
        Cmp::Gt | Cmp::Ge if c > p.lo || (c == p.lo && op == Cmp::Gt) => {
            p.lo = c;
            p.lo_strict = op == Cmp::Gt;
        }
        Cmp::Lt | Cmp::Le if c < p.hi || (c == p.hi && op == Cmp::Lt) => {
            p.hi = c;
            p.hi_strict = op == Cmp::Lt;
        }
        _ => {}
    }
    let empty = p.lo > p.hi || (p.lo == p.hi && (p.lo_strict || p.hi_strict));
    if empty || !(p.can_neg || p.can_zero || p.can_pos) {
        return Err(format!("the assumption {rel} contradicts what is already assumed about {name}"));
    }
    set(&name, p);
    Ok(name)
}

/// Mark `name` as real, positive, integer, … (the attributes of `syms x positive`).
pub fn assume_attribute(name: &str, attr: &str) -> Result<(), String> {
    let mut p = get(name);
    match attr {
        "real" => p.real = true,
        "positive" => {
            p.real = true;
            p.can_neg = false;
            p.can_zero = false;
        }
        "nonnegative" => {
            p.real = true;
            p.can_neg = false;
        }
        "negative" => {
            p.real = true;
            p.can_pos = false;
            p.can_zero = false;
        }
        "integer" => {
            p.real = true;
            p.integer = true;
        }
        "rational" => p.real = true,
        "clear" => p = Props::NONE,
        _ => return Err(format!("unknown assumption '{attr}'")),
    }
    set(name, p);
    Ok(())
}

// ------------------------------------------------------------------ sign reasoning

/// The signs an expression can take: `None` when it may be complex (or nothing is known).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Range {
    pub neg: bool,
    pub zero: bool,
    pub pos: bool,
}

impl Range {
    const POS: Range = Range { neg: false, zero: false, pos: true };
    const NEG: Range = Range { neg: true, zero: false, pos: false };
    const ZERO: Range = Range { neg: false, zero: true, pos: false };
    const NONNEG: Range = Range { neg: false, zero: true, pos: true };
    const REAL: Range = Range { neg: true, zero: true, pos: true };
    pub fn is_pos(self) -> bool {
        !self.neg && !self.zero && self.pos
    }
    pub fn is_neg(self) -> bool {
        self.neg && !self.zero && !self.pos
    }
    pub fn is_nonneg(self) -> bool {
        !self.neg
    }
    pub fn is_nonpos(self) -> bool {
        !self.pos
    }
    pub fn nonzero(self) -> bool {
        !self.zero
    }
    fn mul(self, o: Range) -> Range {
        let mut r = Range { neg: false, zero: self.zero || o.zero, pos: false };
        if (self.pos && o.pos) || (self.neg && o.neg) {
            r.pos = true;
        }
        if (self.pos && o.neg) || (self.neg && o.pos) {
            r.neg = true;
        }
        r
    }
    fn add(self, o: Range) -> Range {
        if self.is_nonneg() && o.is_nonneg() {
            return Range { neg: false, zero: self.zero && o.zero, pos: self.pos || o.pos };
        }
        if self.is_nonpos() && o.is_nonpos() {
            return Range { neg: self.neg || o.neg, zero: self.zero && o.zero, pos: false };
        }
        Range::REAL
    }
}

fn num_range(n: Num) -> Range {
    if n.is_zero() {
        Range::ZERO
    } else if n.is_negative() {
        Range::NEG
    } else {
        Range::POS
    }
}

/// The possible signs of `e` under the current assumptions, `None` if it may be complex.
pub fn range(e: &Expr) -> Option<Range> {
    match e.node() {
        Node::Num(n) => {
            if n.to_f64().is_nan() {
                return None;
            }
            Some(num_range(n.clone()))
        }
        Node::Const(Const::Pi | Const::E) => Some(Range::POS),
        Node::Const(Const::I) => None,
        Node::Sym(s) => {
            let p = get(s);
            p.real.then_some(Range { neg: p.can_neg, zero: p.can_zero, pos: p.can_pos })
        }
        Node::Mul(v) => {
            let mut r = Range::POS;
            for f in v {
                r = r.mul(range(f)?);
            }
            Some(r)
        }
        Node::Add(v) => {
            if let Some(iv) = interval(e) {
                if let Some(r) = iv.sign() {
                    return Some(r);
                }
            }
            let mut r = range(&v[0])?;
            for t in &v[1..] {
                r = r.add(range(t)?);
            }
            Some(r)
        }
        Node::Pow(b, x) => {
            if matches!(b.node(), Node::Const(Const::E)) {
                return range(x).map(|_| Range::POS);
            }
            let rb = range(b);
            if let Some(n) = x.as_num() {
                if n.is_integer() {
                    let rb = rb?;
                    let k = n.as_integer()?;
                    if k % 2 == 0 {
                        return Some(Range { neg: false, zero: rb.zero && k > 0, pos: true });
                    }
                    return Some(if k < 0 { Range { zero: false, ..rb } } else { rb });
                }
                // roots: real only for a nonnegative base (or odd roots)
                let rb = rb?;
                if rb.is_nonneg() {
                    return Some(Range { neg: false, zero: rb.zero && !n.is_negative(), pos: rb.pos });
                }
                // the principal root of a negative number is complex: (-8)^(1/3) = 1 + √3·i
                return None;
            }
            // b^x for b > 0 and real x is positive
            let rb = rb?;
            range(x)?;
            rb.is_pos().then_some(Range::POS)
        }
        Node::Fun(f, a) => {
            match f {
                Func::Abs => return Some(range(a).map_or(Range::NONNEG, |r| Range { neg: false, zero: r.zero, pos: true })),
                Func::Heaviside => return Some(Range::NONNEG),
                Func::KroneckerDelta | Func::Dirac => return Some(Range::NONNEG),
                _ => {}
            }
            let ra = range(a)?;
            Some(match f {
                Func::Cosh => Range::POS,
                // Si(x) > 0 for x > 0, and odd
                Func::Sign | Func::Sinh | Func::Tanh | Func::Atan | Func::Erf | Func::SinInt => ra,
                Func::Sin | Func::Cos | Func::Tan => Range::REAL,
                Func::Log | Func::CosInt if ra.is_pos() => Range::REAL,
                _ => return None,
            })
        }
        _ => None,
    }
}

/// An interval `[lo, hi]` (each end open when `strict`) that holds every value of `e`.
#[derive(Clone, Copy, Debug)]
pub struct Interval {
    pub lo: f64,
    pub lo_strict: bool,
    pub hi: f64,
    pub hi_strict: bool,
}

impl Interval {
    fn point(v: f64) -> Interval {
        Interval { lo: v, lo_strict: false, hi: v, hi_strict: false }
    }
    /// The sign when the interval decides it.
    fn sign(&self) -> Option<Range> {
        if self.lo > 0.0 || (self.lo == 0.0 && self.lo_strict) {
            return Some(Range::POS);
        }
        if self.hi < 0.0 || (self.hi == 0.0 && self.hi_strict) {
            return Some(Range::NEG);
        }
        if self.lo == 0.0 {
            return Some(Range::NONNEG);
        }
        if self.hi == 0.0 {
            return Some(Range { neg: true, zero: true, pos: false });
        }
        None
    }
}

/// Interval arithmetic over the bounds of the symbols: sums, and products with numbers.
pub fn interval(e: &Expr) -> Option<Interval> {
    match e.node() {
        Node::Sym(s) => {
            let p = get(s);
            if !p.real {
                return None;
            }
            let mut iv = Interval { lo: p.lo, lo_strict: p.lo_strict, hi: p.hi, hi_strict: p.hi_strict };
            // the sign flags may be tighter (`syms x positive`)
            if !p.can_neg && iv.lo < 0.0 || (!p.can_neg && iv.lo == 0.0 && !iv.lo_strict) {
                iv.lo = 0.0;
                iv.lo_strict = !p.can_zero;
            }
            if !p.can_pos && iv.hi > 0.0 || (!p.can_pos && iv.hi == 0.0 && !iv.hi_strict) {
                iv.hi = 0.0;
                iv.hi_strict = !p.can_zero;
            }
            Some(iv)
        }
        Node::Add(v) => {
            let mut acc = Interval::point(0.0);
            for t in v {
                let i = interval(t)?;
                acc = Interval {
                    lo: acc.lo + i.lo,
                    lo_strict: acc.lo_strict || i.lo_strict,
                    hi: acc.hi + i.hi,
                    hi_strict: acc.hi_strict || i.hi_strict,
                };
            }
            (!acc.lo.is_nan() && !acc.hi.is_nan()).then_some(acc)
        }
        Node::Mul(v) if v.len() == 2 && v[0].is_constant() => {
            let k = crate::eval::eval_const(&v[0]).ok().filter(|z| z.im == 0.0)?.re;
            let i = interval(&v[1])?;
            Some(if k >= 0.0 {
                Interval { lo: k * i.lo, lo_strict: i.lo_strict, hi: k * i.hi, hi_strict: i.hi_strict }
            } else {
                Interval { lo: k * i.hi, lo_strict: i.hi_strict, hi: k * i.lo, hi_strict: i.lo_strict }
            })
        }
        _ => {
            if !e.is_constant() {
                return None;
            }
            let z = crate::eval::eval_const(e).ok()?;
            (z.im == 0.0 && z.re.is_finite()).then(|| Interval::point(z.re))
        }
    }
}

/// Whether `e` is known to be real.
pub fn is_real(e: &Expr) -> bool {
    range(e).is_some()
}

/// Whether the relation is known to hold (`Some(true)`), known to fail (`Some(false)`) or
/// undecided, using the assumptions.
pub fn decide(rel: &Expr) -> Option<bool> {
    let (op, a, b) = match rel.node() {
        Node::Rel(op, a, b) => (*op, a, b),
        _ => return None,
    };
    let d = crate::algebra::simplify(&(a - b));
    if let Ok(z) = crate::eval::eval_const(&d) {
        if z.im == 0.0 {
            let x = z.re;
            return Some(match op {
                Cmp::Lt => x < 0.0,
                Cmp::Le => x <= 0.0,
                Cmp::Gt => x > 0.0,
                Cmp::Ge => x >= 0.0,
                Cmp::Ne => x != 0.0,
            });
        }
    }
    if let Some(iv) = interval(&d) {
        let (pos, nonneg) = (iv.lo > 0.0 || (iv.lo == 0.0 && iv.lo_strict), iv.lo >= 0.0);
        let (neg, nonpos) = (iv.hi < 0.0 || (iv.hi == 0.0 && iv.hi_strict), iv.hi <= 0.0);
        let verdict = match op {
            Cmp::Gt if pos => Some(true),
            Cmp::Gt if nonpos => Some(false),
            Cmp::Ge if nonneg => Some(true),
            Cmp::Ge if neg => Some(false),
            Cmp::Lt if neg => Some(true),
            Cmp::Lt if nonneg => Some(false),
            Cmp::Le if nonpos => Some(true),
            Cmp::Le if pos => Some(false),
            Cmp::Ne if pos || neg => Some(true),
            _ => None,
        };
        if verdict.is_some() {
            return verdict;
        }
    }
    let r = range(&d).or_else(|| range(&crate::algebra::expand(&d)))?;
    match op {
        Cmp::Gt if r.is_pos() => Some(true),
        Cmp::Gt if r.is_nonpos() => Some(false),
        Cmp::Ge if r.is_nonneg() => Some(true),
        Cmp::Ge if r.is_neg() => Some(false),
        Cmp::Lt if r.is_neg() => Some(true),
        Cmp::Lt if r.is_nonneg() => Some(false),
        Cmp::Le if r.is_nonpos() => Some(true),
        Cmp::Le if r.is_pos() => Some(false),
        Cmp::Ne if r.nonzero() => Some(true),
        _ => None,
    }
}

// ------------------------------------------------------------------ rewriting

/// Rewrite `e` with the rules the assumptions allow (bottom-up):
/// `abs(u) → ±u` and `sign(u) → ±1` when the sign of `u` is known, `sqrt(u^2) → abs(u)` for
/// real `u`, `(a*b)^r → a^r*b^r` and `log(a*b) → log(a) + log(b)` for nonnegative or
/// positive factors, `log(a^r) → r*log(a)` for positive `a`.
pub fn apply(e: &Expr) -> Expr {
    e.map(&mut |x: &Expr| rewrite(x))
}

/// Whether `e` is an integer under the assumptions: integers, integer symbols, and their
/// sums, products and nonnegative integer powers.
pub fn is_integer_valued(e: &Expr) -> bool {
    match e.node() {
        Node::Num(n) => n.is_integer(),
        Node::Sym(s) => get(s).integer,
        Node::Add(v) | Node::Mul(v) => v.iter().all(is_integer_valued),
        Node::Pow(b, x) => is_integer_valued(b) && x.as_num().is_some_and(|k| k.is_integer() && !k.is_negative()),
        _ => false,
    }
}

/// `sin(mπ + y) → (-1)^m·sin(y)` and `cos(mπ + y) → (-1)^m·cos(y)` for the terms `mπ` of the
/// argument with `m` an integer symbol (or a sum or product of them).
fn integer_pi_shift(f: Func, u: &Expr) -> Option<Expr> {
    let pi = Expr::pi();
    let (mut m, mut rest) = (Vec::new(), Vec::new());
    for t in u.terms() {
        let k = &t / &pi;
        if !k.is_constant() && is_integer_valued(&k) {
            m.push(k);
        } else {
            rest.push(t);
        }
    }
    if m.is_empty() {
        return None;
    }
    let sign = Expr::pow(Expr::int(-1), Expr::add(m));
    Some(sign * Expr::fun(f, Expr::add(rest)))
}

fn rewrite(e: &Expr) -> Expr {
    match e.node() {
        Node::Fun(f @ (Func::Sin | Func::Cos), u) => integer_pi_shift(*f, u).unwrap_or_else(|| e.clone()),
        Node::Fun(f @ (Func::Abs | Func::Sign | Func::Heaviside), u) => {
            let Some(r) = range(u) else { return e.clone() };
            match f {
                Func::Abs if r.is_nonneg() => u.clone(),
                Func::Abs if r.is_nonpos() => u.neg(),
                Func::Sign if r.is_pos() => Expr::one(),
                Func::Sign if r.is_neg() => Expr::int(-1),
                Func::Heaviside if r.is_pos() => Expr::one(),
                Func::Heaviside if r.is_neg() => Expr::zero(),
                _ => e.clone(),
            }
        }
        Node::Pow(b, x) => {
            let Some(n) = x.as_num() else { return e.clone() };
            if n.is_integer() {
                return e.clone();
            }
            match b.node() {
                // (u^m)^n
                Node::Pow(u, m) => {
                    let Some(m) = m.as_num() else { return e.clone() };
                    let ru = range(u);
                    if ru.is_some_and(|r| r.is_nonneg()) {
                        return rewrite(&Expr::pow(u.clone(), Expr::num(m.mul(n))));
                    }
                    if ru.is_some() && m.is_integer() && m.as_integer().is_some_and(|k| k % 2 == 0) {
                        // (u^2)^(1/2) = |u| for real u
                        let a = rewrite(&Expr::fun(Func::Abs, u.clone()));
                        return Expr::pow(a, Expr::num(m.mul(n)));
                    }
                    e.clone()
                }
                Node::Mul(v) => {
                    if v.iter().all(|f| range(f).is_some_and(|r| r.is_nonneg())) {
                        return Expr::mul(v.iter().map(|f| rewrite(&Expr::pow(f.clone(), x.clone()))).collect());
                    }
                    e.clone()
                }
                _ => e.clone(),
            }
        }
        Node::Fun(Func::Log, u) => match u.node() {
            Node::Mul(v) if v.iter().all(|f| range(f).is_some_and(|r| r.is_pos())) => {
                Expr::add(v.iter().map(|f| rewrite(&f.log())).collect())
            }
            Node::Pow(b, x) if range(b).is_some_and(|r| r.is_pos()) && range(x).is_some() => x * &rewrite(&b.log()),
            _ => e.clone(),
        },
        _ => e.clone(),
    }
}

/// Whether the value `s` is allowed for the symbol `x` under its assumptions (used to filter
/// solutions). Symbolic values are kept.
pub fn admits(x: &Expr, s: &Expr) -> bool {
    let Some(name) = x.as_sym() else { return true };
    let p = get(name);
    if p.is_none() {
        return true;
    }
    if let Ok(z) = crate::eval::eval_const(s) {
        if p.real && z.im.abs() > 1e-12 * (1.0 + z.re.abs()) {
            return false;
        }
        let v = z.re;
        let tol = 1e-12 * (1.0 + v.abs());
        if p.integer && (v - v.round()).abs() > tol {
            return false;
        }
        if v > tol && !p.can_pos || v < -tol && !p.can_neg || v.abs() <= tol && !p.can_zero {
            return false;
        }
        return p.in_bounds(v);
    }
    // a symbolic value contradicting a sign (e.g. -a for positive a)
    match range(s) {
        Some(r) if r.is_pos() => p.can_pos,
        Some(r) if r.is_neg() => p.can_neg,
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::algebra::simplify;

    #[test]
    fn sign_rules() {
        clear_all();
        let x = Expr::sym("ax_x");
        let y = Expr::sym("ax_y");
        // without assumptions nothing happens
        assert_eq!(simplify(&x.powi(2).sqrt()).to_string(), "sqrt(ax_x^2)");
        assume_attribute("ax_x", "real").unwrap();
        assert_eq!(simplify(&x.powi(2).sqrt()).to_string(), "abs(ax_x)");
        assume_relation(&Expr::relation(Cmp::Gt, x.clone(), Expr::zero()), true).unwrap();
        assert_eq!(simplify(&x.powi(2).sqrt()), x);
        assert_eq!(simplify(&Expr::fun(Func::Abs, x.clone())), x);
        assert_eq!(simplify(&Expr::fun(Func::Abs, x.neg() - Expr::one())), x.clone() + Expr::one());
        assume_attribute("ax_y", "positive").unwrap();
        assert_eq!(simplify(&(x.clone() * y.clone()).log()), x.log() + y.log());
        assert_eq!(simplify(&x.powi(3).log()), Expr::int(3) * x.log());
        assert_eq!(decide(&Expr::relation(Cmp::Gt, x.powi(2) + y.clone(), Expr::zero())), Some(true));
        assert_eq!(decide(&Expr::relation(Cmp::Lt, x.clone(), Expr::zero())), Some(false));
        assert!(!admits(&x, &Expr::int(-2)));
        assert!(admits(&x, &Expr::int(2)));
        assert!(assume_relation(&Expr::relation(Cmp::Lt, x.clone(), Expr::zero()), false).is_err());
        clear_all();
        assert_eq!(simplify(&Expr::fun(Func::Abs, x.clone())).to_string(), "abs(ax_x)");
    }
}
