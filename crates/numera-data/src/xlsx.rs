//! Excel workbooks (.xlsx, Office Open XML) for `readtable` and `writetable`.
//!
//! Reading takes one sheet (the first, or the `"Sheet"` option by name or number): the
//! first non-empty row is the header, and each column becomes numeric (numbers and
//! booleans; empty cells are NaN), datetime (cells with a date format, or ISO date text),
//! duration (cells with an elapsed-time format such as `[h]:mm:ss`) or text. Formulas are
//! read as their cached values. Units: a row of units under the header (as `writetable`
//! writes it), or a unit in the header itself, `v (km/h)`, gives a numeric column a unit.
//! Writing makes one sheet named after the file, with a bold header row (and an italic
//! row of units under it when a column has one), inline strings, and date and duration
//! formats on time columns. Categorical columns are text with a drop-down list of their
//! categories; the categories, ordinal ones and calendar-duration columns are kept in a
//! hidden sheet (`NumeraTypes`) that `readtable` reads back.
//!
//! The format is a zip of XML parts; this reads it with `zip` and `quick-xml` instead of a
//! spreadsheet crate, since tables need only cell values (see ARCHITECTURE.md §7).

use numera_core::data::{Column, Table};
use numera_core::error::{Error, Result};
use numera_core::time::{TimeKind, DAY};
use numera_core::units::Unit;
use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::Path;

fn bad(e: impl std::fmt::Display) -> Error {
    Error::msg(format!("not a readable .xlsx workbook: {e}")).hint("save it again from Excel or LibreOffice as .xlsx; .xls files are not supported")
}

type Zip = zip::ZipArchive<std::fs::File>;

fn part(z: &mut Zip, name: &str) -> Result<Option<String>> {
    let name = name.trim_start_matches('/');
    let mut f = match z.by_name(name) {
        Ok(f) => f,
        Err(zip::result::ZipError::FileNotFound) => return Ok(None),
        Err(e) => return Err(bad(e)),
    };
    let mut s = String::new();
    f.read_to_string(&mut s).map_err(bad)?;
    Ok(Some(s))
}

fn attr(e: &BytesStart, name: &[u8]) -> Option<String> {
    e.try_get_attribute(name).ok().flatten().and_then(|a| a.unescape_value().ok().map(|v| v.into_owned()))
}

/// Text of the current element up to its end tag, with entity references resolved.
fn push_text(ev: &Event, out: &mut String) {
    match ev {
        Event::Text(t) => {
            if let Ok(s) = t.decode() {
                out.push_str(&s);
            }
        }
        Event::CData(t) => {
            if let Ok(s) = t.decode() {
                out.push_str(&s);
            }
        }
        Event::GeneralRef(r) => {
            if let Ok(Some(c)) = r.resolve_char_ref() {
                out.push(c);
            } else if let Ok(name) = r.decode() {
                out.push_str(quick_xml::escape::resolve_predefined_entity(&name).unwrap_or(""));
            }
        }
        _ => {}
    }
}

fn shared_strings(xml: &str) -> Result<Vec<String>> {
    let mut r = Reader::from_str(xml);
    let mut out = Vec::new();
    let mut cur = String::new();
    let (mut in_si, mut in_t, mut in_rph) = (false, false, false);
    loop {
        let ev = r.read_event().map_err(bad)?;
        match &ev {
            Event::Start(e) => match e.local_name().as_ref() {
                b"si" => {
                    in_si = true;
                    cur.clear();
                }
                b"t" if in_si => in_t = true,
                b"rPh" => in_rph = true,
                _ => {}
            },
            Event::Empty(e) if e.local_name().as_ref() == b"si" => out.push(String::new()),
            Event::End(e) => match e.local_name().as_ref() {
                b"si" => {
                    in_si = false;
                    out.push(std::mem::take(&mut cur));
                }
                b"t" => in_t = false,
                b"rPh" => in_rph = false,
                _ => {}
            },
            Event::Eof => break,
            ev if in_t && !in_rph => push_text(ev, &mut cur),
            _ => {}
        }
    }
    Ok(out)
}

