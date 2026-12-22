//! Rewriting: expand, rational normal form (cancel), simplify, collect, coefficients and
//! substitution.

use crate::expr::{Const, Expr, Func, Node};
use crate::mpoly::{self, P};
use crate::num::Num;

// ------------------------------------------------------------------ substitution

/// Replace every occurrence of `old` (a symbol or any sub-expression) with `new`.
/// For `old = s^k` (a symbol to an integer power `k ≥ 2`): replace every `s^(m·k)` by
/// `new^m`. Other expressions are returned unchanged.
pub fn subs_power(e: &Expr, old: &Expr, new: &Expr) -> Expr {
    let Node::Pow(s, k) = old.node() else { return e.clone() };
    let Some(k) = k.as_num().and_then(|k| k.as_integer()).filter(|&k| k >= 2) else { return e.clone() };
    if s.as_sym().is_none() {
        return e.clone();
    }
    e.map(&mut |x: &Expr| {
        if let Node::Pow(b, m) = x.node() {
            if b == s {
                if let Some(m) = m.as_num().and_then(|m| m.as_integer()).filter(|m| m % k == 0) {
                    return new.powi(m / k);
                }
            }
        }
        x.clone()
    })
}

pub fn subs(e: &Expr, old: &Expr, new: &Expr) -> Expr {
    subs_many(e, &[(old.clone(), new.clone())])
}

/// Simultaneous substitution.
pub fn subs_many(e: &Expr, pairs: &[(Expr, Expr)]) -> Expr {
    if let Some((_, n)) = pairs.iter().find(|(o, _)| o == e) {
        return n.clone();
    }
    let a = e.args();
    if a.is_empty() {
        return e.clone();
    }
    e.with_args(a.iter().map(|c| subs_many(c, pairs)).collect())
}

// ------------------------------------------------------------------ expand

fn mul_expanded(a: &Expr, b: &Expr) -> Expr {
    let (ta, tb) = (a.terms(), b.terms());
    if ta.len() == 1 && tb.len() == 1 {
        return a * b;
    }
    let mut out = Vec::with_capacity(ta.len() * tb.len());
    for x in &ta {
        for y in &tb {
            out.push(x * y);
        }
    }
    Expr::add(out)
}

/// Multiply out products and positive integer powers of sums; also `e^(a+b) → e^a·e^b` and
/// `sin`/`cos` of sums and integer multiples.
pub fn expand(e: &Expr) -> Expr {
    expand_with(e, true)
}

/// Polynomial expansion only: products and powers of sums, no trig or `exp` rewriting.
pub fn expand_poly(e: &Expr) -> Expr {
    expand_with(e, false)
}

fn expand_with(e: &Expr, full: bool) -> Expr {
    let expand = |x: &Expr| expand_with(x, full);
    match e.node() {
        Node::Num(_) | Node::Sym(_) | Node::Const(_) | Node::Big(_) => e.clone(),
        Node::Rel(..) | Node::Ufun(..) | Node::Pfun(..) => e.with_args(e.args().iter().map(expand).collect()),
        Node::Add(v) => Expr::add(v.iter().map(expand).collect()),
        Node::Mul(v) => {
            let mut acc = Expr::one();
            for f in v {
                acc = mul_expanded(&acc, &expand(f));
            }
            acc
        }
        Node::Pow(b, x) => {
            let b = expand(b);
            let x = expand(x);
            if let Some(n) = x.as_integer_small() {
                if matches!(b.node(), Node::Add(_)) {
                    if n > 0 && n <= 64 {
                        let mut acc = b.clone();
                        for _ in 1..n {
                            acc = mul_expanded(&acc, &b);
                        }
                        return acc;
                    }
                    if (-64..0).contains(&n) {
                        return expand(&b.powi(-n as i128)).recip();
                    }
                }
            }
            if full && matches!(b.node(), Node::Const(Const::E)) {
                if let Node::Add(ts) = x.node() {
                    return Expr::mul(ts.iter().map(|t| t.exp()).collect());
                }
            }
            Expr::pow(b, x)
        }
        Node::Fun(f @ (Func::Sin | Func::Cos), a) if full => {
            let a = expand(a);
            // angle addition inside an argument that itself holds trig functions grows
            // exponentially with the nesting depth (sin(sin(sin(x + 1) + 1) + 1))
            match trig_split(&a).filter(|_| !has_trig(&a)) {
                Some((u, w)) => {
                    let (su, cu) = (Expr::fun(Func::Sin, u.clone()), Expr::fun(Func::Cos, u));
                    let (sw, cw) = (Expr::fun(Func::Sin, w.clone()), Expr::fun(Func::Cos, w));
                    let r = if *f == Func::Sin { &su * &cw + &cu * &sw } else { &cu * &cw - &su * &sw };
                    expand(&r)
                }
                None => Expr::fun(*f, a),
            }
        }
        Node::Fun(f, a) => Expr::fun(*f, expand(a)),
        Node::Eq(a, b) => Expr::equation(expand(a), expand(b)),
    }
}

