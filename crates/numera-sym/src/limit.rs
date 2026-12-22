//! Limits, by asymptotic series.
//!
//! A limit at `x → a` is turned into a limit at `t → 0+` (`x = a ± t`, or `x = ±1/t` at
//! infinity). The expression is then expanded into a truncated generalised (Puiseux)
//! series `exp(Φ(t)) · Σ c_k t^(e_k)` with rational exponents, where `Φ` holds the
//! singular part of exponentials (`exp(1/t)`) and coefficients may contain `log(t)` as a
//! symbol (`t·log t → 0`). The leading term decides the limit. This covers what
//! L'Hôpital's rule does (`sin(x)/x`, `(1 + 1/x)^x`, `x^n·e^-x`) and more; L'Hôpital
//! itself is the fallback for quotients the series code cannot expand. Bounded
//! oscillation (`sin(x)` at infinity) is tracked so that `sin(x)/x → 0` while
//! `sin(1/x)` at 0 has no limit (`NaN`).

use crate::algebra::{cancel, expand, is_zero, numden, simplify, subs};
use crate::calculus::diff;
use crate::expr::{Const, Expr, Func, Node};
use crate::num::Num;

/// The direction of a limit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    Both,
    Left,
    Right,
}

#[derive(Debug)]
enum Fail {
    /// The truncation was too short to see the leading term: retry with more terms.
    Prec,
    Unknown(String),
}

type R<T> = Result<T, Fail>;

fn unknown<T>(s: impl Into<String>) -> R<T> {
    Err(Fail::Unknown(s.into()))
}

/// A truncated series `exp(Σ phi) · Σ terms + O(t^order)`; `order == None` means exact.
#[derive(Clone, Debug)]
struct Ser {
    /// (exponent, coefficient), exponents increasing, coefficients nonzero.
    terms: Vec<(Num, Expr)>,
    order: Option<Num>,
    /// The singular part of an exponential factor: terms with negative exponents.
    phi: Vec<(Num, Expr)>,
}

/// Asymptotic behaviour: a series, or an oscillation without limit whose size is bounded
/// by a magnitude series (`sin(1/t)` has magnitude 1, `t·sin(1/t)` magnitude `t` and so
/// tends to 0, `e^(1/t)·cos(1/t)` is unbounded).
#[derive(Clone, Debug)]
enum Asy {
    S(Ser),
    Osc(Ser),
}

struct Ctx {
    t: Expr,
    /// The symbol standing for `log(t)` (tends to -∞).
    logt: Expr,
    /// Relative precision: how far beyond the leading exponent terms are kept.
    rel: Num,
    depth: usize,
}

fn coef_zero(c: &Expr) -> bool {
    if c.is_zero() {
        return true;
    }
    if c.is_constant() {
        if let Ok(z) = crate::eval::eval_const(c) {
            if z.re.abs() + z.im.abs() > 1e-9 {
                return false;
            }
            if z.re.abs() + z.im.abs() < 1e-14 {
                return true;
            }
        }
    }
    let e = cancel(&expand(c));
    e.is_zero() || is_zero(&e)
}

fn min_order(a: Option<Num>, b: Option<Num>) -> Option<Num> {
    match (a, b) {
        (None, x) | (x, None) => x,
        (Some(x), Some(y)) => Some(if x.cmp_value(&y).is_lt() { x } else { y }),
    }
}

fn lt(a: Num, b: Num) -> bool {
    a.cmp_value(b).is_lt()
}

/// Merge (exponent, coefficient) lists, summing equal exponents and dropping zeros and
/// terms at or beyond `order`.
fn merge(mut v: Vec<(Num, Expr)>, order: Option<Num>) -> Vec<(Num, Expr)> {
    v.sort_by(|a, b| a.0.cmp_value(b.0.clone()));
    let mut out: Vec<(Num, Expr)> = Vec::new();
    for (e, c) in v {
        if order.clone().is_some_and(|o| !lt(e.clone(), o)) {
            continue;
        }
        if let Some(last) = out.last_mut() {
            if last.0.cmp_value(&e).is_eq() {
                last.1 = &last.1 + &c;
                continue;
            }
        }
        out.push((e, c));
    }
    out.retain(|(_, c)| !coef_zero(c));
    out
}

impl Ser {
    fn exact(terms: Vec<(Num, Expr)>) -> Ser {
        Ser { terms: merge(terms, None), order: None, phi: vec![] }
    }
    fn constant(c: Expr) -> Ser {
        Ser::exact(vec![(Num::ZERO, c)])
    }
    fn is_exact_zero(&self) -> bool {
        self.terms.is_empty() && self.order.is_none()
    }
    fn lead(&self) -> R<(Num, Expr)> {
        match self.terms.first() {
            Some((e, c)) => Ok((e.clone(), c.clone())),
            None if self.order.is_none() => unknown("division by zero"),
            None => Err(Fail::Prec),
        }
    }
    fn scale(&self, k: &Expr) -> Ser {
        if k.is_zero() {
            return Ser::exact(vec![]);
        }
        Ser { terms: self.terms.iter().map(|(e, c)| (e.clone(), c * k)).collect(), order: self.order.clone(), phi: self.phi.clone() }
    }
    fn shift(&self, a: Num) -> Ser {
        Ser {
            terms: self.terms.iter().map(|(e, c)| (e.add(&a), c.clone())).collect(),
            order: self.order.clone().map(|o| o.add(a)),
            phi: self.phi.clone(),
        }
    }
}

fn phi_equal(a: &[(Num, Expr)], b: &[(Num, Expr)]) -> bool {
    let mut d: Vec<(Num, Expr)> = a.to_vec();
    d.extend(b.iter().map(|(e, c)| (e.clone(), c.neg())));
    merge(d, None).is_empty()
}

