//! The expression DAG: hash-consed nodes with automatic simplification.
//!
//! Every node is interned in a per-thread table, so two structurally equal expressions are
//! the same allocation and compare equal in O(1) (`Rc::ptr_eq`). Constructors (`add`, `mul`,
//! `pow`, `fun`) bring their result into a canonical form: sums and products are flattened
//! and sorted, numbers are folded, like terms (`2x + 3x → 5x`) and equal bases
//! (`x·x² → x³`) are collected, and simple identities (`x^0`, `log(e^u)`, `sin(0)`, …) are
//! applied. Subtraction is `a + (-1)·b` and division is `a · b^-1`.

use crate::bigfloat::BigFloat;
use crate::num::Num;
use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::rc::{Rc, Weak};

/// Named constants.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Const {
    Pi,
    E,
    /// The imaginary unit.
    I,
}

/// One-argument elementary functions. `exp(u)` is `e^u` and `sqrt(u)` is `u^(1/2)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Func {
    Sin,
    Cos,
    Tan,
    Asin,
    Acos,
    Atan,
    Sinh,
    Cosh,
    Tanh,
    Log,
    Abs,
    Sign,
    /// The unit step (`heaviside(0) = 1/2`).
    Heaviside,
    /// The Dirac delta (its derivatives are `Node::Ufun` named `dirac`).
    Dirac,
    /// The discrete unit impulse: `kroneckerDelta(0) = 1`, otherwise 0.
    KroneckerDelta,
    /// The error function `2/√π ∫₀ˣ e^(-t²) dt`.
    Erf,
    SinInt,
    CosInt,
}

impl Func {
    pub fn name(self) -> &'static str {
        match self {
            Func::Sin => "sin",
            Func::Cos => "cos",
            Func::Tan => "tan",
            Func::Asin => "asin",
            Func::Acos => "acos",
            Func::Atan => "atan",
            Func::Sinh => "sinh",
            Func::Cosh => "cosh",
            Func::Tanh => "tanh",
            Func::Log => "log",
            Func::Abs => "abs",
            Func::Sign => "sign",
            Func::Heaviside => "heaviside",
            Func::Dirac => "dirac",
            Func::KroneckerDelta => "kroneckerDelta",
            Func::Erf => "erf",
            Func::SinInt => "sinint",
            Func::CosInt => "cosint",
        }
    }
    pub fn from_name(s: &str) -> Option<Func> {
        Some(match s {
            "sin" => Func::Sin,
            "cos" => Func::Cos,
            "tan" => Func::Tan,
            "asin" => Func::Asin,
            "acos" => Func::Acos,
            "atan" => Func::Atan,
            "sinh" => Func::Sinh,
            "cosh" => Func::Cosh,
            "tanh" => Func::Tanh,
            "log" => Func::Log,
            "abs" => Func::Abs,
            "sign" => Func::Sign,
            "heaviside" => Func::Heaviside,
            "dirac" => Func::Dirac,
            "kroneckerDelta" => Func::KroneckerDelta,
            "erf" => Func::Erf,
            "sinint" => Func::SinInt,
            "cosint" => Func::CosInt,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Node {
    Num(Num),
    Sym(Rc<str>),
    Const(Const),
    Add(Vec<Expr>),
    Mul(Vec<Expr>),
    Pow(Expr, Expr),
    Fun(Func, Expr),
    /// An equation `lhs == rhs` (only built by `Expr::equation`, never simplified).
    Eq(Expr, Expr),
    /// An inequality such as `x > 0` (used by `assume` and `isAlways`).
    Rel(Cmp, Expr, Expr),
    /// The `k`-th derivative of an undefined function at an argument: `y(t)` is
    /// `Ufun("y", t, 0)`, `y'(0)` is `Ufun("y", 0, 1)`.
    Ufun(Rc<str>, Expr, u32),
    /// An arbitrary-precision decimal number (from `vpa`).
    Big(Rc<BigFloat>),
    /// An unknown function of several variables and a partial derivative of it:
    /// `f(x, y)` is `Pfun("f", [x, y], [0, 0])`, `∂²f/∂x∂y` has orders `[1, 1]`.
    Pfun(Rc<str>, Vec<Expr>, Vec<u32>),
}

/// The comparison of an inequality.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Cmp {
    Lt,
    Le,
    Gt,
    Ge,
    Ne,
}

impl Cmp {
    pub fn op(self) -> &'static str {
        match self {
            Cmp::Lt => "<",
            Cmp::Le => "<=",
            Cmp::Gt => ">",
            Cmp::Ge => ">=",
            Cmp::Ne => "~=",
        }
    }
}

struct Inner {
    node: Node,
    hash: u64,
}

/// A hash-consed symbolic expression. Cloning is cheap (a reference count).
#[derive(Clone)]
pub struct Expr(Rc<Inner>);

impl PartialEq for Expr {
    fn eq(&self, o: &Expr) -> bool {
        Rc::ptr_eq(&self.0, &o.0)
    }
}
impl Eq for Expr {}
impl Hash for Expr {
    fn hash<H: Hasher>(&self, h: &mut H) {
        h.write_u64(self.0.hash)
    }
}
impl fmt::Debug for Expr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self)
    }
}

#[derive(Default)]
struct Table {
    buckets: HashMap<u64, Vec<Weak<Inner>>>,
    inserts: usize,
}

thread_local! {
    static TABLE: RefCell<Table> = RefCell::new(Table::default());
}

fn intern(node: Node) -> Expr {
    let mut h = DefaultHasher::new();
    node.hash(&mut h);
    let hash = h.finish();
    TABLE.with(|t| {
        let mut t = t.borrow_mut();
        if let Some(b) = t.buckets.get(&hash) {
            for w in b {
                if let Some(rc) = w.upgrade() {
                    if rc.node == node {
                        return Expr(rc);
                    }
                }
            }
        }
        t.inserts += 1;
        if t.inserts > 4096 && t.inserts > 2 * t.buckets.len() {
            t.buckets.retain(|_, b| {
                b.retain(|w| w.strong_count() > 0);
                !b.is_empty()
            });
            t.inserts = 0;
        }
        let rc = Rc::new(Inner { node, hash });
        // entries of expressions that are gone leave the bucket here: a short-lived node that is
        // made again and again (a small number, say) would otherwise make each lookup longer
        let b = t.buckets.entry(hash).or_default();
        b.retain(|w| w.strong_count() > 0);
        b.push(Rc::downgrade(&rc));
        Expr(rc)
    })
}

