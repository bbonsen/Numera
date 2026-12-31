//! Categorical arrays, as MATLAB's `categorical`: values out of a fixed list of categories,
//! such as `["small" "large" "small"]` with the categories small and large. An array is an
//! [`Object`] holding codes (1 for the first category, 0 for `<undefined>`) and the shared
//! category list, which may be ordinal (ordered, so `<` and `max` mean something).
//!
//! In a table a categorical column is a text column with its categories kept beside it
//! (`Table::categories`, as units and zones are), so sorting, grouping and joins work on
//! the text, and `T.c` gives the categorical back. Undefined values are empty text there.

use crate::ast::BinOp;
use crate::error::{Error, Result};
use crate::handles::{object_ref, object_val, Object};
use crate::interp::Interpreter;
use crate::matrix::Matrix;
use crate::value::Value;
use std::rc::Rc;

/// The categories of a categorical array, and whether they are ordered.
#[derive(Clone, Debug, PartialEq)]
pub struct Cats {
    pub names: Vec<String>,
    pub ordinal: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Categorical {
    /// 1-based category numbers; 0 is undefined.
    pub codes: Matrix,
    pub cats: Rc<Cats>,
}

const UNDEFINED: &str = "<undefined>";

impl Categorical {
    fn len(&self) -> usize {
        self.codes.data.len()
    }

    fn text(&self, k: usize) -> &str {
        match self.codes.data[k] as usize {
            0 => UNDEFINED,
            c => &self.cats.names[c - 1],
        }
    }

    /// The values as text, with empty text for undefined ones (a table column).
    pub fn texts(&self) -> Vec<String> {
        self.codes.data.iter().map(|&c| if c == 0.0 { String::new() } else { self.cats.names[c as usize - 1].clone() }).collect()
    }

    fn with_codes(&self, codes: Matrix) -> Categorical {
        Categorical { codes, cats: self.cats.clone() }
    }

    fn counts(&self) -> Vec<f64> {
        let mut n = vec![0.0; self.cats.names.len()];
        for &c in &self.codes.data {
            if c > 0.0 {
                n[c as usize - 1] += 1.0;
            }
        }
        n
    }