/// Whether a number format code shows a date, or an elapsed time (`[h]:mm`).
fn format_kind(code: &str) -> Option<TimeKind> {
    // drop quoted text, escaped characters and [colour]/[$-locale] sections, but keep [h] [mm] [ss]
    let mut plain = String::new();
    let mut chars = code.chars().peekable();
    let mut elapsed = false;
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                for d in chars.by_ref() {
                    if d == '"' {
                        break;
                    }
                }
            }
            '\\' | '_' | '*' => {
                chars.next();
            }
            '[' => {
                let inner: String = chars.by_ref().take_while(|&d| d != ']').collect();
                let l = inner.to_lowercase();
                if !l.is_empty() && l.chars().all(|d| matches!(d, 'h' | 'm' | 's')) {
                    elapsed = true;
                    plain.push_str(&l);
                }
            }
            ';' => break,
            c => plain.push(c.to_ascii_lowercase()),
        }
    }
    if elapsed {
        return Some(TimeKind::Duration);
    }
    if plain.contains(['y', 'd']) || plain.contains("mmm") || (plain.contains('m') && !plain.contains('h') && !plain.contains('s') && plain.contains(['/', '-'])) {
        return Some(TimeKind::Datetime);
    }
    if plain.contains('h') || plain.contains('s') && plain.contains(':') {
        return Some(TimeKind::Datetime);
    }
    None
}

/// For each cell style index, whether it formats a date or an elapsed time.
fn style_kinds(xml: &str) -> Result<Vec<Option<TimeKind>>> {
    let mut r = Reader::from_str(xml);
    let mut custom: HashMap<u32, Option<TimeKind>> = HashMap::new();
    let mut out = Vec::new();
    let mut in_xfs = false;
    loop {
        match r.read_event().map_err(bad)? {
            Event::Start(e) | Event::Empty(e) if e.local_name().as_ref() == b"numFmt" => {
                if let (Some(id), Some(code)) = (attr(&e, b"numFmtId"), attr(&e, b"formatCode")) {
                    custom.insert(id.parse().unwrap_or(0), format_kind(&code));
                }
            }
            Event::Start(e) if e.local_name().as_ref() == b"cellXfs" => in_xfs = true,
            Event::End(e) if e.local_name().as_ref() == b"cellXfs" => in_xfs = false,
            Event::Start(e) | Event::Empty(e) if in_xfs && e.local_name().as_ref() == b"xf" => {
                let id: u32 = attr(&e, b"numFmtId").and_then(|s| s.parse().ok()).unwrap_or(0);
                out.push(match id {
                    14..=17 | 22 | 27..=36 | 50..=58 => Some(TimeKind::Datetime),
                    18..=21 | 45 | 47 => Some(TimeKind::Datetime),
                    46 => Some(TimeKind::Duration),
                    _ => custom.get(&id).copied().flatten(),
                });
            }
            Event::Eof => break,
            _ => {}
        }
    }
    Ok(out)
}

/// A cell value as read.
#[derive(Clone, Debug)]
enum Cell {
    Empty,
    Num(f64),
    Time(TimeKind, f64),
    Text(String),
}

/// Column index (0-based) and row (1-based) of a reference such as `AB12`.
fn cell_ref(r: &str) -> Option<(usize, usize)> {
    let letters: String = r.chars().take_while(|c| c.is_ascii_alphabetic()).collect();
    if letters.is_empty() {
        return None;
    }
    let col = letters.chars().fold(0usize, |a, c| a * 26 + (c.to_ascii_uppercase() as usize - 'A' as usize + 1)) - 1;
    let row = r[letters.len()..].parse().ok()?;
    Some((col, row))
}

fn col_letters(mut c: usize) -> String {
    let mut s = Vec::new();
    loop {
        s.push((b'A' + (c % 26) as u8) as char);
        if c < 26 {
            break;
        }
        c = c / 26 - 1;
    }
    s.iter().rev().collect()
}