// ------------------------------------------------------------------ ordering

fn rank(e: &Expr) -> u8 {
    match e.node() {
        Node::Num(_) | Node::Big(_) => 0,
        Node::Const(_) => 1,
        Node::Sym(_) => 2,
        Node::Ufun(..) | Node::Pfun(..) => 3,
        Node::Pow(..) => 4,
        Node::Mul(_) => 5,
        Node::Add(_) => 6,
        Node::Fun(..) => 7,
        Node::Eq(..) => 8,
        Node::Rel(..) => 9,
    }
}

fn cmp_slices(a: &[Expr], b: &[Expr]) -> Ordering {
    for (x, y) in a.iter().zip(b) {
        let c = x.cmp(y);
        if c != Ordering::Equal {
            return c;
        }
    }
    a.len().cmp(&b.len())
}

/// The canonical total order on expressions: numbers first, then constants, symbols
/// (alphabetical), powers, products, sums and functions.
impl Ord for Expr {
    fn cmp(&self, o: &Expr) -> Ordering {
        if self == o {
            return Ordering::Equal;
        }
        let (ra, rb) = (rank(self), rank(o));
        if ra != rb {
            return ra.cmp(&rb);
        }
        match (self.node(), o.node()) {
            (Node::Num(a), Node::Num(b)) => a.cmp_value(b.clone()).then_with(|| a.is_exact().cmp(&b.is_exact())),
            (Node::Big(a), Node::Big(b)) => a.cmp_value(b),
            (Node::Num(a), Node::Big(b)) => a.to_f64().partial_cmp(&b.to_f64()).unwrap_or(Ordering::Equal).then(Ordering::Less),
            (Node::Big(a), Node::Num(b)) => a.to_f64().partial_cmp(&b.to_f64()).unwrap_or(Ordering::Equal).then(Ordering::Greater),
            (Node::Const(a), Node::Const(b)) => a.cmp(b),
            (Node::Sym(a), Node::Sym(b)) => a.cmp(b),
            (Node::Pow(a, b), Node::Pow(c, d)) => a.cmp(c).then_with(|| b.cmp(d)),
            (Node::Mul(a), Node::Mul(b)) | (Node::Add(a), Node::Add(b)) => cmp_slices(a, b),
            (Node::Fun(f, a), Node::Fun(g, b)) => f.cmp(g).then_with(|| a.cmp(b)),
            (Node::Eq(a, b), Node::Eq(c, d)) => a.cmp(c).then_with(|| b.cmp(d)),
            (Node::Rel(o, a, b), Node::Rel(p, c, d)) => o.cmp(p).then_with(|| a.cmp(c)).then_with(|| b.cmp(d)),
            (Node::Ufun(f, a, k), Node::Ufun(g, b, l)) => f.cmp(g).then_with(|| k.cmp(l)).then_with(|| a.cmp(b)),
            (Node::Pfun(f, a, k), Node::Pfun(g, b, l)) => f.cmp(g).then_with(|| k.cmp(l)).then_with(|| cmp_slices(a, b)),
            (Node::Ufun(..), Node::Pfun(..)) => Ordering::Less,
            (Node::Pfun(..), Node::Ufun(..)) => Ordering::Greater,
            _ => Ordering::Equal,
        }
    }
}
impl PartialOrd for Expr {
    fn partial_cmp(&self, o: &Expr) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

// ------------------------------------------------------------------ constructors

impl Expr {
    pub fn node(&self) -> &Node {
        &self.0.node
    }

    pub fn num(n: Num) -> Expr {
        intern(Node::Num(n))
    }
    pub fn int(n: i128) -> Expr {
        Expr::num(Num::int(n))
    }
    pub fn rat(n: i128, d: i128) -> Expr {
        Expr::num(Num::rat(n, d))
    }
    pub fn float(x: f64) -> Expr {
        Expr::num(Num::float(x))
    }
    pub fn zero() -> Expr {
        Expr::int(0)
    }
    pub fn one() -> Expr {
        Expr::int(1)
    }
    pub fn sym(name: &str) -> Expr {
        intern(Node::Sym(Rc::from(name)))
    }
    pub fn constant(c: Const) -> Expr {
        intern(Node::Const(c))
    }
    pub fn pi() -> Expr {
        Expr::constant(Const::Pi)
    }
    pub fn e() -> Expr {
        Expr::constant(Const::E)
    }
    pub fn i() -> Expr {
        Expr::constant(Const::I)
    }

    /// A number from a float: exact when it has a short rational form (0.25 → 1/4) or is a
    /// simple rational multiple of π (`pi/2` → π/2), otherwise a float.
    pub fn from_f64(x: f64) -> Expr {
        let n = Num::from_f64(x);
        if n.is_exact() || !x.is_finite() {
            return Expr::num(n);
        }
        let r = x / std::f64::consts::PI;
        if let Some((p, q)) = crate::num::approx_rational(r, 24) {
            if p != 0 && p.abs() <= 1000 && (p as f64 * std::f64::consts::PI / q as f64 - x).abs() <= 4.0 * f64::EPSILON * x.abs() {
                return Expr::rat(p, q) * Expr::pi();
            }
        }
        Expr::num(n)
    }

    /// `lhs == rhs`.
    pub fn equation(lhs: Expr, rhs: Expr) -> Expr {
        intern(Node::Eq(lhs, rhs))
    }
    /// An inequality `lhs op rhs`.
    pub fn relation(op: Cmp, lhs: Expr, rhs: Expr) -> Expr {
        intern(Node::Rel(op, lhs, rhs))
    }
    /// The `order`-th derivative of the undefined function `name` at `arg`.
    /// An unknown function of several variables, or a partial derivative of it.
    pub fn pfun(name: &str, args: Vec<Expr>, orders: Vec<u32>) -> Expr {
        intern(Node::Pfun(Rc::from(name), args, orders))
    }
    pub fn ufun(name: &str, arg: Expr, order: u32) -> Expr {
        // a derivative of dirac at a point other than 0
        if name == "dirac" && arg.as_num().is_some_and(|v| !v.is_zero()) {
            return Expr::zero();
        }
        intern(Node::Ufun(Rc::from(name), arg, order))
    }

