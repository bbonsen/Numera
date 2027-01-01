//! Equation solving: polynomials (exact up to degree 4 when possible, numeric beyond),
//! equations solvable by isolating the unknown, and linear systems.

use crate::algebra::{cancel, coeffs, expand, expand_poly, numden, simplify, subs};
use crate::eval::eval_const;
use crate::expr::{Const, Expr, Func, Node};
use crate::num::Num;
use crate::poly::{factor_upoly, UPoly};

fn lhs_minus_rhs(eq: &Expr) -> Expr {
    match eq.node() {
        Node::Eq(a, b) => a - b,
        _ => eq.clone(),
    }
}

/// Solve `eq` (an equation, or an expression meant to equal zero) for `x`. Returns the
/// distinct solutions.
pub fn solve(eq: &Expr, x: &Expr) -> Result<Vec<Expr>, String> {
    let e = lhs_minus_rhs(eq);
    if e.free_of(x) {
        return if crate::algebra::is_zero(&e) {
            Err(format!("the equation holds for every value of {x}"))
        } else {
            Ok(vec![])
        };
    }
    // a side that cannot take the other's value (`sqrt(x) == -1`): no solution
    if crate::conditions::domain_of(eq, x).is_none() {
        return Ok(vec![]);
    }
    let (n, d) = numden(&cancel(&e));
    let sols = match coeffs(&n, x) {
        Some(c) => solve_poly_coeffs(&c, x)?,
        None => match isolate(&n, &Expr::zero(), x) {
            Ok(v) => v,
            Err(m) => exp_substitution(&n, x).or_else(|| one_square_root(&n, x)).ok_or(m)?,
        },
    };
    let mut out: Vec<Expr> = Vec::new();
    for s in sols {
        let s = simplify(&s);
        // drop solutions that make a denominator vanish
        if !d.free_of(x) {
            let dv = cancel(&subs(&d, x, &s));
            if dv.is_zero() {
                continue;
            }
        }
        // a root must satisfy the equation (inverting can add roots: |x| = -2 → ±2)
        if crate::check::root(eq, x, &s) == Some(false) {
            continue;
        }
        if !out.contains(&s) && crate::assume::admits(x, &s) {
            out.push(s);
        }
    }
    Ok(out)
}

/// `P(e^(c·x)) = 0` (also with `cosh`, `sinh`, `tanh` of multiples of `x`): the roots
/// `t ≠ 0` of `P(t)` give `x = log(t)/c`, principal values as in MATLAB
/// (`e^(2x) − 3e^x + 2 = 0 → 0, log(2)`; `cosh(x) = 2 → log(2 ± √3)`).
fn exp_substitution(e: &Expr, x: &Expr) -> Option<Vec<Expr>> {
    let hyp = e.map(&mut |y: &Expr| match y.node() {
        Node::Fun(Func::Cosh, u) => (u.exp() + u.neg().exp()) / Expr::int(2),
        Node::Fun(Func::Sinh, u) => (u.exp() - u.neg().exp()) / Expr::int(2),
        Node::Fun(Func::Tanh, u) => (u.exp() - u.neg().exp()) / (u.exp() + u.neg().exp()),
        _ => y.clone(),
    });
    // e^(a + k·x) = e^a·(e^x)^k; the exponents k·x must be rational multiples of one c·x
    let mut ks: Vec<Num> = Vec::new();
    let split = hyp.map(&mut |y: &Expr| match y.node() {
        Node::Pow(b, p) if matches!(b.node(), Node::Const(Const::E)) && !p.free_of(x) => {
            let p = expand_poly(p);
            let (k, rest): (Vec<Expr>, Vec<Expr>) = p.terms().into_iter().partition(|t| !t.free_of(x));
            let k = simplify(&(Expr::add(k) / x.clone()));
            match k.as_num().filter(|n| n.is_exact()) {
                Some(n) => {
                    ks.push(n.clone());
                    Expr::add(rest).exp() * Expr::pow(Expr::sym("\u{1}E"), Expr::num(n))
                }
                None => y.clone(),
            }
        }
        _ => y.clone(),
    });
    if ks.is_empty() {
        return None;
    }
    // the powers of e^x as they stand after simplification (√(e^x) for e^(x/2))
    let big_e0 = Expr::sym("\u{1}E");
    fn powers(e: &Expr, big_e: &Expr, out: &mut Vec<Num>) {
        match e.node() {
            Node::Pow(b, p) if b == big_e => {
                if let Some(n) = p.as_num() {
                    out.push(n);
                }
            }
            _ if e == big_e => out.push(Num::ONE),
            _ => {
                for a in e.args() {
                    powers(&a, big_e, out);
                }
            }
        }
    }
    ks.clear();
    powers(&split, &big_e0, &mut ks);

    if ks.is_empty() {
        return None;
    }
    // c = gcd of the k (as fractions): numerators' gcd over denominators' lcm
    let gcd = |mut a: i128, mut b: i128| {
        while b != 0 {
            (a, b) = (b, a % b);
        }
        a.abs()
    };
    let (mut g, mut l) = (0i128, 1i128);
    for k in &ks {
        let (p, q) = (k.numer().as_integer()?, k.denom().as_integer()?);
        g = gcd(g, p);
        l = l / gcd(l, q) * q;
    }
    if g == 0 {
        return None;
    }
    let c = Num::rat(g, l);
    let t = Expr::sym("\u{1}t");
    let big_e = Expr::sym("\u{1}E");
    // E^k → t^(k/c)
    // whole powers first, so √(E) becomes t³ and not √(t⁶)
    fn rep(e: &Expr, big_e: &Expr, t: &Expr, c: &Num) -> Expr {
        match e.node() {
            Node::Pow(b, p) if b == big_e && p.as_num().is_some() => Expr::pow(t.clone(), Expr::num(p.as_num().unwrap().div(c))),
            _ if e == big_e => Expr::pow(t.clone(), Expr::num(Num::ONE.div(c))),
            _ => {
                let a = e.args();
                if a.is_empty() {
                    e.clone()
                } else {
                    e.with_args(a.iter().map(|x| rep(x, big_e, t, c)).collect())
                }
            }
        }
    }
    let in_t = rep(&split, &big_e, &t, &c);
    let in_t = simplify(&in_t);
    if !in_t.free_of(x) || !in_t.free_of(&big_e) {
        return None;
    }
    let roots: Vec<Expr> = solve(&in_t, &t).ok()?.into_iter().filter(|r| !r.is_zero()).collect();
    // real values of e^(c·x) that are negative give complex x: drop them when there is a
    // positive one (tanh(x) = 1/2 is log(3)/2 alone; e^x = −1 keeps π·i)
    let sign = |r: &Expr| eval_const(r).ok().filter(|z| z.im == 0.0).map(|z| z.re > 0.0);
    let any_pos = roots.iter().any(|r| sign(r) == Some(true));
    let out: Vec<Expr> = roots
        .into_iter()
        .filter(|r| !(any_pos && sign(r) == Some(false)))
        .map(|r| {
            // log of a negative number r: log(−r) + π·i
            let l = if sign(&r) == Some(false) { (r.neg()).log() + Expr::pi() * Expr::i() } else { r.log() };
            simplify(&(l / Expr::num(c.clone())))
        })
        .collect();
    Some(out)
}

