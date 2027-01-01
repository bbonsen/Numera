//! Differentiation, Taylor expansion and integration.

use crate::algebra::{cancel, coeffs, expand, expand_poly, numden, subs};
use crate::expr::{Const, Expr, Func, Node};
use crate::num::Num;
use crate::poly::{factor_upoly, UPoly};

// ------------------------------------------------------------------ derivative

/// `d e / d x`.
pub fn diff(e: &Expr, x: &Expr) -> Expr {
    if e == x {
        return Expr::one();
    }
    if e.free_of(x) {
        return Expr::zero();
    }
    match e.node() {
        Node::Num(_) | Node::Sym(_) | Node::Const(_) | Node::Big(_) => Expr::zero(),
        Node::Add(v) => Expr::add(v.iter().map(|t| diff(t, x)).collect()),
        Node::Mul(v) => {
            let mut terms = Vec::new();
            for i in 0..v.len() {
                let d = diff(&v[i], x);
                if d.is_zero() {
                    continue;
                }
                let mut f: Vec<Expr> = v.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, f)| f.clone()).collect();
                f.push(d);
                terms.push(Expr::mul(f));
            }
            Expr::add(terms)
        }
        Node::Pow(b, p) => {
            if p.free_of(x) {
                // p·b^(p-1)·b'
                Expr::mul(vec![p.clone(), Expr::pow(b.clone(), p - &Expr::one()), diff(b, x)])
            } else if b.free_of(x) {
                // b^p·log(b)·p'
                Expr::mul(vec![e.clone(), b.log(), diff(p, x)])
            } else {
                // b^p·(p'·log b + p·b'/b)
                e * &(diff(p, x) * b.log() + p * &diff(b, x) / b.clone())
            }
        }
        Node::Fun(f, u) => {
            let du = diff(u, x);
            let one = Expr::one();
            let outer = match f {
                Func::Sin => Expr::fun(Func::Cos, u.clone()),
                Func::Cos => Expr::fun(Func::Sin, u.clone()).neg(),
                Func::Tan => Expr::fun(Func::Tan, u.clone()).powi(2) + one,
                Func::Asin => (one - u.powi(2)).sqrt().recip(),
                Func::Acos => (one - u.powi(2)).sqrt().recip().neg(),
                Func::Atan => (u.powi(2) + one).recip(),
                Func::Sinh => Expr::fun(Func::Cosh, u.clone()),
                Func::Cosh => Expr::fun(Func::Sinh, u.clone()),
                Func::Tanh => one - Expr::fun(Func::Tanh, u.clone()).powi(2),
                Func::Log => u.recip(),
                Func::Abs => Expr::fun(Func::Sign, u.clone()),
                Func::Sign | Func::KroneckerDelta => Expr::zero(),
                Func::Heaviside => Expr::fun(Func::Dirac, u.clone()),
                Func::Dirac => Expr::ufun("dirac", u.clone(), 1),
                Func::Erf => Expr::int(2) / Expr::pi().sqrt() * u.powi(2).neg().exp(),
                Func::SinInt => Expr::fun(Func::Sin, u.clone()) / u.clone(),
                Func::CosInt => Expr::fun(Func::Cos, u.clone()) / u.clone(),
            };
            outer * du
        }
        Node::Eq(a, b) => Expr::equation(diff(a, x), diff(b, x)),
        Node::Rel(o, a, b) => Expr::relation(*o, diff(a, x), diff(b, x)),
        // chain rule: d/dx y^(k)(u) = y^(k+1)(u)·u'
        Node::Ufun(f, u, k) => Expr::ufun(f, u.clone(), k + 1) * diff(u, x),
        // a sum term by term
        Node::Pfun(f, us, ks) if crate::sum::is_symsum(f, us, ks) => {
            crate::sum::unevaluated(&diff(&us[0], x), &us[1], &us[2], &us[3])
        }
        // a root sum under the sum (the polynomial is free of x)
        Node::Pfun(f, us, ks) if crate::sum::is_rootsum(f, us, ks) && us[0].free_of(x) => {
            crate::sum::rootsum(&us[0], &us[1], &diff(&us[2], x))
        }
        // chain rule over every argument: Σ ∂f/∂u_i · u_i'
        Node::Pfun(f, us, ks) if crate::special::is_bessel(f) && us.len() == 2 && ks.iter().all(|&k| k == 0) => {
            let dx = crate::special::bessel_diff(f, &us[0], &us[1]) * diff(&us[1], x);
            if us[0].free_of(x) {
                dx
            } else {
                // no closed form in the order: keep ∂/∂ν
                dx + Expr::pfun(f, us.clone(), vec![1, 0]) * diff(&us[0], x)
            }
        }
        Node::Pfun(f, us, ks) => Expr::add(
            us.iter()
                .enumerate()
                .map(|(i, u)| {
                    let mut k = ks.clone();
                    k[i] += 1;
                    Expr::pfun(f, us.clone(), k) * diff(u, x)
                })
                .collect(),
        ),
    }
}

/// The `n`-th derivative.
pub fn diff_n(e: &Expr, x: &Expr, n: usize) -> Expr {
    (0..n).fold(e.clone(), |acc, _| diff(&acc, x))
}

// ------------------------------------------------------------------ Taylor

/// Taylor polynomial of `f` around `x = a` with terms up to `(x - a)^(order - 1)`
/// (MATLAB's convention: the default order 6 gives terms through the fifth power).
pub fn taylor(f: &Expr, x: &Expr, a: &Expr, order: usize) -> Result<Expr, String> {
    // abs, sign and heaviside have no derivative where their argument vanishes
    if let Some(g) = kink_at(f, x, a) {
        return Err(format!("{g} is not differentiable at {x} = {a}, so it has no Taylor series there"));
    }
    let mut d = f.clone();
    let mut terms = Vec::new();
    let mut fact = Num::ONE;
    let h = x - a;
    for k in 0..order {
        if k > 0 {
            d = diff(&d, x);
            fact = fact.mul(Num::int(k as i128));
        }
        let c = cancel(&subs(&d, x, a));
        if has_infinity(&c) || has_nan(&c) {
            // a removable singularity such as sin(x)/x: expand by series instead
            return crate::limit::power_series(f, x, a, order)
                .map_err(|m| format!("the expression is singular at {x} = {a}, so it has no Taylor series there ({m})"));
        }
        terms.push(Expr::num(fact.recip()) * c * h.powi(k as i128));
    }
    Ok(Expr::add(terms))
}