    /// A product built without the automatic distribution of a number over a sum, so that
    /// factored results such as `2*(x + 1)` stay factored.
    pub fn mul_raw(factors: Vec<Expr>) -> Expr {
        let m = Expr::mul(factors.clone());
        let (c, rest) = m.split_coeff();
        if !c.is_one() && matches!(rest.node(), Node::Add(_)) {
            return intern(Node::Mul(vec![Expr::num(c), rest]));
        }
        m
    }

    pub fn neg(&self) -> Expr {
        Expr::mul(vec![Expr::int(-1), self.clone()])
    }
    pub fn recip(&self) -> Expr {
        Expr::pow(self.clone(), Expr::int(-1))
    }
    pub fn sqrt(&self) -> Expr {
        Expr::pow(self.clone(), Expr::rat(1, 2))
    }
    pub fn exp(&self) -> Expr {
        Expr::pow(Expr::e(), self.clone())
    }
    pub fn log(&self) -> Expr {
        Expr::fun(Func::Log, self.clone())
    }
    pub fn powi(&self, k: i128) -> Expr {
        Expr::pow(self.clone(), Expr::int(k))
    }

    // ----------------------------------------------------------- queries

    pub fn as_num(&self) -> Option<Num> {
        match self.node() {
            Node::Num(n) => Some(n.clone()),
            _ => None,
        }
    }
    pub fn big(b: BigFloat) -> Expr {
        intern(Node::Big(Rc::new(b)))
    }
    pub fn as_big(&self) -> Option<&BigFloat> {
        match self.node() {
            Node::Big(b) => Some(b),
            _ => None,
        }
    }
    pub fn as_sym(&self) -> Option<&str> {
        match self.node() {
            Node::Sym(s) => Some(s),
            _ => None,
        }
    }
    pub fn is_zero(&self) -> bool {
        self.as_num().is_some_and(|n| n.is_zero())
    }
    pub fn is_one(&self) -> bool {
        self.as_num().is_some_and(|n| n.is_one())
    }
    pub fn is_integer(&self) -> bool {
        self.as_num().is_some_and(|n| n.is_integer())
    }
    /// The children of this node.
    pub fn args(&self) -> Vec<Expr> {
        match self.node() {
            Node::Num(_) | Node::Sym(_) | Node::Const(_) | Node::Big(_) => vec![],
            Node::Add(v) | Node::Mul(v) => v.clone(),
            Node::Pow(a, b) | Node::Eq(a, b) => vec![a.clone(), b.clone()],
            Node::Fun(_, a) | Node::Ufun(_, a, _) => vec![a.clone()],
            Node::Pfun(_, a, _) => a.clone(),
            Node::Rel(_, a, b) => vec![a.clone(), b.clone()],
        }
    }
    /// Rebuild this node with new children (re-simplifying).
    pub fn with_args(&self, a: Vec<Expr>) -> Expr {
        match self.node() {
            Node::Num(_) | Node::Sym(_) | Node::Const(_) | Node::Big(_) => self.clone(),
            Node::Add(_) => Expr::add(a),
            Node::Mul(_) => Expr::mul(a),
            Node::Pow(..) => Expr::pow(a[0].clone(), a[1].clone()),
            Node::Eq(..) => Expr::equation(a[0].clone(), a[1].clone()),
            Node::Fun(f, _) => Expr::fun(*f, a[0].clone()),
            Node::Rel(o, ..) => Expr::relation(*o, a[0].clone(), a[1].clone()),
            Node::Ufun(f, _, k) => Expr::ufun(f, a[0].clone(), *k),
            Node::Pfun(f, _, k) if a.len() == 2 && k.iter().all(|&o| o == 0) && crate::special::is_bessel(f) => {
                crate::special::bessel(f, a[0].clone(), a[1].clone())
            }
            Node::Pfun(f, _, k) => intern(Node::Pfun(f.clone(), a, k.clone())),
        }
    }
    /// Apply `f` to every child, bottom-up, rebuilding the tree.
    pub fn map(&self, f: &mut dyn FnMut(&Expr) -> Expr) -> Expr {
        let a = self.args();
        let e = if a.is_empty() { self.clone() } else { self.with_args(a.iter().map(|c| c.map(f)).collect()) };
        f(&e)
    }
    /// Whether `x` occurs in this expression.
    pub fn contains(&self, x: &Expr) -> bool {
        self == x || self.args().iter().any(|c| c.contains(x))
    }
    pub fn free_of(&self, x: &Expr) -> bool {
        !self.contains(x)
    }
    /// The symbols in this expression, sorted by name.
    pub fn symbols(&self) -> Vec<Expr> {
        let mut out = Vec::new();
        fn walk(e: &Expr, out: &mut Vec<Expr>) {
            if let Node::Sym(_) = e.node() {
                if !out.contains(e) {
                    out.push(e.clone());
                }
            }
            for c in e.args() {
                walk(&c, out);
            }
        }
        walk(self, &mut out);
        out.sort();
        out
    }
    /// Number of nodes in the tree (a measure of complexity).
    pub fn size(&self) -> usize {
        1 + self.args().iter().map(|c| c.size()).sum::<usize>()
    }
    /// Whether this is a number or a constant expression without symbols.
    pub fn is_constant(&self) -> bool {
        self.symbols().is_empty()
    }
    /// Split into a numeric coefficient and the rest: `-3x²y → (-3, x²y)`.
    pub fn split_coeff(&self) -> (Num, Expr) {
        match self.node() {
            Node::Num(n) => (n.clone(), Expr::one()),
            Node::Mul(v) => match v[0].node() {
                Node::Num(n) => {
                    let rest = if v.len() == 2 { v[1].clone() } else { intern(Node::Mul(v[1..].to_vec())) };
                    (n.clone(), rest)
                }
                _ => (Num::ONE, self.clone()),
            },
            _ => (Num::ONE, self.clone()),
        }
    }
    /// Whether the expression reads with a leading minus sign.
    pub fn is_negative_term(&self) -> bool {
        match self.node() {
            Node::Big(b) => b.is_negative(),
            Node::Mul(v) if matches!(v[0].node(), Node::Big(_)) => v[0].as_big().unwrap().is_negative(),
            _ => self.split_coeff().0.is_negative(),
        }
    }
    /// Base and exponent: `x^n → (x, n)`, otherwise `(self, 1)`.
    pub fn base_exp(&self) -> (Expr, Expr) {
        match self.node() {
            Node::Pow(b, e) => (b.clone(), e.clone()),
            _ => (self.clone(), Expr::one()),
        }
    }
    /// Factors of a product (or the expression itself).
    pub fn factors(&self) -> Vec<Expr> {
        match self.node() {
            Node::Mul(v) => v.clone(),
            _ => vec![self.clone()],
        }
    }
    /// Terms of a sum (or the expression itself).
    pub fn terms(&self) -> Vec<Expr> {
        match self.node() {
            Node::Add(v) => v.clone(),
            _ => vec![self.clone()],
        }
    }