impl Ctx {
    fn add(&self, a: &Ser, b: &Ser) -> R<Ser> {
        if a.is_exact_zero() {
            return Ok(b.clone());
        }
        if b.is_exact_zero() {
            return Ok(a.clone());
        }
        if !phi_equal(&a.phi, &b.phi) {
            // the larger exponential scale wins
            let mut d: Vec<(Num, Expr)> = a.phi.clone();
            d.extend(b.phi.iter().map(|(e, c)| (e.clone(), c.neg())));
            let d = merge(d, None);
            let (_, c) = d[0].clone();
            return match self.sign(&c)? {
                1 => Ok(a.clone()),
                _ => Ok(b.clone()),
            };
        }
        let order = min_order(a.order.clone(), b.order.clone());
        let mut v = a.terms.clone();
        v.extend(b.terms.iter().cloned());
        Ok(Ser { terms: merge(v, order.clone()), order, phi: a.phi.clone() })
    }

    fn mul(&self, a: &Ser, b: &Ser) -> R<Ser> {
        if a.is_exact_zero() || b.is_exact_zero() {
            return Ok(Ser::exact(vec![]));
        }
        let lead_exp = |s: &Ser| -> Option<Num> { s.terms.first().map(|t| t.0.clone()) };
        let order = match (a.order.clone(), b.order.clone()) {
            (None, None) => None,
            _ => {
                let la = lead_exp(a);
                let lb = lead_exp(b);
                let oa = a.order.clone().map(|o| o.add(lb.unwrap_or(b.order.clone().unwrap_or(Num::ZERO))));
                let ob = b.order.clone().map(|o| o.add(la.unwrap_or(a.order.clone().unwrap_or(Num::ZERO))));
                min_order(oa, ob)
            }
        };
        let mut v = Vec::new();
        for (ea, ca) in &a.terms {
            for (eb, cb) in &b.terms {
                let e = ea.add(eb.clone());
                if order.clone().is_some_and(|o| !lt(e.clone(), o)) {
                    continue;
                }
                v.push((e, ca * cb));
            }
        }
        let mut phi = a.phi.clone();
        phi.extend(b.phi.iter().cloned());
        Ok(Ser { terms: merge(v, order.clone()), order, phi: merge(phi, None) })
    }

    /// `a = c·t^α·(1 + u)`: returns (α, c, u).
    fn normalise(&self, a: &Ser) -> R<(Num, Expr, Ser)> {
        let (al, c) = a.lead()?;
        let inv_c = c.recip();
        let terms = a.terms[1..].iter().map(|(e, k)| (e.sub(&al), k * &inv_c)).collect();
        let order = a.order.clone().map(|o| o.sub(&al));
        Ok((al, c, Ser { terms, order, phi: vec![] }))
    }

    /// Truncate `u` (all exponents > 0) so that `u^k` sums stay within the precision.
    fn cap(&self, u: &Ser) -> Option<Num> {
        Some(match &u.order {
            Some(o) => min_order(Some(o.clone()), Some(self.rel.clone())).unwrap(),
            None => self.rel.clone(),
        })
    }

    /// `Σ_k coef(k)·u^k` for `u → 0`, to relative order `self.rel`.
    fn power_series(&self, u: &Ser, coef: &dyn Fn(usize) -> Expr) -> R<Ser> {
        let cap = self.cap(u);
        let mut acc = Ser::constant(coef(0));
        if u.terms.is_empty() {
            return Ok(Ser { order: u.order.clone().map(|o| min_order(Some(o), cap).unwrap()), ..acc });
        }
        let beta = &u.terms[0].0;
        let kmax = (cap.clone().unwrap().to_f64() / beta.to_f64()).ceil() as usize;
        let mut uk = Ser::constant(Expr::one());
        for k in 1..=kmax.max(1) {
            uk = self.mul(&uk, u)?;
            uk.terms.retain(|(e, _)| cap.clone().is_none_or(|c| lt(e.clone(), c)));
            uk.order = min_order(uk.order, cap.clone());
            let ck = coef(k);
            if !ck.is_zero() {
                acc = self.add(&acc, &uk.scale(&ck))?;
            }
        }
        let trunc = Num::int(kmax as i128 + 1).mul(beta);
        acc.order = min_order(min_order(acc.order, Some(trunc)), cap);
        acc.terms.retain(|(e, _)| acc.order.clone().is_none_or(|o| lt(e.clone(), o)));
        Ok(acc)
    }

    /// `a^n` for a number or a constant exponent.
    fn pow(&self, a: &Ser, n: &Expr) -> R<Ser> {
        if let Some(k) = n.as_num().and_then(|k| k.as_integer()) {
            if (0..=8).contains(&k) && a.order.is_none() {
                let mut acc = Ser::constant(Expr::one());
                for _ in 0..k {
                    acc = self.mul(&acc, a)?;
                }
                return Ok(acc);
            }
        }
        if a.is_exact_zero() {
            return match n.as_num() {
                Some(k) if !k.is_negative() => Ok(Ser::exact(vec![])),
                _ => unknown("division by zero"),
            };
        }
        let (al, c, u) = self.normalise(a)?;
        let alpha_n = match n.as_num() {
            Some(k) => al.mul(k),
            None if al.is_zero() => Num::ZERO,
            None => return unknown("a power with a symbolic exponent"),
        };
        // (1 + u)^n = Σ C(n, k) u^k
        let nn = n.clone();
        let bin = move |k: usize| -> Expr {
            let mut c = Expr::one();
            for j in 0..k {
                c = c * (&nn - &Expr::int(j as i128)) / Expr::int(j as i128 + 1);
            }
            c
        };
        let s = if u.terms.is_empty() && u.order.is_none() { Ser::constant(Expr::one()) } else { self.power_series(&u, &bin)? };
        let mut r = s.shift(alpha_n).scale(&Expr::pow(c, n.clone()));
        r.phi = a.phi.iter().map(|(e, k)| (e.clone(), k * n)).collect();
        Ok(r)
    }