/// The sheets of a workbook in order: (name, part path).
fn sheets(z: &mut Zip) -> Result<(Vec<(String, String)>, bool)> {
    let wb = part(z, "xl/workbook.xml")?.ok_or_else(|| bad("there is no xl/workbook.xml"))?;
    let rels = part(z, "xl/_rels/workbook.xml.rels")?.unwrap_or_default();
    let mut targets = HashMap::new();
    let mut r = Reader::from_str(&rels);
    loop {
        match r.read_event().map_err(bad)? {
            Event::Start(e) | Event::Empty(e) if e.local_name().as_ref() == b"Relationship" => {
                if let (Some(id), Some(t)) = (attr(&e, b"Id"), attr(&e, b"Target")) {
                    let t = if let Some(abs) = t.strip_prefix('/') { abs.to_string() } else { format!("xl/{t}") };
                    targets.insert(id, t);
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    let mut out = Vec::new();
    let mut date1904 = false;
    let mut r = Reader::from_str(&wb);
    loop {
        match r.read_event().map_err(bad)? {
            Event::Start(e) | Event::Empty(e) if e.local_name().as_ref() == b"workbookPr" => {
                date1904 = matches!(attr(&e, b"date1904").as_deref(), Some("1" | "true"));
            }
            Event::Start(e) | Event::Empty(e) if e.local_name().as_ref() == b"sheet" => {
                let name = attr(&e, b"name").unwrap_or_default();
                let rid = e.attributes().flatten().find(|a| a.key.local_name().as_ref() == b"id").and_then(|a| a.unescape_value().ok().map(|v| v.into_owned()));
                if let Some(t) = rid.and_then(|id| targets.get(&id).cloned()) {
                    out.push((name, t));
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    Ok((out, date1904))
}

pub fn read(path: &Path, opts: &[(String, String)]) -> Result<Table> {
    let mut sheet_opt = None;
    for (k, v) in opts {
        match k.as_str() {
            "sheet" => sheet_opt = Some(v.clone()),
            _ => return Err(Error::msg(format!("unknown option \"{k}\" for .xlsx files")).hint("the option is \"Sheet\", with a sheet name or number")),
        }
    }
    let file = std::fs::File::open(path).map_err(|e| Error::msg(format!("cannot read \"{}\": {e}", path.display())))?;
    let mut z = zip::ZipArchive::new(file).map_err(bad)?;
    let (list, date1904) = sheets(&mut z)?;
    let names = || list.iter().map(|(n, _)| format!("\"{n}\"")).collect::<Vec<_>>().join(", ");
    let (_, sheet_path) = match &sheet_opt {
        None => list.first().ok_or_else(|| bad("the workbook has no sheets"))?,
        Some(s) => match s.parse::<usize>() {
            Ok(k) if (1..=list.len()).contains(&k) => &list[k - 1],
            Ok(k) => return Err(Error::msg(format!("the workbook has {} sheets, not {k}", list.len())).hint(format!("the sheets are {}", names()))),
            Err(_) => list
                .iter()
                .find(|(n, _)| n == s)
                .or_else(|| list.iter().find(|(n, _)| n.eq_ignore_ascii_case(s)))
                .ok_or_else(|| Error::msg(format!("the workbook has no sheet \"{s}\"")).hint(format!("the sheets are {}", names())))?,
        },
    };
    let sheet_path = sheet_path.clone();
    let strings = match part(&mut z, "xl/sharedStrings.xml")? {
        Some(x) => shared_strings(&x)?,
        None => Vec::new(),
    };
    let styles = match part(&mut z, "xl/styles.xml")? {
        Some(x) => style_kinds(&x)?,
        None => Vec::new(),
    };
    let xml = part(&mut z, &sheet_path)?.ok_or_else(|| bad(format!("the sheet part {sheet_path} is missing")))?;
    let epoch = if date1904 { 24_107.0 } else { 25_569.0 };
    let grid = read_cells(&xml, &strings, &styles, epoch)?;
    let mut t = to_table(grid)?;
    // the column types `writetable` keeps in a hidden sheet: categories and calendar durations
    if let Some((_, types_path)) = list.iter().find(|(n, _)| n == TYPES_SHEET) {
        let types_path = types_path.clone();
        if let Some(x) = part(&mut z, &types_path)? {
            apply_types(&mut t, &read_cells(&x, &strings, &styles, epoch)?);
        }
    }
    Ok(t)
}

/// The hidden sheet that keeps column types Excel has no cell type for: one row per column,
/// its name, its kind (`categorical`, `ordinal` or `calendarDuration`) and the categories.
/// Excel shows the cells as text, with the categories as a drop-down list.
const TYPES_SHEET: &str = "NumeraTypes";

/// A number as categorical text: `3`, `2.5`.
fn num_text(x: f64) -> String {
    if x.fract() == 0.0 && x.abs() < 1e15 { format!("{}", x as i64) } else { format!("{x}") }
}

fn apply_types(t: &mut Table, rows: &[Vec<Cell>]) {
    let text = |c: Option<&Cell>| match c {
        Some(Cell::Text(s)) => Some(s.clone()),
        Some(Cell::Num(x)) => Some(num_text(*x)),
        _ => None,
    };
    for row in rows {
        let (Some(name), Some(kind)) = (text(row.first()), text(row.get(1))) else { continue };
        let Some(k) = t.names.iter().position(|n| *n == name) else { continue };
        // categories that look like numbers read back as a numeric column
        if let Column::Num(v) = &t.cols[k] {
            t.cols[k] = Column::Str(v.iter().map(|&x| if x.is_nan() { String::new() } else { num_text(x) }).collect());
        }
        if !matches!(t.cols[k], Column::Str(_)) {
            continue;
        }
        match kind.as_str() {
            "calendarDuration" => {
                t.caldurs.insert(name);
            }
            "categorical" | "ordinal" => {
                let names: Vec<String> = row[2..].iter().filter_map(|c| text(Some(c))).collect();
                t.categories.insert(name, std::rc::Rc::new(numera_core::data::categorical::Cats { names, ordinal: kind == "ordinal" }));
            }
            _ => {}
        }
    }
}

/// Rows of cells (only rows that have something), each row indexed by column.
fn read_cells(xml: &str, strings: &[String], styles: &[Option<TimeKind>], epoch: f64) -> Result<Vec<Vec<Cell>>> {
    let mut r = Reader::from_str(xml);
    let mut rows: Vec<Vec<Cell>> = Vec::new();
    let mut row_no = 0usize;
    let mut next_col = 0usize;
    // the cell being read: column, type, style, value text
    let mut cell: Option<(usize, String, Option<TimeKind>)> = None;
    let mut text = String::new();
    let mut in_v = false;
    let mut in_is_t = false;
    let to_value = |t: &str, kind: Option<TimeKind>, raw: &str| -> Cell {
        match t {
            "s" => raw.trim().parse::<usize>().ok().and_then(|i| strings.get(i)).map_or(Cell::Empty, |s| Cell::Text(s.clone())),
            "inlineStr" | "str" => Cell::Text(raw.to_string()),
            "b" => Cell::Num(if raw.trim() == "1" { 1.0 } else { 0.0 }),
            "e" => Cell::Num(f64::NAN),
            "d" => numera_core::time::parse_datetime(raw).map_or(Cell::Text(raw.to_string()), |s| Cell::Time(TimeKind::Datetime, s)),
            _ => match raw.trim().parse::<f64>() {
                Ok(v) => match kind {
                    Some(TimeKind::Datetime) => Cell::Time(TimeKind::Datetime, ((v - epoch) * DAY * 1000.0).round() / 1000.0),
                    Some(TimeKind::Duration) => Cell::Time(TimeKind::Duration, (v * DAY * 1000.0).round() / 1000.0),
                    None => Cell::Num(v),
                },
                Err(_) if raw.trim().is_empty() => Cell::Empty,
                Err(_) => Cell::Text(raw.to_string()),
            },
        }
    };
    let put = |rows: &mut Vec<Vec<Cell>>, row_no: usize, col: usize, v: Cell| {
        if matches!(v, Cell::Empty) {
            return;
        }
        if rows.len() < row_no {
            rows.resize(row_no, Vec::new());
        }
        let row = &mut rows[row_no - 1];
        if row.len() <= col {
            row.resize(col + 1, Cell::Empty);
        }
        row[col] = v;
    };
    loop {
        let ev = r.read_event().map_err(bad)?;
        match &ev {
            Event::Start(e) | Event::Empty(e) if e.local_name().as_ref() == b"row" => {
                row_no = attr(e, b"r").and_then(|s| s.parse().ok()).unwrap_or(row_no + 1);
                next_col = 0;
            }
            Event::Start(e) if e.local_name().as_ref() == b"c" => {
                let col = attr(e, b"r").and_then(|s| cell_ref(&s)).map_or(next_col, |(c, _)| c);
                next_col = col + 1;
                let t = attr(e, b"t").unwrap_or_else(|| "n".into());
                let kind = attr(e, b"s").and_then(|s| s.parse::<usize>().ok()).and_then(|s| styles.get(s).copied().flatten());
                cell = Some((col, t, kind));
                text.clear();
            }
            Event::Empty(e) if e.local_name().as_ref() == b"c" => {
                let col = attr(e, b"r").and_then(|s| cell_ref(&s)).map_or(next_col, |(c, _)| c);
                next_col = col + 1;
            }
            Event::Start(e) if e.local_name().as_ref() == b"v" => in_v = true,
            Event::Start(e) if e.local_name().as_ref() == b"t" => in_is_t = true,
            Event::End(e) => match e.local_name().as_ref() {
                b"v" => in_v = false,
                b"t" => in_is_t = false,
                b"c" => {
                    if let Some((col, t, kind)) = cell.take() {
                        let v = to_value(&t, kind, &text);
                        put(&mut rows, row_no.max(1), col, v);
                    }
                }
                _ => {}
            },
            Event::Eof => break,
            ev if cell.is_some() && (in_v || in_is_t) => push_text(ev, &mut text),
            _ => {}
        }
    }
    Ok(rows)
}

fn to_table(rows: Vec<Vec<Cell>>) -> Result<Table> {
    let mut rows = rows.into_iter().skip_while(|r| r.iter().all(|c| matches!(c, Cell::Empty)));
    let Some(header) = rows.next() else {
        return Ok(Table::default());
    };
    let body: Vec<Vec<Cell>> = rows.collect();
    // drop trailing empty rows
    let last = body.iter().rposition(|r| r.iter().any(|c| !matches!(c, Cell::Empty))).map_or(0, |i| i + 1);
    let mut body = &body[..last];
    let ncols = header.len().max(body.iter().map(Vec::len).max().unwrap_or(0));
    // a row of units under the header
    let mut units: Vec<Option<Unit>> = vec![None; ncols];
    if let Some((first, rest)) = body.split_first() {
        if let Some(u) = units_row(first, rest, ncols) {
            units = u;
            body = rest;
        }
    }
    let mut names: Vec<String> = Vec::new();
    for (c, unit) in units.iter_mut().enumerate() {
        let base = match header.get(c) {
            // a unit in the header: "v (km/h)"
            Some(Cell::Text(s)) if !s.trim().is_empty() => {
                let (name, u) = numera_core::data::csv::split_unit(s);
                if unit.is_none() {
                    *unit = u;
                }
                name.to_string()
            }
            Some(Cell::Num(v)) => numera_core::value::fmt_num(*v),
            _ => format!("Var{}", c + 1),
        };
        let mut n = base.clone();
        let mut k = 2;
        while names.contains(&n) {
            n = format!("{base}_{k}");
            k += 1;
        }
        names.push(n);
    }
    let get = |r: &Vec<Cell>, c: usize| r.get(c).cloned().unwrap_or(Cell::Empty);
    let cols = (0..ncols)
        .map(|c| {
            let cells: Vec<Cell> = body.iter().map(|r| get(r, c)).collect();
            let kinds: Vec<Option<TimeKind>> = cells.iter().filter_map(|x| if let Cell::Time(k, _) = x { Some(Some(*k)) } else { None }).collect();
            let all = |f: fn(&Cell) -> bool| cells.iter().all(|x| matches!(x, Cell::Empty) || f(x));
            if all(|x| matches!(x, Cell::Num(_))) {
                Column::Num(cells.iter().map(|x| if let Cell::Num(v) = x { *v } else { f64::NAN }).collect())
            } else if !kinds.is_empty() && kinds.iter().all(|k| *k == kinds[0]) && all(|x| matches!(x, Cell::Time(..))) {
                Column::Time(kinds[0].expect("a kind"), cells.iter().map(|x| if let Cell::Time(_, v) = x { *v } else { f64::NAN }).collect())
            } else if let Some(z) = numera_core::data::csv::complex_text_column(cells.iter().map(|x| match x {
                Cell::Text(s) => s.as_str(),
                Cell::Empty => "",
                _ => "x",
            })) {
                // complex numbers are text in a spreadsheet (3+4i), as Excel's COMPLEX() writes them
                z
            } else {
                Column::Str(
                    cells
                        .iter()
                        .map(|x| match x {
                            Cell::Empty => String::new(),
                            Cell::Num(v) => numera_core::value::fmt_num(*v),
                            Cell::Time(k, v) => numera_core::time::texts(&numera_core::time::TimeArray::new(*k, numera_core::Matrix::scalar(*v))).remove(0),
                            Cell::Text(s) => s.clone(),
                        })
                        .collect(),
                )
            }
        })
        .collect();
    let mut t = Table::new(names, cols)?;
    for (c, u) in units.into_iter().enumerate() {
        if let (Some(u), Column::Num(_)) = (u, &t.cols[c]) {
            t.units.insert(t.names[c].clone(), u);
        }
    }
    Ok(t)
}

/// A row of units under the header: text cells that read as units (or empty cells), at
/// least one unit, and only numbers (or empty cells) below each unit.
fn units_row(row: &[Cell], rest: &[Vec<Cell>], ncols: usize) -> Option<Vec<Option<Unit>>> {
    if rest.is_empty() {
        return None;
    }
    let units: Vec<Option<Unit>> = (0..ncols)
        .map(|c| match row.get(c) {
            None | Some(Cell::Empty) => Some(None),
            Some(Cell::Text(s)) if s.trim().is_empty() => Some(None),
            Some(Cell::Text(s)) if s.trim().parse::<f64>().is_err() => Unit::parse(s.trim()).ok().filter(|u| !u.is_none()).map(Some),
            _ => None,
        })
        .collect::<Option<_>>()?;
    let numeric = |c: usize| rest.iter().all(|r| matches!(r.get(c), None | Some(Cell::Num(_) | Cell::Empty)));
    (units.iter().any(Option::is_some) && units.iter().enumerate().all(|(c, u)| u.is_none() || numeric(c))).then_some(units)
}

// ---------------------------------------------------------------- writing

fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            // characters XML 1.0 cannot hold
            c if (c as u32) < 0x20 && !matches!(c, '\t' | '\n' | '\r') => {}
            c => o.push(c),
        }
    }
    o
}

/// Style indices in the styles part written below.
const STYLE_HEADER: u32 = 1;
const STYLE_DATE: u32 = 2;
const STYLE_DATETIME: u32 = 3;
const STYLE_DURATION: u32 = 4;
const STYLE_UNIT: u32 = 5;

const STYLES: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
<numFmts count="3"><numFmt numFmtId="164" formatCode="yyyy\-mm\-dd"/><numFmt numFmtId="165" formatCode="yyyy\-mm\-dd\ hh:mm:ss"/><numFmt numFmtId="166" formatCode="[h]:mm:ss"/></numFmts>
<fonts count="3"><font><sz val="11"/><name val="Calibri"/></font><font><b/><sz val="11"/><name val="Calibri"/></font><font><i/><sz val="11"/><name val="Calibri"/></font></fonts>
<fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills>
<borders count="1"><border><left/><right/><top/><bottom/><diagonal/></border></borders>
<cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs>
<cellXfs count="6"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/><xf numFmtId="0" fontId="1" fillId="0" borderId="0" xfId="0" applyFont="1"/><xf numFmtId="164" fontId="0" fillId="0" borderId="0" xfId="0" applyNumberFormat="1"/><xf numFmtId="165" fontId="0" fillId="0" borderId="0" xfId="0" applyNumberFormat="1"/><xf numFmtId="166" fontId="0" fillId="0" borderId="0" xfId="0" applyNumberFormat="1"/><xf numFmtId="0" fontId="2" fillId="0" borderId="0" xfId="0" applyFont="1"/></cellXfs>
<cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles>
</styleSheet>"#;

pub fn write(t: &Table, path: &Path) -> Result<()> {
    let werr = |e: &dyn std::fmt::Display| Error::msg(format!("cannot write \"{}\": {e}", path.display()));
    let sheet_name: String = path.file_stem().and_then(|s| s.to_str()).unwrap_or("Sheet1").chars().filter(|c| !"[]:*?/\\".contains(*c)).take(31).collect();
    let sheet_name = if sheet_name.is_empty() { "Sheet1".to_string() } else { sheet_name };
    let mut sheet = String::from(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetViews><sheetView workbookViewId="0"><pane ySplit="1" topLeftCell="A2" activePane="bottomLeft" state="frozen"/></sheetView></sheetViews><sheetData>"#,
    );
    sheet.push_str("<row r=\"1\">");
    for (c, n) in t.names.iter().enumerate() {
        sheet.push_str(&format!(r#"<c r="{}1" t="inlineStr" s="{STYLE_HEADER}"><is><t>{}</t></is></c>"#, col_letters(c), esc(n)));
    }
    sheet.push_str("</row>");
    // units: a second header row, under the names (read back by `readtable`)
    let has_units = (0..t.ncols()).any(|c| t.unit(&t.names[c]).is_some());
    let first = if has_units { 3 } else { 2 };
    if has_units {
        sheet.push_str("<row r=\"2\">");
        for (c, n) in t.names.iter().enumerate() {
            if let Some(u) = t.unit(n) {
                sheet.push_str(&format!(r#"<c r="{}2" t="inlineStr" s="{STYLE_UNIT}"><is><t>{}</t></is></c>"#, col_letters(c), esc(&u.text())));
            }
        }
        sheet.push_str("</row>");
        sheet = sheet.replace(r#"ySplit="1" topLeftCell="A2""#, r#"ySplit="2" topLeftCell="A3""#);
    }
    // a datetime column shows the time of day only when some value has one
    let date_style: Vec<u32> = t
        .cols
        .iter()
        .map(|c| match c {
            Column::Time(TimeKind::Datetime, v) => {
                if v.iter().any(|s| s.is_finite() && s.rem_euclid(DAY) != 0.0) { STYLE_DATETIME } else { STYLE_DATE }
            }
            _ => 0,
        })
        .collect();
    for r in 0..t.nrows() {
        let row = r + first;
        sheet.push_str(&format!("<row r=\"{row}\">"));
        for (c, col) in t.cols.iter().enumerate() {
            let at = format!("{}{row}", col_letters(c));
            match col {
                Column::Num(v) if v[r].is_finite() => sheet.push_str(&format!(r#"<c r="{at}"><v>{}</v></c>"#, v[r])),
                Column::Num(_) => {}
                Column::Str(v) if v[r].is_empty() || numera_core::strings::is_missing(&v[r]) => {}
                Column::Str(v) => sheet.push_str(&format!(r#"<c r="{at}" t="inlineStr"><is><t xml:space="preserve">{}</t></is></c>"#, esc(&v[r]))),
                Column::Time(_, v) if !v[r].is_finite() => {}
                Column::Time(TimeKind::Datetime, v) => sheet.push_str(&format!(r#"<c r="{at}" s="{}"><v>{}</v></c>"#, date_style[c], v[r] / DAY + 25_569.0)),
                Column::Time(TimeKind::Duration, v) => sheet.push_str(&format!(r#"<c r="{at}" s="{STYLE_DURATION}"><v>{}</v></c>"#, v[r] / DAY)),
                // Excel's own form for complex numbers (as COMPLEX() and IMSUM() use): text such as 3+4i
                Column::Complex(re, _) if re[r].is_nan() => {}
                Column::Complex(re, im) => sheet.push_str(&format!(
                    r#"<c r="{at}" t="inlineStr"><is><t>{}</t></is></c>"#,
                    numera_core::data::csv::complex_csv(re[r], im[r])
                )),
            }
        }
        sheet.push_str("</row>");
    }
    sheet.push_str("</sheetData>");
    // categorical columns: a drop-down list of the categories (kept in the hidden types sheet),
    // and the types sheet itself
    let mut types = String::new();
    let mut lists = Vec::new();
    let typed: Vec<usize> = (0..t.ncols()).filter(|&c| t.categories.contains_key(&t.names[c]) || t.caldurs.contains(&t.names[c])).collect();
    for (i, &c) in typed.iter().enumerate() {
        let name = &t.names[c];
        let row = i + 1;
        let cell = |col: usize, text: &str| format!(r#"<c r="{}{row}" t="inlineStr"><is><t xml:space="preserve">{}</t></is></c>"#, col_letters(col), esc(text));
        types.push_str(&format!("<row r=\"{row}\">{}", cell(0, name)));
        match t.categories.get(name) {
            Some(cats) => {
                types.push_str(&cell(1, if cats.ordinal { "ordinal" } else { "categorical" }));
                for (j, n) in cats.names.iter().enumerate() {
                    types.push_str(&cell(j + 2, n));
                }
                if !cats.names.is_empty() && t.nrows() > 0 {
                    let col = col_letters(c);
                    lists.push(format!(
                        r#"<dataValidation type="list" allowBlank="1" showErrorMessage="1" sqref="{col}{first}:{col}{}"><formula1>{TYPES_SHEET}!$C${row}:${}${row}</formula1></dataValidation>"#,
                        first + t.nrows() - 1,
                        col_letters(cats.names.len() + 1)
                    ));
                }
            }
            None => types.push_str(&cell(1, "calendarDuration")),
        }
        types.push_str("</row>");
    }
    if !lists.is_empty() {
        sheet.push_str(&format!(r#"<dataValidations count="{}">{}</dataValidations>"#, lists.len(), lists.concat()));
    }
    sheet.push_str("</worksheet>");
    let with_types = !typed.is_empty();

    let parts: [(&str, String); 6] = [
        (
            "[Content_Types].xml",
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/><Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/>{}</Types>"#
                .to_string()
                .replace("{}", if with_types { r#"<Override PartName="/xl/worksheets/sheet2.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>"# } else { "" }),
        ),
        (
            "_rels/.rels",
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#
                .into(),
        ),
        (
            "xl/workbook.xml",
            format!(
                r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="{}" sheetId="1" r:id="rId1"/>{}</sheets></workbook>"#,
                esc(&sheet_name),
                if with_types { format!(r#"<sheet name="{TYPES_SHEET}" sheetId="2" state="hidden" r:id="rId3"/>"#) } else { String::new() }
            ),
        ),
        (
            "xl/_rels/workbook.xml.rels",
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>{}</Relationships>"#
                .to_string()
                .replace("{}", if with_types { r#"<Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet2.xml"/>"# } else { "" }),
        ),
        ("xl/styles.xml", STYLES.into()),
        ("xl/worksheets/sheet1.xml", sheet),
    ];
    let types_part = with_types.then(|| {
        (
            "xl/worksheets/sheet2.xml",
            format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>{types}</sheetData></worksheet>"#),
        )
    });
    let file = std::fs::File::create(path).map_err(|e| werr(&e))?;
    let mut z = zip::ZipWriter::new(file);
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (name, body) in parts.into_iter().chain(types_part) {
        z.start_file(name, opts).map_err(|e| werr(&e))?;
        z.write_all(body.as_bytes()).map_err(|e| werr(&e))?;
    }
    z.finish().map_err(|e| werr(&e))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn number_formats() {
        assert_eq!(format_kind("yyyy-mm-dd"), Some(TimeKind::Datetime));
        assert_eq!(format_kind("d/m/yy h:mm"), Some(TimeKind::Datetime));
        assert_eq!(format_kind("[h]:mm:ss"), Some(TimeKind::Duration));
        assert_eq!(format_kind("0.00"), None);
        assert_eq!(format_kind("#,##0 \"days\""), None);
        assert_eq!(format_kind("[Red]0.0"), None);
        assert_eq!(cell_ref("AB12"), Some((27, 12)));
        assert_eq!(col_letters(27), "AB");
        assert_eq!(col_letters(0), "A");
    }

    #[test]
    fn round_trip() {
        let t = Table::new(
            vec!["name".into(), "x".into(), "when".into(), "took".into()],
            vec![
                Column::Str(vec!["a & b".into(), "".into(), "c".into()]),
                Column::Num(vec![1.5, f64::NAN, -2.0]),
                Column::Time(TimeKind::Datetime, vec![1.7e9, 1.7e9 + 3600.0, f64::NAN]),
                Column::Time(TimeKind::Duration, vec![90.0, 3600.0, 0.5]),
            ],
        )
        .unwrap();
        let p = std::env::temp_dir().join(format!("numera-xlsx-{}.xlsx", std::process::id()));
        write(&t, &p).unwrap();
        let back = read(&p, &[]).unwrap();
        assert_eq!(back.names, t.names);
        assert_eq!(back.cols[0], t.cols[0]);
        let Column::Num(x) = &back.cols[1] else { panic!() };
        assert!(x[0] == 1.5 && x[1].is_nan() && x[2] == -2.0);
        let Column::Time(TimeKind::Datetime, w) = &back.cols[2] else { panic!("{:?}", back.cols[2]) };
        assert!(w[0] == 1.7e9 && w[1] == 1.7e9 + 3600.0 && w[2].is_nan());
        assert_eq!(back.cols[3], t.cols[3]);
        assert!(read(&p, &[("sheet".into(), "2".into())]).unwrap_err().message.contains("1 sheets"));
        assert!(read(&p, &[("sheet".into(), "nope".into())]).unwrap_err().hint.unwrap().contains("numera-xlsx"));
        assert!(read(&p, &[("sheet".into(), "1".into())]).is_ok());
        std::fs::remove_file(&p).ok();
    }

    #[test]
    fn shared_strings_rich_text_and_formulas() {
        let strings = shared_strings(r#"<sst><si><t>plain</t></si><si><r><t>ri</t></r><r><t xml:space="preserve">ch &amp; more</t></r><rPh><t>x</t></rPh></si><si/></sst>"#).unwrap();
        assert_eq!(strings, vec!["plain", "rich & more", ""]);
        let xml = r#"<worksheet><sheetData>
            <row r="2"><c r="B2" t="s"><v>0</v></c><c r="C2" t="str"><f>A1</f><v>calc</v></c></row>
            <row r="3"><c r="B3"><v>4</v></c><c r="C3" t="b"><v>1</v></c><c r="D3" s="1"><v>45352.5</v></c></row>
            </sheetData></worksheet>"#;
        let grid = read_cells(xml, &strings, &[None, Some(TimeKind::Datetime)], 25_569.0).unwrap();
        let t = to_table(grid).unwrap();
        assert_eq!(t.names, vec!["Var1", "plain", "calc", "Var4"]);
        assert_eq!(t.cols[1], Column::Num(vec![4.0]));
        let Column::Time(TimeKind::Datetime, d) = &t.cols[3] else { panic!() };
        assert_eq!(numera_core::time::format_datetime(d[0], "yyyy-MM-dd HH:mm"), "2024-03-01 12:00");
    }
}
