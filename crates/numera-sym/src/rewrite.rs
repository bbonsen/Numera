//! Stronger simplification and explicit rewriting.
//!
//! * [`simplify_steps`]: a small beam search over rewrites (expand, factor, exp form,
//!   sin/cos form, product-to-sum, combined logs) for `simplify(f, 'Steps', n)`;
//! * [`ignore_analytic`]: run a function as if every symbol were positive, as
//!   `'IgnoreAnalyticConstraints'` does (`sqrt(x^2) = x`, `log(a·b) = log a + log b`);
//! * [`rewrite`]: `rewrite(f, 'exp' | 'sincos' | 'sin' | 'cos' | 'tan' | 'sinhcosh' | 'log')`;
//! * [`combine`]: `combine(f, 'log' | 'sincos' | 'exp')`.

use crate::algebra::{cancel, complexity, expand, expand_poly, simplify, tan_to_sincos, trig_rewrite};
use crate::assume::{self, Props};
use crate::expr::{Const, Expr, Func, Node};

/// Run `f` with every symbol of `e` assumed positive, then restore the assumptions.
pub fn ignore_analytic<T>(e: &Expr, f: impl FnOnce() -> T) -> T {
    let syms: Vec<String> = e.symbols().iter().filter_map(|s| s.as_sym().map(str::to_string)).collect();
    let saved: Vec<(String, Props)> = syms.iter().map(|s| (s.clone(), assume::get(s))).collect();
    for s in &syms {
        assume::set(s, Props::POSITIVE);
    }
    let r = f();
    for (s, p) in saved {
        if p == Props::NONE {
            assume::clear(&s);
        } else {
            assume::set(&s, p);
        }
    }
    r
}

/// `simplify`, then up to `steps` rounds of rewriting the best few candidates.
pub fn simplify_steps(e: &Expr, steps: usize) -> Expr {
    if let Node::Eq(a, b) = e.node() {
        return Expr::equation(simplify_steps(a, steps), simplify_steps(b, steps));
    }
    let first = simplify(e);
    let mut beam = vec![first.clone(), e.clone()];
    let mut best = first;
    let mut stale = 0;
    for _ in 0..steps {
        let mut next: Vec<Expr> = Vec::new();
        for c in &beam {
            for r in candidates(c) {
                let s = simplify(&r);
                for x in [r, s] {
                    if !next.contains(&x) && x.size() < 4 * e.size() + 40 {
                        next.push(x);
                    }
                }
            }
        }
        next.sort_by_key(complexity);
        next.truncate(4);
        let improved = next.first().is_some_and(|x| complexity(x) < complexity(&best));
        if improved {
            best = next[0].clone();
            stale = 0;
        } else {
            stale += 1;
            if stale >= 2 {
                break;
            }
        }
        beam = next;
    }
    best
}

fn candidates(e: &Expr) -> Vec<Expr> {
    let mut out = vec![expand(e), crate::poly::factor(e), cancel(e), tan_to_sincos(e)];
    for target in ["exp", "sincos", "sin", "cos", "sinhcosh"] {
        if let Ok(r) = rewrite(e, target) {
            if r != *e {
                out.push(cancel(&expand_poly(&r)));
                out.push(r);
            }
        }
    }
    for how in ["log", "sincos"] {
        if let Ok(r) = combine(e, how) {
            out.push(r);
        }
    }
    out
}

fn has_i(e: &Expr) -> bool {
    e.contains(&Expr::i())
}