    fn exp(&self, a: &Ser) -> R<Ser> {
        if !a.phi.is_empty() {
            return unknown("nested exponentials");
        }
        let mut sing = Vec::new();
        let mut c0 = Expr::zero();
        let mut rest = Vec::new();
        for (e, c) in &a.terms {
            if e.is_negative() {
                if c.contains(&self.logt) {
                    return unknown("an exponential of a logarithmic singularity");
                }
                sing.push((e.clone(), c.clone()));
            } else if e.is_zero() {
                c0 = c.clone();
            } else {
                rest.push((e.clone(), c.clone()));
            }
        }
        // exp(p + q·log t) = e^p · t^q
        let mut tpow = Num::ZERO;
        if c0.contains(&self.logt) {
            // terms q·log t become t^q; terms that stay bounded as log t → −∞ (1/log t)
            // remain in the coefficient
            let mut keep = Vec::new();
            for term in expand(&c0).terms() {
                if term.free_of(&self.logt) {
                    keep.push(term);
                    continue;
                }
                let q = cancel(&(term.clone() / self.logt.clone()));
                if let Some(n) = q.as_num() {
                    tpow = tpow.add(n);
                    continue;
                }
                let bounded = term.factors().iter().all(|f| match f.node() {
                    Node::Pow(b, k) if *b == self.logt => k.as_num().is_some_and(|k| k.is_negative()),
                    _ => f.free_of(&self.logt),
                });
                if !bounded {
                    return unknown("an exponential of a logarithm");
                }
                keep.push(term);
            }
            c0 = Expr::add(keep);
        }
        if a.order.clone().is_some_and(|o| !o.is_positive()) {
            return Err(Fail::Prec);
        }
        let u = Ser { terms: rest, order: a.order.clone(), phi: vec![] };
        let fact = std::cell::RefCell::new(Num::ONE);
        let s = self.power_series(&u, &|k| {
            if k > 0 {
                let f = fact.borrow().mul(Num::int(k as i128));
                *fact.borrow_mut() = f;
            }
            Expr::num(fact.borrow().recip())
        })?;
        let mut r = s.scale(&c0.exp()).shift(tpow);
        r.phi = sing;
        Ok(r)
    }

    fn log(&self, a: &Ser) -> R<Ser> {
        let (al, c, u) = self.normalise(a)?;
        // log a = Φ + log c + α·log t + log(1 + u)
        let mut head = vec![(Num::ZERO, c.log() + Expr::num(al) * self.logt.clone())];
        head.extend(a.phi.iter().cloned());
        let base = Ser::exact(head);
        if u.terms.is_empty() && u.order.is_none() {
            return Ok(base);
        }
        let s = self.power_series(&u, &|k| {
            if k == 0 {
                Expr::zero()
            } else {
                Expr::rat(if k % 2 == 1 { 1 } else { -1 }, k as i128)
            }
        })?;
        self.add(&base, &s)
    }

    /// The real sign (+1 or -1) of a nonzero coefficient.
    fn sign(&self, c: &Expr) -> R<i32> {
        if c.contains(&self.logt) {
            // sign as log t → -∞
            let s = self.sub_ctx(c)?;
            let (_, k) = s.lead()?;
            let inner = Ctx { t: Expr::sym(&format!("\u{1}t{}", self.depth + 1)), logt: self.next_logt(), rel: self.rel.clone(), depth: self.depth + 1 };
            return inner.sign(&k);
        }
        if let Ok(z) = crate::eval::eval_const(c) {
            if z.im.abs() <= 1e-12 * z.re.abs() && z.re != 0.0 {
                return Ok(if z.re > 0.0 { 1 } else { -1 });
            }
            return unknown(format!("the sign of {c} is not real"));
        }
        match crate::assume::range(c) {
            Some(r) if r.is_pos() => Ok(1),
            Some(r) if r.is_neg() => Ok(-1),
            _ => unknown(format!("the sign of {c} is unknown")),
        }
    }

    fn next_logt(&self) -> Expr {
        Expr::sym(&format!("\u{1}L{}", self.depth + 1))
    }

    /// The series of a coefficient in `L = log t` as `L → -∞`, i.e. in `s = -1/L → 0+`.
    fn sub_ctx(&self, c: &Expr) -> R<Ser> {
        if self.depth >= 3 {
            return unknown("too many nested logarithms");
        }
        let s = Expr::sym(&format!("\u{1}t{}", self.depth + 1));
        let inner = Ctx { t: s.clone(), logt: self.next_logt(), rel: self.rel.clone(), depth: self.depth + 1 };
        let g = subs(c, &self.logt, &(Expr::int(-1) / s));
        match inner.ser(&g)? {
            Asy::S(x) => Ok(x),
            _ => unknown("an oscillating coefficient"),
        }
    }

    fn real_sign_of_lead(&self, a: &Ser) -> R<i32> {
        let (_, c) = a.lead()?;
        self.sign(&c)
    }

    fn ser(&self, e: &Expr) -> R<Asy> {
        if e.free_of(&self.t) {
            return Ok(Asy::S(Ser::constant(e.clone())));
        }
        if *e == self.t {
            return Ok(Asy::S(Ser::exact(vec![(Num::ONE, Expr::one())])));
        }
        match e.node() {
            Node::Add(v) => {
                let mut acc = Asy::S(Ser::exact(vec![]));
                for x in v {
                    let s = self.ser(x)?;
                    acc = self.asy_add(acc, s)?;
                }
                Ok(acc)
            }
            Node::Mul(v) => {
                let mut acc = Asy::S(Ser::constant(Expr::one()));
                for x in v {
                    let s = self.ser(x)?;
                    acc = self.asy_mul(acc, s)?;
                }
                Ok(acc)
            }
            Node::Pow(b, x) => {
                if x.free_of(&self.t) {
                    return match self.ser(b)? {
                        Asy::S(sb) => Ok(Asy::S(self.pow(&sb, x)?)),
                        Asy::Osc(m) if x.as_num().is_some_and(|k| k.is_integer() && k.is_positive()) => Ok(Asy::Osc(self.pow(&m, x)?)),
                        Asy::Osc(_) => unknown("a power of an oscillating expression"),
                    };
                }
                // b^x = exp(x·log b)
                let lb = if matches!(b.node(), Node::Const(crate::expr::Const::E)) {
                    Ser::constant(Expr::one())
                } else if b.free_of(&self.t) {
                    Ser::constant(b.log())
                } else {
                    let Asy::S(sb) = self.ser(b)? else { return unknown("a power of an oscillating base") };
                    self.log(&sb)?
                };
                let Asy::S(sx) = self.ser(x)? else { return unknown("an oscillating exponent") };
                let arg = self.mul(&sx, &lb)?;
                Ok(Asy::S(self.exp(&arg)?))
            }
            Node::Fun(f, a) => self.fun(*f, a),
            _ => unknown(format!("cannot expand {e}")),
        }
    }