/// A sub-expression `abs(u)`, `sign(u)` or `heaviside(u)` with `u = 0` at `x = a`.
fn kink_at(e: &Expr, x: &Expr, a: &Expr) -> Option<Expr> {
    if let Node::Fun(Func::Abs | Func::Sign | Func::Heaviside, u) = e.node() {
        if !u.free_of(x) && crate::algebra::is_zero(&subs(u, x, a)) {
            return Some(e.clone());
        }
    }
    e.args().iter().find_map(|c| kink_at(c, x, a))
}

/// The arguments of `abs`, `sign` and `heaviside` in `e` that depend on `x`.
fn kink_args(e: &Expr, x: &Expr, out: &mut Vec<Expr>) {
    if let Node::Fun(Func::Abs | Func::Sign | Func::Heaviside, u) = e.node() {
        if !u.free_of(x) && !out.contains(u) {
            out.push(u.clone());
        }
    }
    for c in e.args() {
        kink_args(&c, x, out);
    }
}

/// `∫ₐᵇ e dx` for `e` with `abs`, `sign` or `heaviside` of `x`: split `[a, b]` where their
/// arguments change sign, and on each piece replace them by their value there (`abs(u)` by
/// `±u`). `None` when there is nothing to split or a sign cannot be found.
fn split_at_kinks(e: &Expr, x: &Expr, a: &Expr, b: &Expr, lo: f64, hi: f64) -> Option<Result<Expr, String>> {
    let mut args = Vec::new();
    kink_args(e, x, &mut args);
    if args.is_empty() {
        return None;
    }
    let mut cuts: Vec<(f64, Expr)> = Vec::new();
    for u in &args {
        for r in crate::solve::solve(&Expr::equation(u.clone(), Expr::zero()), x).ok()? {
            let Ok(z) = crate::eval::eval_const(&r) else { continue };
            if z.im == 0.0 && z.re > lo && z.re < hi && !cuts.iter().any(|(v, _)| (v - z.re).abs() < 1e-12) {
                cuts.push((z.re, r));
            }
        }
    }
    cuts.sort_by(|p, q| p.0.total_cmp(&q.0));
    let mut pts = vec![(lo, a.clone())];
    pts.extend(cuts);
    pts.push((hi, b.clone()));
    let mut total = Vec::new();
    for w in pts.windows(2) {
        let mid = Expr::float((w[0].0 + w[1].0) / 2.0);
        let piece = e.map(&mut |n: &Expr| match n.node() {
            Node::Fun(f @ (Func::Abs | Func::Sign | Func::Heaviside), u) if !u.free_of(x) => {
                let s = crate::eval::eval_const(&subs(u, x, &mid)).ok().filter(|z| z.im == 0.0 && z.re != 0.0).map(|z| z.re.signum());
                match (f, s) {
                    (Func::Abs, Some(s)) => u * &Expr::int(s as i128),
                    (Func::Sign, Some(s)) => Expr::int(s as i128),
                    (Func::Heaviside, Some(s)) => Expr::int(if s > 0.0 { 1 } else { 0 }),
                    _ => n.clone(),
                }
            }
            _ => n.clone(),
        });
        let mut left = Vec::new();
        kink_args(&piece, x, &mut left);
        if !left.is_empty() {
            return None;
        }
        match definite(&piece, x, &w[0].1, &w[1].1) {
            Ok(v) => total.push(v),
            Err(m) => return Some(Err(m)),
        }
    }
    Some(Ok(crate::algebra::simplify(&Expr::add(total))))
}

fn has_nan(e: &Expr) -> bool {
    match e.node() {
        Node::Num(n) => n.to_f64().is_nan(),
        _ => e.args().iter().any(has_nan),
    }
}

fn has_infinity(e: &Expr) -> bool {
    match e.node() {
        Node::Num(n) => !n.to_f64().is_finite(),
        _ => e.args().iter().any(has_infinity),
    }
}

// ------------------------------------------------------------------ integration

/// Wall-clock limit for the GCDs of the integration heuristics.
const HEURISTICS_TIME: std::time::Duration = std::time::Duration::from_secs(3);

/// An antiderivative of `e` with respect to `x`, or `None` when no closed form was found.
/// Handles polynomials, rational functions with rational coefficients (partial fractions),
/// elementary functions of linear arguments, products of polynomials with `exp`, `sin`,
/// `cos` and `log` (by parts), and substitution `∫ g(u(x))·u'(x) dx`; then, for towers of
/// exponentials, logarithms and arctangents, the Risch algorithm ([`crate::risch`]).
pub fn integrate(e: &Expr, x: &Expr) -> Option<Expr> {
    // the heuristics first (fast, tidy results), with a time limit on their GCDs so that
    // a hard case still reaches the Risch algorithm
    let outer = crate::mpoly::deadline();
    if outer.is_none() {
        crate::mpoly::set_deadline(Some(std::time::Instant::now() + HEURISTICS_TIME));
    }
    let h = integrate_depth(e, x, 0);
    if outer.is_none() {
        crate::mpoly::set_deadline(None);
    }
    let risch = || match crate::risch::risch(e, x) {
        crate::risch::Verdict::Found(f) => Some(f),
        _ => None,
    };
    // exact first: an answer with floats (numeric roots) for an exact integrand gives way
    // to an exact one from the Risch algorithm (a `rootsum` over the roots), if it has one
    let h = match h {
        Some(f) if has_float(&f) && !has_float(e) => risch().filter(|g| !has_float(g)).or(Some(f)),
        h => h,
    };
    let f = h.or_else(risch)?;
    // a numeric guard: the derivative must give the integrand back
    (crate::check::antiderivative(e, &f, x) != Some(false)).then_some(f)
}

/// Whether `e` has a floating-point number in it.
fn has_float(e: &Expr) -> bool {
    match e.node() {
        Node::Num(n) => !n.is_exact(),
        _ => e.args().iter().any(has_float),
    }
}