    /// The same values with other categories (values not among them become undefined).
    fn recode(&self, cats: Rc<Cats>) -> Categorical {
        let codes = self.codes.map(|c| if c == 0.0 { 0.0 } else { cats.names.iter().position(|n| *n == self.cats.names[c as usize - 1]).map_or(0.0, |k| (k + 1) as f64) });
        Categorical { codes, cats }
    }
}

impl Object for Categorical {
    fn class(&self) -> &'static str {
        "categorical"
    }
    fn display(&self, name: &str) -> String {
        let (r, c) = (self.codes.rows, self.codes.cols);
        if r * c == 1 {
            return format!("{name} = {}\n", self.text(0));
        }
        let mut out = format!("{name} = {r}×{c} categorical array{}\n\n", if self.cats.ordinal { " (ordinal)" } else { "" });
        let w = (0..self.len()).map(|k| self.text(k).chars().count()).max().unwrap_or(0);
        for i in 0..r {
            for j in 0..c {
                out.push_str(&format!("    {:<w$}", self.text(j * r + i)));
            }
            out.truncate(out.trim_end().len());
            out.push('\n');
        }
        out
    }
    fn describe(&self) -> String {
        format!("{}×{} categorical", self.codes.rows, self.codes.cols)
    }
    fn size(&self) -> (usize, usize) {
        (self.codes.rows, self.codes.cols)
    }
    fn index(&self, _it: &mut Interpreter, args: Vec<Value>) -> Option<Result<Value>> {
        Some((|| {
            let n = self.len();
            let pick = |v: &Value, len: usize| -> Result<Vec<usize>> {
                match v {
                    Value::Str(s) if s == ":" => Ok((0..len).collect()),
                    Value::Bool(m) => Ok(m.data.iter().enumerate().filter(|(_, &b)| b != 0.0).map(|(k, _)| k).collect()),
                    v => v
                        .to_matrix()?
                        .data
                        .iter()
                        .map(|&x| if x >= 1.0 && x.fract() == 0.0 && (x as usize) <= len { Ok(x as usize - 1) } else { Err(Error::msg(format!("index {x} is outside the {len} values"))) })
                        .collect(),
                }
            };
            let (idx, rows, cols): (Vec<usize>, usize, usize) = match args.as_slice() {
                [k] => {
                    let idx = pick(k, n)?;
                    let len = idx.len();
                    if self.codes.cols == 1 { (idx, len, 1) } else { (idx, 1, len) }
                }
                [r, c] => {
                    let (rs, cs) = (pick(r, self.codes.rows)?, pick(c, self.codes.cols)?);
                    let idx = cs.iter().flat_map(|&j| rs.iter().map(move |&i| j * self.codes.rows + i)).collect();
                    (idx, rs.len(), cs.len())
                }
                _ => return Err(Error::msg("index a categorical array with one or two indices")),
            };
            Ok(object_val(self.with_codes(Matrix::new(rows, cols, idx.iter().map(|&i| self.codes.data[i]).collect()))))
        })())
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// The categorical array in `v`, if it holds one.
pub fn of(v: &Value) -> Option<Categorical> {
    object_ref::<Categorical>(v)
}

/// A categorical value from a table column's text and categories.
pub fn from_column(texts: &[String], cats: &Rc<Cats>) -> Value {
    let codes = texts.iter().map(|s| cats.names.iter().position(|n| n == s).map_or(0.0, |k| (k + 1) as f64)).collect();
    object_val(Categorical { codes: Matrix::col_vec(codes), cats: cats.clone() })
}

/// A categorical array of the given shape from text (empty text is undefined; text outside
/// the categories too).
pub fn from_texts(rows: usize, cols: usize, texts: &[String], cats: Rc<Cats>) -> Value {
    let codes = texts.iter().map(|s| cats.names.iter().position(|n| n == s).map_or(0.0, |k| (k + 1) as f64)).collect();
    object_val(Categorical { codes: Matrix::new(rows, cols, codes), cats })
}

fn missing(s: &str) -> bool {
    s.is_empty() || crate::strings::is_missing(s) || s == UNDEFINED
}

/// Text values of `v` (strings, characters, a cell array of text).
fn texts(v: &Value) -> Option<(Vec<String>, usize, usize)> {
    match v {
        Value::Str(s) | Value::Char(s) => Some((vec![s.clone()], 1, 1)),
        Value::Strs(a) => Some((a.data.clone(), a.rows, a.cols)),
        Value::Cell(c) => {
            let t: Option<Vec<String>> = c.data.iter().map(|x| match x {
                Value::Str(s) | Value::Char(s) => Some(s.clone()),
                _ => None,
            }).collect();
            t.map(|t| (t, c.rows, c.cols))
        }
        _ => None,
    }
}

fn number_name(x: f64) -> String {
    if x.fract() == 0.0 && x.abs() < 1e15 { format!("{}", x as i64) } else { format!("{x}") }
}

/// `categorical(x)`, `categorical(x, valueset)`, `categorical(x, valueset, catnames)`,
/// with `"Ordinal", true`.
fn categorical(a: &[Value]) -> Result<Categorical> {
    let mut pos: Vec<&Value> = Vec::new();
    let mut ordinal = false;
    let mut k = 0;
    while k < a.len() {
        if let Some(s) = a[k].text().filter(|s| s.eq_ignore_ascii_case("Ordinal") || s.eq_ignore_ascii_case("Protected")) {
            let v = a.get(k + 1).ok_or_else(|| Error::msg(format!("categorical: \"{s}\" needs a value")))?;
            if s.eq_ignore_ascii_case("Ordinal") {
                ordinal = v.as_scalar()? != 0.0;
            }
            k += 2;
        } else {
            pos.push(&a[k]);
            k += 1;
        }
    }
    let Some(x) = pos.first() else { return Err(Error::msg("categorical needs values, e.g. categorical([\"a\" \"b\" \"a\"])")) };
    if let Some(c) = of(x) {
        let cats = Rc::new(Cats { names: c.cats.names.clone(), ordinal: ordinal || c.cats.ordinal });
        return Ok(c.recode(cats));
    }
    // the values as keys to match against the value set, and their names
    let (keys, rows, cols): (Vec<Option<String>>, usize, usize) = match texts(x) {
        Some((t, r, c)) => (t.into_iter().map(|s| (!missing(&s)).then_some(s)).collect(), r, c),
        None => {
            let m = x.to_matrix().map_err(|_| Error::msg(format!("categorical takes text or numbers, got a {}", x.type_name())))?;
            (m.data.iter().map(|&v| (!v.is_nan()).then(|| number_name(v))).collect(), m.rows, m.cols)
        }
    };
    let valueset: Vec<String> = match pos.get(1) {
        Some(v) => match texts(v) {
            Some((t, _, _)) => t,
            None => v.to_matrix().map_err(|_| Error::msg("categorical: the value set is text or numbers"))?.data.iter().map(|&x| number_name(x)).collect(),
        },
        None => {
            // the distinct values, sorted (numbers by value)
            let mut u: Vec<String> = keys.iter().flatten().cloned().collect();
            u.sort();
            u.dedup();
            if texts(x).is_none() {
                u.sort_by(|p, q| p.parse::<f64>().unwrap_or(0.0).total_cmp(&q.parse::<f64>().unwrap_or(0.0)));
            }
            u
        }
    };
    let names: Vec<String> = match pos.get(2) {
        Some(v) => texts(v).ok_or_else(|| Error::msg("categorical: the category names are text"))?.0,
        None => valueset.clone(),
    };
    if names.len() != valueset.len() {
        return Err(Error::msg(format!("categorical: {} category names for {} values", names.len(), valueset.len())));
    }
    if pos.len() > 3 {
        return Err(Error::msg("categorical takes (x), (x, valueset) or (x, valueset, catnames), and \"Ordinal\", true"));
    }
    // several values may share a name (they become one category)
    let mut unique: Vec<String> = Vec::new();
    for n in &names {
        if !unique.contains(n) {
            unique.push(n.clone());
        }
    }
    let codes = keys
        .iter()
        .map(|k| match k {
            Some(s) => valueset.iter().position(|v| v == s).map_or(0.0, |i| (unique.iter().position(|u| *u == names[i]).unwrap_or(0) + 1) as f64),
            None => 0.0,
        })
        .collect();
    Ok(Categorical { codes: Matrix::new(rows, cols, codes), cats: Rc::new(Cats { names: unique, ordinal }) })
}

fn cat_arg(a: &[Value], f: &str) -> Result<Categorical> {
    a.first().and_then(of).ok_or_else(|| Error::msg(format!("{f} needs a categorical array")).hint("make one with categorical(x)"))
}

fn names_arg(v: Option<&Value>, f: &str) -> Result<Vec<String>> {
    v.and_then(|v| texts(v).map(|t| t.0)).ok_or_else(|| Error::msg(format!("{f}: give the categories as text, e.g. [\"a\" \"b\"]")))
}

/// A column of text values: a cell array of character vectors, as MATLAB's `categories`.
fn cellstr(names: &[String]) -> Value {
    cell(names.len(), 1, names.iter().map(|n| Value::Char(n.clone())).collect())
}

fn cell(rows: usize, cols: usize, data: Vec<Value>) -> Value {
    Value::Cell(Rc::new(crate::containers::CellArray { rows, cols, data, nd: Vec::new() }))
}

fn val(c: Categorical) -> Value {
    object_val(c)
}

/// `c'`: the transposed array.
pub(crate) fn transpose(v: &Value) -> Option<Value> {
    let c = of(v)?;
    Some(val(c.with_codes(c.codes.transpose())))
}

/// `[a, b; c, d]` with a categorical array among the values, as MATLAB joins them: the
/// categories of all the arrays, the first's first, and text becomes a category of its own.
/// Ordinal arrays need the same categories in the same order, and text must be one of them.
/// An ordinal and a non-ordinal array do not mix.
pub(crate) fn concat(vals: &[Vec<Value>]) -> Option<Result<Value>> {
    if !vals.iter().flatten().any(|v| of(v).is_some()) {
        return None;
    }
    Some((|| {
        let cs: Vec<Categorical> = vals.iter().flatten().filter_map(of).collect();
        let ordinal = cs[0].cats.ordinal;
        if cs.iter().any(|c| c.cats.ordinal != ordinal) {
            return Err(Error::msg("an ordinal and a non-ordinal categorical array cannot be joined").hint("make both ordinal with categorical(c, \"Ordinal\", true), or neither"));
        }
        let mut names = cs[0].cats.names.clone();
        for v in vals.iter().flatten() {
            let new: Vec<String> = match (of(v), texts(v)) {
                (Some(c), _) => c.cats.names.clone(),
                (None, Some((t, _, _))) => t.into_iter().filter(|s| !missing(s)).collect(),
                (None, None) if matches!(v, Value::Num(m) if m.is_empty()) => continue,
                _ => return Err(Error::msg(format!("a categorical array is joined with text or other categorical arrays, not a {}", v.type_name())).hint("turn numbers into categories with categorical(x)")),
            };
            if ordinal {
                if of(v).is_none() {
                    if let Some(n) = new.iter().find(|n| !names.contains(n)) {
                        return Err(Error::msg(format!("\"{n}\" is not a category of the ordinal array")).hint(format!("the categories are {}; add it first with addcats", names.join(", "))));
                    }
                    continue;
                }
                if of(v).is_some_and(|c| c.cats.names != names) {
                    return Err(Error::msg("ordinal categorical arrays are joined only with the same categories, in the same order").hint(format!("the categories are {}; match them with reordercats, addcats or removecats", names.join(", "))));
                }
            } else {
                for n in new {
                    if !names.contains(&n) {
                        names.push(n);
                    }
                }
            }
        }
        let cats = Rc::new(Cats { names, ordinal });
        let code = |s: &str| if missing(s) { 0.0 } else { cats.names.iter().position(|n| n == s).map_or(0.0, |k| (k + 1) as f64) };
        let mut rows = Vec::new();
        for row in vals {
            let mut mats = Vec::new();
            for v in row {
                if let Some(c) = of(v) {
                    mats.push(c.recode(cats.clone()).codes);
                } else if let Some((t, r, k)) = texts(v) {
                    mats.push(Matrix::new(r, k, t.iter().map(|s| code(s)).collect()));
                }
            }
            if !mats.is_empty() {
                rows.push(crate::interp::hcat(&mats)?);
            }
        }
        let codes = if rows.len() == 1 { rows.pop().expect("one row") } else { crate::interp::vcat(&rows)? };
        Ok(val(Categorical { codes, cats }))
    })())
}

/// `==`, `~=` with text or another categorical; `<`, `<=`, `>`, `>=` for ordinal ones.
pub(crate) fn binary(op: BinOp, a: &Value, b: &Value) -> Option<Result<Value>> {
    let (ca, cb) = (of(a), of(b));
    if ca.is_none() && cb.is_none() {
        return None;
    }
    Some((|| {
        let c = ca.as_ref().or(cb.as_ref()).expect("a categorical");
        // the other side as codes in c's categories (-1: text that is not a category)
        let codes = |v: &Value, mine: &Option<Categorical>| -> Result<Matrix> {
            if let Some(x) = mine {
                if x.cats.names != c.cats.names {
                    if op != BinOp::Eq && op != BinOp::Ne {
                        return Err(Error::msg("categorical arrays compared by order need the same categories"));
                    }
                    return x.recode(c.cats.clone()).codes.zip(&x.codes, "==", |r, o| if o != 0.0 && r == 0.0 { -1.0 } else { r });
                }
                return Ok(x.codes.clone());
            }
            let (t, r, k) = texts(v).ok_or_else(|| Error::msg(format!("a categorical array is compared with text or another categorical, not a {}", v.type_name())))?;
            Ok(Matrix::new(r, k, t.iter().map(|s| if missing(s) { 0.0 } else { c.cats.names.iter().position(|n| n == s).map_or(-1.0, |i| (i + 1) as f64) }).collect()))
        };
        let (x, y) = (codes(a, &ca)?, codes(b, &cb)?);
        let ordered = matches!(op, BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge);
        if ordered {
            if !c.cats.ordinal {
                return Err(Error::msg("only ordinal categorical arrays have an order").hint("make one with categorical(x, valueset, \"Ordinal\", true)"));
            }
            if x.data.iter().chain(&y.data).any(|&v| v < 0.0) {
                return Err(Error::msg("the text is not one of the categories").hint(format!("the categories are {}", c.cats.names.join(", "))));
            }
        }
        // undefined is never equal or ordered
        let f: fn(f64, f64) -> bool = match op {
            BinOp::Eq => |p, q| p > 0.0 && p == q,
            BinOp::Ne => |p, q| !(p > 0.0 && p == q),
            BinOp::Lt => |p, q| p > 0.0 && q > 0.0 && p < q,
            BinOp::Le => |p, q| p > 0.0 && q > 0.0 && p <= q,
            BinOp::Gt => |p, q| p > 0.0 && q > 0.0 && p > q,
            BinOp::Ge => |p, q| p > 0.0 && q > 0.0 && p >= q,
            _ => return Err(Error::msg("this operator is not defined for categorical arrays").hint("compare them with ==, or with < and > when they are ordinal; double(c) gives the category numbers")),
        };
        Ok(Value::Bool(x.zip(&y, "==", |p, q| f(p, q) as u8 as f64)?))
    })())
}

/// Built-ins that also take a categorical array: string, cellstr, char, double, unique,
/// ismember, isequal and summary (size, numel and isempty use [`Object::size`]).
pub(crate) fn overload(it: &mut Interpreter, name: &str, a: &[Value]) -> Option<Result<Vec<Value>>> {
    let c = of(a.first()?)?;
    let one = |v: Value| Ok(vec![v]);
    Some(match name {
        "string" => one(Value::Strs(Rc::new(crate::strings::StrArray { rows: c.codes.rows, cols: c.codes.cols, data: (0..c.len()).map(|k| if c.codes.data[k] == 0.0 { crate::strings::MISSING.to_string() } else { c.text(k).to_string() }).collect() }))),
        "cellstr" => one(cell(c.codes.rows, c.codes.cols, (0..c.len()).map(|k| Value::Char(if c.codes.data[k] == 0.0 { String::new() } else { c.text(k).to_string() })).collect())),
        "char" if c.len() == 1 => one(Value::Char(c.text(0).to_string())),
        "sort" => {
            // in category order, undefined last; "descend" reverses it; [s, i] gives the order
            let desc = a.get(1).and_then(|v| v.text()).is_some_and(|d| d.eq_ignore_ascii_case("descend"));
            let rank = |v: f64| if v == 0.0 { f64::INFINITY } else { v };
            let mut idx: Vec<usize> = (0..c.len()).collect();
            idx.sort_by(|&p, &q| {
                let o = rank(c.codes.data[p]).total_cmp(&rank(c.codes.data[q]));
                if desc { o.reverse() } else { o }
            });
            let (rows, cols) = (c.codes.rows, c.codes.cols);
            if rows > 1 && cols > 1 {
                return Some(Err(Error::msg("sort takes a categorical vector")));
            }
            let codes = Matrix::new(rows, cols, idx.iter().map(|&i| c.codes.data[i]).collect());
            Ok(vec![val(c.with_codes(codes)), Value::Num(Matrix::new(rows, cols, idx.iter().map(|&i| (i + 1) as f64).collect()))])
        }
        "double" => one(Value::Num(c.codes.map(|v| if v == 0.0 { f64::NAN } else { v }))),
        "unique" => {
            // the categories that occur, in category order
            let n = c.counts();
            let codes: Vec<f64> = (0..n.len()).filter(|&k| n[k] > 0.0).map(|k| (k + 1) as f64).collect();
            let len = codes.len();
            one(val(c.with_codes(if c.codes.rows == 1 { Matrix::new(1, len, codes) } else { Matrix::col_vec(codes) })))
        }
        "ismember" => {
            let Some(set) = a.get(1) else { return Some(Err(Error::msg("ismember needs a set"))) };
            let names: Vec<String> = match of(set) {
                Some(s) => s.texts(),
                None => match texts(set) {
                    Some(t) => t.0,
                    None => return Some(Err(Error::msg("ismember: the set of a categorical array is text or categorical"))),
                },
            };
            one(Value::Bool(c.codes.map(|v| (v > 0.0 && names.iter().any(|n| *n == c.cats.names[v as usize - 1])) as u8 as f64)))
        }
        "isequal" => {
            let same = a[1..].iter().all(|b| of(b).is_some_and(|d| d.codes.rows == c.codes.rows && d.codes.cols == c.codes.cols && d.texts() == c.texts()));
            one(Value::boolean(same))
        }
        "summary" => {
            let n = c.counts();
            let w = c.cats.names.iter().map(|s| s.chars().count()).max().unwrap_or(0).max(UNDEFINED.len());
            let mut s: String = c.cats.names.iter().zip(&n).map(|(name, k)| format!("    {name:<w$}    {k}\n")).collect();
            let undefined = c.codes.data.iter().filter(|&&v| v == 0.0).count();
            if undefined > 0 {
                s.push_str(&format!("    {UNDEFINED:<w$}    {undefined}\n"));
            }
            // summary prints, as in MATLAB
            it.print(&format!("{}\n", s.trim_end()));
            Ok(Vec::new())
        }
        _ => return None,
    })
}

pub fn register(it: &mut Interpreter) {
    it.register(
        "categorical",
        "categorical(x) — a categorical array: the values of x (text or numbers) out of the categories, the distinct values sorted;\n  categorical(x, valueset) — these categories, in this order; categorical(x, valueset, catnames) — with other names;\n  \"Ordinal\", true — ordered categories (for <, >, max). Missing values are <undefined>.\n  [a b] joins them: the categories of both, the first's first, and text adds categories; ordinal arrays need the same categories in the same order.\n  Files: Parquet and Arrow keep the categories, their order and ordinal (a dictionary column); MAT files too (writetable and save; MATLAB reads\n  the text as a cell array). CSV and Excel keep only the text: convertvars(T, \"c\", \"categorical\") makes it categorical again. A Parquet file\n  written elsewhere gives the categories that occur, in the order they first appear.",
        |_, a, _| Ok(vec![val(categorical(&a)?)]),
    );
    it.register("categories", "categories(c) — the categories of a categorical array, as a column cell array of text", |_, a, _| Ok(vec![cellstr(&cat_arg(&a, "categories")?.cats.names)]));
    it.register("countcats", "countcats(c) — how many values are in each category (in the order of categories(c))", |_, a, _| {
        let c = cat_arg(&a, "countcats")?;
        let n = c.counts();
        let len = n.len();
        Ok(vec![Value::Num(if c.codes.rows == 1 && c.codes.cols > 1 { Matrix::new(1, len, n) } else { Matrix::col_vec(n) })])
    });
    it.register("iscategorical", "iscategorical(x) — true for a categorical array", |_, a, _| Ok(vec![Value::boolean(a.first().is_some_and(|v| of(v).is_some()))]));
    it.register("isundefined", "isundefined(c) — true where a categorical array has no category (<undefined>)", |_, a, _| {
        let c = cat_arg(&a, "isundefined")?;
        Ok(vec![Value::Bool(c.codes.map(|v| (v == 0.0) as u8 as f64))])
    });
    it.register("isordinal", "isordinal(c) — true for a categorical array with ordered categories", |_, a, _| Ok(vec![Value::boolean(cat_arg(&a, "isordinal")?.cats.ordinal)]));
    it.register("iscategory", "iscategory(c, names) — true for each name that is a category of c", |_, a, _| {
        let c = cat_arg(&a, "iscategory")?;
        let (t, r, k) = a.get(1).and_then(texts).ok_or_else(|| Error::msg("iscategory: give the names as text"))?;
        Ok(vec![Value::Bool(Matrix::new(r, k, t.iter().map(|s| c.cats.names.contains(s) as u8 as f64).collect()))])
    });
    it.register("addcats", "addcats(c, names) — c with more categories (at the end; no values change)", |_, a, _| {
        let c = cat_arg(&a, "addcats")?;
        let mut names = c.cats.names.clone();
        for n in names_arg(a.get(1), "addcats")? {
            if names.contains(&n) {
                return Err(Error::msg(format!("addcats: \"{n}\" is already a category")));
            }
            names.push(n);
        }
        Ok(vec![val(c.recode(Rc::new(Cats { names, ordinal: c.cats.ordinal })))])
    });
    it.register("removecats", "removecats(c) — c without the categories no value uses; removecats(c, names) — without these (their values become <undefined>)", |_, a, _| {
        let c = cat_arg(&a, "removecats")?;
        let n = c.counts();
        let drop: Vec<String> = match a.get(1) {
            Some(v) => names_arg(Some(v), "removecats")?,
            None => c.cats.names.iter().zip(&n).filter(|(_, &k)| k == 0.0).map(|(s, _)| s.clone()).collect(),
        };
        let names = c.cats.names.iter().filter(|s| !drop.contains(s)).cloned().collect();
        Ok(vec![val(c.recode(Rc::new(Cats { names, ordinal: c.cats.ordinal })))])
    });
    it.register("renamecats", "renamecats(c, newnames) — all categories renamed; renamecats(c, oldnames, newnames) — some of them", |_, a, _| {
        let c = cat_arg(&a, "renamecats")?;
        let (old, new) = match a.len() {
            2 => (c.cats.names.clone(), names_arg(a.get(1), "renamecats")?),
            _ => (names_arg(a.get(1), "renamecats")?, names_arg(a.get(2), "renamecats")?),
        };
        if old.len() != new.len() {
            return Err(Error::msg(format!("renamecats: {} new names for {} categories", new.len(), old.len())));
        }
        let mut names = c.cats.names.clone();
        for (o, n) in old.iter().zip(&new) {
            let k = names.iter().position(|s| s == o).ok_or_else(|| Error::msg(format!("renamecats: \"{o}\" is not a category")))?;
            names[k] = n.clone();
        }
        let mut seen = names.clone();
        seen.sort();
        seen.dedup();
        if seen.len() != names.len() {
            return Err(Error::msg("renamecats: two categories would have the same name").hint("use mergecats to join categories"));
        }
        Ok(vec![val(Categorical { codes: c.codes.clone(), cats: Rc::new(Cats { names, ordinal: c.cats.ordinal }) })])
    });
    it.register("mergecats", "mergecats(c, oldnames) — these categories joined into the first; mergecats(c, oldnames, newname) — under a new name", |_, a, _| {
        let c = cat_arg(&a, "mergecats")?;
        let old = names_arg(a.get(1), "mergecats")?;
        let first = old.first().ok_or_else(|| Error::msg("mergecats: give the categories to join"))?;
        let k0 = c.cats.names.iter().position(|s| s == first).ok_or_else(|| Error::msg(format!("mergecats: \"{first}\" is not a category")))?;
        let new = match a.get(2) {
            Some(v) => v.text().ok_or_else(|| Error::msg("mergecats: the new name is text"))?.to_string(),
            None => first.clone(),
        };
        let mut names = c.cats.names.clone();
        names[k0] = new;
        let texts: Vec<String> = c.texts().into_iter().map(|s| if old.contains(&s) { names[k0].clone() } else { s }).collect();
        let names: Vec<String> = names.into_iter().enumerate().filter(|(k, s)| *k == k0 || !old.contains(s)).map(|(_, s)| s).collect();
        let cats = Rc::new(Cats { names, ordinal: c.cats.ordinal });
        let codes = texts.iter().map(|s| cats.names.iter().position(|n| n == s).map_or(0.0, |k| (k + 1) as f64)).collect();
        Ok(vec![val(Categorical { codes: Matrix::new(c.codes.rows, c.codes.cols, codes), cats })])
    });
    it.register("reordercats", "reordercats(c, names) — the same values with the categories in this order (all of them); reordercats(c) — sorted", |_, a, _| {
        let c = cat_arg(&a, "reordercats")?;
        let names = match a.get(1) {
            Some(v) => names_arg(Some(v), "reordercats")?,
            None => {
                let mut n = c.cats.names.clone();
                n.sort();
                n
            }
        };
        let mut a_ = names.clone();
        let mut b_ = c.cats.names.clone();
        a_.sort();
        b_.sort();
        if a_ != b_ {
            return Err(Error::msg("reordercats: give every category once, in the new order").hint(format!("the categories are {}", c.cats.names.join(", "))));
        }
        Ok(vec![val(c.recode(Rc::new(Cats { names, ordinal: c.cats.ordinal })))])
    });
}

/// `c(k) = v`: v is text out of the categories (or `""`/missing for undefined) or a
/// categorical with the same categories. Linear indices may grow a vector.
pub(crate) fn assign(c: &Categorical, keys: &[Value], rhs: &Value) -> Result<Value> {
    let [k] = keys else { return Err(Error::msg("assign into a categorical array with one index: c(k) = \"name\"")) };
    let n = c.len();
    let idx: Vec<usize> = match k {
        Value::Str(s) if s == ":" => (0..n).collect(),
        Value::Bool(m) => m.data.iter().enumerate().filter(|(_, &b)| b != 0.0).map(|(i, _)| i).collect(),
        v => v.to_matrix()?.data.iter().map(|&x| if x >= 1.0 && x.fract() == 0.0 { Ok(x as usize - 1) } else { Err(Error::msg(format!("index {x} is not a positive whole number"))) }).collect::<Result<_>>()?,
    };
    let values: Vec<f64> = match of(rhs) {
        Some(r) => {
            if r.cats.names.iter().any(|x| !c.cats.names.contains(x)) && r.codes.data.iter().any(|&v| v > 0.0 && !c.cats.names.contains(&r.cats.names[v as usize - 1])) {
                return Err(Error::msg("the values are not all categories of the array").hint("add them first with addcats"));
            }
            r.recode(c.cats.clone()).codes.data.to_vec()
        }
        None => {
            let (t, _, _) = texts(rhs).ok_or_else(|| Error::msg(format!("assign text to a categorical array, not a {}", rhs.type_name())))?;
            t.iter()
                .map(|s| {
                    if missing(s) {
                        return Ok(0.0);
                    }
                    c.cats.names.iter().position(|x| x == s).map(|i| (i + 1) as f64).ok_or_else(|| {
                        Error::msg(format!("\"{s}\" is not a category")).hint(format!("the categories are {}; add it first with addcats(c, \"{s}\")", c.cats.names.join(", ")))
                    })
                })
                .collect::<Result<_>>()?
        }
    };
    if values.len() != 1 && values.len() != idx.len() {
        return Err(Error::msg(format!("{} values for {} places", values.len(), idx.len())));
    }
    let mut data = c.codes.data.to_vec();
    let top = idx.iter().max().map_or(0, |m| m + 1);
    if top > n && !(c.codes.rows <= 1 || c.codes.cols <= 1) {
        return Err(Error::msg("a categorical matrix cannot grow by a linear index"));
    }
    data.resize(top.max(n), 0.0);
    for (j, &i) in idx.iter().enumerate() {
        data[i] = values[if values.len() == 1 { 0 } else { j }];
    }
    let len = data.len();
    let codes = if c.codes.cols == 1 && c.codes.rows > 1 { Matrix::col_vec(data.to_vec()) } else if len == n { Matrix::new(c.codes.rows, c.codes.cols, data.to_vec()) } else { Matrix::new(1, len, data.to_vec()) };
    Ok(val(c.with_codes(codes)))
}

/// The categories of a table column set from a categorical value.
pub(crate) fn column_cats(v: &Value) -> Option<(Vec<String>, Rc<Cats>)> {
    let c = of(v)?;
    Some((c.texts(), c.cats.clone()))
}
