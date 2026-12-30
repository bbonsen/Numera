//! Solutions with parameters and the conditions on them: MATLAB's
//! `solve(eqns, vars, 'ReturnConditions', true)`.
//!
//! * Periodic equations get an integer parameter: `sin(x) == 0` → `x = pi*k` with the
//!   condition `in(k, 'integer')`; `exp(x) == 2` → `x = log(2) + 2*pi*k*1i`.
//! * Systems with infinitely many solutions (a curve, a surface) are solved for some of the
//!   unknowns in terms of the others, which become the parameters `z`, `z1`, …:
//!   `x + y == 1` → `x = 1 - z, y = z`. Where a solution divides by an expression in the
//!   parameters, the condition says it is not zero.
//! * Every other solution has the condition `symtrue`.

use crate::algebra::{cancel, coeffs, numden, simplify, subs, subs_many};
use crate::expr::{Cmp, Expr, Node};
use crate::solve::{fresh_name, isolate_in, solve as solve_one, solve_system, Periods};

/// The solutions (one row per solution, one entry per unknown), the parameters they use and
/// one condition per solution.
#[derive(Clone, Debug)]
pub struct Conditional {
    pub solutions: Vec<Vec<Expr>>,
    pub parameters: Vec<Expr>,
    pub conditions: Vec<Expr>,
}

/// The condition that always holds.
pub fn symtrue() -> Expr {
    Expr::sym("symtrue")
}

/// `in(k, 'integer')`.
pub fn integer_condition(k: &Expr) -> Expr {
    Expr::pfun("in", vec![k.clone(), Expr::sym("'integer'")], vec![0, 0])
}

/// All of `cs` (`symtrue` for none), printed `a & b`.
pub fn all_of(cs: Vec<Expr>) -> Expr {
    match cs.len() {
        0 => symtrue(),
        1 => cs.into_iter().next().unwrap(),
        n => Expr::pfun("&", cs, vec![0; n]),
    }
}

fn lhs_minus_rhs(eq: &Expr) -> Expr {
    match eq.node() {
        Node::Eq(a, b) => a - b,
        _ => eq.clone(),
    }
}

fn names_in(eqs: &[Expr], vars: &[Expr]) -> Vec<String> {
    let mut used: Vec<String> = vars.iter().map(|v| v.to_string()).collect();
    for e in eqs {
        used.extend(e.symbols().iter().map(|s| s.to_string()));
    }
    used
}

/// Solve with parameters and conditions (see the module documentation).
pub fn solve_conditions(eqs: &[Expr], vars: &[Expr]) -> Result<Conditional, String> {
    if eqs.len() == 1 && vars.len() == 1 {
        return single(&eqs[0], &vars[0]);
    }
    system(eqs, vars)
}

fn single(eq: &Expr, x: &Expr) -> Result<Conditional, String> {
    let used = names_in(std::slice::from_ref(eq), std::slice::from_ref(x));
    let e = lhs_minus_rhs(eq);
    if e.free_of(x) {
        if crate::algebra::is_zero(&e) {
            // every value: the unknown itself is the parameter
            let z = Expr::sym(&fresh_name("z", &used));
            return Ok(Conditional { solutions: vec![vec![z.clone()]], parameters: vec![z], conditions: vec![symtrue()] });
        }
        return Ok(Conditional { solutions: vec![], parameters: vec![], conditions: vec![] });
    }
    // the ranges of the inverse functions on the way to x (`sqrt(x) == a` needs real(a) ≥ 0)
    let Some(domain) = domain_of(eq, x) else {
        return Ok(Conditional { solutions: vec![], parameters: vec![], conditions: vec![] });
    };
    let (n, d) = numden(&cancel(&e));
    if coeffs(&n, x).is_some() {
        let sols = solve_one(eq, x)?;
        let conditions = vec![all_of(domain.clone()); sols.len()];
        return Ok(Conditional { solutions: sols.into_iter().map(|s| vec![s]).collect(), parameters: vec![], conditions });
    }
    let mut periods = Periods::new(used, crate::assume::is_real(x));
    let sols = isolate_in(&n, &Expr::zero(), x, Some(&mut periods))?;
    let mut out: Vec<Expr> = Vec::new();
    for s in sols {
        let s = simplify(&s);
        let has_param = periods.names.iter().any(|k| !s.free_of(k));
        if !has_param && !d.free_of(x) && cancel(&subs(&d, x, &s)).is_zero() {
            continue;
        }
        if !out.contains(&s) && (has_param || crate::assume::admits(x, &s)) {
            out.push(s);
        }
    }
    let parameters: Vec<Expr> = periods.names.iter().filter(|k| out.iter().any(|s| !s.free_of(k))).cloned().collect();
    let conditions = out
        .iter()
        .map(|s| {
            let mut cs = domain.clone();
            cs.extend(parameters.iter().filter(|k| !s.free_of(k)).map(integer_condition));
            all_of(cs)
        })
        .collect();
    Ok(Conditional { solutions: out.into_iter().map(|s| vec![s]).collect(), parameters, conditions })
}