    // ----------------------------------------------------------- simplifying constructors

    pub fn add(args: Vec<Expr>) -> Expr {
        let mut num = Num::ZERO;
        let mut big: Option<BigFloat> = None;
        let mut order: Vec<Expr> = Vec::new();
        let mut coef: HashMap<Expr, Num> = HashMap::new();
        let mut stack = args;
        stack.reverse();
        while let Some(a) = stack.pop() {
            match a.node() {
                Node::Add(v) => stack.extend(v.iter().rev().cloned()),
                Node::Num(n) => num = num.add(n.clone()),
                Node::Big(b) => big = Some(big.map_or_else(|| (**b).clone(), |s| s.add(b))),
                _ => {
                    let (c, rest) = a.split_coeff();
                    match coef.get_mut(&rest) {
                        Some(x) => *x = x.add(c),
                        None => {
                            coef.insert(rest.clone(), c);
                            order.push(rest);
                        }
                    }
                }
            }
        }
        let mut terms: Vec<Expr> = Vec::new();
        for rest in order {
            let c = &coef[&rest];
            if c.is_zero() && c.is_exact() {
                continue;
            }
            terms.push(with_coeff(c.clone(), &rest));
        }
        if let Some(b) = big {
            let s = b.add(&num_to_big(num, b.prec()));
            if !s.is_zero() || terms.is_empty() {
                terms.push(Expr::big(s));
            }
            if terms.len() == 1 {
                return terms.pop().unwrap();
            }
            terms.sort();
            return intern(Node::Add(terms));
        }
        if !(num.is_zero() && num.is_exact()) || terms.is_empty() {
            terms.push(Expr::num(num));
        }
        if terms.len() == 1 {
            return terms.pop().unwrap();
        }
        terms.sort();
        intern(Node::Add(terms))
    }

    pub fn mul(args: Vec<Expr>) -> Expr {
        Expr::mul_depth(args, 0)
    }

    fn mul_depth(args: Vec<Expr>, depth: usize) -> Expr {
        let mut num = Num::ONE;
        let mut big: Option<BigFloat> = None;
        let mut order: Vec<Expr> = Vec::new();
        let mut exps: HashMap<Expr, Vec<Expr>> = HashMap::new();
        let mut first: HashMap<Expr, Expr> = HashMap::new();
        let mut stack = args;
        stack.reverse();
        while let Some(a) = stack.pop() {
            match a.node() {
                Node::Mul(v) => stack.extend(v.iter().rev().cloned()),
                Node::Num(n) => num = num.mul(n.clone()),
                Node::Big(b) => big = Some(big.map_or_else(|| (**b).clone(), |s| s.mul(b))),
                _ => {
                    let (b, e) = a.base_exp();
                    match exps.get_mut(&b) {
                        Some(v) => v.push(e),
                        None => {
                            exps.insert(b.clone(), vec![e]);
                            first.insert(b.clone(), a.clone());
                            order.push(b);
                        }
                    }
                }
            }
        }
        if num.is_zero() && num.is_exact() {
            return Expr::zero();
        }
        let mut factors: Vec<Expr> = Vec::new();
        let mut again = false;
        for b in order {
            let es = exps.remove(&b).unwrap();
            let merged = es.len() > 1;
            let e = if merged { Expr::add(es) } else { es.into_iter().next().unwrap() };
            // a factor seen once is already canonical: keep it as it came
            let p = if merged { Expr::pow(b, e) } else { first.remove(&b).unwrap() };
            match p.node() {
                Node::Num(n) => num = num.mul(n.clone()),
                Node::Mul(_) => {
                    again = true;
                    factors.push(p)
                }
                _ => factors.push(p),
            }
        }
        if let Some(b) = &big {
            factors.push(Expr::big(b.clone()));
        }
        if again && depth < 8 {
            factors.push(Expr::num(num));
            return Expr::mul_depth(factors, depth + 1);
        }
        if let Some(b) = big {
            factors.pop();
            let c = b.mul(&num_to_big(num, b.prec()));
            if c.is_zero() {
                return Expr::big(c);
            }
            factors.sort();
            if factors.is_empty() {
                return Expr::big(c);
            }
            factors.insert(0, Expr::big(c));
            return intern(Node::Mul(factors));
        }
        if num.is_zero() && num.is_exact() {
            return Expr::zero();
        }
        // a number times a single sum distributes: 2*(x + 1) → 2x + 2
        if factors.len() == 1 && !num.is_one() && num.is_exact() {
            if let Node::Add(ts) = factors[0].node() {
                return Expr::add(ts.iter().map(|t| with_coeff(num.clone(), t)).collect());
            }
        }
        if factors.is_empty() {
            return Expr::num(num);
        }
        factors.sort();
        if num.is_one() && factors.len() == 1 {
            return factors.pop().unwrap();
        }
        if !num.is_one() {
            factors.insert(0, Expr::num(num));
        }
        intern(Node::Mul(factors))
    }