/// `A + B·√u = 0` with one square root: the roots of `A² − B²·u` (the caller keeps only
/// those that satisfy the equation: `x + √(x + 1) = 5` gives 3, not 8).
fn one_square_root(e: &Expr, x: &Expr) -> Option<Vec<Expr>> {
    let mut roots: Vec<Expr> = Vec::new();
    fn find(e: &Expr, x: &Expr, out: &mut Vec<Expr>) {
        if let Node::Pow(b, p) = e.node() {
            if p.as_num().is_some_and(|n| n == Num::rat(1, 2) || n == Num::rat(-1, 2)) && !b.free_of(x) && !out.contains(b) {
                out.push(b.clone());
            }
        }
        for a in e.args() {
            find(&a, x, out);
        }
    }
    find(e, x, &mut roots);
    let [u] = roots.as_slice() else { return None };
    let w = Expr::sym("\u{1}w");
    let g = expand_poly(&numden(&cancel(&subs(e, &u.sqrt(), &w))).0);
    if !g.free_of(x) && g.contains(&u.sqrt()) {
        return None;
    }
    let c = coeffs(&g, &w)?;
    if c.len() != 2 || !c.iter().all(|k| k.free_of(&w) && !k.contains(&u.sqrt())) {
        return None;
    }
    let p = expand_poly(&(c[0].powi(2) - c[1].powi(2) * u.clone()));
    // squaring adds roots of A − B·√u = 0: each root must be shown to satisfy the
    // equation (with a parameter, √(x + a) = x has 1/2 − √(4a + 1)/2 only for some a)
    let roots = solve(&p, x).ok()?;
    let mut out = Vec::new();
    for r in roots {
        match crate::check::root(&Expr::equation(e.clone(), Expr::zero()), x, &r) {
            Some(true) => out.push(r),
            Some(false) => {}
            None => return None,
        }
    }
    Some(out)
}

fn solve_poly_coeffs(c: &[Expr], x: &Expr) -> Result<Vec<Expr>, String> {
    let deg = c.len() - 1;
    if c.iter().all(|k| k.as_num().is_some_and(|n| n.is_exact())) {
        let p = UPoly::new(c.iter().map(|k| k.as_num().unwrap()).collect());
        return Ok(solve_upoly(&p));
    }
    if c.iter().all(|k| k.as_num().is_some()) {
        let p = UPoly::new(c.iter().map(|k| k.as_num().unwrap()).collect());
        return Ok(p.roots().into_iter().map(complex_expr).collect());
    }
    match deg {
        1 => Ok(vec![cancel(&(c[0].neg() / c[1].clone()))]),
        2 => Ok(quadratic(&c[2], &c[1], &c[0])),
        _ => {
            // maybe x^k·(lower degree) or a polynomial in x^k
            if c[0].is_zero() {
                let mut r = vec![Expr::zero()];
                r.extend(solve_poly_coeffs(&c[1..], x)?);
                return Ok(r);
            }
            Err(format!("cannot solve a degree-{deg} polynomial with symbolic coefficients for {x}"))
        }
    }
}

fn complex_expr(z: crate::eval::Complex) -> Expr {
    if z.im == 0.0 {
        Expr::float(z.re)
    } else {
        Expr::float(z.re) + Expr::float(z.im) * Expr::i()
    }
}

/// Roots of `a x² + b x + c`.
fn quadratic(a: &Expr, b: &Expr, c: &Expr) -> Vec<Expr> {
    let disc = cancel(&(b.powi(2) - Expr::int(4) * a.clone() * c.clone()));
    // a numeric factor of the discriminant comes out of the root: √(4 − 4z²) = 2√(1 − z²)
    let s = match disc.node() {
        Node::Add(ts) => {
            let cs: Vec<Num> = ts.iter().map(|t| t.split_coeff().0).collect();
            let k = crate::num::content(&cs);
            if cs.iter().all(|c| c.is_exact()) && !k.is_one() {
                Expr::num(k.clone()).sqrt() * expand(&(disc.clone() / Expr::num(k))).sqrt()
            } else {
                disc.sqrt()
            }
        }
        _ => disc.sqrt(),
    };
    let two_a = Expr::int(2) * a.clone();
    if disc.is_zero() {
        return vec![b.neg() / two_a];
    }
    vec![(b.neg() + s.clone()) / two_a.clone(), (b.neg() - s) / two_a]
}

/// Exact roots of a polynomial with rational coefficients where radicals allow, numeric
/// roots otherwise.
pub fn solve_upoly(p: &UPoly) -> Vec<Expr> {
    let (_, fs) = factor_upoly(p);
    let mut out = Vec::new();
    for (f, _) in fs {
        for r in irreducible_roots(&f) {
            if !out.contains(&r) {
                out.push(r);
            }
        }
    }
    out
}

fn n(v: Num) -> Expr {
    Expr::num(v)
}

fn irreducible_roots(f: &UPoly) -> Vec<Expr> {
    let c = &f.0;
    match f.deg() {
        0 => vec![],
        1 => vec![n(c[0].neg().div(c[1].clone()))],
        2 => quadratic(&n(c[2].clone()), &n(c[1].clone()), &n(c[0].clone())),
        3 => cubic(f),
        4 => quartic(f).unwrap_or_else(|| f.roots().into_iter().map(complex_expr).collect()),
        _ => f.roots().into_iter().map(complex_expr).collect(),
    }
}

