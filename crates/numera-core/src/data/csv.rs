//! CSV reading and writing (RFC 4180: quoted fields, doubled quotes, CRLF).

use super::{Column, Table};
use crate::error::{Error, Result};
use crate::units::Unit;

/// Split CSV text into records of fields.
fn records(text: &str, delim: char) -> Result<Vec<Vec<String>>> {
    let mut out = Vec::new();
    let mut rec = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    let mut line = 1;
    let mut any = false;
    while let Some(c) = chars.next() {
        if quoted {
            match c {
                '"' if chars.peek() == Some(&'"') => {
                    chars.next();
                    field.push('"');
                }
                '"' => quoted = false,
                '\n' => {
                    line += 1;
                    field.push(c);
                }
                _ => field.push(c),
            }
            continue;
        }
        match c {
            '"' if field.trim().is_empty() => {
                field.clear();
                quoted = true;
                any = true;
            }
            '\r' => {}
            '\n' => {
                if any || !field.is_empty() || !rec.is_empty() {
                    rec.push(std::mem::take(&mut field));
                    out.push(std::mem::take(&mut rec));
                }
                any = false;
                line += 1;
            }
            c if c == delim => {
                rec.push(std::mem::take(&mut field));
                any = true;
            }
            _ => {
                field.push(c);
                any = true;
            }
        }
    }
    if quoted {
        return Err(Error::msg(format!("unterminated quoted field (line {line})")).hint("every opening \" needs a closing \""));
    }
    if any || !field.is_empty() || !rec.is_empty() {
        rec.push(field);
        out.push(rec);
    }
    Ok(out)
}

/// The most frequent of `,` `;` tab in the header line (outside quotes).
pub fn detect_delimiter(text: &str) -> char {
    let first = text.lines().next().unwrap_or("");
    let mut counts = [(',', 0), (';', 0), ('\t', 0)];
    let mut q = false;
    for c in first.chars() {
        if c == '"' {
            q = !q;
        } else if !q {
            for e in counts.iter_mut() {
                if e.0 == c {
                    e.1 += 1;
                }
            }
        }
    }
    counts.iter().max_by_key(|e| e.1).filter(|e| e.1 > 0).map_or(',', |e| e.0)
}

/// A valid variable name for a header: letters, digits and `_`, not starting with a digit.
fn clean_name(raw: &str, k: usize) -> String {
    let mut s: String = raw.trim().chars().map(|c| if c.is_alphanumeric() || c == '_' { c } else { '_' }).collect();
    while s.contains("__") {
        s = s.replace("__", "_");
    }
    s = s.trim_matches('_').to_string();
    if s.is_empty() {
        return format!("Var{}", k + 1);
    }
    if s.starts_with(|c: char| c.is_ascii_digit()) {
        s.insert(0, 'x');
    }
    s
}

pub(crate) fn parse_number(s: &str) -> Option<f64> {
    let t = s.trim();
    match t.to_lowercase().as_str() {
        "" | "na" | "nan" | "null" => Some(f64::NAN),
        "inf" | "+inf" => Some(f64::INFINITY),
        "-inf" => Some(f64::NEG_INFINITY),
        "true" => Some(1.0),
        "false" => Some(0.0),
        _ => t.parse().ok(),
    }
}

/// A header with a unit after the name, `v (km/h)` or `v [km/h]`: the name and the unit.
/// Text in brackets that is not a unit (`price (EUR)`) stays part of the name.
pub fn split_unit(h: &str) -> (&str, Option<Unit>) {
    let h = h.trim();
    let (open, close) = match h.chars().last() {
        Some(')') => ('(', ')'),
        Some(']') => ('[', ']'),
        _ => return (h, None),
    };
    let Some(i) = h.rfind(open) else { return (h, None) };
    let inner = &h[i + 1..h.len() - close.len_utf8()];
    match Unit::parse(inner.trim()) {
        Ok(u) if !u.is_none() && !h[..i].trim().is_empty() => (h[..i].trim(), Some(u)),
        _ => (h, None),
    }
}

/// A row of units under the header: every field empty or a unit (not a number), at least one
/// unit, and the columns with a unit numeric below it.
fn units_row(row: &[String], rest: &[Vec<String>]) -> Option<Vec<Option<Unit>>> {
    if rest.is_empty() {
        return None;
    }
    let units: Vec<Option<Unit>> = row
        .iter()
        .map(|f| {
            let f = f.trim();
            if f.is_empty() {
                return Some(None);
            }
            if parse_number(f).is_some() {
                return None;
            }
            Unit::parse(f).ok().filter(|u| !u.is_none()).map(Some)
        })
        .collect::<Option<_>>()?;
    let numeric = |c: usize| rest.iter().all(|r| r.get(c).is_some_and(|f| parse_number(f).is_some()));
    (units.iter().any(Option::is_some) && units.iter().enumerate().all(|(c, u)| u.is_none() || numeric(c))).then_some(units)
}