    pub fn pow(b: Expr, e: Expr) -> Expr {
        if let Some(n) = e.as_num() {
            if n.is_zero() {
                return Expr::one();
            }
            if n.is_one() {
                return b;
            }
        }
        if b.is_one() {
            // 1^±Inf and 1^NaN are undefined (the 1^∞ indeterminate form)
            if e.as_num().is_some_and(|n| !n.to_f64().is_finite()) {
                return Expr::float(f64::NAN);
            }
            return Expr::one();
        }
        match (b.node(), e.node()) {
            (Node::Big(x), Node::Num(n)) => {
                if let Some(r) = big_pow(x, &num_to_big(n.clone(), x.prec())) {
                    return r;
                }
            }
            (Node::Num(x), Node::Big(n)) => {
                if let Some(r) = big_pow(&num_to_big(x.clone(), n.prec()), n) {
                    return r;
                }
            }
            (Node::Big(x), Node::Big(n)) => {
                if let Some(r) = big_pow(x, n) {
                    return r;
                }
            }
            (Node::Const(Const::E), Node::Big(n)) => return Expr::big(n.exp()),
            (Node::Num(x), Node::Num(n)) => return num_pow(x.clone(), n.clone()),
            (Node::Const(Const::I), Node::Num(n)) if n.is_integer() => {
                return match n.as_integer().unwrap().rem_euclid(4) {
                    0 => Expr::one(),
                    1 => Expr::i(),
                    2 => Expr::int(-1),
                    _ => Expr::i().neg(),
                };
            }
            (Node::Const(Const::E), Node::Fun(Func::Log, u)) => return u.clone(),
            (Node::Const(Const::E), Node::Mul(v)) => {
                // e^(k·log u) → u^k for a number k
                if v.len() == 2 {
                    if let (Node::Num(_), Node::Fun(Func::Log, u)) = (v[0].node(), v[1].node()) {
                        return Expr::pow(u.clone(), v[0].clone());
                    }
                }
            }
            (Node::Const(Const::E), Node::Add(v)) => {
                // e^(k·log u + rest) → u^k·e^rest
                let mut out = Vec::new();
                let mut rest = Vec::new();
                for term in v {
                    let lg = match term.node() {
                        Node::Fun(Func::Log, u) => Some((u.clone(), Expr::one())),
                        Node::Mul(w) if w.len() == 2 => match (w[0].node(), w[1].node()) {
                            (Node::Num(_), Node::Fun(Func::Log, u)) => Some((u.clone(), w[0].clone())),
                            _ => None,
                        },
                        _ => None,
                    };
                    match lg {
                        Some((u, k)) => out.push(Expr::pow(u, k)),
                        None => rest.push(term.clone()),
                    }
                }
                if !out.is_empty() {
                    out.push(Expr::pow(b.clone(), Expr::add(rest)));
                    return Expr::mul(out);
                }
            }
            (Node::Pow(b2, e2), Node::Num(n)) if n.is_integer() => {
                return Expr::pow(b2.clone(), Expr::mul(vec![e2.clone(), e.clone()]));
            }
            (Node::Mul(v), Node::Num(n)) if n.is_integer() => {
                return Expr::mul(v.iter().map(|f| Expr::pow(f.clone(), e.clone())).collect());
            }
            (Node::Mul(v), Node::Num(n)) if n.is_exact() => {
                // pull a positive numeric factor out of a root: (4x)^(1/2) → 2·x^(1/2)
                if let Node::Num(c) = v[0].node() {
                    if !c.is_negative() {
                        let rest = Expr::mul(v[1..].to_vec());
                        return Expr::mul(vec![num_pow(c.clone(), n.clone()), Expr::pow(rest, e.clone())]);
                    }
                }
            }
            _ => {}
        }
        if b.is_zero() {
            if let Some(n) = e.as_num() {
                return if n.is_negative() { Expr::float(f64::INFINITY) } else { Expr::zero() };
            }
        }
        intern(Node::Pow(b, e))
    }