/// Real cube root of a constant expression.
fn cbrt(a: &Expr) -> Expr {
    let neg = eval_const(a).map(|z| z.re < 0.0).unwrap_or(false);
    if neg {
        Expr::pow(a.neg(), Expr::rat(1, 3)).neg()
    } else {
        Expr::pow(a.clone(), Expr::rat(1, 3))
    }
}

/// Cardano's formula (one real root) or the trigonometric form (three real roots).
fn cubic(f: &UPoly) -> Vec<Expr> {
    let m = f.monic();
    let (b, c, d) = (m.0[2].clone(), m.0[1].clone(), m.0[0].clone());
    let three = Num::int(3);
    let shift = b.div(&three).neg();
    let p = c.sub(b.clone().mul(&b).div(&three));
    let q = Num::int(2).mul(b.powi(3)).div(Num::int(27)).sub(b.mul(c).div(&three)).add(d);
    let disc = q.div(Num::int(2)).powi(2).add(p.div(&three).powi(3));
    if disc.is_negative() {
        // t_k = 2 sqrt(-p/3) cos(acos(3q/(2p) sqrt(-3/p))/3 - 2πk/3)
        let mag = Expr::int(2) * n(p.div(three).neg()).sqrt();
        let arg = n(Num::int(3).mul(q).div(Num::int(2).mul(&p))) * n(Num::int(-3).div(p)).sqrt();
        let theta = Expr::fun(Func::Acos, arg) / Expr::int(3);
        return (0..3)
            .map(|k| mag.clone() * Expr::fun(Func::Cos, theta.clone() - Expr::rat(2 * k, 3) * Expr::pi()) + n(shift.clone()))
            .collect();
    }
    let (u, v) = if p.is_zero() {
        (cbrt(&n(q.neg())), Expr::zero())
    } else {
        let u = cbrt(&(n(q.div(Num::int(2)).neg()) + n(disc).sqrt()));
        let v = n(p.div(three).neg()) / u.clone();
        (u, v)
    };
    let sum = u.clone() + v.clone();
    let diff = u - v;
    let im = Expr::rat(1, 2) * Expr::int(3).sqrt() * Expr::i() * diff;
    let re = sum.neg() / Expr::int(2) + n(shift.clone());
    vec![sum + n(shift), re.clone() + im.clone(), re - im]
}

/// Biquadratic quartics, and Ferrari's method when the resolvent cubic has a rational root.
fn quartic(f: &UPoly) -> Option<Vec<Expr>> {
    let m = f.monic();
    let (b, c, d, e) = (m.0[3].clone(), m.0[2].clone(), m.0[1].clone(), m.0[0].clone());
    let shift = b.div(Num::int(4)).neg();
    let b2 = b.clone().mul(&b);
    let p = c.sub(Num::rat(3, 8).mul(&b2));
    let q = b2.mul(&b).div(Num::int(8)).sub(b.mul(&c).div(Num::int(2))).add(&d);
    let r = Num::rat(-3, 256).mul(b2.clone().mul(&b2)).add(b2.mul(c).div(Num::int(16))).sub(b.mul(d).div(Num::int(4))).add(e);
    let mut ys = Vec::new();
    if q.is_zero() {
        // y⁴ + p y² + r = 0
        for z in quadratic(&Expr::one(), &n(p), &n(r)) {
            let s = z.sqrt();
            ys.push(s.clone());
            ys.push(s.neg());
        }
    } else {
        // resolvent 8m³ + 8p m² + (2p² − 8r) m − q² = 0
        let res = UPoly::new(vec![q.clone().mul(&q).neg(), Num::int(2).mul(p.clone().mul(&p)).sub(Num::int(8).mul(r)), Num::int(8).mul(&p), Num::int(8)]);
        let (_, fs) = factor_upoly(&res);
        let mroot = fs.iter().filter(|(g, _)| g.deg() == 1).map(|(g, _)| g.0[0].neg().div(g.0[1].clone())).find(|v| !v.is_zero())?;
        let s = n(Num::int(2).mul(&mroot)).sqrt();
        let base = n(p.div(Num::int(2)).add(mroot));
        let k = n(q) / (Expr::int(2) * s.clone());
        ys.extend(quadratic(&Expr::one(), &s.neg(), &(base.clone() + k.clone())));
        ys.extend(quadratic(&Expr::one(), &s, &(base - k)));
    }
    Some(ys.into_iter().map(|y| expand(&(y + n(shift.clone())))).collect())
}

/// Integer parameters for the general solutions of periodic equations (`sin(x) == 0` →
/// `pi*k`), for `solve(..., 'ReturnConditions', true)`.
pub(crate) struct Periods {
    /// The parameters made so far, one per level of nesting (`k`, `k1`, …).
    pub names: Vec<Expr>,
    /// Names already taken (symbols of the equations).
    pub used: Vec<String>,
    level: usize,
    /// The unknown is assumed real: no complex periods of exponentials.
    pub real: bool,
}

impl Periods {
    pub fn new(used: Vec<String>, real: bool) -> Periods {
        Periods { names: Vec::new(), used, level: 0, real }
    }
    /// The parameter of the current level of nesting.
    fn param(&mut self) -> Expr {
        while self.names.len() <= self.level {
            let name = fresh_name("k", &self.used);
            self.used.push(name.clone());
            self.names.push(Expr::sym(&name));
        }
        self.names[self.level].clone()
    }
}

/// `base`, `base1`, `base2`, … : the first not in `used`.
pub(crate) fn fresh_name(base: &str, used: &[String]) -> String {
    (0..).map(|i| if i == 0 { base.to_string() } else { format!("{base}{i}") }).find(|n| !used.contains(n)).unwrap()
}

/// Solve `lhs = rhs` by undoing the outermost operation around the single occurrence of `x`.
fn isolate(lhs: &Expr, rhs: &Expr, x: &Expr) -> Result<Vec<Expr>, String> {
    isolate_in(lhs, rhs, x, None)
}

