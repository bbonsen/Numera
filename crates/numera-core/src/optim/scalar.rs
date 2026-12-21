//! `fzero` (Brent's root finder, with MATLAB's search for a bracket) and `fminbnd`
//! (Brent's minimizer: golden section with parabolic interpolation).

use super::{fmt, func_arg, read_opts, scalar, st, text, Ctx};
use crate::error::{Error, Result};
use crate::interp::Interpreter;
use crate::value::Value;

pub(super) fn register(it: &mut Interpreter) {
    it.register(
        "fzero",
        "x = fzero(f, x0) — a root of f near x0; fzero(f, [a b]) a root between a and b, where f(a) and f(b) differ in sign.\n  [x, fval, exitflag, output] = fzero(f, x0, opts): exitflag 1 found, -3 NaN/Inf met, -4 complex value,\n  -5 may be a singular point, -6 no sign change found. Brent's method; options TolX, MaxIter, MaxFunEvals, Display, OutputFcn.",
        fzero,
    );
    it.register(
        "fminbnd",
        "x = fminbnd(f, a, b) — a local minimum of f(x) on [a, b].\n  [x, fval, exitflag, output] = fminbnd(f, a, b, opts): exitflag 1 converged, 0 iteration limit, -1 stopped by\n  OutputFcn, -2 a > b. Golden section search with parabolic interpolation; options TolX (1e-4), MaxIter, MaxFunEvals, Display.",
        fminbnd,
    );
}

fn outputs(x: f64, fval: f64, flag: i32, output: Value) -> Vec<Value> {
    vec![scalar(x), scalar(fval), scalar(flag as f64), output]
}

fn fail(c: &mut Ctx, flag: i32, msg: &str, ii: usize) -> Result<Vec<Value>> {
    c.report(flag, msg);
    let out = st(vec![
        ("intervaliterations", scalar(ii as f64)),
        ("iterations", scalar(0.0)),
        ("funcCount", scalar(c.fev as f64)),
        ("algorithm", text("bisection, interpolation")),
        ("message", text(msg)),
    ]);
    Ok(outputs(f64::NAN, f64::NAN, flag, out))
}