pub(crate) fn integrate_depth(e: &Expr, x: &Expr, depth: usize) -> Option<Expr> {
    if depth > 6 || crate::mpoly::over() {
        return None;
    }
    if e.free_of(x) {
        return Some(e * x);
    }
    if let Node::Add(v) = e.node() {
        let (mut out, mut failed) = (Vec::new(), Vec::new());
        for t in v {
            match integrate_depth(t, x, depth + 1) {
                Some(r) => out.push(r),
                None => failed.push(t.clone()),
            }
        }
        if failed.is_empty() {
            return Some(Expr::add(out));
        }
        return integrate_together(failed, x, depth).map(|r| Expr::add(out) + r);
    }
    // constant factors
    let (mut c, mut g) = (Vec::new(), Vec::new());
    for f in e.factors() {
        if f.free_of(x) {
            c.push(f)
        } else {
            g.push(f)
        }
    }
    let g = Expr::mul(g);
    let c = Expr::mul(c);
    let r = table(&g, x)
        .or_else(|| crate::integrate::early(&g, x, depth))
        .or_else(|| by_parts(&g, x, depth))
        .or_else(|| rational(&g, x))
        .or_else(|| substitution(&g, x, depth))
        .or_else(|| crate::integrate::heuristics(&g, x, depth))
        .or_else(|| {
            let ex = expand(&g);
            (ex != g && matches!(ex.node(), Node::Add(_))).then(|| integrate_depth(&ex, x, depth + 1)).flatten()
        })?;
    Some(c * r)
}

/// Terms that do not integrate one by one may together: split those with a log or inverse
/// trigonometric factor by parts and add up the remainders (`e^x·log(x) + e^x/x`), or put
/// them over one denominator (`e^x/x − e^x/x²`).
fn integrate_together(terms: Vec<Expr>, x: &Expr, depth: usize) -> Option<Expr> {
    if depth > 3 || terms.len() < 2 && !terms.iter().any(|t| crate::integrate::parts_split(t, x, depth).is_some()) {
        return None;
    }
    let (mut done, mut rest) = (Vec::new(), Vec::new());
    for t in &terms {
        match crate::integrate::parts_split(t, x, depth) {
            Some((a, r)) => {
                done.push(a);
                rest.push(r.neg());
            }
            None => rest.push(t.clone()),
        }
    }
    let rest = crate::algebra::simplify(&cancel(&Expr::add(rest)));
    if rest.is_zero() {
        return Some(Expr::add(done));
    }
    if done.is_empty() && matches!(rest.node(), Node::Add(_)) {
        return None; // nothing combined
    }
    let r = integrate_depth(&rest, x, depth + 1)?;
    Some(Expr::add(done) + r)
}

/// `u = a·x + b` with `a`, `b` free of `x`: returns `a`.
fn linear_coeff(u: &Expr, x: &Expr) -> Option<Expr> {
    let c = coeffs(u, x)?;
    (c.len() == 2).then(|| c[1].clone())
}

fn table(g: &Expr, x: &Expr) -> Option<Expr> {
    if g == x {
        return Some(x.powi(2) / Expr::int(2));
    }
    match g.node() {
        Node::Pow(b, n) if *n == Expr::int(2) && matches!(b.node(), Node::Fun(Func::Sin | Func::Cos, _)) => {
            // sin² and cos² of a linear argument
            if let Node::Fun(f @ (Func::Sin | Func::Cos), u) = b.node() {
                let a = linear_coeff(u, x)?;
                let s2 = Expr::fun(Func::Sin, Expr::int(2) * u.clone()) / (Expr::int(4) * a);
                let half = x / &Expr::int(2);
                return Some(if *f == Func::Sin { half - s2 } else { half + s2 });
            }
            None
        }
        Node::Pow(b, n) if b.free_of(x) => {
            // b^u, u linear
            let a = linear_coeff(n, x)?;
            if matches!(b.node(), Node::Const(Const::E)) {
                return Some(g / &a);
            }
            Some(g / &(a * b.log()))
        }
        Node::Pow(b, n) if n.free_of(x) => {
            let a = linear_coeff(b, x)?;
            if *n == Expr::int(-1) {
                return Some(b.log() / a);
            }
            let n1 = n + &Expr::one();
            Some(Expr::pow(b.clone(), n1.clone()) / (n1 * a))
        }
        Node::Fun(f, u) => {
            let a = linear_coeff(u, x)?;
            let one = Expr::one();
            let r = match f {
                Func::Sin => Expr::fun(Func::Cos, u.clone()).neg(),
                Func::Cos => Expr::fun(Func::Sin, u.clone()),
                Func::Tan => Expr::fun(Func::Cos, u.clone()).log().neg(),
                Func::Sinh => Expr::fun(Func::Cosh, u.clone()),
                Func::Cosh => Expr::fun(Func::Sinh, u.clone()),
                Func::Tanh => Expr::fun(Func::Cosh, u.clone()).log(),
                Func::Log => u * &u.log() - u.clone(),
                Func::Atan => u * &Expr::fun(Func::Atan, u.clone()) - (u.powi(2) + one).log() / Expr::int(2),
                Func::Asin => u * &Expr::fun(Func::Asin, u.clone()) + (one - u.powi(2)).sqrt(),
                Func::Acos => u * &Expr::fun(Func::Acos, u.clone()) - (one - u.powi(2)).sqrt(),
                Func::Sign => u * &Expr::fun(Func::Sign, u.clone()),
                Func::Abs => u * &Expr::fun(Func::Abs, u.clone()) / Expr::int(2),
                Func::Heaviside => u * &Expr::fun(Func::Heaviside, u.clone()),
                Func::Dirac => Expr::fun(Func::Heaviside, u.clone()),
                Func::KroneckerDelta => return None,
                Func::Erf => u * &Expr::fun(Func::Erf, u.clone()) + u.powi(2).neg().exp() / Expr::pi().sqrt(),
                Func::SinInt => u * &Expr::fun(Func::SinInt, u.clone()) + Expr::fun(Func::Cos, u.clone()),
                Func::CosInt => u * &Expr::fun(Func::CosInt, u.clone()) - Expr::fun(Func::Sin, u.clone()),
            };
            Some(r / a)
        }
        Node::Mul(v) if v.len() == 2 => {
            // sin(a x)/x = d/dx sinint(a x), cos(a x)/x = d/dx cosint(a x)
            for (p, q) in [(&v[0], &v[1]), (&v[1], &v[0])] {
                if let (Node::Pow(b, k), Node::Fun(f @ (Func::Sin | Func::Cos), u)) = (p.node(), q.node()) {
                    if b == x && k.as_num().is_some_and(|k| k.is_minus_one()) && linear_coeff(u, x).is_some() && subs(u, x, &Expr::zero()).is_zero() {
                        return Some(Expr::fun(if *f == Func::Sin { Func::SinInt } else { Func::CosInt }, u.clone()));
                    }
                }
            }
            // sin(u)·cos(u) = sin(u)²/2 / a
            if let (Node::Fun(Func::Cos, u1), Node::Fun(Func::Sin, u2)) = (v[0].node(), v[1].node()) {
                if u1 == u2 {
                    let a = linear_coeff(u1, x)?;
                    return Some(Expr::fun(Func::Sin, u1.clone()).powi(2) / (Expr::int(2) * a));
                }
            }
            None
        }
        _ => None,
    }
}