/// `a + b → (a, b)`, `k·u → (u, (k-1)·u)` for an integer k ≥ 2.
fn trig_split(a: &Expr) -> Option<(Expr, Expr)> {
    if let Node::Add(ts) = a.node() {
        return Some((ts[0].clone(), Expr::add(ts[1..].to_vec())));
    }
    let (c, u) = a.split_coeff();
    let k = c.as_integer()?;
    if (2..=12).contains(&k) {
        return Some((u.clone(), Expr::int(k - 1) * u));
    }
    None
}

impl Expr {
    /// A small integer value, if this is one.
    pub fn as_integer_small(&self) -> Option<i64> {
        self.as_num().and_then(|n| n.as_integer()).filter(|k| k.abs() < 1 << 40).map(|k| k as i64)
    }
}

// ------------------------------------------------------------------ rational functions

/// Numerator and denominator: `(x + 1)/(2x) → (x + 1, 2x)`. Sums are brought over a
/// common denominator.
pub fn numden(e: &Expr) -> (Expr, Expr) {
    match e.node() {
        Node::Num(Num::Rat(p, q)) => (Expr::int(*p), Expr::int(*q)),
        Node::Add(v) => {
            let mut n = Expr::zero();
            let mut d = Expr::one();
            for t in v {
                let (tn, td) = numden(t);
                if td == d {
                    n = n + tn;
                } else if td.is_one() {
                    n = n + tn * d.clone();
                } else {
                    n = n * td.clone() + tn * d.clone();
                    d = d * td;
                }
            }
            (n, d)
        }
        Node::Mul(v) => {
            let (mut n, mut d) = (vec![], vec![]);
            for f in v {
                let (a, b) = numden(f);
                n.push(a);
                d.push(b);
            }
            (Expr::mul(n), Expr::mul(d))
        }
        Node::Pow(b, x) => {
            if let Some(k) = x.as_num() {
                if k.is_negative() {
                    let (n, d) = numden(&Expr::pow(b.clone(), Expr::num(k.neg())));
                    return (d, n);
                }
                if k.is_integer() {
                    let (n, d) = numden(b);
                    return (Expr::pow(n, x.clone()), Expr::pow(d, x.clone()));
                }
            }
            if x.is_negative_term() {
                return (Expr::one(), Expr::pow(b.clone(), x.neg()));
            }
            (e.clone(), Expr::one())
        }
        _ => (e.clone(), Expr::one()),
    }
}

/// Polynomial view of two expanded expressions over a shared set of variables.
pub(crate) fn as_polys(a: &Expr, b: &Expr) -> Option<(Vec<Expr>, P, P)> {
    let mut vars = Vec::new();
    mpoly::kernels(a, &mut vars)?;
    mpoly::kernels(b, &mut vars)?;
    vars.sort();
    let pa = mpoly::from_expr(a, &vars)?;
    let pb = mpoly::from_expr(b, &vars)?;
    Some((vars, pa, pb))
}

fn map_fun_args(e: &Expr, f: &dyn Fn(&Expr) -> Expr) -> Expr {
    match e.node() {
        Node::Fun(g, a) => Expr::fun(*g, f(a)),
        _ => {
            let a = e.args();
            if a.is_empty() {
                e.clone()
            } else {
                e.with_args(a.iter().map(|c| map_fun_args(c, f)).collect())
            }
        }
    }
}