    /// `|x|` as a magnitude: its leading power and exponential scale.
    fn magnitude(&self, x: &Ser) -> R<Ser> {
        let (e, _) = x.lead()?;
        Ok(Ser { terms: vec![(e, Expr::one())], order: None, phi: x.phi.clone() })
    }

    /// Which of two series is larger as `t → 0+` (`Greater`: `a` dominates).
    fn cmp_mag(&self, a: &Ser, b: &Ser) -> R<std::cmp::Ordering> {
        use std::cmp::Ordering::*;
        if a.is_exact_zero() {
            return Ok(if b.is_exact_zero() { Equal } else { Less });
        }
        if b.is_exact_zero() {
            return Ok(Greater);
        }
        if !phi_equal(&a.phi, &b.phi) {
            let mut d: Vec<(Num, Expr)> = a.phi.clone();
            d.extend(b.phi.iter().map(|(e, c)| (e.clone(), c.neg())));
            let d = merge(d, None);
            return Ok(if self.sign(&d[0].1)? > 0 { Greater } else { Less });
        }
        let (ea, _) = a.lead()?;
        let (eb, _) = b.lead()?;
        Ok(eb.cmp_value(ea))
    }

    /// Whether a magnitude tends to 0, stays bounded (`Some(false)`) or grows (`None`).
    fn mag_to_zero(&self, m: &Ser) -> R<Option<bool>> {
        if !m.phi.is_empty() {
            return Ok(if self.phi_sign(m)? < 0 { Some(true) } else { None });
        }
        let (e, _) = m.lead()?;
        Ok(if e.is_positive() {
            Some(true)
        } else if e.is_zero() {
            Some(false)
        } else {
            None
        })
    }

    fn asy_add(&self, a: Asy, b: Asy) -> R<Asy> {
        Ok(match (a, b) {
            (Asy::S(x), Asy::S(y)) => Asy::S(self.add(&x, &y)?),
            (Asy::S(mut x), Asy::Osc(m)) | (Asy::Osc(m), Asy::S(mut x)) => {
                if x.is_exact_zero() {
                    return Ok(Asy::Osc(m));
                }
                if self.cmp_mag(&x, &m)? == std::cmp::Ordering::Greater {
                    // the series dominates; it is only known up to the oscillation's size
                    if phi_equal(&x.phi, &m.phi) {
                        let (em, _) = m.lead()?;
                        x.order = min_order(x.order, Some(em.clone()));
                        x.terms.retain(|(e, _)| lt(e.clone(), em.clone()));
                    }
                    Asy::S(x)
                } else {
                    Asy::Osc(m)
                }
            }
            (Asy::Osc(m1), Asy::Osc(m2)) => {
                if self.cmp_mag(&m1, &m2)? == std::cmp::Ordering::Less {
                    Asy::Osc(m2)
                } else {
                    Asy::Osc(m1)
                }
            }
        })
    }

    fn phi_sign(&self, x: &Ser) -> R<i32> {
        self.sign(&x.phi[0].1)
    }

    fn asy_mul(&self, a: Asy, b: Asy) -> R<Asy> {
        Ok(match (a, b) {
            (Asy::S(x), Asy::S(y)) => Asy::S(self.mul(&x, &y)?),
            (Asy::S(x), Asy::Osc(m)) | (Asy::Osc(m), Asy::S(x)) => {
                if x.is_exact_zero() {
                    return Ok(Asy::S(x));
                }
                Asy::Osc(self.mul(&self.magnitude(&x)?, &m)?)
            }
            (Asy::Osc(m1), Asy::Osc(m2)) => Asy::Osc(self.mul(&m1, &m2)?),
        })
    }

    /// `f` of an oscillating argument.
    fn fun_osc(&self, f: Func, m: Ser) -> R<Asy> {
        let bounded_out = matches!(f, Func::Sin | Func::Cos | Func::Atan | Func::Sign | Func::Heaviside | Func::Erf);
        match self.mag_to_zero(&m)? {
            Some(true) => {
                // f(0 + small oscillation) = f(0) + O(m)
                if matches!(f, Func::Sign | Func::Heaviside) {
                    return Ok(Asy::Osc(Ser::constant(Expr::one())));
                }
                let f0 = Expr::fun(f, Expr::zero());
                if has_inf(&f0) {
                    return unknown(format!("{}(...) of an oscillating argument", f.name()));
                }
                self.asy_add(Asy::S(Ser::constant(f0)), Asy::Osc(m))
            }
            Some(false) if bounded_out || f == Func::Abs => Ok(Asy::Osc(Ser::constant(Expr::one()))),
            None if bounded_out => Ok(Asy::Osc(Ser::constant(Expr::one()))),
            _ => unknown(format!("{}(...) of an oscillating argument", f.name())),
        }
    }