/// [`isolate`], with every solution of periodic functions when `periods` is given.
pub(crate) fn isolate_in(lhs: &Expr, rhs: &Expr, x: &Expr, mut periods: Option<&mut Periods>) -> Result<Vec<Expr>, String> {
    if lhs == x {
        return Ok(vec![rhs.clone()]);
    }
    let fail = || Err(format!("could not solve for {x} exactly; for a numeric root use fzero, or roots for polynomials"));
    match lhs.node() {
        Node::Add(v) => {
            let (dep, ind): (Vec<Expr>, Vec<Expr>) = v.iter().cloned().partition(|t| !t.free_of(x));
            if dep.len() != 1 {
                return fail();
            }
            isolate_in(&dep[0], &(rhs - &Expr::add(ind)), x, periods)
        }
        Node::Mul(v) => {
            let (dep, ind): (Vec<Expr>, Vec<Expr>) = v.iter().cloned().partition(|t| !t.free_of(x));
            if dep.len() != 1 {
                // a product is zero when one of its factors is
                if rhs.is_zero() {
                    let mut out = Vec::new();
                    for f in dep {
                        out.extend(isolate_in(&f, rhs, x, periods.as_deref_mut())?);
                    }
                    return Ok(out);
                }
                return fail();
            }
            isolate_in(&dep[0], &(rhs / &Expr::mul(ind)), x, periods)
        }
        Node::Pow(b, k) if k.free_of(x) => {
            if rhs.is_zero() && !k.is_negative_term() {
                return isolate_in(b, rhs, x, periods);
            }
            let root = Expr::pow(rhs.clone(), k.recip());
            let even = k.as_num().is_some_and(|q| q.is_even());
            let mut out = isolate_in(b, &root, x, periods.as_deref_mut())?;
            if even {
                out.extend(isolate_in(b, &root.neg(), x, periods)?);
            }
            Ok(out)
        }
        Node::Pow(b, u) if b.free_of(x) => {
            // e^u = r: u = log(r) + 2πik (all of them unless the unknown is real)
            let mut l = rhs.log();
            if let Some(p) = periods.as_deref_mut().filter(|p| !p.real) {
                l = l + Expr::int(2) * Expr::pi() * Expr::i() * p.param();
            }
            let r = if matches!(b.node(), Node::Const(Const::E)) { l } else { l / b.log() };
            let mut p = periods;
            if let Some(q) = p.as_deref_mut() {
                q.level += 1;
            }
            let out = isolate_in(u, &r, x, p.as_deref_mut());
            if let Some(q) = p {
                q.level -= 1;
            }
            out
        }
        Node::Fun(f, u) => {
            let general = match periods.as_deref_mut() {
                Some(p) => periodic_inverse(*f, rhs, p),
                None => None,
            };
            if let Some(rs) = general {
                let p = periods.unwrap();
                p.level += 1;
                let mut out = Vec::new();
                for r in rs {
                    match isolate_in(u, &r, x, Some(&mut *p)) {
                        Ok(v) => out.extend(v),
                        Err(e) => {
                            p.level -= 1;
                            return Err(e);
                        }
                    }
                }
                p.level -= 1;
                return Ok(out);
            }
            let rs: Vec<Expr> = match f {
                Func::Log => vec![rhs.exp()],
                Func::Sin => {
                    let a = Expr::fun(Func::Asin, rhs.clone());
                    vec![a.clone(), Expr::pi() - a]
                }
                Func::Cos => {
                    let a = Expr::fun(Func::Acos, rhs.clone());
                    vec![a.clone(), a.neg()]
                }
                Func::Tan => vec![Expr::fun(Func::Atan, rhs.clone())],
                Func::Asin => vec![Expr::fun(Func::Sin, rhs.clone())],
                Func::Acos => vec![Expr::fun(Func::Cos, rhs.clone())],
                Func::Atan => vec![Expr::fun(Func::Tan, rhs.clone())],
                Func::Sinh => vec![(rhs.clone() + (rhs.powi(2) + Expr::one()).sqrt()).log()],
                Func::Abs => vec![rhs.clone(), rhs.neg()],
                _ => return fail(),
            };
            let mut out = Vec::new();
            for r in rs {
                out.extend(isolate_in(u, &r, x, periods.as_deref_mut())?);
            }
            Ok(out)
        }
        _ => fail(),
    }
}

/// Every solution of `f(u) = r` for a periodic `f`, with the integer parameter of `periods`:
/// `sin(u) = 0` → `u = πk`, `cos(u) = 1/2` → `u = ±π/3 + 2πk`. `None` for other functions.
fn periodic_inverse(f: Func, r: &Expr, p: &mut Periods) -> Option<Vec<Expr>> {
    let k = p.param();
    let two_pi_k = Expr::int(2) * Expr::pi() * k.clone();
    let pi_k = Expr::pi() * k;
    let is = |v: i128| crate::algebra::is_zero(&(r - &Expr::int(v)));
    Some(match f {
        Func::Sin if is(0) => vec![pi_k],
        Func::Sin if is(1) => vec![Expr::pi() / Expr::int(2) + two_pi_k],
        Func::Sin if is(-1) => vec![Expr::pi().neg() / Expr::int(2) + two_pi_k],
        Func::Sin => {
            let a = Expr::fun(Func::Asin, r.clone());
            vec![a.clone() + two_pi_k.clone(), Expr::pi() - a + two_pi_k]
        }
        Func::Cos if is(0) => vec![Expr::pi() / Expr::int(2) + pi_k],
        Func::Cos if is(1) => vec![two_pi_k],
        Func::Cos if is(-1) => vec![Expr::pi() + two_pi_k],
        Func::Cos => {
            let a = Expr::fun(Func::Acos, r.clone());
            vec![a.clone() + two_pi_k.clone(), a.neg() + two_pi_k]
        }
        Func::Tan => vec![Expr::fun(Func::Atan, r.clone()) + pi_k],
        _ => {
            // not periodic: the parameter made for this level is not used
            if p.names.len() == p.level + 1 {
                if let Some(n) = p.names.pop() {
                    p.used.retain(|u| *u != n.to_string());
                }
            }
            return None;
        }
    })
}

/// Solve a linear system `eqs` for `vars` exactly.
pub fn solve_linear_system(eqs: &[Expr], vars: &[Expr]) -> Result<Vec<Expr>, String> {
    let es: Vec<Expr> = eqs.iter().map(lhs_minus_rhs).collect();
    let zero_subs: Vec<(Expr, Expr)> = vars.iter().map(|v| (v.clone(), Expr::zero())).collect();
    let mut rows: Vec<Vec<Expr>> = Vec::new();
    for e in &es {
        let e = crate::algebra::expand_poly(e);
        let mut row = Vec::new();
        for v in vars {
            let c = cancel(&crate::calculus::diff(&e, v));
            if vars.iter().any(|w| !c.free_of(w)) {
                return Err(format!("the equations are not linear in {}", vars.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(", ")));
            }
            row.push(c);
        }
        row.push(cancel(&crate::algebra::subs_many(&e, &zero_subs).neg()));
        rows.push(row);
    }
    crate::matrix::gauss_jordan(&mut rows, vars.len())
}