/// Rational normal form: one fraction `N/D` with common factors cancelled, `N` and `D`
/// expanded, and `D` with integer coefficients and a positive leading coefficient.
pub fn cancel(e: &Expr) -> Expr {
    if let Node::Eq(a, b) = e.node() {
        return Expr::equation(cancel(a), cancel(b));
    }
    let e = map_fun_args(e, &cancel);
    let (n, d) = numden(&e);
    let (n, d) = (expand_poly(&n), expand_poly(&d));
    if let Some(k) = d.as_num() {
        return expand_poly(&(n / Expr::num(k)));
    }
    let Some((vars, pn, pd)) = as_polys(&n, &d) else {
        return Expr::mul_raw(vec![n, d.recip()]);
    };
    let g = mpoly::gcd(&pn, &pd);
    let pn = pn.div_exact(&g).unwrap_or(pn);
    let pd = pd.div_exact(&g).unwrap_or(pd);
    let (cn, cd) = (pn.num_content(), pd.num_content());
    let pn = pn.scale(cn.recip());
    let pd = pd.scale(cd.recip());
    let coef = cn.div(cd);
    let (ne, de) = (mpoly::to_expr(&pn, &vars), mpoly::to_expr(&pd, &vars));
    if de.is_one() {
        return expand_poly(&(Expr::num(coef) * ne));
    }
    Expr::mul_raw(vec![Expr::num(coef), ne, de.recip()])
}

/// Like [`cancel`] but returns `(N, D)` separately.
pub fn cancel_parts(e: &Expr) -> (Expr, Expr) {
    numden(&cancel(e))
}

// ------------------------------------------------------------------ simplify

/// Complexity used to pick the simplest form: node count, with sums slightly heavier.
pub(crate) fn complexity(e: &Expr) -> usize {
    let own = match e.node() {
        Node::Add(v) => v.len(),
        Node::Num(Num::Rat(p, q)) => ((p.unsigned_abs().max(1) as f64).log10() + (*q as f64).log10()) as usize / 3,
        _ => 0,
    };
    1 + own + e.args().iter().map(complexity).sum::<usize>()
}

/// Rewrite `sin(u)^n` (n ≥ 2) with `1 - cos(u)^2`, or the reverse.
pub(crate) fn trig_rewrite(e: &Expr, from: Func, to: Func) -> Expr {
    e.map(&mut |n| {
        if let Node::Pow(b, x) = n.node() {
            if let (Node::Fun(f, u), Some(k)) = (b.node(), x.as_integer_small()) {
                if *f == from && k >= 2 {
                    let other = Expr::fun(to, u.clone()).powi(2);
                    return Expr::pow(b.clone(), Expr::int(k as i128 - 2)) * (Expr::one() - other);
                }
            }
        }
        n.clone()
    })
}

/// Whether `e` holds `sin`, `cos` or `tan`.
pub(crate) fn has_trig(e: &Expr) -> bool {
    matches!(e.node(), Node::Fun(Func::Sin | Func::Cos | Func::Tan, _)) || e.args().iter().any(has_trig)
}

/// The size above which `simplify` tries no expansions (each can multiply the size).
const SIMPLIFY_BUDGET: usize = 400;

pub(crate) fn tan_to_sincos(e: &Expr) -> Expr {
    e.map(&mut |n| match n.node() {
        Node::Fun(Func::Tan, u) => Expr::fun(Func::Sin, u.clone()) / Expr::fun(Func::Cos, u.clone()),
        _ => n.clone(),
    })
}

/// Search for a simpler equivalent form: tries the rational normal form, expansion,
/// factorization and Pythagorean trig identities, and returns the least complex result.
/// `f(e)` with functions of constants (`sin(2)`) standing in as symbols, so that `cancel`
/// treats them as variables.
fn frozen(e: &Expr, f: &dyn Fn(&Expr) -> Expr) -> Expr {
    let mut table: Vec<(Expr, Expr)> = Vec::new();
    let g = e.map(&mut |n: &Expr| {
        if matches!(n.node(), Node::Fun(..)) && n.is_constant() {
            if let Some((_, s)) = table.iter().find(|(k, _)| k == n) {
                return s.clone();
            }
            let s = Expr::sym(&format!("\u{1}f{}", table.len()));
            table.push((n.clone(), s.clone()));
            return s;
        }
        n.clone()
    });
    if table.is_empty() {
        return f(e);
    }
    let r = f(&g);
    table.iter().fold(r, |acc, (k, s)| subs(&acc, s, k))
}

