//! Gröbner bases over ℚ by Buchberger's algorithm, with the coprime (first) and chain
//! (second) criteria and the normal selection strategy (pair of least lcm first). The
//! result is the reduced basis with primitive integer coefficients and a positive leading
//! coefficient. With the lexicographic order the basis is triangular, which `solve` uses
//! for polynomial systems: its last polynomials involve only the last unknowns.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use crate::expr::Expr;
use crate::num::Num;

/// Monomial orders, named as MATLAB's `'MonomialOrder'` values.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Order {
    /// `'lexicographic'`: the first variable is largest.
    Lex,
    /// `'degreeInverseLexicographic'` (graded reverse lexicographic), MATLAB's default.
    GRevLex,
}

type Mono = Vec<u32>;
type Poly = Vec<(Mono, Num)>;

const MAX_BASIS: usize = 120;
const MAX_TERMS: usize = 3000;
const MAX_PAIRS: usize = 4000;

fn cmp(order: Order, a: &Mono, b: &Mono) -> Ordering {
    match order {
        Order::Lex => a.cmp(b),
        Order::GRevLex => {
            let (da, db): (u32, u32) = (a.iter().sum(), b.iter().sum());
            da.cmp(&db).then_with(|| {
                // the smaller exponent in the last differing variable is larger
                for (x, y) in a.iter().zip(b).rev() {
                    if x != y {
                        return y.cmp(x);
                    }
                }
                Ordering::Equal
            })
        }
    }
}

fn normalise(order: Order, p: Vec<(Mono, Num)>) -> Poly {
    let mut m: BTreeMap<Mono, Num> = BTreeMap::new();
    for (k, c) in p {
        let e = m.entry(k).or_insert(Num::ZERO);
        *e = e.add(c);
    }
    let mut v: Poly = m.into_iter().filter(|(_, c)| !c.is_zero()).collect();
    v.sort_by(|a, b| cmp(order, &b.0, &a.0));
    v
}

fn divides(a: &Mono, b: &Mono) -> bool {
    a.iter().zip(b).all(|(x, y)| x <= y)
}

fn lcm(a: &Mono, b: &Mono) -> Mono {
    a.iter().zip(b).map(|(x, y)| *x.max(y)).collect()
}

/// `p − c·m·q`.
fn sub_mul(order: Order, p: &Poly, c: Num, m: &Mono, q: &Poly) -> Poly {
    let mut v = p.clone();
    for (k, d) in q {
        v.push((k.iter().zip(m).map(|(x, y)| x + y).collect(), c.mul(*d).neg()));
    }
    normalise(order, v)
}

/// Integer coefficients without common factor and a positive leading coefficient (keeps
/// the numbers small: monic polynomials pile up denominators).
fn monic(p: &Poly) -> Poly {
    let mut den = 1i128;
    let mut num = 0i128;
    for (_, c) in p {
        if !c.is_exact() {
            return p.clone();
        }
        den = den / crate::num::gcd(den, c.denom()) * c.denom();
        num = crate::num::gcd(num, c.numer());
    }
    let mut k = Num::rat(den, num.max(1));
    if p[0].1.is_negative() {
        k = k.neg();
    }
    p.iter().map(|(m, c)| (m.clone(), c.mul(k))).collect()
}

/// `a·p − b·m·q`.
fn comb(order: Order, a: Num, p: &Poly, b: Num, m: &Mono, q: &Poly) -> Poly {
    let mut v: Vec<(Mono, Num)> = p.iter().map(|(k, c)| (k.clone(), c.mul(a))).collect();
    for (k, d) in q {
        v.push((k.iter().zip(m).map(|(x, y)| x + y).collect(), d.mul(b).neg()));
    }
    normalise(order, v)
}

