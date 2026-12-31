//! Linear regression models `fitlm`: a table or a matrix of predictors, a model given by
//! name ("linear", "interactions", "purequadratic", "quadratic", "constant") or by a
//! Wilkinson formula, and categorical predictors, as MATLAB defines them.
//!
//! Formulas: `y ~ terms` with `+` (add), `-` (remove; `- 1` removes the intercept), `:`
//! (interaction), `*` (`a*b` is `a + b + a:b`), `^` (`x^2` is `x + x^2`, `(a + b)^2` is
//! `a + b + a^2 + a:b + b^2`) and parentheses. A categorical predictor with L levels gives
//! L − 1 indicator columns against its first level (levels in sorted order), named
//! `var_level` (all L levels when the term without that variable is not in the model, as
//! in `y ~ g - 1`); a power of a categorical predictor is the predictor itself. Terms are put in
//! MATLAB's order: by degree, then products before powers, then in the order of the
//! variables.

use super::describe::{least_squares, Fit};
use super::dist::{f_upper, tcdf};
use super::arg;
use crate::containers::{cell_val, CellArray, StructArray};
use crate::data::{Column, Table};
use crate::error::{Error, Result};
use crate::interp::Interpreter;
use crate::matrix::Matrix;
use crate::value::{fmt_num, Value};
use std::rc::Rc;

pub fn register(it: &mut Interpreter) {
    it.register(
        "fitlm",
        "mdl = fitlm(X, y) — linear regression with an intercept; mdl = fitlm(T) uses the last table variable as the response.\n  fitlm(X, y, modelspec) or fitlm(T, modelspec): modelspec is \"linear\" (default), \"constant\", \"interactions\", \"purequadratic\", \"quadratic\" or a Wilkinson formula such as \"y ~ x1 + x2*x3 - 1\" (+ add, - remove, : interaction, * all products, ^ powers; X columns are x1, x2, ..., y is y).\n  Text table variables are categorical: L levels give L − 1 indicator columns against the first level (sorted), named var_level. Options: \"CategoricalVars\" (names or indices of numeric predictors to treat as categorical), \"VarNames\", \"ResponseVar\", \"PredictorVars\", \"Intercept\" (true).\n  Gives a struct: Formula, CoefficientNames, Coefficients (a table of Estimate, SE, tStat, pValue), NumObservations, DFE, RMSE, Rsquared (Ordinary, Adjusted), SSE, SST, Fstat, pValue, Fitted, Residuals.\n  Example: mdl = fitlm(T, \"y ~ x*g\") fits a line per level of g.\n  A rank-deficient design (a column that is a combination of others) keeps the columns that pivoted QR finds independent, as MATLAB:\n  the others get Estimate 0, SE 0 and tStat/pValue NaN; DFE = n − NumEstimatedCoefficients.",
        fitlm,
    );
}

/// A predictor or response variable.
#[derive(Clone)]
enum Var {
    Num(Vec<f64>),
    /// Level index of each observation (None: missing) and the level names, sorted.
    Cat(Vec<Option<usize>>, Vec<String>),
}

/// A term: the power of each variable (0: not in the term).
type Term = Vec<u32>;

fn categorical_from_text(v: &[String]) -> Var {
    let mut levels: Vec<String> = v.iter().filter(|s| !s.is_empty()).cloned().collect();
    levels.sort();
    levels.dedup();
    let idx = v.iter().map(|s| if s.is_empty() { None } else { levels.binary_search(s).ok() }).collect();
    Var::Cat(idx, levels)
}

fn categorical_from_numbers(v: &[f64]) -> Var {
    let mut levels: Vec<f64> = v.iter().copied().filter(|x| !x.is_nan()).collect();
    levels.sort_by(f64::total_cmp);
    levels.dedup();
    let idx = v.iter().map(|x| if x.is_nan() { None } else { levels.binary_search_by(|l| l.total_cmp(x)).ok() }).collect();
    Var::Cat(idx, levels.iter().map(|&l| fmt_num(l)).collect())
}

// ---------------------------------------------------------------- formulas

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Name(String),
    Num(f64),
    Op(char),
}