// ------------------------------------------------------------------ nonlinear systems

/// The resultant of two polynomials in `v` (the determinant of their Sylvester matrix):
/// zero exactly where they have a common root in `v`.
pub fn resultant(p: &Expr, q: &Expr, v: &Expr) -> Result<Expr, String> {
    let pc = coeffs(p, v).ok_or_else(|| format!("{p} is not a polynomial in {v}"))?;
    let qc = coeffs(q, v).ok_or_else(|| format!("{q} is not a polynomial in {v}"))?;
    let (m, n) = (pc.len() - 1, qc.len() - 1);
    if m == 0 {
        return Ok(p.clone());
    }
    if n == 0 {
        return Ok(q.clone());
    }
    let size = m + n;
    let mut s = crate::matrix::SymMatrix::zeros(size, size);
    for r in 0..n {
        for (k, c) in pc.iter().rev().enumerate() {
            s.set(r, r + k, c.clone());
        }
    }
    for r in 0..m {
        for (k, c) in qc.iter().rev().enumerate() {
            s.set(n + r, r + k, c.clone());
        }
    }
    Ok(crate::algebra::expand_poly(&s.det()?))
}

type Assign = Vec<(Expr, Expr)>;

fn numerator(e: &Expr) -> Expr {
    crate::algebra::expand_poly(&numden(&cancel(e)).0)
}

fn degree_in(e: &Expr, v: &Expr) -> Option<usize> {
    coeffs(e, v).map(|c| c.len() - 1)
}

/// Solve a system of equations (polynomial or not) for `vars`. Returns every solution
/// found, each as values in the order of `vars`. Linear systems give one solution;
/// polynomial systems are reduced by substitution and resultants; equations that can be
/// solved for one unknown (`exp(x) == y`) are used for substitution.
pub fn solve_system(eqs: &[Expr], vars: &[Expr]) -> Result<Vec<Vec<Expr>>, String> {
    let fs: Vec<Expr> = eqs.iter().map(|e| numerator(&lhs_minus_rhs(e))).filter(|f| !f.is_zero()).collect();
    if let Ok(s) = solve_linear_system(eqs, vars) {
        return Ok(vec![s]);
    }
    let found = match groebner_triangular(&fs, vars) {
        Some(Ok((gb, _))) if gb.len() == 1 && gb[0].is_one() => return Ok(vec![]),
        Some(Ok((_, false))) => {
            return Err("the system has infinitely many solutions (they form a curve or a surface); add independent equations or solve for fewer unknowns".into())
        }
        // a lexicographic basis is triangular: solved from the last unknown up
        Some(Ok((gb, true))) => match shape_solutions(&gb, vars) {
            Some(found) => found,
            None => system_rec(&gb, vars, 0).or_else(|_| system_rec(&fs, vars, 0))?,
        },
        _ => system_rec(&fs, vars, 0)?,
    };
    let mut out: Vec<Vec<Expr>> = Vec::new();
    for a in found {
        let vals: Vec<Expr> = vars.iter().map(|v| a.iter().find(|(w, _)| w == v).map(|(_, x)| simplify(x)).unwrap_or_else(|| v.clone())).collect();
        let numeric = vals.iter().all(|v| eval_const(v).is_ok()) && vals.iter().any(has_float);
        let vals = if numeric {
            // a numeric solution from a large basis: refine it on the equations themselves
            match polish(&fs, vars, &vals) {
                Some(v) => v,
                None => continue,
            }
        } else {
            let pairs: Assign = vars.iter().cloned().zip(vals.iter().cloned()).collect();
            if !fs.iter().all(|f| satisfied(&crate::algebra::subs_many(f, &pairs))) {
                continue;
            }
            vals
        };
        if !vals.iter().zip(vars).all(|(s, v)| crate::assume::admits(v, s)) {
            continue;
        }
        if !out.iter().any(|o| o.iter().zip(&vals).all(|(a, b)| a == b || crate::algebra::is_zero(&(a - b)))) {
            out.push(vals);
        }
    }
    // a stable order: real numeric solutions by their values
    out.sort_by(|a, b| {
        let key = |v: &[Expr]| v.iter().map(|x| eval_const(x).map(|z| (z.re, z.im)).unwrap_or((f64::INFINITY, 0.0))).collect::<Vec<_>>();
        key(a).partial_cmp(&key(b)).unwrap_or(std::cmp::Ordering::Equal)
    });
    Ok(out)
}

/// The lexicographic Gröbner basis of a polynomial system with exact coefficients in two or
/// more unknowns (`None` when it is not such a system).
fn groebner_triangular(fs: &[Expr], vars: &[Expr]) -> Option<Result<(Vec<Expr>, bool), String>> {
    let live: Vec<Expr> = vars.iter().filter(|v| fs.iter().any(|f| !f.free_of(v))).cloned().collect();
    if fs.len() < 2 || live.len() < 2 || fs.iter().any(|f| f.symbols().iter().any(|s| !live.contains(s))) {
        return None;
    }
    Some(crate::gbasis::lex_basis(fs, &live))
}

/// A complex number of two arbitrary-precision floats.
#[derive(Clone)]
struct BigC(crate::bigfloat::BigFloat, crate::bigfloat::BigFloat);