/// The conditions under which `eq` can hold, from the ranges of the functions that are
/// inverted to reach `x` when one side of `eq` is free of `x`: `sqrt(u) == w` needs
/// `0 <= real(w)`, another fractional power `u^r == w` (`0 < |r| < 1`) needs
/// `-|r|*pi < angle(w) <= |r|*pi` (`0 <= w` for a real `w`), `log(u) == w` needs
/// `-pi < imag(w) <= pi`, `asin`, `acos` and `atan` bound `real(w)`. Conditions that hold are left out; `None` when one fails (no solution).
pub fn domain_of(eq: &Expr, x: &Expr) -> Option<Vec<Expr>> {
    let (l, r) = match eq.node() {
        Node::Eq(a, b) => (a.clone(), b.clone()),
        _ => (eq.clone(), Expr::zero()),
    };
    let (side, value) = if r.free_of(x) {
        (l, r)
    } else if l.free_of(x) {
        (r, l)
    } else {
        return Some(vec![]);
    };
    let mut out = Vec::new();
    inverse_ranges(&side, &value, x, &mut out)?;
    Some(out)
}

fn inverse_ranges(side: &Expr, w: &Expr, x: &Expr, out: &mut Vec<Expr>) -> Option<()> {
    use crate::expr::{Const, Func};
    if side == x {
        return Some(());
    }
    let pi = Expr::pi;
    let half_pi = || Expr::rat(1, 2) * Expr::pi();
    match side.node() {
        Node::Add(v) => {
            let (fixed, moving): (Vec<Expr>, Vec<Expr>) = v.iter().cloned().partition(|t| t.free_of(x));
            if moving.len() == 1 && !fixed.is_empty() {
                return inverse_ranges(&moving[0], &simplify(&(w - &Expr::add(fixed))), x, out);
            }
        }
        Node::Mul(v) => {
            let (fixed, moving): (Vec<Expr>, Vec<Expr>) = v.iter().cloned().partition(|t| t.free_of(x));
            if moving.len() == 1 && !fixed.is_empty() {
                return inverse_ranges(&moving[0], &simplify(&(w / &Expr::mul(fixed))), x, out);
            }
        }
        Node::Pow(u, k) if k.as_num().is_some_and(|k| k == crate::num::Num::rat(1, 2)) => {
            let re = real_part(w);
            condition(Expr::relation(Cmp::Le, Expr::zero(), re), out)?;
            return inverse_ranges(u, &simplify(&w.powi(2)), x, out);
        }
        Node::Pow(u, k) if k.as_num().is_some_and(|k| k.is_exact() && !k.is_integer()) => {
            // the principal branch: u^r = exp(r·log u) has −|r|·π < angle ≤ |r|·π (for r < 0
            // the ends swap and 0 is left out); for |r| ≥ 1 that covers every angle
            let r = k.as_num()?;
            let rf = r.to_f64();
            if let Ok(z) = crate::eval::eval_const(w) {
                if z.re == 0.0 && z.im == 0.0 {
                    if rf < 0.0 {
                        return None;
                    }
                } else if rf.abs() < 1.0 {
                    let arg = z.im.atan2(z.re);
                    let lim = rf.abs() * std::f64::consts::PI;
                    let tol = 1e-12;
                    let inside = if rf > 0.0 { arg > -lim + tol && arg <= lim + tol } else { arg >= -lim - tol && arg < lim - tol };
                    if !inside {
                        return None;
                    }
                }
            } else if rf.abs() < 1.0 {
                if crate::assume::is_real(w) {
                    condition(Expr::relation(if rf > 0.0 { Cmp::Le } else { Cmp::Lt }, Expr::zero(), w.clone()), out)?;
                } else {
                    let lim = Expr::num(r.abs()) * pi();
                    let angle = Expr::pfun("angle", vec![w.clone()], vec![0]);
                    let (lo, hi) = if rf > 0.0 { (Cmp::Lt, Cmp::Le) } else { (Cmp::Le, Cmp::Lt) };
                    condition(Expr::relation(lo, lim.neg(), angle.clone()), out)?;
                    condition(Expr::relation(hi, angle, lim), out)?;
                    if rf < 0.0 {
                        condition(Expr::relation(Cmp::Ne, w.clone(), Expr::zero()), out)?;
                    }
                }
            } else if rf < 0.0 {
                condition(Expr::relation(Cmp::Ne, w.clone(), Expr::zero()), out)?;
            }
            return inverse_ranges(u, &simplify(&Expr::pow(w.clone(), Expr::num(r.recip()))), x, out);
        }
        Node::Pow(b, _) if matches!(b.node(), Node::Const(Const::E)) => {
            // exp never vanishes; it is periodic, so the logarithm is one of many inverses
            // and nothing more can be said about the argument
            condition(Expr::relation(Cmp::Ne, w.clone(), Expr::zero()), out)?;
        }
        Node::Fun(Func::Abs, _) => {
            // |u| is real and nonnegative (u itself can be either sign: no recursion)
            if let Ok(z) = crate::eval::eval_const(w) {
                if z.im.abs() > 1e-12 * (1.0 + z.re.abs()) || z.re < 0.0 {
                    return None;
                }
            } else {
                condition(Expr::relation(Cmp::Le, Expr::zero(), real_part(w)), out)?;
            }
        }
        Node::Fun(Func::Log, u) => {
            if !crate::assume::is_real(w) {
                let im = Expr::pfun("imag", vec![w.clone()], vec![0]);
                condition(Expr::relation(Cmp::Lt, pi().neg(), im.clone()), out)?;
                condition(Expr::relation(Cmp::Le, im, pi()), out)?;
            }
            return inverse_ranges(u, &w.exp(), x, out);
        }
        Node::Fun(f @ (Func::Asin | Func::Acos | Func::Atan), u) => {
            let re = real_part(w);
            let (lo, hi, strict) = match f {
                Func::Asin => (half_pi().neg(), half_pi(), false),
                Func::Acos => (Expr::zero(), pi(), false),
                _ => (half_pi().neg(), half_pi(), true),
            };
            let op = if strict { Cmp::Lt } else { Cmp::Le };
            condition(Expr::relation(op, lo, re.clone()), out)?;
            condition(Expr::relation(op, re, hi), out)?;
            let inner = match f {
                Func::Asin => Expr::fun(Func::Sin, w.clone()),
                Func::Acos => Expr::fun(Func::Cos, w.clone()),
                _ => Expr::fun(Func::Tan, w.clone()),
            };
            return inverse_ranges(u, &inner, x, out);
        }
        _ => {}
    }
    Some(())
}

