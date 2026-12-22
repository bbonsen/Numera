//! Multivariate polynomials over ℚ in a recursive dense representation, with exact
//! division and GCD (primitive polynomial remainder sequences). Used to cancel rational
//! functions and to find common and repeated factors.
//!
//! A polynomial in variables `v0 < v1 < …` is either a number or `V(l, cs)`: a polynomial
//! in `v_l` whose coefficients `cs` (lowest power first) only use variables after `v_l`.

use crate::expr::{Expr, Node};
use crate::num::Num;

#[derive(Clone, Debug, PartialEq)]
pub enum P {
    C(Num),
    V(usize, Vec<P>),
}

const TOP: usize = usize::MAX;

thread_local! {
    static DEADLINE: std::cell::Cell<Option<std::time::Instant>> = const { std::cell::Cell::new(None) };
    static TIMED_OUT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// A wall-clock limit for GCDs on this thread (`None` for none). Past it a GCD returns a
/// common divisor that may not be the greatest (the GCD of the contents), so `cancel` still
/// gives an equal but less reduced fraction; [`timed_out`] reports that it happened.
/// Returns the previous limit.
pub fn set_deadline(d: Option<std::time::Instant>) -> Option<std::time::Instant> {
    TIMED_OUT.with(|c| c.set(false));
    DEADLINE.with(|c| c.replace(d))
}
/// The current limit.
pub fn deadline() -> Option<std::time::Instant> {
    DEADLINE.with(|c| c.get())
}
/// Whether a GCD stopped early since the last [`set_deadline`].
pub fn timed_out() -> bool {
    TIMED_OUT.with(|c| c.get())
}
/// Whether the limit set by [`set_deadline`] has passed (and records that it has).
pub fn over() -> bool {
    let late = DEADLINE.with(|c| c.get()).is_some_and(|d| std::time::Instant::now() > d);
    if late {
        TIMED_OUT.with(|c| c.set(true));
    }
    late
}

impl P {
    pub fn zero() -> P {
        P::C(Num::ZERO)
    }
    pub fn one() -> P {
        P::C(Num::ONE)
    }
    pub fn is_zero(&self) -> bool {
        matches!(self, P::C(n) if n.is_zero())
    }
    pub fn is_one(&self) -> bool {
        matches!(self, P::C(n) if n.is_one())
    }
    pub fn level(&self) -> usize {
        match self {
            P::C(_) => TOP,
            P::V(l, _) => *l,
        }
    }
    fn norm(l: usize, mut cs: Vec<P>) -> P {
        while cs.last().is_some_and(|c| c.is_zero()) {
            cs.pop();
        }
        match cs.len() {
            0 => P::zero(),
            1 => cs.pop().unwrap(),
            _ => P::V(l, cs),
        }
    }
    /// `v_l^k`.
    pub fn var_pow(l: usize, k: usize) -> P {
        if k == 0 {
            return P::one();
        }
        let mut cs = vec![P::zero(); k];
        cs.push(P::one());
        P::V(l, cs)
    }
    /// Coefficients as a polynomial in `v_l` (requires `self.level() >= l`).
    pub fn coeffs_at(&self, l: usize) -> Vec<P> {
        match self {
            P::V(m, cs) if *m == l => cs.clone(),
            _ => vec![self.clone()],
        }
    }
    pub fn deg_at(&self, l: usize) -> usize {
        match self {
            P::V(m, cs) if *m == l => cs.len() - 1,
            _ => 0,
        }
    }
    fn lc_at(&self, l: usize) -> P {
        match self {
            P::V(m, cs) if *m == l => cs.last().unwrap().clone(),
            _ => self.clone(),
        }
    }
    /// Leading number, following leading coefficients down.
    pub fn lc_num(&self) -> Num {
        match self {
            P::C(n) => n.clone(),
            P::V(_, cs) => cs.last().unwrap().lc_num(),
        }
    }
    pub fn is_exact(&self) -> bool {
        match self {
            P::C(n) => n.is_exact(),
            P::V(_, cs) => cs.iter().all(|c| c.is_exact()),
        }
    }

    pub fn neg(&self) -> P {
        self.scale(Num::MINUS_ONE)
    }
    pub fn scale(&self, k: Num) -> P {
        if k.is_zero() {
            return P::zero();
        }
        match self {
            P::C(n) => P::C(n.mul(k)),
            P::V(l, cs) => P::V(*l, cs.iter().map(|c| c.scale(k.clone())).collect()),
        }
    }
    pub fn add(&self, o: &P) -> P {
        match (self, o) {
            (P::C(a), P::C(b)) => P::C(a.add(b.clone())),
            _ => {
                let (la, lb) = (self.level(), o.level());
                let l = la.min(lb);
                let a = self.coeffs_at(l);
                let b = o.coeffs_at(l);
                let n = a.len().max(b.len());
                let cs = (0..n)
                    .map(|i| match (a.get(i), b.get(i)) {
                        (Some(x), Some(y)) => x.add(y),
                        (Some(x), None) | (None, Some(x)) => x.clone(),
                        _ => P::zero(),
                    })
                    .collect();
                P::norm(l, cs)
            }
        }
    }
    pub fn sub(&self, o: &P) -> P {
        self.add(&o.neg())
    }
    pub fn mul(&self, o: &P) -> P {
        if self.is_zero() || o.is_zero() {
            return P::zero();
        }
        match (self, o) {
            (P::C(a), _) => o.scale(a.clone()),
            (_, P::C(b)) => self.scale(b.clone()),
            _ => {
                let l = self.level().min(o.level());
                let a = self.coeffs_at(l);
                let b = o.coeffs_at(l);
                let mut cs = vec![P::zero(); a.len() + b.len() - 1];
                for (i, x) in a.iter().enumerate() {
                    for (j, y) in b.iter().enumerate() {
                        cs[i + j] = cs[i + j].add(&x.mul(y));
                    }
                }
                P::norm(l, cs)
            }
        }
    }
    /// Derivative with respect to `v_l`.
    pub fn deriv(&self, l: usize) -> P {
        match self {
            P::C(_) => P::zero(),
            P::V(m, cs) if *m == l => P::norm(l, cs.iter().enumerate().skip(1).map(|(i, c)| c.scale(Num::int(i as i128))).collect()),
            P::V(m, cs) if *m < l => P::norm(*m, cs.iter().map(|c| c.deriv(l)).collect()),
            P::V(..) => P::zero(),
        }
    }

    /// `self / o` when the division is exact.
    pub fn div_exact(&self, o: &P) -> Option<P> {
        if o.is_zero() {
            return None;
        }
        if let P::C(c) = o {
            return Some(self.scale(c.recip()));
        }
        if self.is_zero() {
            return Some(P::zero());
        }
        let (la, lb) = (self.level(), o.level());
        if la == TOP || la > lb {
            return None;
        }
        if la < lb {
            let cs = self.coeffs_at(la).iter().map(|c| c.div_exact(o)).collect::<Option<Vec<_>>>()?;
            return Some(P::norm(la, cs));
        }
        let l = la;
        let db = o.deg_at(l);
        let lcb = o.lc_at(l);
        let mut r = self.clone();
        let mut q = P::zero();
        let mut guard = 0;
        while !r.is_zero() {
            guard += 1;
            if guard > 10_000 || r.level() != l || r.deg_at(l) < db {
                return None;
            }
            let k = r.deg_at(l) - db;
            let t = r.lc_at(l).div_exact(&lcb)?.mul(&P::var_pow(l, k));
            q = q.add(&t);
            r = r.sub(&t.mul(o));
        }
        Some(q)
    }

    /// A pseudo-remainder of `self` by `o` in `v_l` (a nonzero multiple of the remainder).
    fn prem(&self, o: &P, l: usize) -> P {
        let db = o.deg_at(l);
        let lcb = o.lc_at(l);
        let mut r = self.clone();
        let mut guard = 0;
        while !r.is_zero() && r.level() <= l && r.deg_at(l) >= db && guard < 10_000 && !(guard % 8 == 7 && over()) {
            guard += 1;
            if r.level() < l {
                // r is a polynomial in an earlier variable, i.e. a constant in v_l: o divides
                // it only through its content, so the remainder is r itself
                break;
            }
            let k = r.deg_at(l) - db;
            r = r.mul(&lcb).sub(&r.lc_at(l).mul(&P::var_pow(l, k)).mul(o));
        }
        if r.level() > l || r.level() == TOP {
            // free of v_l: a "constant" remainder, unless o is free of v_l as well
            if db == 0 {
                return P::zero();
            }
        }
        r
    }

    /// GCD of the coefficients at the top level (for a number: its absolute value).
    pub fn content(&self) -> P {
        match self {
            P::C(n) => P::C(n.abs()),
            P::V(_, cs) => {
                let mut g = P::zero();
                for c in cs {
                    g = gcd(&g, c);
                    if g.is_one() {
                        break;
                    }
                }
                g
            }
        }
    }
    /// GCD of all the numbers in the polynomial, with the sign of the leading number.
    pub fn num_content(&self) -> Num {
        fn walk(p: &P, g: Num) -> Num {
            match p {
                P::C(n) => rat_gcd(g, n.clone()),
                P::V(_, cs) => cs.iter().fold(g, |g, c| walk(c, g)),
            }
        }
        let g = walk(self, Num::ZERO);
        if g.is_zero() {
            return Num::ONE;
        }
        if self.lc_num().is_negative() {
            g.neg()
        } else {
            g
        }
    }
    pub fn primitive(&self) -> P {
        let c = self.content();
        if c.is_zero() {
            return P::zero();
        }
        self.div_exact(&c).unwrap_or_else(|| self.clone())
    }
}

/// GCD of rationals: gcd of numerators over lcm of denominators (always ≥ 0).
pub fn rat_gcd(a: Num, b: Num) -> Num {
    if a.is_zero() {
        return b.abs();
    }
    if b.is_zero() {
        return a.abs();
    }
    if !a.is_exact() || !b.is_exact() {
        return Num::ONE;
    }
    a.gcd(b)
}

/// Greatest common divisor, normalised to a positive leading number.
pub fn gcd(a: &P, b: &P) -> P {
    let g = gcd_raw(a, b);
    if g.lc_num().is_negative() {
        g.neg()
    } else {
        g
    }
}

fn gcd_raw(a: &P, b: &P) -> P {
    if a.is_zero() {
        return b.clone();
    }
    if b.is_zero() {
        return a.clone();
    }
    if !a.is_exact() || !b.is_exact() {
        return P::one();
    }
    if let (P::C(x), P::C(y)) = (a, b) {
        return P::C(rat_gcd(x.clone(), y.clone()));
    }
    let (la, lb) = (a.level(), b.level());
    if la != lb {
        // the earlier variable occurs in only one of them: gcd with each of its coefficients
        let (hi, lo) = if la < lb { (a, b) } else { (b, a) };
        let mut g = lo.clone();
        for c in hi.coeffs_at(hi.level()) {
            g = gcd_raw(&g, &c);
            if matches!(g, P::C(_)) {
                return content_gcd_num(hi, lo);
            }
        }
        return g;
    }
    let l = la;
    let (ca, cb) = (a.content(), b.content());
    let g0 = gcd_raw(&ca, &cb);
    let mut p = a.div_exact(&ca).unwrap_or_else(|| a.clone());
    let mut q = b.div_exact(&cb).unwrap_or_else(|| b.clone());
    if p.deg_at(l) < q.deg_at(l) {
        std::mem::swap(&mut p, &mut q);
    }
    let mut guard = 0;
    loop {
        guard += 1;
        if guard > 200 || over() {
            return g0;
        }
        let r = p.prem(&q, l);
        if timed_out() {
            // past the deadline: the contents' GCD still divides both
            return g0;
        }
        if r.is_zero() {
            break;
        }
        if r.level() != l {
            // remainder free of v_l: the primitive parts are coprime
            return g0;
        }
        p = q;
        q = r.primitive();
    }
    g0.mul(&q.primitive())
}

/// GCD when one side reduced to a number: the rational gcd of their number contents.
fn content_gcd_num(a: &P, b: &P) -> P {
    P::C(rat_gcd(a.num_content(), b.num_content()))
}

// ------------------------------------------------------------------ conversion

/// The "variables" of an expanded polynomial: symbols and opaque sub-expressions such as
/// `sin(x)` or `sqrt(2)`. `None` if a term has a negative or non-integer power of a sum.
pub fn kernels(e: &Expr, out: &mut Vec<Expr>) -> Option<()> {
    for t in e.terms() {
        for f in t.factors() {
            let k = match f.node() {
                Node::Num(_) => continue,
                Node::Pow(b, x) if x.as_num().is_some_and(|n| n.is_integer() && !n.is_negative()) => b.clone(),
                Node::Pow(_, x) if x.as_num().is_some_and(|n| n.is_integer() && n.is_negative()) => return None,
                Node::Add(_) => return None,
                _ => f.clone(),
            };
            if matches!(k.node(), Node::Add(_)) {
                return None;
            }
            if !out.contains(&k) {
                out.push(k);
            }
        }
    }
    Some(())
}

/// Convert an expanded polynomial in `vars` to a [`P`].
pub fn from_expr(e: &Expr, vars: &[Expr]) -> Option<P> {
    let mut acc = P::zero();
    for t in e.terms() {
        let mut m = P::one();
        for f in t.factors() {
            if let Some(n) = f.as_num() {
                m = m.scale(n);
                continue;
            }
            let (b, k) = match f.node() {
                Node::Pow(b, x) if x.as_num().is_some_and(|n| n.is_integer() && !n.is_negative()) && vars.contains(b) => {
                    (b.clone(), x.as_num().unwrap().as_integer()? as usize)
                }
                _ => (f.clone(), 1),
            };
            let l = vars.iter().position(|v| *v == b)?;
            m = m.mul(&P::var_pow(l, k));
        }
        acc = acc.add(&m);
    }
    Some(acc)
}

pub fn to_expr(p: &P, vars: &[Expr]) -> Expr {
    match p {
        P::C(n) => Expr::num(n.clone()),
        P::V(l, cs) => Expr::add(
            cs.iter()
                .enumerate()
                .filter(|(_, c)| !c.is_zero())
                .map(|(i, c)| Expr::mul(vec![to_expr(c, vars), vars[*l].powi(i as i128)]))
                .collect(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::algebra::expand;

    #[test]
    fn gcd_multivariate() {
        let (x, y) = (Expr::sym("x"), Expr::sym("y"));
        let a = expand(&((&x + &y) * (&x - &y)));
        let b = expand(&((&x + &y) * (&x + &y)));
        let vars = vec![x.clone(), y.clone()];
        let pa = from_expr(&a, &vars).unwrap();
        let pb = from_expr(&b, &vars).unwrap();
        let g = gcd(&pa, &pb);
        assert_eq!(to_expr(&g, &vars), &x + &y);
        let q = pa.div_exact(&g).unwrap();
        assert_eq!(to_expr(&q, &vars), &x - &y);
    }

    #[test]
    fn gcd_univariate() {
        let x = Expr::sym("x");
        let vars = vec![x.clone()];
        let a = from_expr(&expand(&(x.powi(2) - Expr::one())), &vars).unwrap();
        let b = from_expr(&expand(&(x.powi(2) + Expr::int(2) * &x + Expr::one())), &vars).unwrap();
        assert_eq!(to_expr(&gcd(&a, &b), &vars), &x + Expr::one());
        let c = from_expr(&(Expr::int(2) * &x + Expr::int(4)), &vars).unwrap();
        assert_eq!(c.num_content(), Num::int(2));
    }
}