    fn fun(&self, f: Func, a: &Expr) -> R<Asy> {
        let sa = match self.ser(a)? {
            Asy::S(s) => s,
            Asy::Osc(m) => return self.fun_osc(f, m),
        };
        match f {
            Func::Log => return Ok(Asy::S(self.log(&sa)?)),
            Func::Abs | Func::Sign | Func::Heaviside => {
                if sa.is_exact_zero() {
                    return Ok(Asy::S(Ser::constant(Expr::fun(f, Expr::zero()))));
                }
                let s = self.real_sign_of_lead(&sa)?;
                return Ok(Asy::S(match f {
                    Func::Abs => sa.scale(&Expr::int(s as i128)),
                    Func::Sign => Ser::constant(Expr::int(s as i128)),
                    _ => Ser::constant(Expr::int((s > 0) as i128)),
                }));
            }
            _ => {}
        }
        let (e, _) = if sa.is_exact_zero() { (Num::ONE, Expr::zero()) } else { sa.lead()? };
        // an exponential factor grows or decays with the sign of its exponent
        let infinite = if sa.phi.is_empty() { e.is_negative() } else { self.phi_sign(&sa)? > 0 };
        if infinite {
            return match f {
                Func::Sin | Func::Cos => Ok(Asy::Osc(Ser::constant(Expr::one()))),
                Func::Atan => {
                    // atan(z) = sign(z)·π/2 - atan(1/z)
                    let s = if sa.phi.is_empty() { self.real_sign_of_lead(&sa)? } else { self.sign(&sa.terms[0].1)? };
                    let inv = self.pow(&sa, &Expr::int(-1))?;
                    let Asy::S(at) = self.fun_finite(Func::Atan, &inv)? else { unreachable!() };
                    let half = Ser::constant(Expr::rat(s as i128, 2) * Expr::pi());
                    Ok(Asy::S(self.add(&half, &at.scale(&Expr::int(-1)))?))
                }
                Func::Erf if sa.phi.is_empty() => {
                    // erf(z) = sign(z) - O(e^(-z²)): the tail is beyond every power of t
                    let s = self.real_sign_of_lead(&sa)?;
                    Ok(Asy::S(Ser::constant(Expr::int(s as i128))))
                }
                Func::SinInt | Func::CosInt if sa.phi.is_empty() => {
                    // Si(z) = sign(z)·π/2 − cos(z)/z + …, Ci(z) = sin(z)/z + … (z → +∞)
                    let s = self.real_sign_of_lead(&sa)?;
                    if f == Func::CosInt && s < 0 {
                        return unknown("cosint of a negative argument".to_string());
                    }
                    let tail = Asy::Osc(self.pow(&sa, &Expr::int(-1))?);
                    let c = if f == Func::SinInt { Expr::rat(s as i128, 2) * Expr::pi() } else { Expr::zero() };
                    self.asy_add(Asy::S(Ser::constant(c)), tail)
                }
                _ => unknown(format!("{} of an unbounded argument", f.name())),
            };
        }
        self.fun_finite(f, &sa)
    }

    /// `f(a0 + u)` by Taylor expansion around the finite limit `a0`.
    fn fun_finite(&self, f: Func, sa: &Ser) -> R<Asy> {
        if !sa.phi.is_empty() {
            return self.fun_small(f, sa);
        }
        let mut a0 = Expr::zero();
        let mut rest = Vec::new();
        for (e, c) in &sa.terms {
            if e.is_zero() {
                a0 = c.clone();
            } else {
                rest.push((e.clone(), c.clone()));
            }
        }
        if sa.order.clone().is_some_and(|o| !o.is_positive()) {
            return Err(Fail::Prec);
        }
        if a0.contains(&self.logt) {
            return unknown(format!("{}(...) of a logarithmic term", f.name()));
        }
        let u = Ser { terms: rest, order: sa.order.clone(), phi: vec![] };
        let z = Expr::sym("\u{1}z");
        let derivs = std::cell::RefCell::new(vec![Expr::fun(f, z.clone())]);
        let fact = std::cell::RefCell::new(vec![Num::ONE]);
        let bad = std::cell::Cell::new(false);
        let si0 = f == Func::SinInt && a0.is_zero();
        let coef = |k: usize| -> Expr {
            if si0 {
                // Si(u) = Σ (−1)^m u^(2m+1)/((2m+1)·(2m+1)!): its derivatives are 0/0 at 0
                if k.is_multiple_of(2) {
                    return Expr::zero();
                }
                let fk = (1..=k as i128).fold(Num::ONE, |a, i| a.mul(Num::int(i)));
                let sign = if (k / 2).is_multiple_of(2) { 1 } else { -1 };
                return Expr::int(sign) / Expr::num(fk.mul(Num::int(k as i128)));
            }
            let mut d = derivs.borrow_mut();
            let mut fa = fact.borrow_mut();
            while d.len() <= k {
                let n = d.len();
                let next = diff(&d[n - 1], &z);
                d.push(next);
                let fnext = fa[n - 1].mul(Num::int(n as i128));
                fa.push(fnext);
            }
            let v = simplify(&subs(&d[k], &z, &a0));
            if has_inf(&v) {
                bad.set(true);
            }
            v / Expr::num(fa[k].clone())
        };
        let s = self.power_series(&u, &coef)?;
        if bad.get() {
            return unknown(format!("{} is singular at {a0}", f.name()));
        }
        Ok(Asy::S(s))
    }
}

impl Ctx {
    /// `f(u)` for an exponentially small `u` (`e^(-1/t)`, below every power of `t`):
    /// `f(0) + f'(0)·u + …` up to the first derivative that is not zero.
    fn fun_small(&self, f: Func, u: &Ser) -> R<Asy> {
        if self.phi_sign(u)? > 0 {
            return unknown(format!("{} of an exponentially large argument", f.name()));
        }
        let z = Expr::sym("\u{1}z");
        let mut d = Expr::fun(f, z.clone());
        let mut fact = Num::ONE;
        let c0 = simplify(&subs(&d, &z, &Expr::zero()));
        if has_inf(&c0) || has_nan(&c0) {
            return unknown(format!("{} is singular at 0", f.name()));
        }
        for k in 1..=4i128 {
            d = diff(&d, &z);
            fact = fact.mul(Num::int(k));
            let ck = simplify(&subs(&d, &z, &Expr::zero()));
            if has_inf(&ck) || has_nan(&ck) {
                return unknown(format!("{} is singular at 0", f.name()));
            }
            if !ck.is_zero() {
                let uk = self.pow(u, &Expr::int(k))?;
                let tail = uk.scale(&(ck / Expr::num(fact)));
                return Ok(Asy::S(self.add(&Ser::constant(c0), &tail)?));
            }
        }
        Ok(Asy::S(Ser::constant(c0)))
    }
}