fn fzero(it: &mut Interpreter, a: Vec<Value>, _nargout: usize) -> Result<Vec<Value>> {
    let f = func_arg(&a, 0, "the function")?;
    let x0 = a.get(1).ok_or_else(|| Error::msg("missing the start point or bracket"))?.to_matrix()?;
    let opts = read_opts(a.get(2), "fzero", 1)?;
    let mut c = Ctx::new(it, f, (1, 1), opts, "fzero");
    let tol = c.opts.tol_x;
    let mut interval_iters = 0usize;
    let bad = |v: f64| !v.is_finite();
    let (mut a_, mut fa, mut b, mut fb);
    match x0.numel() {
        1 => {
            let x = x0.data[0];
            let fx = c.scalar(&[x])?;
            if bad(fx) {
                return Err(Error::msg("the function value at the starting guess must be finite and real"));
            }
            if c.iter_display() {
                c.print("Search for an interval around x0 containing a sign change:\n Func-count    a          f(a)             b          f(b)        Procedure");
            }
            if fx == 0.0 {
                let out = st(vec![
                    ("intervaliterations", scalar(0.0)),
                    ("iterations", scalar(0.0)),
                    ("funcCount", scalar(c.fev as f64)),
                    ("algorithm", text("bisection, interpolation")),
                    ("message", text("Zero found at the initial point")),
                ]);
                return Ok(outputs(x, 0.0, 1, out));
            }
            let mut dx = if x != 0.0 { x / 50.0 } else { 1.0 / 50.0 };
            a_ = x;
            fa = fx;
            b = x;
            fb = fx;
            while (fa > 0.0) == (fb > 0.0) {
                interval_iters += 1;
                dx *= std::f64::consts::SQRT_2;
                a_ = x - dx;
                fa = c.scalar(&[a_])?;
                if bad(fa) {
                    return fail(&mut c, -3, &format!("Aborted searching for an interval containing a sign change: NaN or Inf met at {}", fmt(a_)), interval_iters);
                }
                if c.iter_display() {
                    let line = format!("{:>6} {:>12} {:>14} {:>12} {:>14}   search", c.fev, fmt(a_), fmt(fa), fmt(b), fmt(fb));
                    c.print(&line);
                }
                if (fa > 0.0) != (fb > 0.0) {
                    break;
                }
                b = x + dx;
                fb = c.scalar(&[b])?;
                if bad(fb) {
                    return fail(&mut c, -3, &format!("Aborted searching for an interval containing a sign change: NaN or Inf met at {}", fmt(b)), interval_iters);
                }
                if !a_.is_finite() || !b.is_finite() || c.fev >= c.opts.max_fev || interval_iters >= c.opts.max_iter {
                    return fail(&mut c, -6, "No sign change found while searching for an interval", interval_iters);
                }
            }
        }
        2 => {
            a_ = x0.data[0];
            b = x0.data[1];
            fa = c.scalar(&[a_])?;
            fb = c.scalar(&[b])?;
            if bad(fa) || bad(fb) {
                return Err(Error::msg("the function values at the interval endpoints must be finite and real"));
            }
            if (fa > 0.0) == (fb > 0.0) && fa != 0.0 && fb != 0.0 {
                return Err(Error::msg(format!(
                    "the function values at the interval endpoints must differ in sign: f({}) = {}, f({}) = {}",
                    fmt(a_),
                    fmt(fa),
                    fmt(b),
                    fmt(fb)
                ))
                .hint("widen the interval, or give one start point and fzero searches for a sign change"));
            }
        }
        _ => return Err(Error::msg("x0 must be a start point or a two-element bracket [a b]")),
    }
    let (save_fa, save_fb) = (fa.abs(), fb.abs());
    if c.iter_display() {
        c.print("\n Func-count    x          f(x)             Procedure");
    }
    // Brent's zeroin, as in MATLAB's fzero
    let mut iters = 0usize;
    if fa == 0.0 {
        b = a_;
        fb = fa;
    }
    let (mut cc, mut fc) = (b, fb);
    let (mut d, mut e) = (b - a_, b - a_);
    let mut flag = 1;
    let mut msg = String::new();
    if c.output(&[b], 0, fb, "init")? {
        flag = -1;
    }
    while fb != 0.0 && a_ != b && flag == 1 {
        if (fb > 0.0) == (fc > 0.0) {
            cc = a_;
            fc = fa;
            d = b - a_;
            e = d;
        }
        if fc.abs() < fb.abs() {
            a_ = b;
            b = cc;
            cc = a_;
            fa = fb;
            fb = fc;
            fc = fa;
        }
        let m = 0.5 * (cc - b);
        let toler = 2.0 * tol * b.abs().max(1.0);
        if m.abs() <= toler || fb == 0.0 {
            break;
        }
        if iters >= c.opts.max_iter || c.fev >= c.opts.max_fev {
            flag = 0;
            msg = "Exiting: the maximum number of iterations or function evaluations was reached".into();
            break;
        }
        let mut how = "bisection";
        if e.abs() < toler || fa.abs() <= fb.abs() {
            d = m;
            e = m;
        } else {
            let s = fb / fa;
            let (mut p, mut q);
            if a_ == cc {
                p = 2.0 * m * s;
                q = 1.0 - s;
            } else {
                let q0 = fa / fc;
                let r = fb / fc;
                p = s * (2.0 * m * q0 * (q0 - r) - (b - a_) * (r - 1.0));
                q = (q0 - 1.0) * (r - 1.0) * (s - 1.0);
            }
            if p > 0.0 {
                q = -q;
            } else {
                p = -p;
            }
            if 2.0 * p < 3.0 * m * q - (toler * q).abs() && p < (0.5 * e * q).abs() {
                e = d;
                d = p / q;
                how = if a_ == cc { "interpolation" } else { "interpolation (inverse quadratic)" };
            } else {
                d = m;
                e = m;
            }
        }
        a_ = b;
        fa = fb;
        if d.abs() > toler {
            b += d;
        } else if b > cc {
            b -= toler;
        } else {
            b += toler;
        }
        fb = c.scalar(&[b])?;
        iters += 1;
        if !fb.is_finite() {
            return fail(&mut c, -3, "NaN or Inf function value met", interval_iters);
        }
        if c.iter_display() {
            let line = format!("{:>6} {:>14} {:>14}   {how}", c.fev, fmt(b), fmt(fb));
            c.print(&line);
        }
        if c.output(&[b], iters, fb, "iter")? {
            flag = -1;
        }
    }
    if flag == -1 {
        msg = "Stopped by the output function".into();
    } else if flag == 1 {
        if fb.abs() > save_fa.max(save_fb) && fb != 0.0 {
            flag = -5;
            msg = format!("Current point x may be near a singular point: |f(x)| = {} grew while the interval shrank", fmt(fb.abs()));
        } else {
            msg = format!("Zero found in the interval [{}, {}]", fmt(a_.min(cc).min(b)), fmt(a_.max(cc).max(b)));
        }
    }
    c.output(&[b], iters, fb, "done")?;
    c.report(flag, &msg);
    let out = st(vec![
        ("intervaliterations", scalar(interval_iters as f64)),
        ("iterations", scalar(iters as f64)),
        ("funcCount", scalar(c.fev as f64)),
        ("algorithm", text("bisection, interpolation")),
        ("message", text(&msg)),
    ]);
    Ok(outputs(b, fb, flag, out))
}

