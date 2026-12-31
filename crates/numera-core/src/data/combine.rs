//! Putting tables together: `[A; B]` and `vertcat` stack rows, `[A, B]` and `horzcat` put
//! columns side by side, and joins match keys. Columns with units must agree: a column in
//! km/h stacked on one in m/s is converted to km/h; a length stacked on a time, or a column
//! with a unit on one without, is an error.

use super::{Column, Table};
use crate::error::{Error, Result};
use crate::units::{Quantity, Unit};
use crate::{Matrix, Value};
use std::rc::Rc;

/// A numeric column in `from`, converted to `to`; an error names the column.
pub(crate) fn convert(v: &[f64], from: &Unit, to: &Unit, name: &str) -> Result<Vec<f64>> {
    if from == to {
        return Ok(v.to_vec());
    }
    let q = Quantity { value: Matrix::col_vec(v.to_vec()), unit: from.clone() };
    q.in_unit(to).map(|m| m.data.into_vec()).map_err(|e| Error { message: format!("column `{name}`: {}", e.message), ..e })
}

/// Column `name` of two tables either both have a unit or neither has.
pub(crate) fn agree(name: &str, a: Option<&Unit>, b: Option<&Unit>) -> Result<()> {
    match (a, b) {
        (Some(u), None) | (None, Some(u)) => Err(Error::msg(format!("column `{name}` is in {} in one table but has no unit in the other", u.text()))
            .hint(format!("give it the unit in both tables: T.{name} = T.{name} * unit(\"{}\")", u.text()))),
        _ => Ok(()),
    }
}

/// Column `name` of `t`, converted to the unit `to` when both have one.
fn column_in(t: &Table, name: &str, to: Option<&Unit>) -> Result<Column> {
    let col = t.column(name)?;
    Ok(match (to, t.unit(name), col) {
        (Some(to), Some(from), Column::Num(v)) => Column::Num(convert(v, from, to, name)?),
        _ => col.clone(),
    })
}

pub(crate) fn append(a: &Column, b: &Column, name: &str) -> Result<Column> {
    let cat = |x: &[f64], y: &[f64]| [x, y].concat();
    let zeros = |n: usize| vec![0.0; n];
    Ok(match (a, b) {
        (Column::Num(x), Column::Num(y)) => Column::Num(cat(x, y)),
        (Column::Str(x), Column::Str(y)) => Column::Str([x.as_slice(), y].concat()),
        (Column::Time(k, x), Column::Time(j, y)) if k == j => Column::Time(*k, cat(x, y)),
        (Column::Complex(xr, xi), Column::Complex(yr, yi)) => Column::Complex(cat(xr, yr), cat(xi, yi)),
        (Column::Num(x), Column::Complex(yr, yi)) => Column::Complex(cat(x, yr), cat(&zeros(x.len()), yi)),
        (Column::Complex(xr, xi), Column::Num(y)) => Column::Complex(cat(xr, y), cat(xi, &zeros(y.len()))),
        _ => {
            return Err(Error::msg(format!("column `{name}` holds {} values in one table and {} values in the other", a.type_name(), b.type_name()))
                .hint("stacked tables need the same kind of column under each name"))
        }
    })
}

/// The rows of `ts`, one table under the other. The columns are matched by name (the order
/// of the first table is kept); units are converted to the first table's.
pub fn vcat(ts: &[&Table]) -> Result<Table> {
    let ts: Vec<&Table> = ts.iter().copied().filter(|t| t.ncols() > 0).collect();
    let Some(first) = ts.first() else { return Ok(Table::default()) };
    let mut out = (*first).clone();
    for (k, t) in ts.iter().enumerate().skip(1) {
        if t.ncols() != first.ncols() || first.names.iter().any(|n| !t.names.contains(n)) {
            return Err(Error::msg(format!("table {} has the columns {}, but table 1 has {}", k + 1, t.names.join(", "), first.names.join(", ")))
                .hint("tables stacked with [A; B] need the same column names; to add columns use [A, B] or join"));
        }
        for (i, name) in first.names.iter().enumerate() {
            agree(name, first.unit(name), t.unit(name))?;
            let col = rezone(column_in(t, name, first.unit(name))?, name, t.zones.get(name), first.zones.get(name))?;
            out.cols[i] = append(&out.cols[i], &col, name)?;
            // calendar-duration columns: in every table, or in none
            if out.caldurs.contains(name) != t.caldurs.contains(name) {
                return Err(Error::msg(format!("column `{name}` holds calendar durations in one table but not in table {}", k + 1)).hint("make both calendar durations, e.g. with caldays(x)"));
            }
            // categorical columns: the categories of all the tables, the first's first; a text
            // column joined to a categorical one gives its values as categories
            let (a, b) = (out.categories.get(name).cloned(), t.categories.get(name).cloned());
            if a.is_some() || b.is_some() {
                let text_names = |col: &Column| -> Vec<String> {
                    let mut seen: Vec<String> = Vec::new();
                    if let Column::Str(v) = col {
                        for s in v.iter().filter(|s| !s.is_empty() && !crate::strings::is_missing(s)) {
                            if !seen.contains(s) {
                                seen.push(s.clone());
                            }
                        }
                    }
                    seen
                };
                let a_names = a.as_ref().map_or_else(|| text_names(&out.cols[i]), |c| c.names.clone());
                let b_names = b.as_ref().map_or_else(|| text_names(&col), |c| c.names.clone());
                let ordinal = a.as_ref().or(b.as_ref()).is_some_and(|c| c.ordinal);
                if ordinal {
                    let fits = match (&a, &b) {
                        (Some(x), Some(y)) => x == y,
                        (Some(x), None) => b_names.iter().all(|n| x.names.contains(n)),
                        (None, Some(y)) => a_names.iter().all(|n| y.names.contains(n)),
                        (None, None) => true,
                    };
                    if !fits {
                        return Err(Error::msg(format!("column `{name}` is ordinal categorical with other categories in table {}", k + 1)).hint("give both the same categories, e.g. with reordercats or addcats"));
                    }
                    if a.is_none() {
                        out.categories.insert(name.clone(), b.clone().expect("categories"));
                    }
                } else if a_names != b_names || a.is_none() {
                    let mut names = a_names;
                    names.extend(b_names.into_iter().filter(|n| !names.contains(n)).collect::<Vec<_>>());
                    out.categories.insert(name.clone(), Rc::new(super::categorical::Cats { names, ordinal: false }));
                }
            }
        }
    }
    // row names: all tables have them (and they stay unique), or none keeps any
    if ts.iter().any(|t| !t.row_names.is_empty()) {
        if ts.iter().any(|t| t.row_names.is_empty() && t.nrows() > 0) {
            return Err(Error::msg("some of the tables have row names and some do not").hint("give them all row names, or remove them with T.Properties.RowNames = []"));
        }
        let names: Vec<String> = ts.iter().flat_map(|t| t.row_names.iter().cloned()).collect();
        let mut seen = std::collections::HashSet::new();
        if let Some(d) = names.iter().find(|n| !seen.insert(n.as_str())) {
            return Err(Error::msg(format!("row name \"{d}\" is in more than one table")).hint("row names must be unique"));
        }
        out.row_names = names;
    }
    Ok(out)
}