/// Rewrite functions in terms of another family.
pub fn rewrite(e: &Expr, target: &str) -> Result<Expr, String> {
    let i = Expr::i();
    let two = Expr::int(2);
    let half = Expr::rat(1, 2);
    let r = match target {
        "exp" => e.map(&mut |n| match n.node() {
            Node::Fun(Func::Sin, u) => ((&i * u).exp() - (i.neg() * u.clone()).exp()) / (two.clone() * i.clone()),
            Node::Fun(Func::Cos, u) => ((&i * u).exp() + (i.neg() * u.clone()).exp()) / two.clone(),
            Node::Fun(Func::Tan, u) => {
                let (p, m) = ((&i * u).exp(), (i.neg() * u.clone()).exp());
                (p.clone() - m.clone()) / (i.clone() * (p + m))
            }
            Node::Fun(Func::Sinh, u) => (u.exp() - u.neg().exp()) / two.clone(),
            Node::Fun(Func::Cosh, u) => (u.exp() + u.neg().exp()) / two.clone(),
            Node::Fun(Func::Tanh, u) => (u.exp() - u.neg().exp()) / (u.exp() + u.neg().exp()),
            _ => n.clone(),
        }),
        "log" => e.map(&mut |n| match n.node() {
            Node::Fun(Func::Atan, u) => &i / &two * ((Expr::one() - &i * u).log() - (Expr::one() + &i * u).log()),
            Node::Fun(Func::Asin, u) => i.neg() * (&i * u + (Expr::one() - u.powi(2)).sqrt()).log(),
            Node::Fun(Func::Acos, u) => Expr::pi() / two.clone() + &i * &(&i * u + (Expr::one() - u.powi(2)).sqrt()).log(),
            _ => n.clone(),
        }),
        "sincos" => e.map(&mut |n| match n.node() {
            Node::Fun(Func::Tan, u) => Expr::fun(Func::Sin, u.clone()) / Expr::fun(Func::Cos, u.clone()),
            Node::Pow(b, p) if matches!(b.node(), Node::Const(Const::E)) && has_i(p) => {
                let (re, im): (Vec<Expr>, Vec<Expr>) = expand_poly(p).terms().into_iter().partition(|t| !has_i(t));
                let w = expand_poly(&(Expr::add(im) / i.clone()));
                if has_i(&w) {
                    return n.clone();
                }
                Expr::add(re).exp() * (Expr::fun(Func::Cos, w.clone()) + i.clone() * Expr::fun(Func::Sin, w))
            }
            _ => n.clone(),
        }),
        "sinhcosh" => e.map(&mut |n| match n.node() {
            Node::Pow(b, p) if matches!(b.node(), Node::Const(Const::E)) && !p.is_constant() => {
                Expr::fun(Func::Cosh, p.clone()) + Expr::fun(Func::Sinh, p.clone())
            }
            Node::Fun(Func::Tanh, u) => Expr::fun(Func::Sinh, u.clone()) / Expr::fun(Func::Cosh, u.clone()),
            _ => n.clone(),
        }),
        "sin" => trig_rewrite(&tan_to_sincos(e), Func::Cos, Func::Sin),
        "cos" => trig_rewrite(&tan_to_sincos(e), Func::Sin, Func::Cos),
        "tan" => e.map(&mut |n| match n.node() {
            // half-angle: sin u = 2 tan(u/2)/(1 + tan²(u/2)), cos u = (1 − tan²(u/2))/(1 + tan²(u/2))
            Node::Fun(f @ (Func::Sin | Func::Cos), u) => {
                let t = Expr::fun(Func::Tan, &half * u);
                let d = Expr::one() + t.powi(2);
                if *f == Func::Sin {
                    two.clone() * t / d
                } else {
                    (Expr::one() - t.powi(2)) / d
                }
            }
            _ => n.clone(),
        }),
        _ => return Err(format!("unknown rewrite target '{target}'")),
    };
    Ok(r)
}

/// Combine terms: `'log'` (`a·log(x) + log(y) → log(x^a·y)` for positive arguments),
/// `'sincos'` (products of sin/cos → sums), `'exp'` (products of exponentials, automatic).
pub fn combine(e: &Expr, how: &str) -> Result<Expr, String> {
    match how {
        "log" => Ok(combine_logs(e)),
        "sincos" => {
            let x = e.symbols().into_iter().next().unwrap_or_else(|| Expr::sym("x"));
            Ok(Expr::add(expand_poly(e).terms().iter().flat_map(|t| crate::transform::linear_terms(t, &x)).collect()))
        }
        "exp" => Ok(expand_poly(e)),
        _ => Err(format!("unknown combine target '{how}'")),
    }
}

fn positive(e: &Expr) -> bool {
    e.as_num().is_some_and(|n| n.is_positive()) || assume::range(e).is_some_and(|r| r.is_pos())
}

fn combine_logs(e: &Expr) -> Expr {
    let e = e.map(&mut |n| n.clone());
    let Node::Add(ts) = e.node() else { return e.clone() };
    let mut args = Vec::new();
    let mut rest = Vec::new();
    for t in ts {
        let (c, r) = t.split_coeff();
        match r.node() {
            Node::Fun(Func::Log, u) if positive(u) && c.is_exact() => args.push(Expr::pow(u.clone(), Expr::num(c))),
            _ => rest.push(t.clone()),
        }
    }
    if args.len() < 2 {
        return e.clone();
    }
    rest.push(cancel(&Expr::mul(args)).log());
    Expr::add(rest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rewrites() {
        let x = Expr::sym("x");
        let sin = Expr::fun(Func::Sin, x.clone());
        assert_eq!(rewrite(&sin, "exp").unwrap().to_string(), "-(exp(x*1i) - exp(-x*1i))*1i/2");
        let back = rewrite(&rewrite(&sin, "exp").unwrap(), "sincos").unwrap();
        assert_eq!(simplify(&back).to_string(), "sin(x)");
        assert_eq!(rewrite(&Expr::fun(Func::Cosh, x.clone()), "exp").unwrap().to_string(), "exp(x)/2 + exp(-x)/2");
        // with every symbol positive: sqrt(x^2) = x
        assert_eq!(ignore_analytic(&x, || simplify(&x.powi(2).sqrt())).to_string(), "x");
        assert_eq!(simplify(&x.powi(2).sqrt()).to_string(), "sqrt(x^2)");
        // stronger search: cosh^2 - sinh^2 = 1 needs the exp form
        let ch = Expr::fun(Func::Cosh, x.clone()).powi(2) - Expr::fun(Func::Sinh, x.clone()).powi(2);
        assert_eq!(simplify_steps(&ch, 10).to_string(), "1");
        let y = Expr::sym("y");
        let logs = ignore_analytic(&(x.clone() + y.clone()), || combine(&(x.log() + Expr::int(2) * y.log()), "log").unwrap());
        assert_eq!(logs.to_string(), "log(x*y^2)");
    }
}