/// `real(w)`, with real constant terms and factors taken out (`w` itself when it is real).
fn real_part(w: &Expr) -> Expr {
    let real_const = |t: &Expr| t.is_constant() && crate::assume::is_real(t);
    if crate::assume::is_real(w) {
        return w.clone();
    }
    match w.node() {
        Node::Add(v) if v.iter().any(real_const) => {
            let (c, rest): (Vec<Expr>, Vec<Expr>) = v.iter().cloned().partition(real_const);
            Expr::add(c) + real_part(&Expr::add(rest))
        }
        Node::Mul(v) if v.iter().any(real_const) => {
            let (c, rest): (Vec<Expr>, Vec<Expr>) = v.iter().cloned().partition(real_const);
            Expr::mul(c) * real_part(&Expr::mul(rest))
        }
        _ => Expr::pfun("real", vec![w.clone()], vec![0]),
    }
}

/// `lo op hi` with the constants on one side: `0 <= real(a) - 2` → `2 <= real(a)`,
/// `0 <= pi/2 - real(a)` → `real(a) <= pi/2`.
fn tidy_relation(op: Cmp, lo: &Expr, hi: &Expr) -> Expr {
    let d = simplify(&(hi - lo));
    let (k, r): (Vec<Expr>, Vec<Expr>) = d.terms().into_iter().partition(|t| t.is_constant());
    let (k, r) = (Expr::add(k), Expr::add(r));
    if r.is_zero() {
        return Expr::relation(op, lo.clone(), hi.clone());
    }
    // r + k ≥ 0: −k ≤ r, or (−r) ≤ k when r is negative; a positive number factor divides out
    let (mut lhs, mut rhs) = if r.is_negative_term() { (r.neg(), k) } else { (k.neg(), r) };
    let side = if lhs.is_constant() { &rhs } else { &lhs };
    let (c, _) = side.split_coeff();
    if c.is_positive() && !c.is_one() {
        lhs = simplify(&(lhs / Expr::num(c.clone())));
        rhs = simplify(&(rhs / Expr::num(c)));
    }
    Expr::relation(op, lhs, rhs)
}