/// The full normal form of `p` modulo `g` (every term reduced).
fn reduce(order: Order, p: &Poly, g: &[Poly]) -> Result<Poly, String> {
    let mut p = p.clone();
    let mut rem: Poly = Vec::new();
    while !p.is_empty() {
        if p.len() > MAX_TERMS || p.iter().any(|(_, c)| !c.is_exact()) {
            return Err("the Gröbner basis computation grows too large".into());
        }
        let (lm, lc) = p[0].clone();
        match g.iter().find(|q| divides(&q[0].0, &lm)) {
            Some(q) => {
                // fraction-free: lc(q)·p − lc(p)·m·q, then the common content removed
                let m: Mono = lm.iter().zip(&q[0].0).map(|(x, y)| x - y).collect();
                let g = Num::int(crate::num::gcd(lc.numer(), q[0].1.numer()).max(1));
                let (a, b) = (q[0].1.div(g), lc.div(g));
                rem = rem.into_iter().map(|(k, c)| (k, c.mul(a))).collect();
                p = comb(order, a, &p, b, &m, q);
                let all: Poly = normalise(order, rem.iter().chain(p.iter()).cloned().collect());
                if !all.is_empty() {
                    let k = monic(&all)[0].1.div(all[0].1);
                    rem = rem.into_iter().map(|(m, c)| (m, c.mul(k))).collect();
                    p = p.into_iter().map(|(m, c)| (m, c.mul(k))).collect();
                }
            }
            None => {
                rem.push((lm, lc));
                p.remove(0);
            }
        }
    }
    Ok(rem)
}

fn spoly(order: Order, f: &Poly, g: &Poly) -> Poly {
    let l = lcm(&f[0].0, &g[0].0);
    let mf: Mono = l.iter().zip(&f[0].0).map(|(x, y)| x - y).collect();
    let mg: Mono = l.iter().zip(&g[0].0).map(|(x, y)| x - y).collect();
    let a = sub_mul(order, &Vec::new(), g[0].1.neg(), &mf, f);
    sub_mul(order, &a, f[0].1, &mg, g)
}

fn buchberger(order: Order, input: Vec<Poly>) -> Result<Vec<Poly>, String> {
    let mut g: Vec<Poly> = Vec::new();
    for p in input {
        let r = reduce(order, &p, &g)?;
        if !r.is_empty() {
            g.push(monic(&r));
        }
    }
    let mut pairs: Vec<(usize, usize)> = (0..g.len()).flat_map(|j| (0..j).map(move |i| (i, j))).collect();
    let mut done = std::collections::HashSet::new();
    let mut steps = 0;
    while !pairs.is_empty() {
        steps += 1;
        if steps > MAX_PAIRS || g.len() > MAX_BASIS {
            return Err("the Gröbner basis computation grows too large".into());
        }
        // normal strategy: the pair with the smallest lcm
        let k = (0..pairs.len()).min_by(|&a, &b| {
            let la = lcm(&g[pairs[a].0][0].0, &g[pairs[a].1][0].0);
            let lb = lcm(&g[pairs[b].0][0].0, &g[pairs[b].1][0].0);
            cmp(order, &la, &lb)
        });
        let (i, j) = pairs.swap_remove(k.unwrap());
        done.insert((i, j));
        let (li, lj) = (&g[i][0].0, &g[j][0].0);
        let l = lcm(li, lj);
        // first criterion: coprime leading monomials reduce to zero
        if li.iter().zip(lj).all(|(a, b)| *a == 0 || *b == 0) {
            continue;
        }
        // second criterion: some g_k with lm | lcm and both pairs with k already treated
        let key = |a: usize, b: usize| (a.min(b), a.max(b));
        if (0..g.len()).any(|k| k != i && k != j && divides(&g[k][0].0, &l) && done.contains(&key(i, k)) && done.contains(&key(j, k))) {
            continue;
        }
        let s = spoly(order, &g[i], &g[j]);
        let r = reduce(order, &s, &g)?;
        if r.is_empty() {
            continue;
        }
        let r = monic(&r);
        let n = g.len();
        g.push(r);
        // a constant: the ideal is everything
        if g[n][0].0.iter().all(|&e| e == 0) {
            return Ok(vec![g[n].clone()]);
        }
        for a in 0..n {
            pairs.push((a, n));
        }
    }
    // reduced basis: drop redundant leading monomials, then interreduce
    let mut keep: Vec<Poly> = Vec::new();
    for (a, p) in g.iter().enumerate() {
        let redundant = g.iter().enumerate().any(|(b, q)| b != a && divides(&q[0].0, &p[0].0) && (q[0].0 != p[0].0 || b < a));
        if !redundant {
            keep.push(p.clone());
        }
    }
    let mut out = Vec::new();
    for a in 0..keep.len() {
        let others: Vec<Poly> = keep.iter().enumerate().filter(|(b, _)| *b != a).map(|(_, q)| q.clone()).collect();
        // the leading term is irreducible by the others, so only the tail changes
        out.push(monic(&reduce(order, &keep[a], &others)?));
    }
    out.sort_by(|a, b| cmp(order, &a[0].0, &b[0].0).reverse());
    Ok(out)
}

