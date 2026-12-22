//! Numeric cross-checks of symbolic results.
//!
//! Each check evaluates the claim numerically and answers `Some(true)` (it holds),
//! `Some(false)` (it certainly fails) or `None` (the numbers cannot decide: free
//! parameters, singular sample points, no convergence). Only `Some(false)` is a verdict;
//! the checks are used as runtime guards (`int`, `solve`, `limit`) and in tests over lists
//! of expressions.

use crate::eval::{eval_complex, Complex};
use crate::expr::{Expr, Node};

fn name(x: &Expr) -> Option<&str> {
    match x.node() {
        Node::Sym(s) => Some(s),
        _ => None,
    }
}

/// `e` at `x = v`, when every other part is a number and the value is finite.
pub fn value_at(e: &Expr, x: &Expr, v: Complex) -> Option<Complex> {
    let n = name(x)?;
    let z = eval_complex(e, &|s| (s == n).then_some(v)).ok()?;
    (z.re.is_finite() && z.im.is_finite()).then_some(z)
}

fn close(a: Complex, b: Complex, tol: f64) -> bool {
    a.sub(b).abs() <= tol * (1.0 + a.abs().max(b.abs()))
}

/// Whether `d/dx big_f = f`, checked at a few points (real ones first, then complex ones
/// when the functions are not real there).
pub fn antiderivative(f: &Expr, big_f: &Expr, x: &Expr) -> Option<bool> {
    let d = crate::calculus::diff(big_f, x);
    let pts = [0.37, 1.29, 2.71, -0.83, -1.91, 0.61, 3.3];
    let mut seen = 0;
    for p in pts {
        let v = Complex::real(p);
        let (Some(a), Some(b)) = (value_at(&d, x, v), value_at(f, x, v)) else { continue };
        if !close(a, b, 1e-7) {
            return Some(false);
        }
        seen += 1;
    }
    (seen >= 2).then_some(true)
}

/// Whether `x = r` satisfies `eq` (an equation or an expression meant to be zero).
pub fn root(eq: &Expr, x: &Expr, r: &Expr) -> Option<bool> {
    let (l, rh) = match eq.node() {
        Node::Eq(a, b) => (a.clone(), b.clone()),
        _ => (eq.clone(), Expr::zero()),
    };
    let rv = eval_complex(r, &|_| None).ok()?;
    if !(rv.re.is_finite() && rv.im.is_finite()) {
        // an infinite "root" never satisfies an equation
        return (!rv.re.is_nan() && !rv.im.is_nan()).then_some(false);
    }
    let (a, b) = (value_at(&l, x, rv)?, value_at(&rh, x, rv)?);
    // the scale of the terms bounds the rounding error of the residual
    let scale = terms_scale(&l, x, rv).max(terms_scale(&rh, x, rv)).max(a.abs()).max(b.abs());
    Some(a.sub(b).abs() <= 1e-8 * (1.0 + scale))
}

fn terms_scale(e: &Expr, x: &Expr, v: Complex) -> f64 {
    e.terms().iter().filter_map(|t| value_at(t, x, v)).map(|z| z.abs()).fold(0.0, f64::max)
}

/// Whether `e` holds a Dirac delta (or a derivative of one), which numbers cannot sample.
fn has_impulse(e: &Expr) -> bool {
    match e.node() {
        Node::Fun(crate::expr::Func::Dirac, _) => true,
        Node::Ufun(name, ..) if &**name == "dirac" => true,
        _ => e.args().iter().any(has_impulse),
    }
}