/// Add `c` unless it certainly holds; `None` when it certainly fails.
fn condition(c: Expr, out: &mut Vec<Expr>) -> Option<()> {
    let Node::Rel(op, a, b) = c.node() else { return Some(()) };
    let diff = simplify(&(b - a));
    // decide by the value when there are no symbols, or by the sign from the assumptions
    let known = if let Ok(z) = crate::eval::eval_const(&diff) {
        match op {
            Cmp::Ne => Some(z.re != 0.0 || z.im != 0.0),
            _ => (z.im == 0.0).then_some(if *op == Cmp::Lt { z.re > 0.0 } else { z.re >= 0.0 }),
        }
    } else if *op == Cmp::Ne {
        crate::assume::range(&diff).and_then(|r| r.nonzero().then_some(true))
    } else {
        crate::assume::range(&diff).and_then(|r| {
            if r.is_pos() || (*op == Cmp::Le && r.is_nonneg()) {
                Some(true)
            } else if r.is_neg() || (*op == Cmp::Lt && r.is_nonpos()) {
                Some(false)
            } else {
                None
            }
        })
    };
    match known {
        Some(true) => Some(()),
        Some(false) => None,
        None => {
            let c = tidy_relation(*op, a, b);
            if !out.contains(&c) {
                out.push(c);
            }
            Some(())
        }
    }
}

/// A system: the finite solutions, or the unknowns at the end of `vars` made parameters until
/// the rest have finitely many solutions.
fn system(eqs: &[Expr], vars: &[Expr]) -> Result<Conditional, String> {
    let fs: Vec<Expr> = eqs.iter().map(lhs_minus_rhs).collect();
    let mut used = names_in(&fs, vars);
    let n = vars.len();
    let mut last_err = String::new();
    for free in 0..n {
        let (solve_for, made_free) = vars.split_at(n - free);
        let params: Vec<Expr> = made_free
            .iter()
            .map(|_| {
                let name = fresh_name("z", &used);
                used.push(name.clone());
                Expr::sym(&name)
            })
            .collect();
        let pairs: Vec<(Expr, Expr)> = made_free.iter().cloned().zip(params.iter().cloned()).collect();
        let sub: Vec<Expr> = fs.iter().map(|f| subs_many(f, &pairs)).filter(|f| !crate::algebra::is_zero(f)).collect();
        if sub.is_empty() {
            // nothing left to satisfy: every unknown is free (only when there are no equations)
            if solve_for.is_empty() {
                return Ok(finish(vec![params.clone()], params));
            }
            continue;
        }
        let found = if solve_for.is_empty() {
            // all unknowns are parameters: a condition on them
            Err("no unknowns left".to_string())
        } else {
            solve_system(&sub, solve_for)
        };
        match found {
            Ok(rows) => {
                // an unknown left without a value (`x + y == 1` solved for x and y leaves y)
                // is free as well; free unknowns are named z, z1, … in the order of `vars`
                let left: Vec<Expr> = solve_for.iter().enumerate().filter(|(i, v)| rows.iter().any(|r| r[*i] == **v)).map(|(_, v)| v.clone()).collect();
                let taken = names_in(&fs, vars);
                let names: Vec<Expr> = (0..left.len() + params.len()).map(|i| Expr::sym(&fresh_name_nth("z", i, &taken))).collect();
                let rename: Vec<(Expr, Expr)> = left.iter().chain(params.iter()).cloned().zip(names.iter().cloned()).collect();
                let full: Vec<Vec<Expr>> = rows
                    .into_iter()
                    .map(|r| {
                        let mut row: Vec<Expr> = r.iter().map(|e| simplify(&subs_many(e, &rename))).collect();
                        row.extend(names[left.len()..].iter().cloned());
                        row
                    })
                    .collect();
                return Ok(finish(full, names));
            }
            Err(e) if e.contains("infinitely many") || e.contains("underdetermined") || e.contains("no unknowns") => {
                last_err = e;
                continue;
            }
            Err(e) => return Err(e),
        }
    }
    Err(last_err)
}