fn from_expr(e: &Expr, vars: &[Expr]) -> Result<Vec<(Mono, Num)>, String> {
    let mut v = Vec::new();
    for t in crate::algebra::expand(e).terms() {
        let (c, rest) = t.split_coeff();
        if !c.is_exact() {
            return Err("gbasis needs exact coefficients (use sym(0.5) or fractions)".into());
        }
        let mut m = vec![0u32; vars.len()];
        for f in rest.factors() {
            if f.as_num().is_some() {
                continue;
            }
            let (b, k) = f.base_exp();
            let i = vars.iter().position(|x| *x == b).ok_or_else(|| format!("{t} is not a polynomial term in {}", names(vars)))?;
            let k = k.as_num().and_then(|k| k.as_integer()).filter(|k| *k >= 0).ok_or_else(|| format!("{t} is not a polynomial term in {}", names(vars)))?;
            m[i] += k as u32;
        }
        v.push((m, c));
    }
    Ok(v)
}

fn names(vars: &[Expr]) -> String {
    vars.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(", ")
}

/// Primitive integer coefficients with a positive leading coefficient.
fn to_expr(p: &Poly, vars: &[Expr]) -> Expr {
    let mut den = 1i128;
    let mut num = 0i128;
    for (_, c) in p {
        den = den / crate::num::gcd(den, c.denom()) * c.denom();
        num = crate::num::gcd(num, c.numer());
    }
    let mut k = Num::rat(den, num.max(1));
    if p.first().is_some_and(|(_, c)| c.is_negative()) {
        k = k.neg();
    }
    Expr::add(
        p.iter()
            .map(|(m, c)| {
                let mut f = vec![Expr::num(c.mul(k))];
                for (v, &e) in vars.iter().zip(m) {
                    if e > 0 {
                        f.push(v.powi(e as i128));
                    }
                }
                Expr::mul(f)
            })
            .collect(),
    )
}

/// The exact normal form of `p` modulo the basis `g` (rational division).
fn nf(p: &Poly, g: &[Poly]) -> Result<Poly, String> {
    let mut p = p.clone();
    let mut rem: Poly = Vec::new();
    while !p.is_empty() {
        if p.len() > MAX_TERMS || p.iter().any(|(_, c)| !c.is_exact()) {
            return Err("the Gröbner basis computation grows too large".into());
        }
        let (lm, lc) = p[0].clone();
        match g.iter().find(|q| divides(&q[0].0, &lm)) {
            Some(q) => {
                let m: Mono = lm.iter().zip(&q[0].0).map(|(x, y)| x - y).collect();
                p = sub_mul(Order::GRevLex, &p, lc.div(q[0].1), &m, q);
            }
            None => {
                rem.push((lm, lc));
                p.remove(0);
            }
        }
    }
    Ok(rem)
}