/// `∫ p(x)·h(u) dx` with `p` a polynomial and `h` one of `exp`, `sin`, `cos`, `sinh`,
/// `cosh` of a linear `u` (repeated integration by parts), or `h = log(u)`.
fn by_parts(g: &Expr, x: &Expr, depth: usize) -> Option<Expr> {
    let fs = g.factors();
    if fs.len() < 2 {
        return None;
    }
    for i in 0..fs.len() {
        let h = &fs[i];
        let p = Expr::mul(fs.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, f)| f.clone()).collect());
        let Some(pc) = coeffs(&p, x) else { continue };
        if pc.len() < 2 {
            continue;
        }
        let deg = pc.len() - 1;
        let is_kernel = match h.node() {
            Node::Pow(b, u) => matches!(b.node(), Node::Const(Const::E)) && linear_coeff(u, x).is_some(),
            Node::Fun(Func::Sin | Func::Cos | Func::Sinh | Func::Cosh, u) => linear_coeff(u, x).is_some(),
            Node::Fun(Func::Log, _) => true,
            _ => false,
        };
        if !is_kernel {
            continue;
        }
        if let Node::Fun(Func::Log, u) = h.node() {
            // ∫ p·log u = P·log u − ∫ P·u'/u
            let big_p = integrate_depth(&p, x, depth + 1)?;
            let rest = integrate_depth(&cancel(&(big_p.clone() * diff(u, x) / u.clone())), x, depth + 1)?;
            return Some(big_p * h.clone() - rest);
        }
        // tabular integration: Σ (-1)^k p^(k) · H_{k+1}, H_{k+1} the (k+1)-fold antiderivative of h
        let mut out = Vec::new();
        let mut dp = p.clone();
        let mut hk = h.clone();
        for k in 0..=deg {
            hk = table(&hk, x).or_else(|| integrate_depth(&hk, x, depth + 1))?;
            let s = if k % 2 == 0 { Expr::one() } else { Expr::int(-1) };
            out.push(s * dp.clone() * hk.clone());
            dp = diff(&dp, x);
        }
        return Some(Expr::add(out));
    }
    None
}

/// `∫ g(u(x))·u'(x) dx = G(u)`: try each sub-expression as `u`.
fn substitution(g: &Expr, x: &Expr, depth: usize) -> Option<Expr> {
    let mut cands: Vec<Expr> = Vec::new();
    fn walk(e: &Expr, out: &mut Vec<Expr>) {
        match e.node() {
            Node::Fun(_, a) => {
                out.push(e.clone());
                out.push(a.clone());
            }
            Node::Pow(b, p) => {
                out.push(b.clone());
                out.push(p.clone());
                // e^(a + b): try e^a and e^b too (e^(x + e^x) = e^(e^x)·e^x)
                if matches!(b.node(), Node::Const(Const::E)) && matches!(p.node(), Node::Add(_)) {
                    out.extend(p.terms().iter().map(|t| t.exp()));
                }
            }
            _ => {}
        }
        for c in e.args() {
            walk(&c, out);
        }
    }
    walk(g, &mut cands);
    let t = Expr::sym("\u{1d461}"); // a private symbol that does not clash with user names
    let mut seen = Vec::new();
    for u in cands {
        if u.free_of(x) || u == *x || seen.contains(&u) || linear_coeff(&u, x).is_some() {
            continue;
        }
        seen.push(u.clone());
        let du = diff(&u, x);
        if du.is_zero() {
            continue;
        }
        let q = cancel(&(g / &du));
        let qt = subs(&q, &u, &t);
        if qt.free_of(x) {
            let r = integrate_depth(&qt, &t, depth + 1)?;
            return Some(subs(&r, &t, &u));
        }
        // u = x^k: replace remaining powers of x via x = u^(1/k) is not attempted
    }
    None
}