fn has_inf(e: &Expr) -> bool {
    match e.node() {
        Node::Num(n) => !n.to_f64().is_finite(),
        _ => e.args().iter().any(has_inf),
    }
}

/// Rewrite functions the series code expands through others: `tan = sin/cos`,
/// hyperbolic functions through `exp`.
fn prepare(e: &Expr) -> Expr {
    e.map(&mut |x: &Expr| match x.node() {
        Node::Fun(Func::Tan, u) => Expr::fun(Func::Sin, u.clone()) / Expr::fun(Func::Cos, u.clone()),
        Node::Fun(Func::Sinh, u) => (u.exp() - u.neg().exp()) / Expr::int(2),
        Node::Fun(Func::Cosh, u) => (u.exp() + u.neg().exp()) / Expr::int(2),
        Node::Fun(Func::Tanh, u) => {
            let e2 = (Expr::int(2) * u.clone()).exp();
            (&e2 - &Expr::one()) / (e2 + Expr::one())
        }
        _ => x.clone(),
    })
}

fn infinity(sign: i32) -> Expr {
    Expr::float(if sign > 0 { f64::INFINITY } else { f64::NEG_INFINITY })
}

fn nan() -> Expr {
    Expr::float(f64::NAN)
}

impl Ctx {
    /// The limit as `t → 0+` of the asymptotic form.
    fn value(&self, a: &Asy) -> R<Expr> {
        let s = match a {
            Asy::Osc(m) => return Ok(if self.mag_to_zero(m)? == Some(true) { Expr::zero() } else { nan() }),
            Asy::S(s) => s,
        };
        if s.is_exact_zero() {
            return Ok(Expr::zero());
        }
        let (e, c) = s.lead()?;
        if !s.phi.is_empty() {
            return Ok(if self.phi_sign(s)? > 0 { infinity(self.sign(&c)?) } else { Expr::zero() });
        }
        if e.is_positive() {
            return Ok(Expr::zero());
        }
        if e.is_negative() {
            return match self.sign(&c) {
                Ok(sg) => Ok(infinity(sg)),
                Err(Fail::Unknown(_)) if !c.contains(&self.logt) => Ok(Expr::float(f64::INFINITY) * c),
                Err(x) => Err(x),
            };
        }
        if c.contains(&self.logt) {
            let inner = Ctx { t: Expr::sym(&format!("\u{1}t{}", self.depth + 1)), logt: self.next_logt(), rel: self.rel.clone(), depth: self.depth + 1 };
            let sc = self.sub_ctx(&c)?;
            return inner.value(&Asy::S(sc));
        }
        Ok(simplify(&c))
    }
}

/// `lim g(t)` as `t → 0+`, with retries at higher precision and L'Hôpital as fallback.
fn limit_zero_right(g: &Expr, t: &Expr, depth: usize) -> Result<Expr, String> {
    let g = prepare(g);
    let mut last = String::new();
    for rel in [4, 8, 16, 24] {
        let ctx = Ctx { t: t.clone(), logt: Expr::sym("\u{1}L0"), rel: Num::int(rel), depth: 0 };
        match ctx.ser(&g).and_then(|a| ctx.value(&a)) {
            Ok(v) => return Ok(v),
            Err(Fail::Prec) => last = "the leading term cancels to high order".into(),
            Err(Fail::Unknown(s)) => {
                last = s;
                break;
            }
        }
    }
    // L'Hôpital for 0/0 and ∞/∞
    if depth < 4 {
        let (n, d) = numden(&g);
        if !d.free_of(t) {
            let ln = limit_zero_right(&n, t, depth + 1)?;
            let ld = limit_zero_right(&d, t, depth + 1)?;
            let inf = |x: &Expr| x.as_num().is_some_and(|k| k.to_f64().is_infinite());
            if (ln.is_zero() && ld.is_zero()) || (inf(&ln) && inf(&ld)) {
                return limit_zero_right(&(diff(&n, t) / diff(&d, t)), t, depth + 1);
            }
            if !ld.is_zero() && !inf(&ld) && !has_nan(&ln) && !has_nan(&ld) {
                return Ok(simplify(&(ln / ld)));
            }
        }
    }
    Err(format!("could not determine the limit: {last}"))
}

/// `f` with `x = a`, or `None` when some sub-expression becomes infinite or undefined on
/// the way (`(1 + x)^(1/x)` at 0 passes through `1^Inf`), so plain substitution says
/// nothing about the limit.
fn subs_finite(f: &Expr, x: &Expr, a: &Expr) -> Option<Expr> {
    if f == x {
        return Some(a.clone());
    }
    let args = f.args();
    if args.is_empty() || f.free_of(x) {
        return Some(f.clone());
    }
    let new: Option<Vec<Expr>> = args.iter().map(|c| subs_finite(c, x, a)).collect();
    let v = f.with_args(new?);
    (!has_inf(&v) && !has_nan(&v)).then_some(v)
}

fn has_nan(e: &Expr) -> bool {
    match e.node() {
        Node::Num(n) => n.to_f64().is_nan(),
        _ => e.args().iter().any(has_nan),
    }
}

fn discontinuous(e: &Expr) -> bool {
    match e.node() {
        Node::Fun(Func::Heaviside | Func::Sign | Func::KroneckerDelta | Func::Dirac, _) => true,
        _ => e.args().iter().any(discontinuous),
    }
}