fn tokens(s: &str) -> Result<Vec<Tok>> {
    let mut out = Vec::new();
    let c: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < c.len() {
        let ch = c[i];
        if ch.is_whitespace() {
            i += 1;
        } else if ch.is_ascii_alphabetic() || ch == '_' {
            let st = i;
            while i < c.len() && (c[i].is_ascii_alphanumeric() || c[i] == '_') {
                i += 1;
            }
            out.push(Tok::Name(c[st..i].iter().collect()));
        } else if ch.is_ascii_digit() || ch == '.' {
            let st = i;
            while i < c.len() && (c[i].is_ascii_digit() || c[i] == '.') {
                i += 1;
            }
            let t: String = c[st..i].iter().collect();
            out.push(Tok::Num(t.parse().map_err(|_| Error::msg(format!("formula: bad number \"{t}\"")))?));
        } else if "+-*:^()~".contains(ch) {
            out.push(Tok::Op(ch));
            i += 1;
        } else {
            return Err(Error::msg(format!("formula: unexpected character '{ch}'")).hint("formulas use names, numbers and + - * : ^ ( ) ~"));
        }
    }
    Ok(out)
}

struct Parser<'a> {
    t: Vec<Tok>,
    i: usize,
    names: &'a [String],
    cat: &'a [bool],
}

/// A set of terms, with the intercept as the all-zero term.
type Set = Vec<Term>;

fn add_terms(a: &mut Set, b: Set) {
    for t in b {
        if !a.contains(&t) {
            a.push(t);
        }
    }
}

impl Parser<'_> {
    fn peek(&self) -> Option<&Tok> {
        self.t.get(self.i)
    }
    fn eat(&mut self, c: char) -> bool {
        if self.peek() == Some(&Tok::Op(c)) {
            self.i += 1;
            true
        } else {
            false
        }
    }
    fn product(&self, a: &Set, b: &Set) -> Set {
        let mut out = Vec::new();
        for x in a {
            for y in b {
                let t: Term = x.iter().zip(y).enumerate().map(|(k, (p, q))| if self.cat[k] { p.saturating_add(*q).min(1) } else { p.saturating_add(*q) }).collect();
                add_terms(&mut out, vec![t]);
            }
        }
        out
    }
    /// sum := ['-'] prod (('+' | '-') prod)*  — gives the added and the removed terms.
    fn sum(&mut self) -> Result<(Set, Set)> {
        let (mut plus, mut minus) = (Vec::new(), Vec::new());
        let mut neg = self.eat('-');
        loop {
            let s = self.star()?;
            if neg { add_terms(&mut minus, s) } else { add_terms(&mut plus, s) }
            if self.eat('+') {
                neg = false;
            } else if self.eat('-') {
                neg = true;
            } else {
                break;
            }
        }
        Ok((plus, minus))
    }
    fn star(&mut self) -> Result<Set> {
        let mut a = self.colon()?;
        while self.eat('*') {
            let b = self.colon()?;
            let ab = self.product(&a, &b);
            add_terms(&mut a, b);
            add_terms(&mut a, ab);
        }
        Ok(a)
    }
    fn colon(&mut self) -> Result<Set> {
        let mut a = self.power()?;
        while self.eat(':') {
            let b = self.power()?;
            a = self.product(&a, &b);
        }
        Ok(a)
    }
    fn power(&mut self) -> Result<Set> {
        let a = self.atom()?;
        if self.eat('^') {
            let k = match self.peek() {
                Some(Tok::Num(k)) if *k >= 1.0 && k.fract() == 0.0 => *k as usize,
                _ => return Err(Error::msg("formula: ^ needs a positive whole number")),
            };
            self.i += 1;
            let mut out = a.clone();
            let mut cur = a.clone();
            for _ in 1..k {
                cur = self.product(&cur, &a);
                add_terms(&mut out, cur.clone());
            }
            return Ok(out);
        }
        Ok(a)
    }
    fn atom(&mut self) -> Result<Set> {
        let nv = self.names.len();
        match self.peek().cloned() {
            Some(Tok::Op('(')) => {
                self.i += 1;
                let (plus, minus) = self.sum()?;
                if !self.eat(')') {
                    return Err(Error::msg("formula: a ( has no matching )"));
                }
                Ok(plus.into_iter().filter(|t| !minus.contains(t)).collect())
            }
            Some(Tok::Num(v)) if v == 1.0 || v == 0.0 => {
                self.i += 1;
                // 1 is the intercept; "+ 0" (or "- 1") leaves it out, handled by the caller
                Ok(if v == 1.0 { vec![vec![0; nv]] } else { vec![vec![u32::MAX; nv]] })
            }
            Some(Tok::Name(n)) => {
                self.i += 1;
                let k = self.names.iter().position(|x| *x == n).ok_or_else(|| Error::msg(format!("formula: unknown variable \"{n}\"")).hint(format!("the predictors are {}", self.names.join(", "))))?;
                let mut t = vec![0; nv];
                t[k] = 1;
                Ok(vec![t])
            }
            other => Err(Error::msg(format!("formula: unexpected {}", other.map_or("end".to_string(), |t| format!("{t:?}"))))),
        }
    }
}