/// Partial fractions for a rational function with rational coefficients.
fn rational(g: &Expr, x: &Expr) -> Option<Expr> {
    let (n, d) = numden(&cancel(g));
    if d.free_of(x) {
        let p = UPoly::from_expr(&expand_poly(&n), x)?;
        let p = p.scale(d.as_num()?.recip());
        return Some(poly_integral(&p, x));
    }
    let pn = UPoly::from_expr(&expand_poly(&n), x)?;
    let pd = UPoly::from_expr(&expand_poly(&d), x)?;
    if !pn.is_exact() || !pd.is_exact() {
        return None;
    }
    let (q, r) = pn.divrem(&pd);
    let mut out = vec![poly_integral(&q, x)];
    if r.is_zero() {
        return Some(Expr::add(out));
    }
    let (c, fs) = factor_upoly(&pd);
    if fs.iter().any(|(f, _)| f.deg() > 2) {
        return None;
    }
    // r / (c·Π f^m) = Σ_i Σ_j (A_ij x^? ...)/f_i^j : unknown basis polynomials
    let monic: Vec<(UPoly, usize)> = fs.iter().map(|(f, m)| (f.monic(), *m)).collect();
    let mut dm = UPoly::constant(Num::ONE);
    for (f, m) in &monic {
        for _ in 0..*m {
            dm = dm.mul(f);
        }
    }
    // pd = k·dm
    let k = pd.lc();
    let r = r.scale(k.recip()); // now integrate r/dm
    let mut basis: Vec<(usize, usize, usize, UPoly)> = Vec::new(); // (factor, j, power of x, polynomial)
    for (i, (f, m)) in monic.iter().enumerate() {
        let mut fj = UPoly::constant(Num::ONE);
        for j in 1..=*m {
            fj = fj.mul(f);
            let b = dm.divrem(&fj).0;
            for xp in 0..f.deg() {
                let mut bx = b.clone();
                for _ in 0..xp {
                    bx = bx.mul(&UPoly::linear(Num::ONE, Num::ZERO));
                }
                basis.push((i, j, xp, bx));
            }
        }
    }
    let n_unk = basis.len();
    if n_unk != dm.deg() {
        return None;
    }
    // linear system: Σ c_u basis_u = r, coefficient by coefficient
    let mut a: Vec<Vec<Num>> = (0..n_unk)
        .map(|row| {
            let mut v: Vec<Num> = basis.iter().map(|(_, _, _, b)| b.0.get(row).cloned().unwrap_or(Num::ZERO)).collect();
            v.push(r.0.get(row).cloned().unwrap_or(Num::ZERO));
            v
        })
        .collect();
    let sol = solve_rational_system(&mut a)?;
    let _ = c;
    // integrate each partial fraction
    let mut idx = 0;
    for (f, m) in monic.iter() {
        for j in 1..=*m {
            let fe = f.to_expr(x);
            if f.deg() == 1 {
                let a_ = Expr::num(<Num as Clone>::clone(&sol[idx]));
                idx += 1;
                if a_.is_zero() {
                    continue;
                }
                if j == 1 {
                    out.push(a_ * fe.log());
                } else {
                    let p = 1 - j as i128;
                    out.push(a_ * fe.powi(p) / Expr::int(p));
                }
            } else {
                let (cc, bb) = (<Num as Clone>::clone(&sol[idx]), <Num as Clone>::clone(&sol[idx + 1])); // constant term, x coefficient
                idx += 2;
                out.push(quadratic_term(bb, cc, f, j, x));
            }
        }
    }
    Some(Expr::add(out))
}

fn poly_integral(p: &UPoly, x: &Expr) -> Expr {
    Expr::add(p.0.iter().enumerate().map(|(i, c)| Expr::num(c.div(Num::int(i as i128 + 1))) * x.powi(i as i128 + 1)).collect())
}

/// `∫ (B x + C) / (x² + p x + q)^j dx` for an irreducible quadratic.
fn quadratic_term(b: Num, c: Num, f: &UPoly, j: usize, x: &Expr) -> Expr {
    let (q, p) = (f.0[0].clone(), f.0[1].clone());
    let fe = f.to_expr(x);
    let mut out = Vec::new();
    // B x + C = B/2 (2x + p) + (C - B p/2)
    let half_b = b.div(Num::int(2));
    if !b.is_zero() {
        if j == 1 {
            out.push(Expr::num(half_b.clone()) * fe.log());
        } else {
            let e = 1 - j as i128;
            out.push(Expr::num(half_b.clone()) * fe.powi(e) / Expr::int(e));
        }
    }
    let rest = c.sub(half_b.mul(&p));
    if !rest.is_zero() {
        out.push(Expr::num(rest) * inv_quadratic_power(p, q, j, x));
    }
    Expr::add(out)
}

/// `∫ dx / (x² + p x + q)^j` by the reduction formula.
fn inv_quadratic_power(p: Num, q: Num, j: usize, x: &Expr) -> Expr {
    let dn = Num::int(4).mul(&q).sub(p.clone().mul(&p));
    let disc = Expr::num(dn.clone());
    let fe = x.powi(2) + Expr::num(p.clone()) * x.clone() + Expr::num(q.clone());
    let lin = Expr::int(2) * x.clone() + Expr::num(p.clone());
    if j == 1 && dn.is_negative() {
        // irrational real roots: log((2x + p − s)/(2x + p + s))/s with s = √(p² − 4q)
        let s = disc.neg().sqrt();
        return ((lin.clone() - s.clone()).log() - (lin + s.clone()).log()) / s;
    }
    if j == 1 {
        let s = disc.sqrt();
        return Expr::int(2) / s.clone() * Expr::fun(Func::Atan, lin / s);
    }
    let jm = Expr::int(j as i128 - 1);
    let first = lin / (jm.clone() * disc.clone() * fe.powi(j as i128 - 1));
    let k = Expr::int(2 * (2 * j as i128 - 3)) / (jm * disc);
    first + k * inv_quadratic_power(p, q, j - 1, x)
}

/// Solve an augmented rational system in place (Gauss–Jordan); `None` if singular.
pub fn solve_rational_system(a: &mut [Vec<Num>]) -> Option<Vec<Num>> {
    let n = a.len();
    for col in 0..n {
        let piv = (col..n).find(|&r| !a[r][col].is_zero())?;
        a.swap(col, piv);
        let pv = a[col][col].clone();
        for v in a[col].iter_mut() {
            *v = v.div(&pv);
        }
        for r in 0..n {
            if r != col && !a[r][col].is_zero() {
                let f = a[r][col].clone();
                let pivot_row = a[col].clone();
                for (v, p) in a[r].iter_mut().zip(pivot_row) {
                    *v = v.sub(f.mul(p));
                }
            }
        }
    }
    Some(a.iter().map(|row| row[n].clone()).collect())
}

/// Definite integral `∫_a^b e dx` via an antiderivative.
pub fn integrate_definite(e: &Expr, x: &Expr, a: &Expr, b: &Expr) -> Option<Expr> {
    definite(e, x, a, b).ok()
}