    pub fn fun(f: Func, a: Expr) -> Expr {
        if let Some(r) = fun_rules(f, &a) {
            return r;
        }
        intern(Node::Fun(f, a))
    }
}

/// `c · rest` without re-running the product rules (rest is already canonical).
fn with_coeff(c: Num, rest: &Expr) -> Expr {
    let (c2, r2) = rest.split_coeff();
    if !c2.is_one() {
        return with_coeff(c.mul(c2), &r2);
    }
    if c.is_zero() && c.is_exact() {
        return Expr::zero();
    }
    if c.is_one() {
        return rest.clone();
    }
    if rest.is_one() {
        return Expr::num(c);
    }
    match rest.node() {
        Node::Mul(v) => {
            let mut f = Vec::with_capacity(v.len() + 1);
            f.push(Expr::num(c));
            f.extend(v.iter().cloned());
            intern(Node::Mul(f))
        }
        Node::Add(_) => Expr::mul(vec![Expr::num(c), rest.clone()]),
        _ => intern(Node::Mul(vec![Expr::num(c), rest.clone()])),
    }
}

/// `x^n` for numbers: exact for integer powers and perfect roots; roots are partly
/// extracted (`8^(1/2) → 2·2^(1/2)`); `(-4)^(1/2) → 2i`.
/// `x^n` in high precision, on the principal branch for a negative `x`:
/// `|x|^n·(cos πn + i·sin πn)`.
fn big_pow(x: &crate::bigfloat::BigFloat, n: &crate::bigfloat::BigFloat) -> Option<Expr> {
    if let Some(r) = x.pow(n) {
        return Some(Expr::big(r));
    }
    if !x.is_negative() {
        return None;
    }
    let m = x.neg().pow(n)?;
    let prec = m.prec();
    let (sn, cs) = crate::bigfloat::BigFloat::pi(prec).mul(n).sin_cos();
    Some(Expr::big(m.mul(&cs)) + Expr::big(m.mul(&sn)) * Expr::i())
}

fn num_pow(x: Num, n: Num) -> Expr {
    if !x.is_exact() || !n.is_exact() {
        let (a, b) = (x.to_f64(), n.to_f64());
        if a < 0.0 && b.fract() != 0.0 {
            if (b * 2.0).fract() == 0.0 {
                // (-a)^(k/2) = a^(k/2) · i^k
                return Expr::mul(vec![Expr::float((-a).powf(b)), Expr::pow(Expr::i(), Expr::int((b * 2.0) as i128))]);
            }
            return intern(Node::Pow(Expr::num(x), Expr::num(n)));
        }
        return Expr::float(a.powf(b));
    }
    if let Some(k) = n.as_integer() {
        if x == Num::MINUS_ONE {
            return Expr::int(if k % 2 == 0 { 1 } else { -1 });
        }
        // past the exact-number size limit the power stays unevaluated (exact), not a float
        if !x.is_zero() && x.bits().saturating_mul(k.unsigned_abs().min(u64::MAX as u128) as u64) > crate::num::MAX_BITS {
            return intern(Node::Pow(Expr::num(x), Expr::num(n)));
        }
        if x.is_zero() && k < 0 {
            return Expr::float(f64::INFINITY);
        }
        return Expr::num(x.powi(k as i64));
    }
    if x.is_zero() {
        return if n.is_negative() { Expr::float(f64::INFINITY) } else { Expr::zero() };
    }
    // n = p/q, q > 1
    let (Some(p), Some(q)) = (n.numer().as_integer(), n.denom().as_integer()) else {
        return intern(Node::Pow(Expr::num(x), Expr::num(n)));
    };
    if q > 64 {
        return intern(Node::Pow(Expr::num(x), Expr::num(n)));
    }
    if x.is_negative() {
        if q == 2 {
            // (-a)^(p/2) = a^(p/2) · i^p
            return Expr::mul(vec![num_pow(x.neg(), n), Expr::pow(Expr::i(), Expr::int(p))]);
        }
        if q % 2 == 1 {
            // the principal branch, as numerically: (-a)^(p/q) = (-1)^(p/q) · a^(p/q), with
            // (-1)^(p/q) = e^(iπp/q) kept exact and p reduced to −q < p ≤ q
            let mut r = p.rem_euclid(2 * q);
            if r > q {
                r -= 2 * q;
            }
            let unit = intern(Node::Pow(Expr::int(-1), Expr::num(Num::rat(r, q))));
            if x == Num::MINUS_ONE {
                return unit;
            }
            return Expr::mul(vec![unit, num_pow(x.neg(), n)]);
        }
        return intern(Node::Pow(Expr::num(x), Expr::num(n)));
    }
    // positive rational: integer part of the exponent, then the root of num and den separately
    let k = n.floor().unwrap();
    let r = p - k * q; // 0 < r < q
    let whole = x.powi(k as i64);
    let root_of = |m: Num| -> (Num, Num) {
        // m^(r/q) = a^r · rest^(r/q), rest without q-th powers
        if let Some(rt) = m.exact_root(q as u32) {
            return (rt.powi(r as i64), Num::ONE);
        }
        let (a, rest) = crate::num::extract_power(&m, q as u32);
        (a.powi(r as i64), rest)
    };
    let (an, rn) = root_of(x.numer());
    let (ad, rd) = root_of(x.denom());
    let coef = whole.mul(an).div(ad);
    let frac = Expr::num(Num::rat(r, q));
    let mut fs = vec![Expr::num(coef)];
    if !rn.is_one() {
        fs.push(intern(Node::Pow(Expr::num(rn), frac.clone())));
    }
    if !rd.is_one() {
        fs.push(intern(Node::Pow(Expr::num(rd), Expr::num(Num::rat(-r, q)))));
    }
    if fs.len() == 1 {
        return fs.pop().unwrap();
    }
    Expr::mul(fs)
}

/// Exact values of trig functions at rational multiples of π (denominators 1, 2, 3, 4, 6).
fn trig_at(f: Func, k: Num) -> Option<Expr> {
    if !k.is_exact() {
        return None;
    }
    let q = k.denom().as_integer()?;
    if ![1, 2, 3, 4, 6].contains(&q) {
        return None;
    }
    // angle in twelfths of π, reduced to [0, 24) (the numerator taken modulo 2q first)
    let p = k.numer().rem_int(Num::int(2 * q))?.as_integer()?;
    let t = (p * (12 / q)).rem_euclid(24);
    let s3 = Expr::int(3).sqrt();
    let s2 = Expr::int(2).sqrt();
    let sin_tab = |t: i128| -> Expr {
        let (t, sgn) = if t >= 12 { (t - 12, -1) } else { (t, 1) };
        let t = if t > 6 { 12 - t } else { t };
        let v = match t {
            0 => Expr::zero(),
            2 => Expr::rat(1, 2),
            3 => Expr::rat(1, 2) * s2.clone(),
            4 => Expr::rat(1, 2) * s3.clone(),
            6 => Expr::one(),
            _ => unreachable!(),
        };
        Expr::int(sgn) * v
    };
    match f {
        Func::Sin => Some(sin_tab(t)),
        Func::Cos => Some(sin_tab((t + 6) % 24)),
        Func::Tan => {
            let c = sin_tab((t + 6) % 24);
            if c.is_zero() {
                return None;
            }
            Some(sin_tab(t) / c)
        }
        _ => None,
    }
}

/// An exact or float number at the given precision.
pub fn num_to_big(n: Num, prec: u32) -> BigFloat {
    match n {
        Num::Rat(p, q) => {
            let b = BigFloat::from_int(p, prec + 5);
            if q == 1 {
                b.with_prec(prec)
            } else {
                b.div(&BigFloat::from_int(q, prec + 5)).unwrap().with_prec(prec)
            }
        }
        Num::Big(r) => {
            let b = BigFloat::parse(&r.num.to_string(), prec + 5).unwrap();
            if r.is_integer() {
                b.with_prec(prec)
            } else {
                b.div(&BigFloat::parse(&r.den.to_string(), prec + 5).unwrap()).unwrap().with_prec(prec)
            }
        }
        Num::Float(x) => BigFloat::from_f64(x, prec),
    }
}

/// `f` of an arbitrary-precision number, if defined there.
fn big_fun(f: Func, x: &BigFloat) -> Option<BigFloat> {
    use Func::*;
    let p = x.prec();
    let one = BigFloat::from_int(1, p);
    Some(match f {
        Sin => x.sin_cos().0,
        Cos => x.sin_cos().1,
        Tan => {
            let (s, c) = x.sin_cos();
            s.div(&c)?
        }
        Atan => x.atan(),
        Asin => {
            let c = one.sub(&x.mul(x)).sqrt()?;
            if c.is_zero() {
                let h = BigFloat::pi(p).div_int(2);
                if x.is_negative() { h.neg() } else { h }
            } else {
                x.div(&c)?.atan()
            }
        }
        Acos => BigFloat::pi(p).div_int(2).sub(&big_fun(Asin, x)?),
        Sinh => x.exp().sub(&x.neg().exp()).div_int(2),
        Cosh => x.exp().add(&x.neg().exp()).div_int(2),
        Tanh => {
            let e2 = x.mul_int(2).exp();
            e2.sub(&one).div(&e2.add(&one))?
        }
        Log => x.log()?,
        Abs => x.abs(),
        Sign => BigFloat::from_int(if x.is_zero() { 0 } else if x.is_negative() { -1 } else { 1 }, p),
        Erf => x.erf(),
        Heaviside => {
            if x.is_zero() {
                one.div_int(2)
            } else {
                BigFloat::from_int((!x.is_negative()) as i128, p)
            }
        }
        _ => return None,
    })
}

fn fun_rules(f: Func, a: &Expr) -> Option<Expr> {
    use Func::*;
    if let Node::Big(x) = a.node() {
        return big_fun(f, x).map(Expr::big);
    }
    if let Some(n) = a.as_num() {
        if !n.is_exact() {
            let x = n.to_f64();
            let v = match f {
                Sin => x.sin(),
                Cos => x.cos(),
                Tan => x.tan(),
                Asin if x.abs() <= 1.0 => x.asin(),
                Acos if x.abs() <= 1.0 => x.acos(),
                Atan => x.atan(),
                Sinh => x.sinh(),
                Cosh => x.cosh(),
                Tanh => x.tanh(),
                Log if x > 0.0 => x.ln(),
                Abs => x.abs(),
                Sign => x.signum(),
                Heaviside => return Some(heaviside_num(n)),
                Dirac => return Some(dirac_num(n)),
                KroneckerDelta => return Some(Expr::int((x == 0.0) as i128)),
                Erf => crate::eval::erf(x),
                SinInt => crate::special::sinint(x),
                CosInt if x > 0.0 => crate::special::cosint(x),
                _ => return None,
            };
            return Some(Expr::float(v));
        }
        if n.is_zero() {
            return match f {
                Sin | Tan | Asin | Atan | Sinh | Tanh | Abs | Sign | Erf | SinInt => Some(Expr::zero()),
                CosInt => Some(Expr::float(f64::NEG_INFINITY)),
                Cos | Cosh => Some(Expr::one()),
                Acos => Some(Expr::rat(1, 2) * Expr::pi()),
                Log => Some(Expr::float(f64::NEG_INFINITY)),
                Heaviside => Some(Expr::rat(1, 2)),
                Dirac => Some(Expr::float(f64::INFINITY)),
                KroneckerDelta => Some(Expr::one()),
            };
        }
        match f {
            Abs => return Some(Expr::num(n.abs())),
            Sign => return Some(Expr::int(if n.is_negative() { -1 } else { 1 })),
            Heaviside => return Some(heaviside_num(n)),
            Dirac => return Some(dirac_num(n)),
            KroneckerDelta => return Some(Expr::zero()),
            Log if n.is_one() => return Some(Expr::zero()),
            Acos if n.is_one() => return Some(Expr::zero()),
            Asin if n.is_one() => return Some(Expr::rat(1, 2) * Expr::pi()),
            Atan if n.is_one() => return Some(Expr::rat(1, 4) * Expr::pi()),
            _ => {}
        }
    }
    match (f, a.node()) {
        (Log, Node::Const(Const::E)) => return Some(Expr::one()),
        (Log, Node::Pow(b, e)) if matches!(b.node(), Node::Const(Const::E)) => return Some(e.clone()),
        (Sin | Cos | Tan, Node::Const(Const::Pi)) => return trig_at(f, Num::ONE),
        (Abs, Node::Fun(Abs, _)) => return Some(a.clone()),
        (Abs, Node::Const(Const::Pi | Const::E)) => return Some(a.clone()),
        (Heaviside | Dirac | KroneckerDelta | Sign, _) if a.is_constant() => {
            // a constant such as pi - 4: decide by its value
            if let Ok(z) = crate::eval::eval_const(a) {
                if z.im == 0.0 && z.re != 0.0 && z.re.is_finite() {
                    let pos = z.re > 0.0;
                    return Some(match f {
                        Heaviside => Expr::int(pos as i128),
                        Sign => Expr::int(if pos { 1 } else { -1 }),
                        _ => Expr::zero(),
                    });
                }
            }
        }
        (Sin | Cos | Tan, Node::Mul(v)) if v.len() == 2 && matches!(v[1].node(), Node::Const(Const::Pi)) => {
            if let Some(k) = v[0].as_num() {
                if let Some(r) = trig_at(f, k) {
                    return Some(r);
                }
            }
        }
        (Tan, Node::Fun(Atan, u)) | (Sin, Node::Fun(Asin, u)) | (Cos, Node::Fun(Acos, u)) => return Some(u.clone()),
        // atan(tan(c)) for a real constant c: c shifted into the principal range, c − kπ
        (Atan, Node::Fun(Tan, c)) | (Asin, Node::Fun(Sin, c)) | (Acos, Node::Fun(Cos, c)) if c.is_constant() => {
            if let Ok(z) = crate::eval::eval_const(c) {
                if z.im == 0.0 && z.re.is_finite() {
                    let pi = std::f64::consts::PI;
                    let period = if f == Acos { 2.0 * pi } else { pi };
                    let k = (z.re / period).round();
                    if k.abs() < 1e15 {
                        let shifted = c - &(Expr::int(k as i128) * Expr::num(Num::int(if f == Acos { 2 } else { 1 })) * Expr::pi());
                        return Some(match f {
                            Asin if k as i128 % 2 != 0 => shifted.neg(),
                            Acos if z.re - k * period < 0.0 => shifted.neg(),
                            _ => shifted,
                        });
                    }
                }
            }
        }
        (Asin | Acos | Atan, _) if a.is_constant() => {
            // exact inverse values at the angles trig_at knows: asin(1/2) = π/6
            let (base, lo, hi) = match f {
                Asin => (Sin, -6, 6),
                Acos => (Cos, 0, 12),
                _ => (Tan, -5, 5),
            };
            for k in lo..=hi {
                let t = Num::rat(k, 12);
                if trig_at(base, t.clone()).as_ref() == Some(a) {
                    return Some(Expr::num(t) * Expr::pi());
                }
            }
        }
        _ => {}
    }
    // odd and even symmetry: sin(-u) = -sin(u), cos(-u) = cos(u)
    if a.is_negative_term() {
        let m = a.neg();
        match f {
            Sin | Tan | Asin | Atan | Sinh | Tanh | Sign | Erf | SinInt => return Some(Expr::fun(f, m).neg()),
            Cos | Cosh | Abs | Dirac | KroneckerDelta => return Some(Expr::fun(f, m)),
            _ => {}
        }
    }
    None
}

fn heaviside_num(n: Num) -> Expr {
    let x = n.to_f64();
    if x > 0.0 {
        Expr::one()
    } else if x < 0.0 {
        Expr::zero()
    } else {
        Expr::rat(1, 2)
    }
}

fn dirac_num(n: Num) -> Expr {
    if n.to_f64() == 0.0 {
        Expr::float(f64::INFINITY)
    } else {
        Expr::zero()
    }
}

// ------------------------------------------------------------------ operators

macro_rules! binop {
    ($tr:ident, $m:ident, $body:expr) => {
        impl std::ops::$tr for Expr {
            type Output = Expr;
            fn $m(self, o: Expr) -> Expr {
                let f: fn(Expr, Expr) -> Expr = $body;
                f(self, o)
            }
        }
        impl std::ops::$tr<&Expr> for &Expr {
            type Output = Expr;
            fn $m(self, o: &Expr) -> Expr {
                let f: fn(Expr, Expr) -> Expr = $body;
                f(self.clone(), o.clone())
            }
        }
        impl std::ops::$tr<&Expr> for Expr {
            type Output = Expr;
            fn $m(self, o: &Expr) -> Expr {
                let f: fn(Expr, Expr) -> Expr = $body;
                f(self, o.clone())
            }
        }
        impl std::ops::$tr<Expr> for &Expr {
            type Output = Expr;
            fn $m(self, o: Expr) -> Expr {
                let f: fn(Expr, Expr) -> Expr = $body;
                f(self.clone(), o)
            }
        }
    };
}
binop!(Add, add, |a, b| Expr::add(vec![a, b]));
binop!(Sub, sub, |a, b| Expr::add(vec![a, b.neg()]));
binop!(Mul, mul, |a, b| Expr::mul(vec![a, b]));
binop!(Div, div, |a, b| Expr::mul(vec![a, b.recip()]));

impl std::ops::Neg for Expr {
    type Output = Expr;
    fn neg(self) -> Expr {
        Expr::neg(&self)
    }
}

impl From<i32> for Expr {
    fn from(n: i32) -> Expr {
        Expr::int(n as i128)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn x() -> Expr {
        Expr::sym("x")
    }
    fn y() -> Expr {
        Expr::sym("y")
    }

    #[test]
    fn hash_consing() {
        let a = x() + y() * Expr::int(2);
        let b = Expr::int(2) * y() + x();
        assert_eq!(a, b);
        assert!(Rc::ptr_eq(&a.0, &b.0));
    }

    #[test]
    fn collect_terms_and_powers() {
        assert_eq!(x() + x(), Expr::int(2) * x());
        assert_eq!(x() - x(), Expr::zero());
        assert_eq!(x() * x() * x(), x().powi(3));
        assert_eq!(x().powi(2) / x(), x());
        assert_eq!(x() / x(), Expr::one());
        assert_eq!(Expr::int(2) * Expr::int(3) + Expr::int(1), Expr::int(7));
        assert_eq!(x().powi(2).powi(3), x().powi(6));
        assert_eq!((x() * y()).powi(2), x().powi(2) * y().powi(2));
        assert_eq!(Expr::int(2) * (x() + Expr::one()) - Expr::int(2) * x(), Expr::int(2));
    }

    #[test]
    fn numeric_powers() {
        assert_eq!(Expr::int(8).sqrt(), Expr::int(2) * Expr::int(2).sqrt());
        assert_eq!(Expr::int(2).sqrt() * Expr::int(2).sqrt(), Expr::int(2));
        assert_eq!(Expr::rat(4, 9).sqrt(), Expr::rat(2, 3));
        assert_eq!(Expr::int(-4).sqrt(), Expr::int(2) * Expr::i());
        assert_eq!(Expr::i() * Expr::i(), Expr::int(-1));
        // the principal branch: (-8)^(1/3) = 2·(-1)^(1/3) = 1 + √3·i
        assert_eq!(Expr::pow(Expr::int(-8), Expr::rat(1, 3)).to_string(), "2*(-1)^(1/3)");
    }

    #[test]
    fn functions() {
        assert_eq!(Expr::fun(Func::Sin, Expr::zero()), Expr::zero());
        assert_eq!(Expr::fun(Func::Cos, Expr::pi()), Expr::int(-1));
        assert_eq!(Expr::fun(Func::Sin, Expr::rat(1, 6) * Expr::pi()), Expr::rat(1, 2));
        assert_eq!(x().log().exp(), x());
        assert_eq!(x().exp().log(), x());
        assert_eq!(Expr::fun(Func::Sin, x().neg()), Expr::fun(Func::Sin, x()).neg());
        assert_eq!(Expr::fun(Func::Cos, x().neg()), Expr::fun(Func::Cos, x()));
        assert_eq!(x().exp() * x().neg().exp(), Expr::one());
    }

    #[test]
    fn from_float() {
        assert_eq!(Expr::from_f64(0.5), Expr::rat(1, 2));
        assert_eq!(Expr::from_f64(std::f64::consts::PI / 2.0), Expr::rat(1, 2) * Expr::pi());
        assert!(Expr::from_f64(1.234567891234).as_num().is_some());
    }

    #[test]
    fn expressions_that_are_gone_leave_the_table() {
        let count = || {
            TABLE.with(|t| {
                let t = t.borrow();
                t.buckets.values().flatten().filter(|w| w.strong_count() == 0).count()
            })
        };
        let before = count();
        for _ in 0..1000 {
            Expr::int(987_654_321);
        }
        assert!(count() <= before + 1, "{} entries left behind", count() - before);
    }
}