/// Whether the ideal of the basis (in its own order) has finitely many zeros: every
/// variable has a pure power among the leading monomials.
fn zero_dimensional(g: &[Poly], n: usize) -> bool {
    (0..n).all(|i| g.iter().any(|p| p[0].0.iter().enumerate().all(|(j, &e)| (j == i) == (e > 0))))
}

/// FGLM: the lexicographic basis of a zero-dimensional ideal from its grevlex basis, by
/// finding linear relations among the normal forms of monomials taken in increasing lex
/// order.
fn fglm(g: &[Poly], n: usize) -> Result<Vec<Poly>, String> {
    type Vec_ = BTreeMap<Mono, Num>;
    // echelon rows: (normal form, combination of staircase monomials, pivot)
    let mut rows: Vec<(Vec_, BTreeMap<usize, Num>, Mono)> = Vec::new();
    let mut stairs: Vec<Mono> = Vec::new();
    let mut lex: Vec<Poly> = Vec::new();
    let mut todo: std::collections::BTreeSet<Mono> = std::collections::BTreeSet::new();
    todo.insert(vec![0; n]);
    while let Some(m) = todo.pop_first() {
        if lex.iter().any(|p| divides(&p[0].0, &m)) || stairs.contains(&m) {
            continue;
        }
        if stairs.len() > 200 {
            return Err("the system has too many solutions for an exact Gröbner basis".into());
        }
        let mut v: Vec_ = nf(&vec![(m.clone(), Num::ONE)], g)?.into_iter().collect();
        let idx = stairs.len();
        let mut combo: BTreeMap<usize, Num> = BTreeMap::new();
        combo.insert(idx, Num::ONE);
        for (rv, rc, piv) in &rows {
            let Some(&c) = v.get(piv) else { continue };
            let k = c.div(rv[piv]);
            for (key, x) in rv {
                let e = v.entry(key.clone()).or_insert(Num::ZERO);
                *e = e.sub(k.mul(*x));
                if !e.is_exact() {
                    return Err("the Gröbner basis computation grows too large".into());
                }
            }
            v.retain(|_, x| !x.is_zero());
            for (i, x) in rc {
                let e = combo.entry(*i).or_insert(Num::ZERO);
                *e = e.sub(k.mul(*x));
            }
            combo.retain(|_, x| !x.is_zero());
        }
        if v.is_empty() {
            // m + Σ c_i·stairs_i = 0: a new lex basis polynomial with leading monomial m
            let mut p: Vec<(Mono, Num)> = vec![(m.clone(), combo[&idx])];
            for (i, c) in &combo {
                if *i != idx {
                    p.push((stairs[*i].clone(), *c));
                }
            }
            lex.push(monic(&normalise(Order::Lex, p)));
        } else {
            let piv = v.keys().next_back().unwrap().clone();
            rows.push((v, combo, piv));
            stairs.push(m.clone());
            for i in 0..n {
                let mut mm = m.clone();
                mm[i] += 1;
                todo.insert(mm);
            }
        }
    }
    lex.sort_by(|a, b| cmp(Order::Lex, &b[0].0, &a[0].0));
    Ok(lex)
}

/// A lexicographic basis for `solve`, and whether the system has finitely many solutions.
pub(crate) fn lex_basis(polys: &[Expr], vars: &[Expr]) -> Result<(Vec<Expr>, bool), String> {
    let mut input = Vec::new();
    for p in polys {
        let q = normalise(Order::GRevLex, from_expr(p, vars)?);
        if !q.is_empty() {
            input.push(q);
        }
    }
    let grev = buchberger(Order::GRevLex, input.clone())?;
    if grev.len() == 1 && grev[0][0].0.iter().all(|&e| e == 0) {
        return Ok((vec![Expr::one()], true));
    }
    let zero_dim = zero_dimensional(&grev, vars.len());
    let lex = if zero_dim {
        fglm(&grev, vars.len())?
    } else {
        buchberger(Order::Lex, input.into_iter().map(|p| normalise(Order::Lex, p)).collect())?
    };
    Ok((lex.iter().map(|p| to_expr(p, vars)).collect(), zero_dim))
}