/// `c·sin(u)²·r + c·cos(u)²·r → c·r` in every sum (bottom-up).
fn pythagoras(e: &Expr) -> Expr {
    e.map(&mut |n: &Expr| {
        let Node::Add(v) = n.node() else { return n.clone() };
        let mut terms: Vec<Expr> = v.to_vec();
        let mut changed = false;
        let mut i = 0;
        while i < terms.len() {
            let t = terms[i].clone();
            let sq = t.factors().into_iter().find(|f| {
                matches!(f.node(), Node::Pow(b, k) if *k == Expr::int(2) && matches!(b.node(), Node::Fun(Func::Sin, _)))
            });
            if let Some(sq) = sq {
                let Node::Pow(b, _) = sq.node() else { unreachable!() };
                let Node::Fun(_, u) = b.node() else { unreachable!() };
                let rest = &t / &sq;
                let partner = &rest * &Expr::fun(Func::Cos, u.clone()).powi(2);
                if let Some(j) = terms.iter().position(|s| *s == partner) {
                    terms[i] = rest;
                    terms.remove(j);
                    changed = true;
                    continue;
                }
            }
            i += 1;
        }
        if changed {
            Expr::add(terms)
        } else {
            n.clone()
        }
    })
}

pub fn simplify(e: &Expr) -> Expr {
    if let Node::Eq(a, b) = e.node() {
        return Expr::equation(simplify(a), simplify(b));
    }
    if let Node::Rel(o, a, b) = e.node() {
        return Expr::relation(*o, simplify(a), simplify(b));
    }
    let e = crate::assume::apply(e);
    let e = map_fun_args(&e, &simplify);
    let e = pythagoras(&e);
    let c = cancel(&e);
    // a sum of fractions is shown combined (1/x + 1/y → (x + y)/(x*y)) unless something is simpler
    let sum_of_fractions = matches!(e.node(), Node::Add(_))
        && e.terms().iter().any(|t| {
            t.factors().iter().any(|f| matches!(f.node(), Node::Pow(b, x) if x.is_negative_term() && !b.is_constant()))
        });
    let mut cands = vec![c.clone()];
    if !sum_of_fractions {
        cands.push(e.clone());
    }
    // a node budget: expansions of large expressions are skipped, and a candidate that
    // grew far beyond the input is dropped before the next (costlier) step
    let size = complexity(&e);
    let small = size <= SIMPLIFY_BUDGET;
    let within = |x: &Expr| complexity(x) <= 4 * size + 100;
    let mut trig = Vec::new();
    if small && has_trig(&e) {
        // tan → sin/cos over one denominator, then sin² + cos² = 1, term by term
        let t = Expr::add(e.terms().iter().map(|t| frozen(&pythagoras(&frozen(&tan_to_sincos(t), &cancel)), &cancel)).collect());
        if within(&t) {
            cands.push(t);
        }
        let t = expand(&tan_to_sincos(&e));
        if within(&t) {
            for (a, b) in [(Func::Sin, Func::Cos), (Func::Cos, Func::Sin)] {
                let r = expand(&trig_rewrite(&t, a, b));
                if within(&r) {
                    trig.push(cancel(&r));
                }
            }
        }
    }
    let base: Vec<Expr> = cands.clone();
    for x in &base {
        if complexity(x) <= SIMPLIFY_BUDGET {
            cands.push(crate::poly::factor(x));
        }
    }
    if !sum_of_fractions && small {
        cands.push(expand_poly(&e));
    }
    let mut best = cands[0].clone();
    for x in cands.into_iter().skip(1) {
        if complexity(&x) < complexity(&best) {
            best = x;
        }
    }
    // trig rewrites (which expand sin(2x) and the like) must win clearly
    let factored: Vec<Expr> = trig.iter().filter(|x| complexity(x) <= SIMPLIFY_BUDGET / 3).map(crate::poly::factor).collect();
    for x in trig.iter().chain(factored.iter()) {
        if complexity(x) + 1 < complexity(&best) {
            best = x.clone();
        }
    }
    crate::assume::apply(&best)
}

/// Whether an expression is identically zero (as far as [`simplify`] can tell).
pub fn is_zero(e: &Expr) -> bool {
    e.is_zero() || cancel(e).is_zero() || simplify(e).is_zero()
}

// ------------------------------------------------------------------ collect, coefficients