/// `∫_a^b e dx` by the antiderivative, with limits at infinite or singular endpoints
/// (improper integrals); an error says why there is no value (divergent, a pole inside).
///
/// With numeric limits the interval is split at every point inside it where the integrand
/// or the antiderivative may be singular or jump (the zeros of denominators and of the
/// arguments of `log` and `tan`, periodic families included), and the pieces are summed
/// from one-sided limits. A numeric value is checked against quadrature before it is
/// returned.
pub fn definite(e: &Expr, x: &Expr, a: &Expr, b: &Expr) -> Result<Expr, String> {
    match definite_core(e, x, a, b)? {
        Improper::Value(r) => Ok(r),
        Improper::Infinite(_, m) | Improper::Undefined(m) => Err(m),
    }
}

/// `∫_a^b e dx` as MATLAB gives it: `Inf` or `-Inf` when every piece that diverges
/// diverges the same way (`∫_{−1}^{1} dx/x² = Inf`, `∫_1^∞ dx/x = Inf`), `NaN` when
/// pieces diverge both ways (`∫_{−1}^{1} dx/x`, `∫_0^2 tan(x)`).
pub fn definite_value(e: &Expr, x: &Expr, a: &Expr, b: &Expr) -> Result<Expr, String> {
    match definite_core(e, x, a, b)? {
        Improper::Value(r) => Ok(r),
        Improper::Infinite(s, _) => Ok(Expr::float(if s > 0 { f64::INFINITY } else { f64::NEG_INFINITY })),
        Improper::Undefined(_) => Ok(Expr::float(f64::NAN)),
    }
}

/// What [`definite_core`] found.
enum Improper {
    Value(Expr),
    /// Diverges to `±∞` (the sign), with the message for [`definite`].
    Infinite(i8, String),
    /// Pieces that diverge in both directions.
    Undefined(String),
}

/// The sign of the divergence of `Σ parts` when each part is a real number or `±∞`:
/// `Some(Ok(s))` when all infinite parts have the sign `s`, `Some(Err(()))` when they
/// differ, None when a part is not such a number.
fn divergence(parts: &[Expr]) -> Option<Result<i8, ()>> {
    let mut sign = 0i8;
    for p in parts {
        // log of a negative number has a finite imaginary part: only the real part diverges
        let z = crate::eval::eval_const(p).ok()?;
        if z.re.is_nan() || z.im.is_nan() || z.im.is_infinite() {
            return None;
        }
        if z.re.is_infinite() {
            let s = if z.re > 0.0 { 1 } else { -1 };
            if sign != 0 && sign != s {
                return Some(Err(()));
            }
            sign = s;
        }
    }
    (sign != 0).then_some(Ok(sign))
}

fn definite_core(e: &Expr, x: &Expr, a: &Expr, b: &Expr) -> Result<Improper, String> {
    use crate::limit::{limit, Dir};
    let num = |v: &Expr| crate::eval::eval_const(v).ok().filter(|z| z.im == 0.0 && !z.re.is_nan()).map(|z| z.re);
    let (av, bv) = (num(a), num(b));
    if let (Some(p), Some(q)) = (av, bv) {
        if p > q {
            return Ok(match definite_core(e, x, b, a)? {
                Improper::Value(r) => Improper::Value(r.neg()),
                Improper::Infinite(s, m) => Improper::Infinite(-s, m),
                u => u,
            });
        }
        if p == q {
            return Ok(Improper::Value(Expr::zero()));
        }
    }
    let Some(f) = integrate(e, x) else {
        if let (Some(lo), Some(hi)) = (av, bv) {
            if let Some(r) = split_at_kinks(e, x, a, b, lo, hi) {
                return r.map(Improper::Value);
            }
        }
        return Err(format!("could not find an antiderivative of {e}"));
    };
    let breaks = match (av, bv) {
        (Some(lo), Some(hi)) => breakpoints(e, &f, x, lo, hi)?,
        _ => Vec::new(),
    };
    let singular = std::cell::RefCell::new(None);
    let side = |v: &Expr, dir: Dir| -> Result<Expr, String> {
        let r = limit(&f, x, v, dir)?;
        if has_infinity(&r) || has_nan(&r) {
            singular.borrow_mut().get_or_insert_with(|| format!("the integrand is singular at {x} = {v} inside the interval, so the integral does not converge"));
        }
        Ok(r)
    };
    let end = |v: &Expr, dir: Dir| -> Result<Expr, String> {
        if has_infinity(v) {
            return limit(&f, x, v, Dir::Both);
        }
        let direct = subs(&f, x, v);
        // 0^(a + 1) is 0, ∞ or undefined by the sign of a + 1: that needs the limit
        fn zero_power(e: &Expr) -> bool {
            match e.node() {
                Node::Pow(b, p) if b.is_zero() && p.as_num().is_none() => true,
                _ => e.args().iter().any(zero_power),
            }
        }
        if !has_infinity(&direct) && !has_nan(&direct) && !zero_power(&direct) {
            return Ok(direct);
        }
        if zero_power(&direct) && !has_infinity(&direct) && !has_nan(&direct) {
            // 0^p = 0 when p > 0 is known (assume(a > -1) for ∫_0^1 x^a); otherwise the
            // limit decides, and says when the sign is unknown
            let mut known = true;
            let d = direct.map(&mut |y: &Expr| match y.node() {
                Node::Pow(b, p) if b.is_zero() && p.as_num().is_none() => {
                    if crate::assume::decide(&Expr::relation(crate::expr::Cmp::Gt, p.clone(), Expr::zero())) == Some(true) {
                        Expr::zero()
                    } else {
                        known = false;
                        y.clone()
                    }
                }
                _ => y.clone(),
            });
            if known {
                return Ok(crate::algebra::simplify(&d));
            }
        }
        limit(&f, x, v, dir)
    };
    let upper_left = !matches!(crate::eval::eval_const(&(b - a)), Ok(z) if z.re < 0.0);
    let (db, da) = if upper_left { (Dir::Left, Dir::Right) } else { (Dir::Right, Dir::Left) };
    // F(b−) − F(p_m+) + Σ (F(p_k−) − F(p_(k−1)+)) + … − F(a+)
    let mut parts = vec![end(b, db)?, end(a, da)?.neg()];
    for p in &breaks {
        parts.push(side(p, Dir::Left)?);
        parts.push(side(p, Dir::Right)?.neg());
    }
    if let Some(m) = singular.borrow().clone() {
        // a pole inside: the pieces on its two sides diverge the same way or not
        return Ok(match divergence(&parts) {
            Some(Ok(s)) => Improper::Infinite(s, m),
            Some(Err(())) => Improper::Undefined(m),
            None => return Err(m),
        });
    }
    let r = Expr::add(parts.clone());
    if has_nan(&r) {
        // ∞ − ∞ from two endpoints (∫ x/(x² + 1) over ℝ), or no limit at all
        if let Some(Err(())) = divergence(&parts) {
            return Ok(Improper::Undefined("the integral diverges at both ends in opposite directions".into()));
        }
        return Ok(Improper::Undefined("the integral has no limit at an endpoint (it oscillates)".into()));
    }
    if has_infinity(&r) {
        let m = format!("the integral diverges (it is {})", crate::algebra::simplify(&r));
        return Ok(match divergence(&parts) {
            Some(Ok(s)) => Improper::Infinite(s, m),
            Some(Err(())) => Improper::Undefined(m),
            None => return Err(m),
        });
    }
    let r = crate::algebra::simplify(&r);
    if crate::check::definite(e, x, a, b, &r) == Some(false) {
        return Err(format!("the result {r} from the antiderivative {f} disagrees with numeric quadrature"));
    }
    Ok(Improper::Value(r))
}