impl BigC {
    fn add(&self, o: &BigC) -> BigC {
        BigC(self.0.add(&o.0), self.1.add(&o.1))
    }
    fn sub(&self, o: &BigC) -> BigC {
        BigC(self.0.sub(&o.0), self.1.sub(&o.1))
    }
    fn mul(&self, o: &BigC) -> BigC {
        BigC(self.0.mul(&o.0).sub(&self.1.mul(&o.1)), self.0.mul(&o.1).add(&self.1.mul(&o.0)))
    }
    fn div(&self, o: &BigC) -> Option<BigC> {
        let d = o.0.mul(&o.0).add(&o.1.mul(&o.1));
        let re = self.0.mul(&o.0).add(&self.1.mul(&o.1)).div(&d)?;
        let im = self.1.mul(&o.0).sub(&self.0.mul(&o.1)).div(&d)?;
        Some(BigC(re, im))
    }
    fn eval(p: &UPoly, z: &BigC, prec: u32) -> BigC {
        let zero = crate::bigfloat::BigFloat::zero(prec);
        p.0.iter().rev().fold(BigC(zero.clone(), zero.clone()), |acc, c| acc.mul(z).add(&BigC(crate::expr::num_to_big(c.clone(), prec), zero.clone())))
    }
}

/// Numeric solutions of a zero-dimensional lexicographic basis in shape position,
/// `{c₁x₁ + p₁(xₙ), …, cₙ₋₁xₙ₋₁ + pₙ₋₁(xₙ), pₙ(xₙ)}`, when `pₙ` has no exact roots to speak of
/// (degree above 4). Substituting a float root into the `pᵢ`, whose coefficients are often
/// hundreds of digits long, would cancel away every correct digit, so the roots are refined
/// and the `pᵢ` evaluated in enough decimal digits. `None` when the basis has another shape.
fn shape_solutions(gb: &[Expr], vars: &[Expr]) -> Option<Vec<Assign>> {
    let live: Vec<Expr> = vars.iter().filter(|v| gb.iter().any(|f| !f.free_of(v))).cloned().collect();
    let n = live.len();
    if n < 2 || gb.len() != n {
        return None;
    }
    let last = &live[n - 1];
    let others = &live[..n - 1];
    let pn = gb.iter().find(|g| others.iter().all(|v| g.free_of(v)))?;
    let pn = UPoly::from_expr(pn, last)?;
    if pn.deg() <= 4 || !pn.is_exact() {
        return None;
    }
    let (_, factors) = factor_upoly(&pn);
    let mut lin: Vec<(Num, UPoly)> = Vec::new();
    for v in others {
        let g = gb.iter().find(|g| !g.free_of(v) && others.iter().all(|w| w == v || g.free_of(w)))?;
        let c = coeffs(g, v)?;
        if c.len() != 2 {
            return None;
        }
        lin.push((c[1].as_num()?, UPoly::from_expr(&c[0], last)?));
    }
    let bits = std::iter::once(&pn).chain(lin.iter().map(|(_, p)| p)).flat_map(|p| p.0.iter()).map(|c| c.bits()).max().unwrap_or(0);
    let prec = 40 + (bits as u32) / 3;
    let big = |x: f64| crate::bigfloat::BigFloat::from_f64(x, prec);
    let mut out = Vec::new();
    // each irreducible factor once (a multiple root is one solution)
    for (f, _) in factors {
        // the other unknowns only matter modulo the factor (smaller numbers)
        let reduced: Vec<(Num, UPoly)> = lin.iter().map(|(c, p)| (c.clone(), p.divrem(&f).1)).collect();
        if f.deg() <= 4 {
            for r in solve(&f.to_expr(last), last).ok()? {
                let mut a: Assign = Vec::new();
                for (v, (c, p)) in others.iter().zip(&reduced) {
                    a.push((v.clone(), simplify(&(p.to_expr(&r) / Expr::num(c.neg())))));
                }
                a.push((last.clone(), r));
                out.push(a);
            }
            continue;
        }
        let df = f.deriv();
        for r in f.roots() {
            let mut z = BigC(big(r.re), big(r.im));
            for _ in 0..80 {
                let Some(step) = BigC::eval(&f, &z, prec).div(&BigC::eval(&df, &z, prec)) else { break };
                z = z.sub(&step);
                let (s, m) = (step.0.to_f64().hypot(step.1.to_f64()), z.0.to_f64().hypot(z.1.to_f64()));
                if s <= m.max(1e-300) * 10f64.powi(-(prec.min(300) as i32) + 10) || s == 0.0 {
                    break;
                }
            }
            let mut a: Assign = Vec::new();
            for (v, (c, p)) in others.iter().zip(&reduced) {
                let val = BigC::eval(p, &z, prec).div(&BigC(crate::expr::num_to_big(c.neg(), prec), crate::bigfloat::BigFloat::zero(prec)))?;
                a.push((v.clone(), big_complex_expr(&val)));
            }
            a.push((last.clone(), big_complex_expr(&z)));
            out.push(a);
        }
    }
    Some(out)
}

fn big_complex_expr(z: &BigC) -> Expr {
    let (re, im) = (z.0.to_f64(), z.1.to_f64());
    let im = if im.abs() <= 1e-14 * re.abs() { 0.0 } else { im };
    complex_expr(crate::eval::Complex::new(re, im))
}

fn has_float(e: &Expr) -> bool {
    let mut found = false;
    e.map(&mut |n| {
        if matches!(n.node(), Node::Num(Num::Float(_))) {
            found = true;
        }
        n.clone()
    });
    found
}