/// The response name and the terms of a formula over the predictor names.
fn parse_formula(f: &str, response_names: &[String], names: &[String], cat: &[bool]) -> Result<(String, Set)> {
    let (lhs, rhs) = f.split_once('~').ok_or_else(|| Error::msg(format!("\"{f}\" is not a model name or a formula")).hint("a formula looks like \"y ~ x1 + x2\"; model names: linear, constant, interactions, purequadratic, quadratic"))?;
    let lhs = lhs.trim().to_string();
    if !response_names.contains(&lhs) {
        return Err(Error::msg(format!("formula: unknown response \"{lhs}\"")));
    }
    let mut p = Parser { t: tokens(rhs)?, i: 0, names, cat };
    let (plus, minus) = p.sum()?;
    if p.i != p.t.len() {
        return Err(Error::msg(format!("formula: unexpected {:?}", p.t[p.i])));
    }
    let zero = vec![0u32; names.len()];
    let none = vec![u32::MAX; names.len()];
    let mut terms = vec![zero.clone()];
    add_terms(&mut terms, plus.iter().filter(|t| **t != none).cloned().collect());
    if plus.contains(&none) || minus.contains(&zero) {
        terms.retain(|t| *t != zero);
    }
    terms.retain(|t| !minus.contains(t));
    Ok((lhs, terms))
}

fn named_model(spec: &str, nv: usize, cat: &[bool]) -> Option<Set> {
    let unit = |k: usize| -> Term { (0..nv).map(|j| (j == k) as u32).collect() };
    let mut terms: Set = vec![vec![0; nv]];
    let linear = |t: &mut Set| (0..nv).for_each(|k| t.push(unit(k)));
    let pairs = |t: &mut Set| {
        for a in 0..nv {
            for b in a + 1..nv {
                t.push((0..nv).map(|j| (j == a || j == b) as u32).collect());
            }
        }
    };
    let squares = |t: &mut Set| (0..nv).filter(|&k| !cat[k]).for_each(|k| t.push((0..nv).map(|j| 2 * (j == k) as u32).collect()));
    match spec.to_ascii_lowercase().as_str() {
        "constant" => {}
        "linear" => linear(&mut terms),
        "interactions" => {
            linear(&mut terms);
            pairs(&mut terms);
        }
        "purequadratic" => {
            linear(&mut terms);
            squares(&mut terms);
        }
        "quadratic" => {
            linear(&mut terms);
            pairs(&mut terms);
            squares(&mut terms);
        }
        _ => return None,
    }
    Some(terms)
}

/// MATLAB's term order: degree, then the highest power, then the variables in order.
fn sort_terms(terms: &mut Set) {
    terms.sort_by(|a, b| {
        let deg = |t: &Term| t.iter().sum::<u32>();
        let top = |t: &Term| t.iter().copied().max().unwrap_or(0);
        deg(a).cmp(&deg(b)).then(top(a).cmp(&top(b))).then(b.cmp(a))
    });
}

// ---------------------------------------------------------------- the fit

fn text_list(v: &Value) -> Result<Vec<String>> {
    match v {
        Value::Cell(c) => c.data.iter().map(|e| e.as_str().map(str::to_string)).collect(),
        Value::Strs(s) => Ok(s.data.clone()),
        v => Ok(vec![v.as_str()?.to_string()]),
    }
}

