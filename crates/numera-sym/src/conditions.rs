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
    let (n, d) = numden(&cancel(&e));
    if coeffs(&n, x).is_some() {
        let sols = solve_one(eq, x)?;
        let conditions = vec![symtrue(); sols.len()];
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
    let conditions = out.iter().map(|s| all_of(parameters.iter().filter(|k| !s.free_of(k)).map(integer_condition).collect())).collect();
    Ok(Conditional { solutions: out.into_iter().map(|s| vec![s]).collect(), parameters, conditions })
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