/// Refine a numeric solution of `fs` by a few Newton steps (values found by back-substitution
/// through a lexicographic basis with large coefficients lose digits). `None` when the result
/// does not satisfy the equations to a relative accuracy of 10⁻⁸ (measured against the size
/// of the terms).
fn polish(fs: &[Expr], vars: &[Expr], vals: &[Expr]) -> Option<Vec<Expr>> {
    use crate::eval::{eval_complex, Complex};
    let names: Vec<String> = vars.iter().map(|v| v.to_string()).collect();
    let mut z: Vec<Complex> = vals.iter().map(|v| eval_const(v).ok()).collect::<Option<_>>()?;
    let at = |e: &Expr, z: &[Complex]| eval_complex(e, &|s| names.iter().position(|n| n == s).map(|i| z[i]));
    let residual = |z: &[Complex]| -> Option<f64> {
        let mut worst = 0.0f64;
        for f in fs {
            let scale: f64 = f.terms().iter().map(|t| at(t, z).map(|c| c.abs()).unwrap_or(0.0)).sum();
            worst = worst.max(at(f, z).ok()?.abs() / (scale + 1e-300));
        }
        Some(worst)
    };
    if fs.len() == vars.len() {
        let jac: Vec<Vec<Expr>> = fs.iter().map(|f| vars.iter().map(|v| crate::calculus::diff(f, v)).collect()).collect();
        for _ in 0..6 {
            let r: Vec<Complex> = fs.iter().map(|f| at(f, &z)).collect::<Result<_, _>>().ok()?;
            let mut m: Vec<Vec<Complex>> = jac.iter().map(|row| row.iter().map(|d| at(d, &z)).collect::<Result<_, _>>()).collect::<Result<_, _>>().ok()?;
            let n = z.len();
            for (row, ri) in m.iter_mut().zip(&r) {
                row.push(*ri);
            }
            // Gaussian elimination with partial pivoting
            let mut ok = true;
            for c in 0..n {
                let p = (c..n).max_by(|&a, &b| m[a][c].abs().partial_cmp(&m[b][c].abs()).unwrap_or(std::cmp::Ordering::Equal)).unwrap();
                if m[p][c].abs() == 0.0 {
                    ok = false;
                    break;
                }
                m.swap(c, p);
                for i in c + 1..n {
                    let k = m[i][c].div(m[c][c]);
                    for j in c..=n {
                        let t = m[c][j];
                        m[i][j] = m[i][j].sub(k.mul(t));
                    }
                }
            }
            if !ok {
                break;
            }
            let mut dz = vec![Complex::ZERO; n];
            for i in (0..n).rev() {
                let mut s = m[i][n];
                for j in i + 1..n {
                    s = s.sub(m[i][j].mul(dz[j]));
                }
                dz[i] = s.div(m[i][i]);
            }
            if dz.iter().any(|d| !d.re.is_finite() || !d.im.is_finite()) {
                break;
            }
            let before = residual(&z)?;
            let next: Vec<Complex> = z.iter().zip(&dz).map(|(a, d)| a.sub(*d)).collect();
            if residual(&next)? > before {
                break;
            }
            z = next;
        }
    }
    // relative to the size of the terms, or absolutely tiny (a value that should be zero)
    let absolute = fs.iter().map(|f| at(f, &z).map(|c| c.abs())).try_fold(0.0f64, |m, r| r.map(|r| m.max(r))).ok()?;
    if residual(&z)? > 1e-8 && absolute > 1e-9 {
        return None;
    }
    Some(
        z.iter()
            .map(|c| {
                let im = if c.im.abs() < 1e-12 * (1.0 + c.re.abs()) { 0.0 } else { c.im };
                complex_expr(Complex::new(c.re, im))
            })
            .collect(),
    )
}

fn satisfied(e: &Expr) -> bool {
    let s = simplify(e);
    if s.is_zero() {
        return true;
    }
    match eval_const(&s) {
        Ok(z) => z.re.abs() < 1e-9 && z.im.abs() < 1e-9,
        Err(_) => crate::algebra::is_zero(&s),
    }
}