/// Parse CSV text with a header row. Columns whose fields all read as numbers (empty
/// fields become NaN) are numeric; the rest are text. Units come from the header
/// (`v (km/h)`) or from a row of units under it.
pub fn parse(text: &str, delim: Option<char>) -> Result<Table> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let delim = delim.unwrap_or_else(|| detect_delimiter(text));
    let recs = records(text, delim)?;
    let Some((head, mut rows)) = recs.split_first() else {
        return Err(Error::msg("the file is empty").hint("a CSV file needs a header row with the column names"));
    };
    let mut units: Vec<Option<Unit>> = vec![None; head.len()];
    if let Some((first, rest)) = rows.split_first() {
        if first.len() == head.len() {
            if let Some(u) = units_row(first, rest) {
                units = u;
                rows = rest;
            }
        }
    }
    let mut names: Vec<String> = Vec::new();
    for (k, h) in head.iter().enumerate() {
        let (h, u) = split_unit(h);
        if units[k].is_none() {
            units[k] = u;
        }
        let mut n = clean_name(h, k);
        while names.contains(&n) {
            n = format!("{n}_{}", k + 1);
        }
        names.push(n);
    }
    for (r, rec) in rows.iter().enumerate() {
        if rec.len() != names.len() {
            return Err(Error::msg(format!(
                "row {} has {} fields but the header has {} columns",
                r + 2,
                rec.len(),
                names.len()
            ))
            .hint(format!("check for a stray delimiter or missing quotes; the delimiter used was {:?}", delim)));
        }
    }
    // calendar durations (1mo, 10d) are text columns a table marks as such
    let mut caldurs = Vec::new();
    let cols = (0..names.len())
        .map(|c| {
            let nums: Option<Vec<f64>> = rows.iter().map(|r| parse_number(&r[c])).collect();
            if let Some(v) = nums {
                return Column::Num(v);
            }
            // dates (2024-03-01, 2024-03-01 14:30, …) or durations (01:30:00); empty cells are missing
            let all = |f: fn(&str) -> Option<f64>| -> Option<Vec<f64>> {
                let mut any = false;
                let v = rows
                    .iter()
                    .map(|r| {
                        let s = r[c].trim();
                        if s.is_empty() {
                            return Some(f64::NAN);
                        }
                        any = true;
                        f(s)
                    })
                    .collect::<Option<Vec<f64>>>()?;
                any.then_some(v)
            };
            let is_clock = |s: &str| if s.contains(':') && !s.contains(['-', '/']) { crate::time::parse_duration(s) } else { None };
            if let Some(v) = all(crate::time::parse_datetime) {
                Column::Time(crate::time::TimeKind::Datetime, v)
            } else if let Some(v) = all(is_clock) {
                Column::Time(crate::time::TimeKind::Duration, v)
            } else if let Some(z) = complex_cells(rows, c) {
                z
            } else {
                let cells: Vec<String> = rows.iter().map(|r| r[c].trim().to_string()).collect();
                match crate::calendar::column_from_text(&cells) {
                    Some(texts) => {
                        caldurs.push(c);
                        Column::Str(texts)
                    }
                    None => Column::Str(cells),
                }
            }
        })
        .collect();
    let mut t = Table::new(names, cols)?;
    for c in caldurs {
        t.caldurs.insert(t.names[c].clone());
    }
    for (k, u) in units.into_iter().enumerate() {
        if let (Some(u), Column::Num(_)) = (u, &t.cols[k]) {
            t.units.insert(t.names[k].clone(), u);
        }
    }
    Ok(t)
}

fn quote(s: &str, delim: char) -> String {
    if s.contains(delim) || s.contains('"') || s.contains('\n') || s.contains('\r') || s.starts_with(' ') || s.ends_with(' ') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

/// Format a number so that it reads back exactly; NaN is an empty field.
pub(crate) fn fmt_csv_number(v: f64) -> String {
    if v.is_nan() {
        String::new()
    } else if v.is_infinite() {
        if v > 0.0 { "Inf".into() } else { "-Inf".into() }
    } else {
        format!("{v}")
    }
}

/// A column of complex numbers (3+4i), mixed with plain numbers and empty cells, if it has
/// at least one complex cell.
fn complex_cells(rows: &[Vec<String>], c: usize) -> Option<Column> {
    complex_text_column(rows.iter().map(|r| r[c].as_str()))
}

/// Text cells as a complex column, if every cell is a complex number (3+4i), a plain number
/// or empty, and at least one is complex. Spreadsheets and Parquet files store complex
/// values as such text.
pub fn complex_text_column<'a>(cells: impl Iterator<Item = &'a str>) -> Option<Column> {
    let mut any = false;
    let (mut re, mut im) = (Vec::new(), Vec::new());
    for s in cells {
        let s = s.trim();
        let (a, b) = if s.is_empty() {
            (f64::NAN, 0.0)
        } else if let Some(x) = parse_number(s) {
            (x, 0.0)
        } else {
            any = true;
            parse_complex(s)?
        };
        re.push(a);
        im.push(b);
    }
    any.then_some(Column::Complex(re, im))
}