fn fminbnd(it: &mut Interpreter, a: Vec<Value>, _nargout: usize) -> Result<Vec<Value>> {
    let f = func_arg(&a, 0, "the function")?;
    let ax = a.get(1).ok_or_else(|| Error::msg("missing the lower end a"))?.as_scalar()?;
    let bx = a.get(2).ok_or_else(|| Error::msg("missing the upper end b"))?.as_scalar()?;
    let opts = read_opts(a.get(3), "fminbnd", 1)?;
    let mut c = Ctx::new(it, f, (1, 1), opts, "fminbnd");
    let algo = "golden section search, parabolic interpolation";
    if ax > bx {
        let msg = "Exiting: the bounds are inconsistent (a > b)";
        c.report(-2, msg);
        let out = st(vec![("iterations", scalar(0.0)), ("funcCount", scalar(0.0)), ("algorithm", text(algo)), ("message", text(msg))]);
        let e = crate::containers::empty();
        return Ok(vec![e.clone(), e, scalar(-2.0), out]);
    }
    let tolx = c.opts.tol_x;
    let seps = f64::EPSILON.sqrt();
    let gr = 0.5 * (3.0 - 5f64.sqrt());
    let (mut lo, mut hi) = (ax, bx);
    let mut v = lo + gr * (hi - lo);
    let mut w = v;
    let mut xf = v;
    let (mut d, mut e) = (0.0f64, 0.0f64);
    let mut fx = c.scalar(&[xf])?;
    let (mut fv, mut fw) = (fx, fx);
    let mut xm = 0.5 * (lo + hi);
    let mut tol1 = seps * xf.abs() + tolx / 3.0;
    let mut tol2 = 2.0 * tol1;
    let mut iters = 0usize;
    let mut flag = 1;
    if c.iter_display() {
        c.print(" Func-count     x          f(x)         Procedure");
        let line = format!("{:>6} {:>14} {:>14}   initial", c.fev, fmt(xf), fmt(fx));
        c.print(&line);
    }
    if c.output(&[xf], 0, fx, "init")? {
        flag = -1;
    }
    while flag == 1 && (xf - xm).abs() > tol2 - 0.5 * (hi - lo) {
        if iters >= c.opts.max_iter || c.fev >= c.opts.max_fev {
            flag = 0;
            break;
        }
        let mut golden = true;
        let mut how = "golden";
        if e.abs() > tol1 {
            golden = false;
            let mut r = (xf - w) * (fx - fv);
            let mut q = (xf - v) * (fx - fw);
            let mut p = (xf - v) * q - (xf - w) * r;
            q = 2.0 * (q - r);
            if q > 0.0 {
                p = -p;
            }
            q = q.abs();
            r = e;
            e = d;
            if p.abs() < (0.5 * q * r).abs() && p > q * (lo - xf) && p < q * (hi - xf) {
                d = p / q;
                let x = xf + d;
                how = "parabolic";
                if (x - lo) < tol2 || (hi - x) < tol2 {
                    let si = if xm - xf >= 0.0 { 1.0 } else { -1.0 };
                    d = tol1 * si;
                }
            } else {
                golden = true;
            }
        }
        if golden {
            e = if xf >= xm { lo - xf } else { hi - xf };
            d = gr * e;
        }
        let si = if d >= 0.0 { 1.0 } else { -1.0 };
        let x = xf + si * d.abs().max(tol1);
        let fu = c.scalar(&[x])?;
        iters += 1;
        if c.iter_display() {
            let line = format!("{:>6} {:>14} {:>14}   {how}", c.fev, fmt(x), fmt(fu));
            c.print(&line);
        }
        if fu <= fx {
            if x >= xf {
                lo = xf;
            } else {
                hi = xf;
            }
            v = w;
            fv = fw;
            w = xf;
            fw = fx;
            xf = x;
            fx = fu;
        } else {
            if x < xf {
                lo = x;
            } else {
                hi = x;
            }
            if fu <= fw || w == xf {
                v = w;
                fv = fw;
                w = x;
                fw = fu;
            } else if fu <= fv || v == xf || v == w {
                v = x;
                fv = fu;
            }
        }
        xm = 0.5 * (lo + hi);
        tol1 = seps * xf.abs() + tolx / 3.0;
        tol2 = 2.0 * tol1;
        if c.output(&[xf], iters, fx, "iter")? {
            flag = -1;
        }
    }
    let msg = match flag {
        1 => format!("Optimization terminated: the current x satisfies the termination criteria using TolX of {}", fmt(tolx)),
        0 => "Exiting: the maximum number of iterations or function evaluations was reached".to_string(),
        _ => "Stopped by the output function".to_string(),
    };
    c.output(&[xf], iters, fx, "done")?;
    c.report(flag, &msg);
    let out = st(vec![("iterations", scalar(iters as f64)), ("funcCount", scalar(c.fev as f64)), ("algorithm", text(algo)), ("message", text(&msg))]);
    Ok(outputs(xf, fx, flag, out))
}