/// The reduced Gröbner basis of the polynomials `polys` in `vars`.
pub fn gbasis(polys: &[Expr], vars: &[Expr], order: Order) -> Result<Vec<Expr>, String> {
    if order == Order::Lex {
        // through grevlex and FGLM when the ideal is zero-dimensional (smaller numbers)
        let ps: Vec<Expr> = polys.iter().map(|p| match p.node() {
            crate::expr::Node::Eq(a, b) => a - b,
            _ => p.clone(),
        }).collect();
        if let Ok((b, true)) = lex_basis(&ps, vars) {
            return Ok(b);
        }
    }
    let mut input = Vec::new();
    for p in polys {
        let p = match p.node() {
            crate::expr::Node::Eq(a, b) => a - b,
            _ => p.clone(),
        };
        let q = normalise(order, from_expr(&p, vars)?);
        if !q.is_empty() {
            input.push(q);
        }
    }
    if input.is_empty() {
        return Ok(vec![Expr::zero()]);
    }
    Ok(buchberger(order, input)?.iter().map(|p| to_expr(p, vars)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn show(v: &[Expr]) -> Vec<String> {
        v.iter().map(|e| e.to_string()).collect()
    }

    #[test]
    fn bases() {
        let (x, y, z) = (Expr::sym("x"), Expr::sym("y"), Expr::sym("z"));
        let vars = [x.clone(), y.clone()];
        // circle and line: lex basis is triangular
        let ps = [x.powi(2) + y.powi(2) - Expr::int(25), &x - &y - Expr::one()];
        assert_eq!(show(&gbasis(&ps, &vars, Order::Lex).unwrap()), ["x - y - 1", "y^2 + y - 12"]);
        // inconsistent: the basis is 1
        let ps = [&x + &y - Expr::one(), &x + &y - Expr::int(2)];
        assert_eq!(show(&gbasis(&ps, &vars, Order::GRevLex).unwrap()), ["1"]);
        // the classic example (Cox–Little–O'Shea): x^2 - y, x^3 - z in lex x > y > z
        let vars3 = [x.clone(), y.clone(), z.clone()];
        let ps = [x.powi(2) - &y, x.powi(3) - &z];
        assert_eq!(show(&gbasis(&ps, &vars3, Order::Lex).unwrap()), ["x^2 - y", "x*y - z", "x*z - y^2", "y^3 - z^2"]);
        // Katsura-3 through grevlex and FGLM: the last lex polynomial is univariate
        let v: Vec<Expr> = ["a", "b", "c", "d"].iter().map(|s| Expr::sym(s)).collect();
        let (a, b, c, d) = (v[0].clone(), v[1].clone(), v[2].clone(), v[3].clone());
        let two = || Expr::int(2);
        let ps = vec![
            &a + two() * &b + two() * &c + two() * &d - Expr::one(),
            a.powi(2) + two() * b.powi(2) + two() * c.powi(2) + two() * d.powi(2) - &a,
            two() * &a * &b + two() * &b * &c + two() * &c * &d - &b,
            b.powi(2) + two() * &a * &c + two() * &b * &d - &c,
        ];
        let lex = gbasis(&ps, &v, Order::Lex).unwrap();
        assert_eq!(lex.len(), 4);
        assert_eq!(lex[3].to_string(), "128304*d^8 - 93312*d^7 + 15552*d^6 + 3144*d^5 - 1120*d^4 + 36*d^3 + 15*d^2 - d");
        assert_eq!(gbasis(&ps, &v, Order::GRevLex).unwrap().len(), 7);
    }
}