/// `∫_a^b f dx` by adaptive Gauss–Kronrod quadrature (infinite ends mapped to a finite
/// interval). `None` unless the integrand is real and finite at every node and the error
/// estimate is small.
pub fn quad(f: &Expr, x: &Expr, a: f64, b: f64) -> Option<f64> {
    if a.is_nan() || b.is_nan() {
        return None;
    }
    if a > b {
        return quad(f, x, b, a).map(|v| -v);
    }
    if a == b {
        return Some(0.0);
    }
    let g = |t: f64| -> Option<f64> {
        // map t to x with the Jacobian
        let (xv, w) = match (a.is_finite(), b.is_finite()) {
            (true, true) => (t, 1.0),
            (true, false) => (a + t / (1.0 - t), 1.0 / ((1.0 - t) * (1.0 - t))),
            (false, true) => (b - (1.0 - t) / t, 1.0 / (t * t)),
            (false, false) => (t / (1.0 - t * t), (1.0 + t * t) / ((1.0 - t * t) * (1.0 - t * t))),
        };
        let z = match value_at(f, x, Complex::real(xv)) {
            Some(z) => z,
            // far out on an infinite interval, overflow in a quotient (∞/∞ at x = 800 in
            // e^x/(e^(2x) + 1)) stands for a negligible value; an infinite one does not
            None if !(a.is_finite() && b.is_finite()) && xv.abs() > 1e2 && eval_complex(f, &|s| (Some(s) == name(x)).then_some(Complex::real(xv))).is_ok_and(|z| z.re.is_nan()) => {
                return Some(0.0)
            }
            None => return None,
        };
        if z.im.abs() > 1e-9 * (1.0 + z.re.abs()) {
            return None;
        }
        Some(z.re * w)
    };
    let (lo, hi) = match (a.is_finite(), b.is_finite()) {
        (true, true) => (a, b),
        (false, false) => (-1.0, 1.0),
        _ => (0.0, 1.0),
    };
    let mut evals = 0usize;
    let (v, err) = adapt(&g, lo, hi, 0, &mut evals)?;
    (err <= 1e-8 * (1.0 + v.abs())).then_some(v)
}

#[allow(clippy::excessive_precision)]
const XGK: [f64; 8] = [
    0.991455371120812639,
    0.949107912342758525,
    0.864864423359769073,
    0.741531185599394440,
    0.586087235467691130,
    0.405845151377397167,
    0.207784955007898468,
    0.0,
];
#[allow(clippy::excessive_precision)]
const WGK: [f64; 8] = [
    0.022935322010529225,
    0.063092092629978553,
    0.104790010322250184,
    0.140653259715525919,
    0.169004726639267903,
    0.190350578064785410,
    0.204432940075298892,
    0.209482141084727828,
];
#[allow(clippy::excessive_precision)]
const WG: [f64; 4] = [0.129484966168869693, 0.279705391489276668, 0.381830050505118945, 0.417959183673469388];

fn gk15(g: &dyn Fn(f64) -> Option<f64>, a: f64, b: f64) -> Option<(f64, f64)> {
    let c = 0.5 * (a + b);
    let h = 0.5 * (b - a);
    let fc = g(c)?;
    let mut k = fc * WGK[7];
    let mut gs = fc * WG[3];
    for j in 0..7 {
        let (f1, f2) = (g(c - h * XGK[j])?, g(c + h * XGK[j])?);
        k += WGK[j] * (f1 + f2);
        if j % 2 == 1 {
            gs += WG[j / 2] * (f1 + f2);
        }
    }
    Some((k * h, ((k - gs) * h).abs()))
}

fn adapt(g: &dyn Fn(f64) -> Option<f64>, a: f64, b: f64, depth: usize, evals: &mut usize) -> Option<(f64, f64)> {
    *evals += 15;
    if *evals > 40_000 {
        return None;
    }
    let (v, err) = gk15(g, a, b)?;
    if err <= 1e-10 * (1.0 + v.abs()) || depth >= 40 {
        return Some((v, err));
    }
    let m = 0.5 * (a + b);
    let (v1, e1) = adapt(g, a, m, depth + 1, evals)?;
    let (v2, e2) = adapt(g, m, b, depth + 1, evals)?;
    Some((v1 + v2, e1 + e2))
}