fn system_rec(fs: &[Expr], vars: &[Expr], depth: usize) -> Result<Vec<Assign>, String> {
    if depth > 12 {
        return Err("the system is too large to solve symbolically".into());
    }
    let fs: Vec<Expr> = fs.iter().map(numerator).filter(|f| !f.is_zero()).collect();
    let live: Vec<Expr> = vars.iter().filter(|v| fs.iter().any(|f| !f.free_of(v))).cloned().collect();
    // an equation without unknowns: consistent or not
    for f in &fs {
        if live.iter().all(|v| f.free_of(v)) && !satisfied(f) && f.is_constant() {
            return Ok(vec![]);
        }
    }
    if live.is_empty() {
        return Ok(vec![vec![]]);
    }
    let fs: Vec<Expr> = fs.into_iter().filter(|f| live.iter().any(|v| !f.free_of(v))).collect();
    let branch = |i: usize, v: &Expr, values: Vec<Expr>| -> Result<Vec<Assign>, String> {
        let rest_vars: Vec<Expr> = live.iter().filter(|w| *w != v).cloned().collect();
        let mut out = Vec::new();
        for val in values {
            let others: Vec<Expr> = fs.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, f)| subs(f, v, &val)).collect();
            for mut a in system_rec(&others, &rest_vars, depth + 1)? {
                let vv = simplify(&crate::algebra::subs_many(&val, &a));
                a.push((v.clone(), vv));
                out.push(a);
            }
        }
        Ok(out)
    };
    // 1. an equation linear in one unknown with a constant coefficient, then any linear one
    for want_const in [true, false] {
        for (i, f) in fs.iter().enumerate() {
            for v in &live {
                let Some(c) = coeffs(f, v).filter(|c| c.len() == 2) else { continue };
                if want_const && !c[1].is_constant() {
                    continue;
                }
                if c[1].is_zero() {
                    continue;
                }
                return branch(i, v, vec![simplify(&(c[0].neg() / c[1].clone()))]);
            }
        }
    }
    // 2. an equation in one unknown
    for (i, f) in fs.iter().enumerate() {
        let inside: Vec<&Expr> = live.iter().filter(|v| !f.free_of(v)).collect();
        if inside.len() == 1 {
            let v = inside[0].clone();
            return branch(i, &v, solve(f, &v)?);
        }
    }
    // 3. polynomial elimination by resultants
    let poly = fs.iter().all(|f| live.iter().all(|v| coeffs(f, v).is_some()));
    if poly && fs.len() >= 2 {
        // eliminate the unknown of lowest total degree in the equation of lowest degree
        let v = live
            .iter()
            .min_by_key(|v| fs.iter().filter_map(|f| degree_in(f, v)).filter(|&d| d > 0).min().unwrap_or(usize::MAX))
            .unwrap()
            .clone();
        let (i0, f0) = fs
            .iter()
            .enumerate()
            .filter(|(_, f)| !f.free_of(&v))
            .min_by_key(|(_, f)| degree_in(f, &v).unwrap_or(usize::MAX))
            .map(|(i, f)| (i, f.clone()))
            .unwrap();
        let mut reduced = Vec::new();
        for (j, f) in fs.iter().enumerate() {
            if j == i0 {
                continue;
            }
            if f.free_of(&v) {
                reduced.push(f.clone());
            } else {
                let r = resultant(&f0, f, &v)?;
                if r.size() > 4000 {
                    return Err("the resultants grow too large; try fewer unknowns or solve numerically".into());
                }
                reduced.push(crate::poly::factor(&r));
            }
        }
        if reduced.is_empty() {
            return Err(format!("the system is underdetermined: one equation is left for {} unknowns", live.len()));
        }
        let rest_vars: Vec<Expr> = live.iter().filter(|w| **w != v).cloned().collect();
        let mut out = Vec::new();
        for a in system_rec(&reduced, &rest_vars, depth + 1)? {
            let g = numerator(&crate::algebra::subs_many(&f0, &a));
            if g.free_of(&v) {
                continue;
            }
            for val in solve(&g, &v).unwrap_or_default() {
                let mut b = a.clone();
                b.push((v.clone(), val));
                out.push(b);
            }
        }
        return Ok(out);
    }
    // 4. solve some equation for some unknown (exp(x) == y, sin(x) == y/2)
    for (i, f) in fs.iter().enumerate() {
        for v in &live {
            if let Ok(vals) = solve(f, v) {
                if !vals.is_empty() && vals.iter().all(|x| x.free_of(v)) {
                    return branch(i, v, vals);
                }
            }
        }
    }
    Err("could not solve the system symbolically".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn x() -> Expr {
        Expr::sym("x")
    }

    #[test]
    fn nonlinear_systems() {
        let (x, y) = (x(), Expr::sym("y"));
        let show = |s: Vec<Vec<Expr>>| s.iter().map(|v| v.iter().map(|e| e.to_string()).collect::<Vec<_>>().join(", ")).collect::<Vec<_>>();
        // circle and line
        let s = solve_system(&[Expr::equation(x.powi(2) + y.powi(2), Expr::int(25)), Expr::equation(x.clone() - y.clone(), Expr::one())], &[x.clone(), y.clone()]).unwrap();
        assert_eq!(show(s), ["-3, -4", "4, 3"]);
        // two conics, by resultants
        let s = solve_system(&[x.powi(2) + y.powi(2) - Expr::int(4), x.clone() * y.clone() - Expr::one()], &[x.clone(), y.clone()]).unwrap();
        assert_eq!(s.len(), 4);
        // x*y = 6, x + y = 5
        let s = solve_system(&[x.clone() * y.clone() - Expr::int(6), x.clone() + y.clone() - Expr::int(5)], &[x.clone(), y.clone()]).unwrap();
        assert_eq!(show(s), ["2, 3", "3, 2"]);
        // non-polynomial: exp(x) = y, y = 2
        let s = solve_system(&[Expr::equation(x.exp(), y.clone()), Expr::equation(y.clone(), Expr::int(2))], &[x.clone(), y.clone()]).unwrap();
        assert_eq!(show(s), ["log(2), 2"]);
        // inconsistent
        let s = solve_system(&[x.powi(2) + y.powi(2) + Expr::one(), x.clone() - y.clone()], &[x.clone(), y.clone()]).unwrap();
        assert!(s.iter().all(|v| v.iter().any(|e| e.contains(&Expr::i()))));
    }

    fn sols(e: Expr) -> Vec<String> {
        let mut v: Vec<String> = solve(&e, &x()).unwrap().iter().map(|s| s.to_string()).collect();
        v.sort();
        v
    }

    fn check_roots(p: Expr) {
        for s in solve(&p, &x()).unwrap() {
            let v = eval_const(&subs(&p, &x(), &s)).unwrap();
            assert!(v.abs() < 1e-9, "{p} at {s} = {v:?}");
        }
    }

    #[test]
    fn polynomials() {
        assert_eq!(sols(Expr::int(2) * x() - Expr::int(3)), vec!["3/2"]);
        assert_eq!(sols(x().powi(2) - Expr::int(4)), vec!["-2", "2"]);
        assert_eq!(sols(x().powi(2) - Expr::int(2)), vec!["-sqrt(2)", "sqrt(2)"]);
        assert_eq!(sols(x().powi(2) + Expr::one()), vec!["-1i", "1i"]);
        assert_eq!(sols(x().powi(3) - Expr::int(6) * x().powi(2) + Expr::int(11) * x() - Expr::int(6)), vec!["1", "2", "3"]);
        assert_eq!(sols((x() - Expr::one()).powi(2)), vec!["1"]);
        check_roots(x().powi(3) - Expr::int(2)); // one real root, Cardano
        check_roots(x().powi(3) - Expr::int(3) * x() + Expr::one()); // three real roots
        check_roots(x().powi(4) - Expr::int(10) * x().powi(2) + Expr::one()); // biquadratic
        check_roots(x().powi(4) + Expr::int(4) * x() - Expr::int(1)); // Ferrari or numeric
        check_roots(x().powi(5) - x() + Expr::one()); // numeric
        assert_eq!(solve(&(x().powi(5) - x() + Expr::one()), &x()).unwrap().len(), 5);
    }

    #[test]
    fn symbolic_coefficients() {
        let (a, b, c) = (Expr::sym("a"), Expr::sym("b"), Expr::sym("c"));
        let s = solve(&(&a * &x() + &b), &x()).unwrap();
        assert_eq!(s[0].to_string(), "-b/a");
        let s = solve(&(&a * x().powi(2) + &b * x() + c.clone()), &x()).unwrap();
        assert_eq!(s.len(), 2);
        assert!(crate::algebra::is_zero(&subs(&(&a * x().powi(2) + &b * x() + c), &x(), &s[0])));
    }

    #[test]
    fn non_polynomial() {
        assert_eq!(sols(x().exp() - Expr::int(2)), vec!["log(2)"]);
        assert_eq!(sols(Expr::fun(Func::Sin, x()) - Expr::rat(1, 2)), vec!["5*pi/6", "pi/6"]);
        assert_eq!(sols(Expr::one() / x() - Expr::int(2)), vec!["1/2"]);
        assert_eq!(sols(Expr::equation(x().log(), Expr::int(1))), vec!["exp(1)"]);
    }

    #[test]
    fn linear_systems() {
        let y = Expr::sym("y");
        let e1 = Expr::equation(x() + y.clone(), Expr::int(3));
        let e2 = Expr::equation(x() - y.clone(), Expr::int(1));
        let s = solve_linear_system(&[e1, e2], &[x(), y.clone()]).unwrap();
        assert_eq!(s, vec![Expr::int(2), Expr::one()]);
        let a = Expr::sym("a");
        let s = solve_linear_system(&[&a * &x() + y.clone() - Expr::one(), x() - y.clone()], &[x(), y]).unwrap();
        assert_eq!(s[0].to_string(), "1/(a + 1)");
    }
}