/// The points strictly inside `(lo, hi)` where the integrand `e` or its antiderivative `f`
/// may be singular or jump: zeros of denominators and of the arguments of `log`, and the
/// poles of `tan` (`cos(u) = 0`), with periodic families enumerated. Sorted, exact.
fn breakpoints(e: &Expr, f: &Expr, x: &Expr, lo: f64, hi: f64) -> Result<Vec<Expr>, String> {
    fn walk(e: &Expr, x: &Expr, out: &mut Vec<Expr>) {
        if e.free_of(x) {
            return;
        }
        match e.node() {
            Node::Pow(b, p) if p.as_num().is_some_and(|n| n.is_negative()) => out.push(b.clone()),
            Node::Fun(Func::Log, u) => out.push(u.clone()),
            Node::Fun(Func::Tan, u) => out.push(Expr::fun(Func::Cos, u.clone())),
            _ => {}
        }
        for c in e.args() {
            walk(&c, x, out);
        }
    }
    let mut zero_sets = Vec::new();
    walk(e, x, &mut zero_sets);
    walk(f, x, &mut zero_sets);
    let mut pts: Vec<(f64, Expr)> = Vec::new();
    let add = |v: f64, p: Expr, pts: &mut Vec<(f64, Expr)>| {
        let tol = 1e-12 * (1.0 + v.abs());
        if v > lo + tol && v < hi - tol && !pts.iter().any(|(w, _)| (w - v).abs() <= tol) {
            pts.push((v, p));
        }
    };
    let mut seen = Vec::new();
    for d in zero_sets {
        if seen.contains(&d) {
            continue;
        }
        seen.push(d.clone());
        let Ok(c) = crate::conditions::solve_conditions(std::slice::from_ref(&d), std::slice::from_ref(x)) else { continue };
        for sol in c.solutions {
            let s = &sol[0];
            let params: Vec<&Expr> = c.parameters.iter().filter(|k| !s.free_of(k)).collect();
            match params.as_slice() {
                [] => {
                    if let Ok(z) = crate::eval::eval_const(s) {
                        if z.im.abs() < 1e-12 {
                            add(z.re, s.clone(), &mut pts);
                        }
                    }
                }
                [k] => {
                    // s(k) = s0 + c·k for integers k
                    let at = |n: i128| crate::eval::eval_const(&subs(s, k, &Expr::int(n))).ok();
                    let (Some(z0), Some(z1), Some(z2)) = (at(0), at(1), at(2)) else { continue };
                    let c = z1.re - z0.re;
                    if z0.im.abs() > 1e-12 || z1.im.abs() > 1e-12 || c == 0.0 || (z2.re - z0.re - 2.0 * c).abs() > 1e-9 * (1.0 + c.abs()) {
                        continue;
                    }
                    let (k1, k2) = ((lo - z0.re) / c, (hi - z0.re) / c);
                    let (k1, k2) = if k1 <= k2 { (k1, k2) } else { (k2, k1) };
                    if !(k1.is_finite() && k2.is_finite()) {
                        if k2 >= k1.ceil() {
                            return Err(format!("the integrand has infinitely many singular points {s} in the interval"));
                        }
                        continue;
                    }
                    if k2 - k1 > 500.0 {
                        return Err(format!("the integrand has too many singular points {s} in the interval"));
                    }
                    for n in (k1.ceil() as i128)..=(k2.floor() as i128) {
                        let p = crate::algebra::simplify(&subs(s, k, &Expr::int(n)));
                        if let Ok(z) = crate::eval::eval_const(&p) {
                            add(z.re, p, &mut pts);
                        }
                    }
                }
                _ => {}
            }
        }
    }
    pts.sort_by(|a, b| a.0.total_cmp(&b.0));
    Ok(pts.into_iter().map(|(_, p)| p).collect())
}

/// Whether `e` is known to have no elementary antiderivative (see
/// [`non_elementary_conditions`]).
pub fn non_elementary(e: &Expr, x: &Expr) -> bool {
    non_elementary_conditions(e, x).is_some()
}

/// `Some(conditions)` when `e` is known to have no elementary antiderivative: by the
/// Risch algorithm (towers of exponentials, logarithms and trigonometric functions; with
/// symbolic parameters for generic values of them, the proof needing each listed
/// expression to be nonzero), or `p(x)·e^(q(x))` with polynomials `p`, `q` (deg q ≥ 2)
/// for which the Risch equation `r' + q'r = p` has no polynomial solution, and
/// `sin(x)/x`-type quotients.
pub fn non_elementary_conditions(e: &Expr, x: &Expr) -> Option<Vec<Expr>> {
    if let crate::risch::Verdict::NonElementary(c) = crate::risch::risch(e, x) {
        return Some(c);
    }
    non_elementary_special(e, x).then(Vec::new)
}