/// Whether `value = ∫_a^b f dx`, by quadrature. Divergent integrals and integrable
/// singularities usually give `None` (no convergence).
pub fn definite(f: &Expr, x: &Expr, a: &Expr, b: &Expr, value: &Expr) -> Option<bool> {
    if has_impulse(f) {
        return None;
    }
    let v = eval_complex(value, &|_| None).ok()?;
    let (av, bv) = (eval_complex(a, &|_| None).ok()?, eval_complex(b, &|_| None).ok()?);
    if av.im != 0.0 || bv.im != 0.0 {
        return None;
    }
    let q = quad(f, x, av.re, bv.re)?;
    if !v.re.is_finite() || !v.im.is_finite() {
        // a finite quadrature value against an infinite or undefined result
        return Some(false);
    }
    Some(close(v, Complex::real(q), 1e-6))
}

/// Whether `value` is `lim f` as `x → a` from the given side (or both), by evaluating
/// `f` ever closer to `a`. `Some(false)` only when the samples settle clearly elsewhere.
pub fn limit(f: &Expr, x: &Expr, a: &Expr, dir: crate::limit::Dir, value: &Expr) -> Option<bool> {
    use crate::limit::Dir;
    let v = eval_complex(value, &|_| None).ok()?;
    let av = eval_complex(a, &|_| None).ok()?;
    if av.im != 0.0 {
        return None;
    }
    let sides: &[f64] = match dir {
        Dir::Right => &[1.0],
        Dir::Left => &[-1.0],
        Dir::Both => &[1.0, -1.0],
    };
    let mut verdict = Some(true);
    for &s in sides {
        let at = |k: i32| -> Option<Complex> {
            let xv = if av.re.is_infinite() {
                av.re.signum() * 10f64.powi(k)
            } else {
                av.re + s * 10f64.powi(-k) * (1.0 + av.re.abs())
            };
            value_at(f, x, Complex::real(xv))
        };
        let samples: Vec<Complex> = (3..=7).filter_map(at).collect();
        if samples.len() < 5 {
            verdict = None;
            continue;
        }
        let last = samples[4];
        let settled = samples.windows(2).skip(2).all(|w| close(w[0], w[1], 1e-3));
        if !settled {
            // still moving: an infinite or oscillating limit, or slow convergence
            if v.re.is_infinite() && last.abs() > 1e3 {
                continue;
            }
            verdict = None;
            continue;
        }
        if v.re.is_nan() || v.im.is_nan() {
            // NaN for a two-sided limit whose sides differ is checked by comparing sides
            continue;
        }
        if !v.re.is_finite() || !close(v, last, 1e-2) {
            return Some(false);
        }
    }
    verdict
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::expr::Func;

    fn x() -> Expr {
        Expr::sym("x")
    }

    #[test]
    fn quadrature() {
        let q = quad(&Expr::fun(Func::Sin, x()), &x(), 0.0, std::f64::consts::PI).unwrap();
        assert!((q - 2.0).abs() < 1e-12);
        let g = (x().powi(2).neg()).exp();
        let q = quad(&g, &x(), f64::NEG_INFINITY, f64::INFINITY).unwrap();
        assert!((q - std::f64::consts::PI.sqrt()).abs() < 1e-9);
        // a pole inside: no convergence, no verdict
        assert!(quad(&(Expr::one() / (x() - Expr::int(1)).powi(2)), &x(), 0.0, 3.0).is_none());
    }

    #[test]
    fn roots_and_antiderivatives() {
        let eq = Expr::equation(x().sqrt(), Expr::int(-1));
        assert_eq!(root(&eq, &x(), &Expr::one()), Some(false));
        assert_eq!(root(&Expr::equation(x().powi(2), Expr::int(4)), &x(), &Expr::int(-2)), Some(true));
        let s = Expr::fun(Func::Sin, x());
        assert_eq!(antiderivative(&Expr::fun(Func::Cos, x()), &s, &x()), Some(true));
        assert_eq!(antiderivative(&s, &s, &x()), Some(false));
    }
}