/// A complex cell as text, `3+4i` (empty when missing): CSV, spreadsheets and Parquet store it so.
pub fn complex_csv(re: f64, im: f64) -> String {
    if re.is_nan() {
        return String::new();
    }
    let sign = if im < 0.0 { '-' } else { '+' };
    // + 0.0 turns -0 into 0
    format!("{}{sign}{}i", fmt_csv_number(re + 0.0), fmt_csv_number(im.abs()))
}

/// A complex number written as `3+4i`, `-2.5-1i` or `4i` (also with j), if `s` is one.
pub fn parse_complex(s: &str) -> Option<(f64, f64)> {
    let s = s.trim();
    let body = s.strip_suffix(['i', 'j'])?;
    if body.is_empty() {
        return None;
    }
    // split at the last + or - that is not a leading sign or part of an exponent
    let b = body.as_bytes();
    let cut = (1..b.len()).rev().find(|&k| (b[k] == b'+' || b[k] == b'-') && !matches!(b[k - 1], b'e' | b'E'));
    match cut {
        Some(k) => {
            let re: f64 = body[..k].trim().parse().ok()?;
            let im_text = body[k..].replace(' ', "");
            let im: f64 = if im_text == "+" || im_text == "-" { format!("{im_text}1").parse().ok()? } else { im_text.parse().ok()? };
            Some((re, im))
        }
        None => Some((0.0, body.trim().parse().ok()?)),
    }
}

pub fn write(t: &Table, delim: char) -> String {
    // a unit goes in the header, "v (km/h)", which reading back understands
    let mut s = (0..t.ncols()).map(|i| quote(&t.heading(i), delim)).collect::<Vec<_>>().join(&delim.to_string());
    // dates and durations are written in ISO form (empty when missing), each column in one format
    let times: Vec<Option<Vec<String>>> = t
        .cols
        .iter()
        .map(|c| match c {
            Column::Time(k, v) => Some(
                crate::time::texts(&crate::time::TimeArray::new(*k, crate::Matrix::col_vec(v.clone())))
                    .into_iter()
                    .map(|s| if s == "NaT" || s == "NaN" { String::new() } else { s })
                    .collect(),
            ),
            _ => None,
        })
        .collect();
    s.push('\n');
    for r in 0..t.nrows() {
        let row: Vec<String> = t
            .cols
            .iter()
            .zip(&times)
            .map(|(c, tx)| match c {
                Column::Num(v) => fmt_csv_number(v[r]),
                // a missing string is an empty field
                Column::Str(v) if crate::strings::is_missing(&v[r]) => String::new(),
                Column::Str(v) => quote(&v[r], delim),
                Column::Time(..) => tx.as_ref().map_or(String::new(), |tx| tx[r].clone()),
                // complex cells as 3+4i, which reading back recognises
                Column::Complex(re, im) => complex_csv(re[r], im[r]),
            })
            .collect();
        s.push_str(&row.join(&delim.to_string()));
        s.push('\n');
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quoted_fields_and_types() {
        let t = parse("name,score,\"note, with comma\"\r\nAnn,3.5,\"say \"\"hi\"\"\"\nBob,,x\n", None).unwrap();
        assert_eq!(t.names, ["name", "score", "note_with_comma"]);
        assert_eq!(t.cols[0], Column::Str(vec!["Ann".into(), "Bob".into()]));
        match &t.cols[1] {
            Column::Num(v) => assert!(v[0] == 3.5 && v[1].is_nan()),
            c => panic!("{c:?}"),
        }
        assert_eq!(t.cols[2], Column::Str(vec!["say \"hi\"".into(), "x".into()]));
        let back = parse(&write(&t, ','), None).unwrap();
        assert_eq!(back.names, t.names);
        assert_eq!(back.cols[0], t.cols[0]);
        assert_eq!(back.cols[2], t.cols[2]);
    }
    #[test]
    fn semicolons_and_bad_rows() {
        let t = parse("a;b\n1;2\n3;4\n", None).unwrap();
        assert_eq!(t.cols[1], Column::Num(vec![2.0, 4.0]));
        let e = parse("a,b\n1,2,3\n", None).unwrap_err();
        assert!(e.message.contains("row 2 has 3 fields"), "{}", e.message);
    }
}