fn non_elementary_special(e: &Expr, x: &Expr) -> bool {
    // R(x)·e^(q(x)) whose Risch equation y' + q'y = R has no rational solution
    for f in e.factors() {
        if let Node::Pow(b, q) = f.node() {
            if matches!(b.node(), Node::Const(Const::E)) && coeffs(q, x).is_some_and(|c| c.len() >= 2) {
                let r = cancel(&(e / &f));
                if r.free_of(x) || !numden(&r).1.free_of(x) {
                    if let Some(None) = crate::integrate::rde_rational(&r, q, x) {
                        return true;
                    }
                }
            }
        }
    }
    let fs = e.factors();
    let rest_poly = |skip: usize| coeffs(&Expr::mul(fs.iter().enumerate().filter(|(j, _)| *j != skip).map(|(_, f)| f.clone()).collect()), x).is_some();
    for (i, f) in fs.iter().enumerate() {
        match f.node() {
            Node::Pow(b, q) if matches!(b.node(), Node::Const(Const::E)) && coeffs(q, x).is_some_and(|c| c.len() >= 3) => return rest_poly(i),
            Node::Fun(Func::Sin | Func::Cos | Func::Sinh | Func::Cosh, u) if linear_coeff(u, x).is_some() => {
                // trig(u)/x^k, exp(u)/x
                let r = Expr::mul(fs.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, f)| f.clone()).collect());
                return matches!(r.node(), Node::Pow(b, k) if b == x && k.as_num().is_some_and(|k| k.is_negative()));
            }
            Node::Pow(b, u) if matches!(b.node(), Node::Const(Const::E)) && linear_coeff(u, x).is_some() => {
                let r = Expr::mul(fs.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, f)| f.clone()).collect());
                return matches!(r.node(), Node::Pow(b, k) if b == x && k.as_num().is_some_and(|k| k.is_negative()));
            }
            Node::Fun(Func::Log, u) if u == x => {
                let r = Expr::mul(fs.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, f)| f.clone()).collect());
                return matches!(r.node(), Node::Pow(b, k) if b == f && k.as_num() == Some(Num::int(-2)));
            }
            _ => {}
        }
    }
    matches!(e.node(), Node::Pow(b, k) if matches!(b.node(), Node::Fun(Func::Log, u) if u == x) && k.as_num() == Some(Num::int(-1)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::algebra::{is_zero, simplify};

    fn x() -> Expr {
        Expr::sym("x")
    }

    #[test]
    fn derivatives() {
        let d = |e: Expr| diff(&e, &x()).to_string();
        assert_eq!(d(x().powi(3)), "3*x^2");
        assert_eq!(d(Expr::fun(Func::Sin, x().powi(2))), "2*x*cos(x^2)");
        assert_eq!(d(x().exp() * x()), "x*exp(x) + exp(x)");
        assert_eq!(d(x().log()), "1/x");
        assert_eq!(d(Expr::one() / x()), "-1/x^2");
        assert_eq!(d(x().sqrt()), "1/(2*sqrt(x))");
        assert_eq!(d(Expr::fun(Func::Tan, x())), "tan(x)^2 + 1");
        assert_eq!(d(Expr::fun(Func::Atan, x())), "1/(x^2 + 1)");
        assert_eq!(d(Expr::pow(x(), x())), "x^x*(log(x) + 1)");
        assert_eq!(diff_n(&x().powi(4), &x(), 3).to_string(), "24*x");
    }

    #[test]
    fn taylor_series() {
        let t = taylor(&x().exp(), &x(), &Expr::zero(), 4).unwrap();
        assert_eq!(t.to_string(), "x^3/6 + x^2/2 + x + 1");
        let t = taylor(&Expr::fun(Func::Sin, x()), &x(), &Expr::zero(), 6).unwrap();
        assert_eq!(t.to_string(), "x^5/120 - x^3/6 + x");
        // removable singularity: expanded by series
        let t = taylor(&(Expr::fun(Func::Sin, x()) / x()), &x(), &Expr::zero(), 3).unwrap();
        assert_eq!(t.to_string(), "1 - x^2/6");
        // a pole has no Taylor series
        assert!(taylor(&(Expr::one() / x()), &x(), &Expr::zero(), 3).is_err());
    }

    fn check_int(f: Expr) -> Expr {
        let big_f = integrate(&f, &x()).unwrap_or_else(|| panic!("no antiderivative for {f}"));
        let back = diff(&big_f, &x());
        assert!(is_zero(&(back.clone() - f.clone())), "d/dx {big_f} = {} ≠ {f}", simplify(&back));
        big_f
    }

    #[test]
    fn integrals() {
        assert_eq!(check_int(x().powi(2)).to_string(), "x^3/3");
        assert_eq!(check_int(Expr::one() / x()).to_string(), "log(x)");
        assert_eq!(check_int(Expr::fun(Func::Cos, Expr::int(2) * x())).to_string(), "sin(2*x)/2");
        check_int(x() * x().exp());
        check_int(x().powi(2) * Expr::fun(Func::Sin, x()));
        check_int(x().log());
        check_int(x() * x().log());
        check_int(Expr::one() / (x().powi(2) + Expr::one()));
        check_int(Expr::one() / (x().powi(2) - Expr::one()));
        check_int((x().powi(3) + Expr::one()) / (x().powi(2) + Expr::int(2) * x() + Expr::int(5)));
        check_int(Expr::one() / (x().powi(2) + Expr::one()).powi(2));
        check_int(Expr::one() / ((x() - Expr::one()).powi(2) * (x() + Expr::int(2))));
        check_int(x() * x().powi(2).exp());
        check_int(Expr::fun(Func::Sin, x()).powi(3) * Expr::fun(Func::Cos, x()));
        check_int(Expr::fun(Func::Sin, x()).powi(2));
        check_int(x() / (x().powi(2) + Expr::int(4)).sqrt());
        check_int(Expr::fun(Func::Tan, x()));
        let i = integrate_definite(&x().powi(2), &x(), &Expr::zero(), &Expr::int(3)).unwrap();
        assert_eq!(i, Expr::int(9));
        let i = integrate_definite(&Expr::fun(Func::Sin, x()), &x(), &Expr::zero(), &Expr::pi()).unwrap();
        assert_eq!(i, Expr::int(2));
    }
}