/// `lim f` as `x → a` (`a` may be `±Inf`) from the given side. A two-sided limit whose
/// one-sided limits differ is `NaN`, as in MATLAB.
pub fn limit(f: &Expr, x: &Expr, a: &Expr, dir: Dir) -> Result<Expr, String> {
    let v = limit_unchecked(f, x, a, dir)?;
    // a numeric guard: values of f near the point must not settle somewhere else
    if crate::check::limit(f, x, a, dir, &v) == Some(false) {
        return Err(format!("the result {v} disagrees with values of the function near the point"));
    }
    Ok(v)
}

fn limit_unchecked(f: &Expr, x: &Expr, a: &Expr, dir: Dir) -> Result<Expr, String> {
    if let Node::Eq(l, r) = f.node() {
        return Ok(Expr::equation(limit(l, x, a, dir)?, limit(r, x, a, dir)?));
    }
    let t = Expr::sym("\u{1}t0");
    let av = a.as_num().map(|n| n.to_f64());
    if let Some(v) = av.filter(|v| v.is_infinite()) {
        return limit_at_infinity(f, x, v > 0.0, 0);
    }
    if !a.free_of(x) {
        return Err("the limit point must not depend on the variable".into());
    }
    // continuous at a: substitute
    if dir == Dir::Both && !discontinuous(f) {
        if let Some(v) = subs_finite(f, x, a).map(|v| cancel(&v)).filter(|v| !has_inf(v) && !has_nan(v)) {
            let fv = simplify(&v);
            if !has_inf(&fv) && !has_nan(&fv) {
                return Ok(fv);
            }
        }
    }
    let right = || limit_zero_right(&subs(f, x, &(a + &t)), &t, 0);
    let left = || limit_zero_right(&subs(f, x, &(a - &t)), &t, 0);
    match dir {
        Dir::Right => right(),
        Dir::Left => left(),
        Dir::Both => {
            let (r, l) = (right()?, left()?);
            let same = r == l || (!has_inf(&r) && !has_inf(&l) && !has_nan(&r) && is_zero(&(&r - &l)));
            Ok(if same { r } else { nan() })
        }
    }
}

/// `x → ±∞`. Nested exponentials (`e^(e^x)`) are beyond one exponential scale, so on
/// failure the variable is rescaled, `x = ±log(u)` with `u → ∞`, which lowers every tower
/// by one level (`e^(e^x) = e^u`, `e^(kx) = u^k`, `x = log u`), up to three times.
fn limit_at_infinity(f: &Expr, x: &Expr, positive: bool, level: usize) -> Result<Expr, String> {
    let t = Expr::sym("\u{1}t0");
    let sub = if positive { t.recip() } else { t.recip().neg() };
    let u = Expr::sym(&format!("\u{1}u{level}"));
    let lx = if positive { u.log() } else { u.log().neg() };
    // an exponential inside an exponent: its exponentially small parts matter
    // (e^(x + e^(-x)) − e^x → 1), so rescale before expanding
    if level < 3 && nested_exp(f, x, false) {
        if let Ok(r) = limit_at_infinity(&subs(f, x, &lx), &u, true, level + 1) {
            return Ok(r);
        }
    }
    match limit_zero_right(&subs(f, x, &sub), &t, 0) {
        Ok(r) => Ok(r),
        Err(e) if level < 3 && has_exp_of(f, x) => limit_at_infinity(&subs(f, x, &lx), &u, true, level + 1).map_err(|_| e),
        Err(e) => Err(e),
    }
}

/// Whether an exponential of `x` occurs inside an exponent (or inside a hyperbolic function).
fn nested_exp(e: &Expr, x: &Expr, inside: bool) -> bool {
    match e.node() {
        Node::Pow(b, p) if matches!(b.node(), Node::Const(Const::E)) && !p.free_of(x) => inside || nested_exp(p, x, true),
        Node::Fun(Func::Sinh | Func::Cosh | Func::Tanh, u) if !u.free_of(x) => inside || nested_exp(u, x, true),
        _ => e.args().iter().any(|c| nested_exp(c, x, inside)),
    }
}

/// Whether `x` occurs in an exponent.
fn has_exp_of(e: &Expr, x: &Expr) -> bool {
    match e.node() {
        Node::Pow(b, p) if matches!(b.node(), Node::Const(Const::E)) && !p.free_of(x) => true,
        Node::Fun(Func::Sinh | Func::Cosh | Func::Tanh, u) if !u.free_of(x) => true,
        _ => e.args().iter().any(|c| has_exp_of(c, x)),
    }
}