/// Indices into `names` given by names, 1-based numbers or a logical mask.
fn var_indices(v: &Value, names: &[String]) -> Result<Vec<usize>> {
    let find = |s: &str| names.iter().position(|n| n == s).ok_or_else(|| Error::msg(format!("there is no variable \"{s}\"")));
    match v {
        Value::Cell(_) | Value::Strs(_) | Value::Char(_) | Value::Str(_) => text_list(v)?.iter().map(|s| find(s)).collect(),
        Value::Bool(m) => Ok(m.data.iter().enumerate().filter(|(_, b)| **b != 0.0).map(|(k, _)| k).collect()),
        v => v
            .to_matrix()?
            .data
            .iter()
            .map(|&k| if k >= 1.0 && (k as usize) <= names.len() { Ok(k as usize - 1) } else { Err(Error::msg(format!("there is no variable {k}"))) })
            .collect(),
    }
}

fn fitlm(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    // data arguments, then the model, then name-value options
    let is_table = matches!(a.first(), Some(Value::Table(_)));
    let ndata = if is_table { 1 } else { 2 };
    if a.len() < ndata {
        return Err(Error::msg("use fitlm(X, y), fitlm(T) or fitlm(..., modelspec)"));
    }
    let mut i = ndata;
    let option_names = ["intercept", "categoricalvars", "varnames", "responsevar", "predictorvars"];
    let mut spec: Option<String> = None;
    if let Some(s) = a.get(i).and_then(|v| v.text()) {
        if !option_names.contains(&s.to_ascii_lowercase().as_str()) {
            spec = Some(s.to_string());
            i += 1;
        }
    }
    let (mut intercept, mut catvars, mut varnames, mut respvar, mut predvars) = (true, None, None, None, None);
    while i < a.len() {
        let name = a[i].text().ok_or_else(|| Error::msg("fitlm: expected an option name"))?.to_ascii_lowercase();
        let v = arg(&a, i + 1).map_err(|_| Error::msg(format!("option \"{name}\" has no value")))?.clone();
        match name.as_str() {
            "intercept" => intercept = v.is_true(),
            "categoricalvars" => catvars = Some(v),
            "varnames" => varnames = Some(text_list(&v)?),
            "responsevar" => respvar = Some(v),
            "predictorvars" => predvars = Some(v),
            _ => return Err(Error::msg(format!("unknown option \"{name}\"")).hint("the options are Intercept, CategoricalVars, VarNames, ResponseVar and PredictorVars")),
        }
        i += 2;
    }
    // all variables (predictor candidates and the response), with names
    let (mut names, mut vars): (Vec<String>, Vec<Var>) = if let Value::Table(t) = &a[0] {
        let vars = t
            .cols
            .iter()
            .zip(&t.names)
            .map(|(c, n)| match c {
                Column::Num(v) => Ok(Var::Num(v.clone())),
                Column::Str(v) => Ok(categorical_from_text(v)),
                _ => Err(Error::msg(format!("fitlm: variable \"{n}\" must hold numbers or text"))),
            })
            .collect::<Result<_>>()?;
        (t.names.clone(), vars)
    } else {
        let x = a[0].to_matrix()?;
        let x = if x.rows == 1 && x.cols > 1 { x.transpose() } else { x };
        let y = a[1].to_matrix()?.data;
        let mut vars: Vec<Var> = (0..x.cols).map(|c| Var::Num(x.data[c * x.rows..(c + 1) * x.rows].to_vec())).collect();
        vars.push(Var::Num(y.to_vec()));
        let names = (1..=x.cols).map(|k| format!("x{k}")).chain(std::iter::once("y".to_string())).collect();
        (names, vars)
    };
    if let Some(vn) = varnames {
        if vn.len() != names.len() {
            return Err(Error::msg(format!("VarNames needs {} names (the predictors and the response)", names.len())));
        }
        names = vn;
    }
    let nobs = match &vars[0] {
        Var::Num(v) => v.len(),
        Var::Cat(v, _) => v.len(),
    };
    if vars.iter().any(|v| match v {
        Var::Num(x) => x.len() != nobs,
        Var::Cat(x, _) => x.len() != nobs,
    }) {
        return Err(Error::msg("fitlm: X and y must have the same number of rows"));
    }
    if let Some(c) = &catvars {
        for k in var_indices(c, &names)? {
            if let Var::Num(v) = &vars[k] {
                vars[k] = categorical_from_numbers(v);
            }
        }
    }
    let cat: Vec<bool> = vars.iter().map(|v| matches!(v, Var::Cat(..))).collect();
    // the response and the terms
    let (resp, mut terms) = match spec.as_deref() {
        Some(f) if f.contains('~') => {
            let (r, t) = parse_formula(f, &names, &names, &cat)?;
            (names.iter().position(|n| *n == r).expect("checked"), t)
        }
        spec => {
            let resp = match &respvar {
                Some(v) => *var_indices(v, &names)?.first().ok_or_else(|| Error::msg("ResponseVar names no variable"))?,
                None => names.len() - 1,
            };
            let preds: Vec<usize> = match &predvars {
                Some(v) => var_indices(v, &names)?,
                None => (0..names.len()).filter(|&k| k != resp).collect(),
            };
            let sub_cat: Vec<bool> = preds.iter().map(|&k| cat[k]).collect();
            let s = spec.unwrap_or("linear");
            let sub = named_model(s, preds.len(), &sub_cat).ok_or_else(|| Error::msg(format!("\"{s}\" is not a model name or a formula")).hint("use linear, constant, interactions, purequadratic, quadratic or a formula such as \"y ~ x1 + x2\""))?;
            let full = sub
                .into_iter()
                .map(|t| {
                    let mut f = vec![0; names.len()];
                    for (j, &k) in preds.iter().enumerate() {
                        f[k] = t[j];
                    }
                    f
                })
                .collect();
            (resp, full)
        }
    };
    if !intercept {
        terms.retain(|t| t.iter().any(|&p| p > 0));
    }
    if terms.iter().any(|t| t[resp] > 0) {
        return Err(Error::msg(format!("the response \"{}\" cannot also be a predictor", names[resp])));
    }
    sort_terms(&mut terms);
    let Var::Num(yall) = &vars[resp] else {
        return Err(Error::msg(format!("the response \"{}\" must be numeric", names[resp])));
    };
    // the observations with every value used
    let used: Vec<usize> = (0..names.len()).filter(|&k| k == resp || terms.iter().any(|t| t[k] > 0)).collect();
    let rows: Vec<usize> = (0..nobs)
        .filter(|&r| {
            used.iter().all(|&k| match &vars[k] {
                Var::Num(v) => !v[r].is_nan(),
                Var::Cat(v, _) => v[r].is_some(),
            })
        })
        .collect();
    let y: Vec<f64> = rows.iter().map(|&r| yall[r]).collect();
    // the design matrix, term by term
    let mut cols: Vec<Vec<f64>> = Vec::new();
    let mut coef_names: Vec<String> = Vec::new();
    for t in &terms {
        let mut part: Vec<(String, Vec<f64>)> = vec![(String::new(), vec![1.0; rows.len()])];
        for (k, &p) in t.iter().enumerate() {
            if p == 0 {
                continue;
            }
            let pieces: Vec<(String, Vec<f64>)> = match &vars[k] {
                Var::Num(v) => {
                    let name = if p == 1 { names[k].clone() } else { format!("{}^{p}", names[k]) };
                    vec![(name, rows.iter().map(|&r| v[r].powi(p as i32)).collect())]
                }
                // all levels when the term without this variable is not in the model
                Var::Cat(idx, levels) => (if terms.iter().any(|u| u.iter().enumerate().all(|(j, &q)| if j == k { q == 0 } else { q == t[j] })) { 1 } else { 0 }..levels.len())
                    .map(|l| (format!("{}_{}", names[k], levels[l]), rows.iter().map(|&r| (idx[r] == Some(l)) as i32 as f64).collect()))
                    .collect(),
            };
            let mut next = Vec::new();
            for (pn, pv) in &pieces {
                for (cn, cv) in &part {
                    let name = if cn.is_empty() { pn.clone() } else { format!("{cn}:{pn}") };
                    next.push((name, cv.iter().zip(pv).map(|(a, b)| a * b).collect()));
                }
            }
            part = next;
        }
        for (n, c) in part {
            coef_names.push(if n.is_empty() { "(Intercept)".into() } else { n });
            cols.push(c);
        }
    }
    let n = y.len();
    let p = cols.len();
    let design = Matrix::new(n, p, cols.concat());
    let f: Fit = least_squares(&design, &y)?;
    let has_int = terms.first().is_some_and(|t| t.iter().all(|&p| p == 0));
    let (nf, pf) = (n as f64, f.rank as f64);
    let dfe = nf - pf;
    let tstat: Vec<f64> = f.b.iter().zip(&f.se).map(|(b, s)| b / s).collect();
    let pv: Vec<f64> = tstat.iter().map(|t| 2.0 * tcdf(-t.abs(), dfe)).collect();
    let coef = Table::new(
        vec!["Name".into(), "Estimate".into(), "SE".into(), "tStat".into(), "pValue".into()],
        vec![Column::Str(coef_names.clone()), Column::Num(f.b.clone()), Column::Num(f.se.clone()), Column::Num(tstat), Column::Num(pv)],
    )?;
    let sst = if has_int { f.sst } else { y.iter().map(|v| v * v).sum() };
    let r2 = 1.0 - f.sse / sst;
    let dfm = if has_int { pf - 1.0 } else { pf };
    let adj = 1.0 - (1.0 - r2) * (nf - has_int as i32 as f64) / dfe;
    let fstat = ((sst - f.sse) / dfm) / (f.sse / dfe);
    let term_text: Vec<String> = terms
        .iter()
        .map(|t| {
            let parts: Vec<String> = t.iter().enumerate().filter(|(_, &p)| p > 0).map(|(k, &p)| if p == 1 { names[k].clone() } else { format!("{}^{p}", names[k]) }).collect();
            if parts.is_empty() { "1".to_string() } else { parts.join(":") }
        })
        .collect();
    let rsq = StructArray::scalar(vec![("Ordinary".into(), Value::scalar(r2)), ("Adjusted".into(), Value::scalar(adj))]);
    let s = StructArray::scalar(vec![
        ("Formula".into(), Value::Str(format!("{} ~ {}", names[resp], term_text.join(" + ")))),
        ("CoefficientNames".into(), cell_val(CellArray::new(1, p, coef_names.into_iter().map(Value::Char).collect()))),
        ("Coefficients".into(), Value::Table(Rc::new(coef))),
        ("NumObservations".into(), Value::scalar(nf)),
        ("NumCoefficients".into(), Value::scalar(p as f64)),
        ("NumEstimatedCoefficients".into(), Value::scalar(pf)),
        ("DFE".into(), Value::scalar(dfe)),
        ("RMSE".into(), Value::scalar((f.sse / dfe).sqrt())),
        ("Rsquared".into(), Value::Struct(Rc::new(rsq))),
        ("SSE".into(), Value::scalar(f.sse)),
        ("SST".into(), Value::scalar(sst)),
        ("Fstat".into(), Value::scalar(fstat)),
        ("pValue".into(), Value::scalar(f_upper(fstat, dfm, dfe))),
        ("Fitted".into(), Value::Num(Matrix::col_vec(f.fitted))),
        ("Residuals".into(), Value::Num(Matrix::col_vec(f.resid))),
    ]);
    Ok(vec![Value::Struct(Rc::new(s))])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn terms(f: &str, n: usize, cat: &[bool]) -> Vec<Term> {
        let names: Vec<String> = (1..=n).map(|k| format!("x{k}")).chain(["y".to_string()]).collect();
        let mut c = cat.to_vec();
        c.push(false);
        let (_, mut t) = parse_formula(f, &names, &names, &c).unwrap();
        sort_terms(&mut t);
        t.into_iter().map(|mut v| {
            v.pop();
            v
        }).collect()
    }

    #[test]
    fn formulas_expand_like_matlab() {
        assert_eq!(terms("y ~ x1*x2", 2, &[false, false]), vec![vec![0, 0], vec![1, 0], vec![0, 1], vec![1, 1]]);
        assert_eq!(terms("y ~ x1*x2 - 1", 2, &[false, false]), vec![vec![1, 0], vec![0, 1], vec![1, 1]]);
        assert_eq!(terms("y ~ x1^2", 2, &[false, false]), vec![vec![0, 0], vec![1, 0], vec![2, 0]]);
        assert_eq!(terms("y ~ (x1 + x2)^2", 2, &[false, false]), vec![vec![0, 0], vec![1, 0], vec![0, 1], vec![1, 1], vec![2, 0], vec![0, 2]]);
        assert_eq!(terms("y ~ x1*x2*x3 - x1:x2:x3", 3, &[false; 3]).len(), 7);
        assert_eq!(terms("y ~ 1", 1, &[false]), vec![vec![0]]);
        // a categorical variable has no powers
        assert_eq!(terms("y ~ x1^2", 1, &[true]), vec![vec![0], vec![1]]);
    }
}