/// The `i`-th of `base`, `base1`, … not in `used`.
fn fresh_name_nth(base: &str, i: usize, used: &[String]) -> String {
    let mut taken = used.to_vec();
    let mut name = String::new();
    for _ in 0..=i {
        name = fresh_name(base, &taken);
        taken.push(name.clone());
    }
    name
}

/// Attach the conditions: a parameter in a denominator must not make it vanish.
fn finish(solutions: Vec<Vec<Expr>>, parameters: Vec<Expr>) -> Conditional {
    let used: Vec<Expr> = parameters.iter().filter(|p| solutions.iter().any(|r| r.iter().any(|e| !e.free_of(p)))).cloned().collect();
    let conditions = solutions
        .iter()
        .map(|r| {
            let mut cs: Vec<Expr> = Vec::new();
            for e in r {
                let (_, d) = numden(&cancel(e));
                if !d.is_constant() && used.iter().any(|p| !d.free_of(p)) {
                    let c = Expr::relation(Cmp::Ne, d, Expr::zero());
                    if !cs.contains(&c) {
                        cs.push(c);
                    }
                }
            }
            all_of(cs)
        })
        .collect();
    Conditional { solutions, parameters: used, conditions }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn x() -> Expr {
        Expr::sym("x")
    }
    fn show(c: &Conditional) -> (Vec<String>, Vec<String>, Vec<String>) {
        (
            c.solutions.iter().map(|r| r.iter().map(|e| e.to_string()).collect::<Vec<_>>().join(", ")).collect(),
            c.parameters.iter().map(|e| e.to_string()).collect(),
            c.conditions.iter().map(|e| e.to_string()).collect(),
        )
    }

    #[test]
    fn periodic_equations() {
        let c = solve_conditions(&[Expr::equation(Expr::fun(crate::expr::Func::Sin, x()), Expr::zero())], &[x()]).unwrap();
        assert_eq!(show(&c), (vec!["pi*k".into()], vec!["k".into()], vec!["in(k, 'integer')".into()]));
        let c = solve_conditions(&[Expr::equation(Expr::fun(crate::expr::Func::Cos, x()), Expr::rat(1, 2))], &[x()]).unwrap();
        assert_eq!(show(&c).0, vec!["2*pi*k + pi/3", "2*pi*k - pi/3"]);
        let c = solve_conditions(&[Expr::equation(Expr::fun(crate::expr::Func::Sin, Expr::int(2) * x()), Expr::one())], &[x()]).unwrap();
        assert_eq!(show(&c).0, vec!["pi*k + pi/4"]);
        let c = solve_conditions(&[Expr::equation(x().exp(), Expr::int(2))], &[x()]).unwrap();
        assert_eq!(show(&c).0, vec!["2*pi*k*1i + log(2)"]);
        // a polynomial: no parameters
        let c = solve_conditions(&[Expr::equation(x().powi(2), Expr::int(4))], &[x()]).unwrap();
        assert_eq!(show(&c), (vec!["-2".into(), "2".into()], vec![], vec!["symtrue".into(), "symtrue".into()]));
    }

    #[test]
    fn curves_and_surfaces() {
        let (y, z) = (Expr::sym("y"), Expr::sym("zz"));
        let c = solve_conditions(&[Expr::equation(x() + y.clone(), Expr::one())], &[x(), y.clone()]).unwrap();
        assert_eq!(show(&c), (vec!["1 - z, z".into()], vec!["z".into()], vec!["symtrue".into()]));
        let c = solve_conditions(&[Expr::equation(x() + y.clone() + z.clone(), Expr::one()), Expr::equation(x() - y.clone(), Expr::int(2))], &[x(), y.clone(), z]).unwrap();
        assert_eq!(show(&c).0, vec!["3/2 - z/2, -z/2 - 1/2, z"]);
        // x·y = 1: y = 1/z with z ≠ 0
        let c = solve_conditions(&[Expr::equation(x() * y.clone(), Expr::one())], &[x(), y]).unwrap();
        assert_eq!(show(&c), (vec!["1/z, z".into()], vec!["z".into()], vec!["z ~= 0".into()]));
    }
}