/// A datetime column's clock times in zone `from`, as clock times in zone `to`; zoned and
/// unzoned datetimes do not mix.
fn rezone(c: Column, name: &str, from: Option<&Rc<crate::tz::Zone>>, to: Option<&Rc<crate::tz::Zone>>) -> Result<Column> {
    match (c, from, to) {
        (Column::Time(k, v), Some(a), Some(b)) if a.name != b.name => Ok(Column::Time(k, v.iter().map(|&x| if x.is_finite() { b.to_local(a.to_utc(x)) } else { x }).collect())),
        (Column::Time(crate::time::TimeKind::Datetime, _), Some(_), None) | (Column::Time(crate::time::TimeKind::Datetime, _), None, Some(_)) => {
            Err(Error::msg(format!("column `{name}` has a time zone in one table but not in the other")).hint(format!("give both a zone: T.{name}.TimeZone = \"UTC\"")))
        }
        (c, _, _) => Ok(c),
    }
}

/// The columns of `ts` side by side; every table needs the same number of rows and its own
/// column names.
pub fn hcat(ts: &[&Table]) -> Result<Table> {
    let ts: Vec<&Table> = ts.iter().copied().filter(|t| t.ncols() > 0).collect();
    let Some(first) = ts.first() else { return Ok(Table::default()) };
    let mut out = (*first).clone();
    for t in &ts[1..] {
        if t.nrows() != out.nrows() {
            return Err(Error::msg(format!("tables put side by side need the same number of rows, not {} and {}", out.nrows(), t.nrows()))
                .hint("to match rows by a key, use join(A, B, \"key\")"));
        }
        for (i, n) in t.names.iter().enumerate() {
            if out.names.contains(n) {
                return Err(Error::msg(format!("both tables have a column `{n}`")).hint(format!("rename one, or match rows on it: join(A, B, \"{n}\")")));
            }
            out.names.push(n.clone());
            out.cols.push(t.cols[i].clone());
            if let Some(u) = t.units.get(n) {
                out.units.insert(n.clone(), u.clone());
            }
            if let Some(d) = t.descriptions.get(n) {
                out.descriptions.insert(n.clone(), d.clone());
            }
            if let Some(z) = t.zones.get(n) {
                out.zones.insert(n.clone(), z.clone());
            }
            if let Some(c) = t.categories.get(n) {
                out.categories.insert(n.clone(), c.clone());
            }
            if t.caldurs.contains(n) {
                out.caldurs.insert(n.clone());
            }
        }
    }
    Ok(out)
}

/// `[A, B; C, D]` when one of the values is a table: `None` when none is.
pub(crate) fn concat(vals: &[Vec<Value>]) -> Option<Result<Value>> {
    if !vals.iter().flatten().any(|v| matches!(v, Value::Table(_))) {
        return None;
    }
    Some((|| {
        let mut rows = Vec::new();
        for row in vals {
            let mut ts: Vec<&Table> = Vec::new();
            for v in row {
                match v {
                    Value::Table(t) => ts.push(t),
                    Value::Num(m) if m.is_empty() => {}
                    other => {
                        return Err(Error::msg(format!("cannot put a table and a {} in one array", other.type_name()))
                            .hint("add a column with T.name = values, or make a table of it first: [A; table(\"x\", 5)]"))
                    }
                }
            }
            rows.push(hcat(&ts)?);
        }
        let refs: Vec<&Table> = rows.iter().collect();
        Ok(Value::Table(Rc::new(vcat(&refs)?)))
    })())
}