/// The series of `f` around `x = a` up to (excluding) `(x - a)^order`, when it is a
/// power series (used by `taylor` at removable singularities such as `sin(x)/x`).
pub fn power_series(f: &Expr, x: &Expr, a: &Expr, order: usize) -> Result<Expr, String> {
    let t = Expr::sym("\u{1}t0");
    let g = prepare(&subs(f, x, &(a + &t)));
    for rel in [order as i128 + 2, 2 * order as i128 + 4, 4 * order as i128 + 8] {
        let ctx = Ctx { t: t.clone(), logt: Expr::sym("\u{1}L0"), rel: Num::int(rel), depth: 0 };
        let s = match ctx.ser(&g) {
            Ok(Asy::S(s)) => s,
            Ok(_) => return Err(format!("the expression oscillates near {x} = {a}")),
            Err(Fail::Prec) => continue,
            Err(Fail::Unknown(m)) => return Err(m),
        };
        if !s.phi.is_empty() {
            return Err(format!("the expression has an essential singularity at {x} = {a}"));
        }
        let complete = s.order.is_none_or(|o| !lt(o, Num::int(order as i128)));
        if !complete {
            continue;
        }
        let h = x - a;
        let mut out = Vec::new();
        for (e, c) in &s.terms {
            if !lt(e.clone(), Num::int(order as i128)) {
                break;
            }
            let k = e.as_integer().filter(|k| *k >= 0).ok_or_else(|| format!("the expansion at {x} = {a} has a term (x - a)^({}), so it is not a Taylor series", Expr::num(e.clone())))?;
            if c.contains(&ctx.logt) {
                return Err(format!("the expansion at {x} = {a} has a logarithmic term"));
            }
            out.push(simplify(c) * h.powi(k));
        }
        return Ok(Expr::add(out));
    }
    Err(format!("could not expand around {x} = {a}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn x() -> Expr {
        Expr::sym("x")
    }
    fn lim(f: Expr, a: Expr, d: Dir) -> String {
        limit(&f, &x(), &a, d).unwrap().to_string()
    }
    fn inf() -> Expr {
        Expr::float(f64::INFINITY)
    }

    #[test]
    fn classic_limits() {
        let s = |e: Expr| Expr::fun(Func::Sin, e);
        let c = |e: Expr| Expr::fun(Func::Cos, e);
        let z = Expr::zero();
        assert_eq!(lim(s(x()) / x(), z.clone(), Dir::Both), "1");
        assert_eq!(lim((Expr::one() - c(x())) / x().powi(2), z.clone(), Dir::Both), "1/2");
        assert_eq!(lim((x().exp() - Expr::one() - x()) / x().powi(2), z.clone(), Dir::Both), "1/2");
        assert_eq!(lim((Expr::one() + Expr::one() / x()).powi(1).log() * x(), inf(), Dir::Both), "1");
        assert_eq!(lim(Expr::pow(Expr::one() + Expr::one() / x(), x()), inf(), Dir::Both), "exp(1)");
        assert_eq!(lim(Expr::pow(Expr::one() + Expr::int(3) / x(), Expr::int(2) * x()), inf(), Dir::Both), "exp(6)");
        assert_eq!(lim(x().powi(3) * x().neg().exp(), inf(), Dir::Both), "0");
        assert_eq!(lim(x().exp() / x().powi(5), inf(), Dir::Both), "Inf");
        assert_eq!(lim(x() * x().log(), z.clone(), Dir::Right), "0");
        assert_eq!(lim(x().log() / x(), inf(), Dir::Both), "0");
        assert_eq!(lim(Expr::pow(x(), x()), z.clone(), Dir::Right), "1");
        assert_eq!(lim((x().powi(2) + x()).sqrt() - x(), inf(), Dir::Both), "1/2");
        assert_eq!(lim((Expr::int(3) * x().powi(2) + x()) / (Expr::int(2) * x().powi(2) - Expr::one()), inf(), Dir::Both), "3/2");
        assert_eq!(lim(s(x()) / x(), inf(), Dir::Both), "0");
        assert_eq!(lim(x() * s(Expr::one() / x()), inf(), Dir::Both), "1");
        assert_eq!(lim(x() * s(Expr::one() / x()), z.clone(), Dir::Both), "0");
        assert_eq!(lim(Expr::fun(Func::Atan, x()), inf(), Dir::Both), "pi/2");
        assert_eq!(lim(Expr::fun(Func::Tanh, x()), inf().neg(), Dir::Both), "-1");
        assert_eq!(lim(Expr::fun(Func::Tan, x()) / x(), z.clone(), Dir::Both), "1");
        assert_eq!(lim(x().powi(2), inf().neg(), Dir::Both), "Inf");
        assert_eq!(lim(x().powi(3), inf().neg(), Dir::Both), "-Inf");
        // a growing oscillation dominated by a faster exponential
        let r3 = Expr::int(3).sqrt();
        let f = (Expr::int(-2) * x()).exp() * (x().exp() * c(r3 * x()) - (Expr::int(2) * x()).exp());
        assert_eq!(lim(f, inf(), Dir::Both), "-1");
        assert_eq!(lim(x().exp() * s(x()), inf(), Dir::Both), "NaN");
        // nested exponentials, by rescaling x = log(u)
        let e = |u: Expr| u.exp();
        assert_eq!(lim(e(x() + e(x().neg())) - e(x()), inf(), Dir::Both), "1");
        assert_eq!(lim(e(e(x())) / x().powi(100), inf(), Dir::Both), "Inf");
        assert_eq!(lim(e(e(x()).neg()) * e(x()).powi(5), inf(), Dir::Both), "0");
        // Gruntz's example
        let g = e(x()) * (e(x().recip() - e(x().neg())) - e(x().recip()));
        assert_eq!(lim(g, inf(), Dir::Both), "-1");
    }

    #[test]
    fn one_sided_and_nonexistent() {
        let z = Expr::zero();
        assert_eq!(lim(Expr::one() / x(), z.clone(), Dir::Right), "Inf");
        assert_eq!(lim(Expr::one() / x(), z.clone(), Dir::Left), "-Inf");
        assert_eq!(lim(Expr::one() / x(), z.clone(), Dir::Both), "NaN");
        assert_eq!(lim(Expr::one() / x().powi(2), z.clone(), Dir::Both), "Inf");
        assert_eq!(lim(Expr::fun(Func::Abs, x()) / x(), z.clone(), Dir::Left), "-1");
        assert_eq!(lim(Expr::fun(Func::Sin, Expr::one() / x()), z.clone(), Dir::Right), "NaN");
        assert_eq!(lim(Expr::fun(Func::Heaviside, x()), z.clone(), Dir::Right), "1");
        assert_eq!(lim(Expr::fun(Func::Heaviside, x()), z.clone(), Dir::Both), "NaN");
        assert_eq!(lim((Expr::one() / x()).exp(), z.clone(), Dir::Left), "0");
        assert_eq!(lim((Expr::one() / x()).exp(), z, Dir::Right), "Inf");
        // a symbolic point and a parameter
        let a = Expr::sym("a");
        assert_eq!(lim((x().powi(2) - a.powi(2)) / (x() - a.clone()), a.clone(), Dir::Both), "2*a");
    }

    #[test]
    fn removable_taylor() {
        let s = power_series(&(Expr::fun(Func::Sin, x()) / x()), &x(), &Expr::zero(), 5).unwrap();
        assert_eq!(s.to_string(), "x^4/120 - x^2/6 + 1");
    }
}