/// Group terms by their dependence on `x`: `a·x + b·x + c → (a + b)·x + c`.
pub fn collect(e: &Expr, x: &Expr) -> Expr {
    let ex = expand_poly(e);
    let mut keys: Vec<Expr> = Vec::new();
    let mut groups: Vec<Vec<Expr>> = Vec::new();
    for t in ex.terms() {
        let (mut ind, mut dep) = (vec![], vec![]);
        for f in t.factors() {
            if f.free_of(x) {
                ind.push(f)
            } else {
                dep.push(f)
            }
        }
        let key = Expr::mul(dep);
        let c = Expr::mul(ind);
        match keys.iter().position(|k| *k == key) {
            Some(i) => groups[i].push(c),
            None => {
                keys.push(key);
                groups.push(vec![c]);
            }
        }
    }
    let terms = keys.iter().zip(groups).map(|(k, g)| Expr::mul_raw(vec![Expr::add(g), k.clone()])).collect();
    Expr::add(terms)
}

/// Coefficients of a polynomial in `x`, lowest power first; `None` if `e` is not a
/// polynomial in `x`.
pub fn coeffs(e: &Expr, x: &Expr) -> Option<Vec<Expr>> {
    let ex = expand_poly(e);
    let mut out: Vec<Vec<Expr>> = Vec::new();
    for t in ex.terms() {
        let (mut ind, mut k) = (vec![], 0usize);
        for f in t.factors() {
            if f.free_of(x) {
                ind.push(f);
            } else if f == *x {
                k += 1;
            } else if let Node::Pow(b, p) = f.node() {
                let n = p.as_integer_small().filter(|&n| n >= 0)?;
                if b != x {
                    return None;
                }
                k += n as usize;
            } else {
                return None;
            }
        }
        if out.len() <= k {
            out.resize(k + 1, vec![]);
        }
        out[k].push(Expr::mul(ind));
    }
    if out.is_empty() {
        return Some(vec![Expr::zero()]);
    }
    Some(out.into_iter().map(Expr::add).collect())
}

/// Degree of `e` as a polynomial in `x`.
pub fn degree(e: &Expr, x: &Expr) -> Option<usize> {
    coeffs(e, x).map(|c| c.len() - 1)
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
    fn expanding() {
        let e = expand(&(x() + Expr::one()).powi(3));
        assert_eq!(e.to_string(), "x^3 + 3*x^2 + 3*x + 1");
        let e = expand(&((x() + y()) * (x() - y())));
        assert_eq!(e, x().powi(2) - y().powi(2));
        let s = expand(&Expr::fun(Func::Sin, x() + y()));
        assert_eq!(s.to_string(), "sin(x)*cos(y) + sin(y)*cos(x)");
    }

    #[test]
    fn cancelling() {
        let e = (x().powi(2) - Expr::one()) / (x() - Expr::one());
        assert_eq!(cancel(&e), x() + Expr::one());
        let e = Expr::one() / x() + Expr::one() / y();
        assert_eq!(cancel(&e).to_string(), "(x + y)/(x*y)");
        let e = (x().powi(2) - y().powi(2)) / (x() + y());
        assert_eq!(cancel(&e), x() - y());
        let e = x() / (Expr::int(2) * x() + Expr::int(4));
        assert_eq!(cancel(&e).to_string(), "x/(2*(x + 2))");
    }

    #[test]
    fn simplifying() {
        let s = Expr::fun(Func::Sin, x()).powi(2) + Expr::fun(Func::Cos, x()).powi(2);
        assert_eq!(simplify(&s), Expr::one());
        let e = x().powi(2) + Expr::int(2) * x() + Expr::one();
        assert_eq!(simplify(&e), (x() + Expr::one()).powi(2));
        let e = (x() + Expr::one()) * (x() - Expr::one()) - x().powi(2);
        assert_eq!(simplify(&e), Expr::int(-1));
        assert!(is_zero(&(Expr::fun(Func::Tan, x()) * Expr::fun(Func::Cos, x()) - Expr::fun(Func::Sin, x()))));
    }

    #[test]
    fn collecting() {
        let a = Expr::sym("a");
        let e = &a * x() + Expr::int(2) * x() + &a * x().powi(2);
        assert_eq!(collect(&e, &x()).to_string(), "a*x^2 + x*(a + 2)");
        let c = coeffs(&(x().powi(2) * Expr::int(3) - Expr::one()), &x()).unwrap();
        assert_eq!(c, vec![Expr::int(-1), Expr::zero(), Expr::int(3)]);
        assert!(coeffs(&(Expr::one() / x()), &x()).is_none());
        assert_eq!(subs(&(x().powi(2) + y()), &x(), &Expr::int(3)), y() + Expr::int(9));
    }
}
