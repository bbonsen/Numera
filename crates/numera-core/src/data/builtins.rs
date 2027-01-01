//! Table builtins: readtable, writetable, table, head, summary, sortrows, groupsummary, joins…

use super::{csv, Column, Table};
use crate::error::{Error, Result};
use crate::interp::Interpreter;
use crate::matrix::Matrix;
use crate::value::Value;
use std::rc::Rc;

fn table_arg(a: &[Value], i: usize, f: &str) -> Result<Rc<Table>> {
    match a.get(i) {
        Some(Value::Table(t)) => Ok(t.clone()),
        Some(v) => Err(Error::msg(format!("expected a table, got a {}", v.type_name())).hint(format!("make one with readtable(\"file.csv\") or table(\"x\", [1 2 3]); then call {f}(T, …)"))),
        None => Err(Error::msg("missing the table argument").hint(format!("call it as {f}(T, …)"))),
    }
}

fn str_arg<'a>(a: &'a [Value], i: usize, what: &str) -> Result<&'a str> {
    match a.get(i) {
        Some(Value::Str(s)) => Ok(s),
        Some(v) => Err(Error::msg(format!("{what} must be a string, got a {}", v.type_name()))),
        None => Err(Error::msg(format!("missing {what}"))),
    }
}

fn table_val(t: Table) -> Result<Vec<Value>> {
    Ok(vec![Value::Table(Rc::new(t))])
}

/// `T.name`: a numeric column as a column vector (a quantity when the column has a unit), a
/// text column as a string array.
pub(crate) fn get_column(v: &Value, name: &str) -> Result<Value> {
    match v {
        Value::Table(t) if name == "Properties" && !t.names.iter().any(|n| n == name) => Ok(super::reshape::properties(t)),
        Value::Table(t) => match t.column(name)? {
            Column::Num(c) => Ok(match t.unit(name) {
                Some(u) => crate::units::quantity(Matrix::col_vec(c.clone()), u.clone()),
                None => Value::Num(Matrix::col_vec(c.clone())),
            }),
            Column::Str(c) if t.caldurs.contains(name) => crate::calendar::from_texts(c),
            Column::Str(c) => Ok(match t.categories.get(name) {
                Some(cats) => super::categorical::from_column(c, cats),
                None => crate::strings::column(c.clone()),
            }),
            Column::Time(k, c) => Ok(match t.zones.get(name) {
                // clock times in the column's zone back to zoned instants
                Some(z) => Value::Time(std::rc::Rc::new(crate::time::TimeArray { kind: *k, secs: Matrix::col_vec(c.iter().map(|&x| z.to_utc(x)).collect()), zone: Some(z.clone()) })),
                None => crate::time::value(*k, Matrix::col_vec(c.clone())),
            }),
            Column::Complex(re, im) => Ok(Column::complex_value(re, im)),
        },
        other => Err(Error::msg(format!("Cannot read `.{name}` from a {}", other.type_name())).hint("only tables have named columns")),
    }
}

/// `T{rows, cols}`: one variable as `T.name` gives it; several numeric ones as a matrix (a
/// timetable's row times are left out).
pub(crate) fn table_contents(t: &Table) -> Result<Value> {
    let vars: Vec<usize> = (t.first_var()..t.ncols()).collect();
    match vars.as_slice() {
        [one] => get_column(&Value::Table(Rc::new(t.clone())), &t.names[*one]),
        _ => {
            let v = t.select_cols(&vars);
            // the same unit for every column: a quantity matrix
            let units: Vec<Option<&crate::units::Unit>> = v.names.iter().map(|n| v.unit(n)).collect();
            let m = v.to_matrix()?;
            Ok(match units.first() {
                Some(Some(u)) if units.iter().all(|x| x == &Some(*u)) => crate::units::quantity(m, (*u).clone()),
                _ => Value::Num(m),
            })
        }
    }
}

/// `t` with column `name` added or replaced (a scalar fills every row). A quantity keeps its
/// unit in the table.
pub(crate) fn with_column(mut t: Table, name: &str, v: Value) -> Result<Table> {
    // T.Properties = s, T.Properties.VariableUnits = …
    if name == "Properties" && !t.names.iter().any(|n| n == name) && matches!(v, Value::Struct(_)) {
        return super::reshape::set_properties(t, &v);
    }
    let unit = match &v {
        Value::Quantity(q) => Some(q.unit.clone()),
        _ => None,
    };
    let v = match v {
        Value::Quantity(q) => Value::Num(q.value.clone()),
        v => v,
    };
    let cats = super::categorical::column_cats(&v);
    let cal = crate::calendar::texts(&v);
    let col = match &v {
        _ if cal.is_some() => {
            let texts = cal.clone().expect("calendar durations");
            if texts.len() == 1 && t.ncols() > 0 { Column::Str(vec![texts[0].clone(); t.nrows()]) } else { Column::Str(texts) }
        }
        _ if cats.is_some() => {
            let texts = cats.as_ref().expect("categories").0.clone();
            if texts.len() == 1 && t.ncols() > 0 { Column::Str(vec![texts[0].clone(); t.nrows()]) } else { Column::Str(texts) }
        }
        Value::Str(s) if t.ncols() > 0 && !s.contains(',') => Column::Str(vec![s.clone(); t.nrows()]),
        Value::Str(s) => Column::Str(split_list(s)),
        Value::Strs(a) => Column::Str(a.data.clone()),
        // table columns hold clock times: a zoned datetime keeps its local time
        Value::Time(tm) if tm.secs.is_scalar() && t.ncols() > 0 => Column::Time(tm.kind, vec![tm.local().data[0]; t.nrows()]),
        Value::Time(tm) if tm.secs.is_vector() || tm.secs.is_empty() => Column::Time(tm.kind, tm.local().data.to_vec()),
        Value::Time(tm) => return Err(Error::msg(format!("a column must be a vector, got a {}×{} {} array", tm.secs.rows, tm.secs.cols, tm.kind.name()))),
        Value::Complex(z) if z.re.is_scalar() && t.ncols() > 0 => Column::Complex(vec![z.re.data[0]; t.nrows()], vec![z.im.data[0]; t.nrows()]),
        Value::Complex(_) => complex_column(&v)?,
        _ => {
            let m = v.to_matrix()?;
            if m.is_scalar() && t.ncols() > 0 {
                Column::Num(vec![m.data[0]; t.nrows()])
            } else if m.is_vector() || m.is_empty() {
                Column::Num(m.data.to_vec())
            } else {
                return Err(Error::msg(format!("a column must be a vector, got a {}×{} matrix", m.rows, m.cols)));
            }
        }
    };
    if t.row_times && t.names.first().is_some_and(|n| n == name) && !matches!(col, Column::Time(..)) {
        return Err(Error::msg(format!("the row times `{name}` must be datetimes or durations, got a {}", v.type_name())).hint("timetable2table(T) turns them into an ordinary column"));
    }
    t.set_column(name, col)?;
    match unit {
        Some(u) => t.units.insert(name.to_string(), u),
        None => t.units.remove(name),
    };
    match zone_of(&v) {
        Some(z) => t.zones.insert(name.to_string(), z),
        None => t.zones.remove(name),
    };
    match cats {
        Some((_, c)) => t.categories.insert(name.to_string(), c),
        None => t.categories.remove(name),
    };
    if cal.is_some() {
        t.caldurs.insert(name.to_string());
    } else {
        t.caldurs.remove(name);
    }
    Ok(t)
}

/// The time zone of a zoned datetime value.
pub(crate) fn zone_of(v: &Value) -> Option<std::rc::Rc<crate::tz::Zone>> {
    match v {
        Value::Time(t) => t.zone.clone(),
        _ => None,
    }
}

/// A complex vector as a table column.
fn complex_column(v: &Value) -> Result<Column> {
    let Value::Complex(z) = v else { unreachable!() };
    if !z.re.is_vector() && !z.re.is_empty() {
        return Err(Error::msg(format!("a column must be a vector, got a {}×{} complex matrix", z.re.rows, z.re.cols)));
    }
    Ok(Column::Complex(z.re.data.to_vec(), z.im.data.to_vec()))
}

fn split_list(s: &str) -> Vec<String> {
    s.split(',').map(|x| x.trim().to_string()).collect()
}

/// Column values for a table constructor: vectors become numeric columns,
/// a comma-separated string a text column.
fn to_column(v: &Value) -> Result<Column> {
    if let Some((texts, _)) = super::categorical::column_cats(v) {
        return Ok(Column::Str(texts));
    }
    if let Some(texts) = crate::calendar::texts(v) {
        return Ok(Column::Str(texts));
    }
    match v {
        Value::Str(s) => Ok(Column::Str(split_list(s))),
        Value::Strs(a) if a.rows == 1 || a.cols == 1 => Ok(Column::Str(a.data.clone())),
        Value::Strs(a) => Err(Error::msg(format!("a column must be a vector, got a {}×{} string array", a.rows, a.cols))),
        Value::Time(t) if t.secs.is_vector() || t.secs.is_empty() => Ok(Column::Time(t.kind, t.local().data.to_vec())),
        Value::Time(t) => Err(Error::msg(format!("a column must be a vector, got a {}×{} {} array", t.secs.rows, t.secs.cols, t.kind.name()))),
        Value::Complex(_) => complex_column(v),
        _ => {
            let m = v.to_matrix()?;
            if !m.is_vector() && !m.is_empty() {
                return Err(Error::msg(format!("a column must be a vector, got a {}×{} matrix", m.rows, m.cols)).hint("use array2table(M) to turn each matrix column into a table column"));
            }
            Ok(Column::Num(m.data.to_vec()))
        }
    }
}

/// `table(id, g)` and `table(x, y, "VariableNames", names)`, MATLAB's forms; None for
/// Numera's name/value pairs, `table("x", [1 2 3])`. MATLAB's form is chosen when the first
/// argument is a variable or not text, or when "VariableNames" is given.
fn matlab_table(it: &Interpreter, a: &[Value]) -> Result<Option<Table>> {
    let opt = a.len().checked_sub(2).filter(|&k| a[k].text().is_some_and(|t| t.eq_ignore_ascii_case("VariableNames")));
    let matlab = opt.is_some() || it.input_name(0).is_some() || a.first().is_some_and(|v| v.text().is_none());
    if !matlab || a.is_empty() {
        return Ok(None);
    }
    let values = &a[..opt.unwrap_or(a.len())];
    let names: Vec<String> = match opt {
        Some(k) => {
            let n: Vec<String> = match &a[k + 1] {
                Value::Str(s) | Value::Char(s) => vec![s.clone()],
                Value::Strs(s) => s.data.clone(),
                Value::Cell(c) => c.data.iter().map(|v| v.text().map(String::from).ok_or_else(|| Error::msg("VariableNames must be text"))).collect::<Result<_>>()?,
                _ => return Err(Error::msg("VariableNames must be text, e.g. [\"a\" \"b\"]")),
            };
            if n.len() != values.len() {
                return Err(Error::msg(format!("{} VariableNames for {} columns", n.len(), values.len())));
            }
            n
        }
        None => (0..values.len()).map(|k| it.input_name(k).map(String::from).unwrap_or_else(|| format!("Var{}", k + 1))).collect(),
    };
    columns_table(values, names).map(Some)
}

/// A table of one column per value, MATLAB's way: one text is one value, a cell column holds
/// text, a quantity keeps its unit and a zoned datetime its zone.
pub(super) fn columns_table(values: &[Value], names: Vec<String>) -> Result<Table> {
    let mut cols = Vec::new();
    for (v, name) in values.iter().zip(&names) {
        cols.push(match v {
            // in MATLAB's form one text is one value
            Value::Str(s) | Value::Char(s) => Column::Str(vec![s.clone()]),
            Value::Cell(c) if c.rows == 1 || c.cols == 1 => Column::Str(
                c.data.iter().map(|v| v.text().map(String::from).ok_or_else(|| Error::msg(format!("column `{name}`: a cell column must hold text")))).collect::<Result<_>>()?,
            ),
            // a quantity keeps its unit: table(id, speed)
            Value::Quantity(q) => to_column(&Value::Num(q.value.clone())).map_err(|e| Error { message: format!("column `{name}`: {}", e.message), ..e })?,
            v => to_column(v).map_err(|e| Error { message: format!("column `{name}`: {}", e.message), ..e })?,
        });
    }
    let mut t = Table::new(names, cols)?;
    t.zones = t.names.iter().zip(values).filter_map(|(n, v)| Some((n.clone(), zone_of(v)?))).collect();
    t.categories = t.names.iter().zip(values).filter_map(|(n, v)| Some((n.clone(), super::categorical::column_cats(v)?.1))).collect();
    t.caldurs = t.names.iter().zip(values).filter(|(_, v)| crate::calendar::of(v).is_some()).map(|(n, _)| n.clone()).collect();
    t.units = t.names.iter().zip(values).filter_map(|(n, v)| match v {
        Value::Quantity(q) if !q.unit.is_none() => Some((n.clone(), q.unit.clone())),
        _ => None,
    }).collect();
    Ok(t)
}

fn read_file(path: &str) -> Result<String> {
    std::fs::read_to_string(path).map_err(|e| {
        Error::msg(format!("cannot read \"{path}\": {e}")).hint(format!(
            "paths are relative to the working directory ({})",
            std::env::current_dir().map(|d| d.display().to_string()).unwrap_or_default()
        ))
    })
}

fn delimiter_opt(a: &[Value], from: usize) -> Result<Option<char>> {
    let mut i = from;
    let mut delim = None;
    while i < a.len() {
        let key = str_arg(a, i, "an option name")?.to_lowercase();
        let val = str_arg(a, i + 1, &format!("the value of \"{key}\""))?;
        match key.as_str() {
            "delimiter" => {
                delim = Some(match val {
                    "\\t" | "tab" => '\t',
                    "comma" => ',',
                    "semicolon" => ';',
                    s if s.chars().count() == 1 => s.chars().next().unwrap(),
                    s => return Err(Error::msg(format!("the delimiter must be one character, got \"{s}\""))),
                })
            }
            _ => return Err(Error::msg(format!("unknown option \"{key}\"")).hint("the options are \"delimiter\" and, in readtable, \"VariableUnits\"")),
        }
        i += 2;
    }
    Ok(delim)
}

/// A true/false option (`"WriteRowNames", true`) taken out of name/value pairs.
fn take_flag(a: &[Value], key: &str) -> Result<(Vec<Value>, bool)> {
    let mut rest = Vec::new();
    let mut on = false;
    let mut i = 0;
    while i < a.len() {
        if matches!(&a[i], Value::Str(k) | Value::Char(k) if k.eq_ignore_ascii_case(key)) {
            let v = a.get(i + 1).ok_or_else(|| Error::msg(format!("\"{key}\" needs true or false")))?;
            on = match v {
                Value::Str(s) | Value::Char(s) => match s.to_lowercase().as_str() {
                    "true" | "on" => true,
                    "false" | "off" => false,
                    _ => return Err(Error::msg(format!("\"{key}\" takes true or false, got \"{s}\""))),
                },
                v => v.as_scalar().map_err(|_| Error::msg(format!("\"{key}\" takes true or false")))? != 0.0,
            };
            i += 2;
        } else {
            rest.push(a[i].clone());
            i += 1;
        }
    }
    Ok((rest, on))
}

/// Text files and Excel keep row names only as a first column (`"WriteRowNames", true`).
fn row_names_in_column(path: &str) -> bool {
    let p = path.to_lowercase();
    ["xlsx", "csv", "tsv", "txt", "dat"].iter().any(|e| p.ends_with(&format!(".{e}"))) || !p.contains('.')
}

/// `readtable`'s "VariableUnits" option taken out of the arguments after the file name:
/// one unit per column, "" for none, as a string array or a comma-separated string.
fn take_units(a: &[Value]) -> Result<(Vec<Value>, Option<Vec<String>>)> {
    let mut rest = Vec::new();
    let mut units = None;
    for p in a.chunks(2) {
        if matches!(&p[0], Value::Str(k) | Value::Char(k) if k.eq_ignore_ascii_case("variableunits")) {
            units = Some(match p.get(1) {
                Some(Value::Strs(s)) => s.data.clone(),
                Some(Value::Str(s) | Value::Char(s)) => s.split(',').map(|u| u.trim().to_string()).collect(),
                Some(Value::Cell(c)) => c.data.iter().map(|v| v.as_str().map(str::to_string)).collect::<Result<_>>()?,
                _ => return Err(Error::msg("\"VariableUnits\" takes one unit per column").hint("readtable(\"f.csv\", \"VariableUnits\", [\"s\" \"km/h\" \"\"])")),
            });
        } else {
            rest.extend(p.iter().cloned());
        }
    }
    Ok((rest, units))
}

/// `readtable`'s "TextType" option taken out of the arguments after the file name: true
/// for "string", false for "char" (the default).
fn take_text_type(a: &[Value]) -> Result<(Vec<Value>, bool)> {
    let mut rest = Vec::new();
    let mut strings = false;
    let mut i = 0;
    while i < a.len() {
        if matches!(&a[i], Value::Str(k) | Value::Char(k) if k.eq_ignore_ascii_case("texttype")) {
            strings = match a.get(i + 1).and_then(Value::text).map(str::to_ascii_lowercase).as_deref() {
                Some("string") => true,
                Some("char") => false,
                _ => return Err(Error::msg("\"TextType\" is \"string\" or \"char\"").hint("readtable(\"f.csv\", \"TextType\", \"string\") reads empty text fields as missing strings")),
            };
            i += 2;
        } else {
            rest.push(a[i].clone());
            i += 1;
        }
    }
    Ok((rest, strings))
}

/// Empty cells of text columns (not categorical ones) become missing strings, as
/// `readtable` gives them with "TextType", "string".
fn empty_text_as_missing(t: &mut Table) {
    for (name, col) in t.names.iter().zip(t.cols.iter_mut()) {
        if t.categories.contains_key(name) {
            continue;
        }
        if let Column::Str(v) = col {
            for s in v.iter_mut().filter(|s| s.is_empty()) {
                *s = crate::strings::MISSING.to_string();
            }
        }
    }
}

/// Give the columns of `t` the units in `units` (one per column, "" for none).
pub(crate) fn set_units(t: &mut Table, units: &[String]) -> Result<()> {
    if units.len() != t.ncols() {
        return Err(Error::msg(format!("{} units for {} columns", units.len(), t.ncols())).hint("give \"\" for a column without a unit"));
    }
    for (k, u) in units.iter().enumerate() {
        let name = t.names[k].clone();
        if u.trim().is_empty() {
            t.units.remove(&name);
            continue;
        }
        let unit = crate::units::Unit::parse(u.trim()).map_err(|e| Error::msg(format!("column `{name}`: {e}")))?;
        if !matches!(t.cols[k], Column::Num(_)) {
            return Err(Error::msg(format!("column `{name}` holds {} values, which cannot have a unit", t.cols[k].type_name())));
        }
        t.units.insert(name, unit);
    }
    Ok(())
}

fn check_format(path: &str) -> Result<()> {
    let ext = std::path::Path::new(path).extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
    if matches!(ext.as_str(), "parquet" | "arrow" | "feather" | "ipc" | "xlsx" | "mat") {
        return Err(Error::msg(format!(".{ext} files need the numera-data crate")).hint("the numera CLI and app include it; a program embedding numera-core calls numera_data::register(&mut interp)"));
    }
    if matches!(ext.as_str(), "xls" | "xlsm" | "xlsb" | "ods") {
        return Err(Error::msg(format!(".{ext} files are not supported")).hint("save the sheet as .xlsx or CSV"));
    }
    Ok(())
}

fn with_path(path: &str, e: Error) -> Error {
    if e.message.contains(path) { e } else { Error { message: format!("{path}: {}", e.message), ..e } }
}

/// `save`/`load` variable names: those given, or all of them.
fn var_names(a: &[Value], from: usize) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for v in &a[from.min(a.len())..] {
        match v {
            Value::Str(s) => out.extend(s.split([',', ' ']).filter(|n| !n.is_empty()).map(str::to_string)),
            Value::Strs(s) => out.extend(s.data.iter().cloned()),
            other => return Err(Error::msg(format!("variable names must be text, got a {}", other.type_name())).hint("e.g. save(\"data.mat\", \"x\", \"y\")")),
        }
    }
    Ok(out)
}

fn var_format(path: &str) -> Result<super::VarFormat> {
    super::var_format_for(path).ok_or_else(|| {
        let ext = std::path::Path::new(path).extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
        if matches!(ext.as_str(), "mat" | "h5" | "hdf5") {
            Error::msg(format!(".{ext} files need the numera-data crate")).hint("the numera CLI and app include it; a program embedding numera-core calls numera_data::register(&mut interp)")
        } else {
            Error::msg(format!("save and load use MAT and HDF5 files, not .{ext}")).hint("name the file data.mat (or data.h5); for tables use writetable / readtable")
        }
    })
}

pub fn register(it: &mut Interpreter) {
    it.register(
        "save",
        "save(\"file.mat\") — save every variable in a MATLAB MAT file (v5, compressed); save(\"file.mat\", \"x\", \"y\") only those;\n  save(\"file.mat\", \"-v7.3\") an HDF5-based v7.3 file; save(\"file.h5\") a plain HDF5 file.\n  Numbers, logicals, text, string arrays, datetimes (as datenum) and durations (as seconds) are saved;\n  tables become a struct of columns, with their units in a struct T_units beside them (load puts them back);\n  cell arrays and struct arrays of these are saved with all their dimensions; v7.3 and HDF5 also keep complex numbers. Other values (objects, function handles) are skipped.",
        |it, a, _| {
            let path = str_arg(&a, 0, "the file name")?.to_string();
            let f = var_format(&path)?;
            let mut names = var_names(&a, 1)?;
            // -v7.3, -v7, -v6: flags, not names
            let flags: Vec<String> = names.iter().filter(|n| n.starts_with('-')).cloned().collect();
            names.retain(|n| !n.starts_with('-'));
            if let Some(bad) = flags.iter().find(|f| !matches!(f.as_str(), "-v7.3" | "-v7" | "-v6" | "-v73")) {
                return Err(Error::msg(format!("save: unknown option \"{bad}\"")).hint("the MAT versions are \"-v7.3\" (HDF5) and \"-v7\" (the default)"));
            }
            let mut vars = Vec::new();
            if names.is_empty() {
                vars = it.variables();
            } else {
                for n in names.iter().cloned() {
                    let v = it.get_var(&n).cloned().ok_or_else(|| Error::msg(format!("no variable `{n}` to save")))?;
                    vars.push((n, v));
                }
            }
            // objects: a struct of their properties tagged with the class
            let vars = vars.into_iter().map(|(n, v)| it.saved_form(&v).map(|v| (n, v))).collect::<Result<Vec<_>>>()?;
            let skipped = (f.write)(std::path::Path::new(&path), &vars, &flags).map_err(|e| with_path(&path, e))?;
            if !skipped.is_empty() {
                if !names.is_empty() {
                    return Err(Error::msg(format!("cannot save {}", skipped.join("; "))).hint("MAT files hold numbers, logicals, text, datetimes, durations, tables, cell arrays, structs and objects of classdef classes (not function handles)"));
                }
                it.print(&format!("not saved: {}\n", skipped.join("; ")));
            }
            Ok(vec![])
        },
    );
    it.register(
        "load",
        "load(\"file.mat\") — put the variables of a MAT file (v5, v7 or v7.3) in the workspace; load(\"file.mat\", \"x\") only x;\n  x = load(\"file.mat\", \"x\") returns one variable. Numeric and logical arrays, text and cell arrays of text are read;\n  structs of columns come back as tables; cells, structs and objects (saved by Numera) come back as they were\n  (save calls a class's saveobj method, load its static loadobj method);\n  v7.3 files also give complex numbers and sparse matrices (dense).\n  load(\"file.h5\") reads the datasets of an HDF5 file (dims reversed, like h5read; groups become structs).\n  Other values are skipped with a note.",
        |it, a, nargout| {
            let path = str_arg(&a, 0, "the file name")?.to_string();
            let f = var_format(&path)?;
            let names = var_names(&a, 1)?;
            let (vars, skipped) = (f.read)(std::path::Path::new(&path)).map_err(|e| with_path(&path, e))?;
            let pick = |n: &str| names.is_empty() || names.iter().any(|m| m == n);
            for n in &names {
                if !vars.iter().any(|(v, _)| v == n) {
                    let why = skipped.iter().find(|s| s.starts_with(&format!("{n}:"))).map(|s| format!(" ({s})")).unwrap_or_default();
                    return Err(Error::msg(format!("{path} has no variable `{n}` that Numera can read{why}")));
                }
            }
            if nargout > 0 {
                return match vars.into_iter().filter(|(n, _)| pick(n)).collect::<Vec<_>>().as_slice() {
                    [(_, v)] => Ok(vec![it.restored_form(v.clone())?]),
                    _ => Err(Error::msg("name the one variable to return: x = load(\"file.mat\", \"x\")").hint("or call load(\"file.mat\") to put every variable in the workspace")),
                };
            }
            let mut got = Vec::new();
            for (n, v) in vars.into_iter().filter(|(n, _)| pick(n)) {
                got.push(n.clone());
                let v = it.restored_form(v)?;
                it.set_var(&n, v);
            }
            if !skipped.is_empty() && names.is_empty() {
                it.print(&format!("skipped: {}\n", skipped.join("; ")));
            }
            Ok(vec![])
        },
    );
    it.register(
        "readtable",
        "readtable(\"file.csv\") — read a CSV file with a header row into a table.\n  Numeric columns become numbers (empty cells are NaN), dates and hh:mm:ss datetimes and durations, the rest text.\n  Options: \"delimiter\", \";\" (auto-detected by default); \"ReadRowNames\", true takes the first column as row names;\n  \"TextType\", \"string\" reads empty text fields as missing strings (\"char\", the default, as \"\").\n  Units: a header \"v (km/h)\" or a row of units under the header gives a column a unit (T.v is then a quantity);\n  or say them: \"VariableUnits\", [\"s\" \"km/h\" \"\"] (\"\" for none).\n  Also reads Excel (.xlsx; option \"Sheet\", name or number), MAT (.mat: equal-length vectors become columns),\n  Parquet (.parquet) and Arrow IPC / Feather (.arrow, .feather, .ipc) files; they keep units too\n  (a units row under an Excel header, a VariableUnits struct in a MAT file, field metadata in Parquet and Arrow).",
        |_, a, _| {
            let path = str_arg(&a, 0, "the file name")?;
            let (rest, row_names) = take_flag(&a[1..], "ReadRowNames")?;
            let (rest, units) = take_units(&rest)?;
            let (rest, strings) = take_text_type(&rest)?;
            let a: Vec<Value> = std::iter::once(a[0].clone()).chain(rest).collect();
            let with_units = |mut t: Table| -> Result<Vec<Value>> {
                if strings {
                    empty_text_as_missing(&mut t);
                }
                if row_names {
                    t = super::reshape::first_column_as_row_names(t)?;
                }
                if let Some(u) = &units {
                    set_units(&mut t, u)?;
                }
                table_val(t)
            };
            if let Some(f) = super::format_for(path) {
                let mut opts = Vec::new();
                for p in a[1..].chunks(2) {
                    let k = str_arg(p, 0, "an option name")?.to_lowercase();
                    let v = match p.get(1) {
                        Some(Value::Num(m)) if m.is_scalar() => crate::value::fmt_num(m.data[0]),
                        _ => str_arg(p, 1, &format!("the value of \"{k}\""))?.to_string(),
                    };
                    opts.push((k, v));
                }
                return with_units((f.read)(std::path::Path::new(path), &opts).map_err(|e| with_path(path, e))?);
            }
            check_format(path)?;
            let text = read_file(path)?;
            let delim = delimiter_opt(&a, 1)?.or(path.to_lowercase().ends_with(".tsv").then_some('\t'));
            with_units(csv::parse(&text, delim).map_err(|e| Error { message: format!("{path}: {}", e.message), ..e })?)
        },
    );
    it.register("writetable", "writetable(T, \"file.csv\") — write a table as CSV (option \"delimiter\"; a column's unit goes in its header, \"v (km/h)\"), or by extension as Excel (.xlsx),\n  MAT (.mat, one variable per column), Parquet or Arrow IPC (.parquet, .arrow, .feather).\n  Units are kept: a row of units under the Excel header, a VariableUnits struct in MAT, field metadata (\"unit\") in Parquet and Arrow.\n  MAT, Parquet and Arrow also keep row names, descriptions, DimensionNames, UserData and time zones;\n  for CSV and Excel, \"WriteRowNames\", true writes the row names as a first column (as in MATLAB, they are left out otherwise)", |_, a, _| {
        let t = table_arg(&a, 0, "writetable")?;
        let path = str_arg(&a, 1, "the file name")?;
        let (rest, row_names) = take_flag(&a[2..], "WriteRowNames")?;
        let a: Vec<Value> = a[..2].iter().cloned().chain(rest).collect();
        // MAT, Parquet and Arrow keep row names themselves
        let t = if row_names && row_names_in_column(path) { Rc::new(super::reshape::row_names_as_column(&t)) } else { t };
        if let Some(f) = super::format_for(path) {
            crate::arity::at_most("writetable to this file type", 2, a.len())?;
            (f.write)(&t, std::path::Path::new(path)).map_err(|e| with_path(path, e))?;
            return Ok(vec![]);
        }
        check_format(path)?;
        let delim = delimiter_opt(&a, 2)?.unwrap_or(if path.to_lowercase().ends_with(".tsv") { '\t' } else { ',' });
        std::fs::write(path, csv::write(&t, delim)).map_err(|e| Error::msg(format!("cannot write \"{path}\": {e}")))?;
        Ok(vec![])
    });
    it.register(
        "table",
        "table(\"name1\", values1, \"name2\", values2, ...) — a table from columns.\n  Values are vectors (numeric columns) or comma-separated strings (text columns), e.g. table(\"city\", \"Oslo,Rome\", \"t\", [3 18]).\n  table(id, g) as in MATLAB: one column per variable, named after it (Var1, Var2, … for expressions);\n  table(x, y, \"VariableNames\", [\"a\" \"b\"]) names them.",
        |it, a, _| {
            if let Some(t) = matlab_table(it, &a)? {
                return table_val(t);
            }
            if a.len() % 2 != 0 {
                return Err(Error::msg("give columns as name/value pairs").hint("table(\"x\", [1 2 3], \"y\", [4 5 6])"));
            }
            let mut names = Vec::new();
            let mut cols = Vec::new();
            let mut units = std::collections::BTreeMap::new();
            let mut zones = std::collections::BTreeMap::new();
            let mut categories = std::collections::BTreeMap::new();
            let mut t_caldurs = std::collections::BTreeSet::new();
            for p in a.chunks(2) {
                let name = str_arg(p, 0, "a column name")?.to_string();
                // a quantity column keeps its unit: table("v", [50; 90] * unit("km/h"))
                match &p[1] {
                    Value::Quantity(q) => {
                        units.insert(name.clone(), q.unit.clone());
                        cols.push(to_column(&Value::Num(q.value.clone()))?);
                    }
                    v => cols.push(to_column(v)?),
                }
                if let Some(z) = zone_of(&p[1]) {
                    zones.insert(name.clone(), z);
                }
                if let Some((_, c)) = super::categorical::column_cats(&p[1]) {
                    categories.insert(name.clone(), c);
                }
                if crate::calendar::of(&p[1]).is_some() {
                    t_caldurs.insert(name.clone());
                }
                names.push(name);
            }
            let mut t = Table::new(names, cols)?;
            t.units = units;
            t.zones = zones;
            t.categories = categories;
            t.caldurs = t_caldurs;
            table_val(t)
        },
    );
    it.register("array2table", "array2table(M) / array2table(M, \"a, b, c\") — one table column per matrix column", |_, a, _| {
        let m = arg_matrix(&a, 0)?;
        let names: Vec<String> = match a.get(1) {
            Some(Value::Str(s)) => s.split([',', ' ']).filter(|x| !x.is_empty()).map(String::from).collect(),
            Some(_) => return Err(Error::msg("column names must be a string such as \"a, b, c\"")),
            None => (1..=m.cols).map(|k| format!("Var{k}")).collect(),
        };
        if names.len() != m.cols {
            return Err(Error::msg(format!("{} names for {} columns", names.len(), m.cols)));
        }
        let cols = (0..m.cols).map(|c| Column::Num(m.data[c * m.rows..(c + 1) * m.rows].to_vec())).collect();
        table_val(Table::new(names, cols)?)
    });
    it.register("table2array", "table2array(T) — the numeric columns of a table as a matrix (a timetable's row times are left out)", |_, a, _| {
        let t = table_arg(&a, 0, "table2array")?;
        let vars: Vec<usize> = (t.first_var()..t.ncols()).collect();
        Ok(vec![Value::Num(t.select_cols(&vars).to_matrix()?)])
    });
    for (name, from_end, help) in [
        ("head", false, "head(T) / head(T, n) — the first n rows (default 5) of a table or matrix"),
        ("tail", true, "tail(T) / tail(T, n) — the last n rows (default 5) of a table or matrix"),
    ] {
        it.register(name, help, move |_, a, _| {
            let n = match a.get(1) {
                Some(v) => {
                    let x = v.as_scalar()?;
                    if x < 0.0 || x.fract() != 0.0 {
                        return Err(Error::msg("the row count must be a non-negative whole number"));
                    }
                    x as usize
                }
                None => 5,
            };
            match a.first() {
                Some(Value::Table(t)) => table_val(if from_end { t.tail(n) } else { t.head(n) }),
                Some(v) => {
                    let m = v.to_matrix()?;
                    let n = n.min(m.rows);
                    let rows: Vec<usize> = if from_end { (m.rows - n..m.rows).collect() } else { (0..n).collect() };
                    let mut out = Matrix::zeros(rows.len(), m.cols);
                    for c in 0..m.cols {
                        for (i, &r) in rows.iter().enumerate() {
                            out.set(i, c, m.get(r, c));
                        }
                    }
                    Ok(vec![Value::Num(out)])
                }
                None => Err(Error::msg("missing the table argument")),
            }
        });
    }
    it.register("height", "height(T) — number of rows", |_, a, _| Ok(vec![Value::scalar(a.first().ok_or_else(|| Error::msg("missing argument"))?.size().0 as f64)]));
    it.register("width", "width(T) — number of columns", |_, a, _| Ok(vec![Value::scalar(a.first().ok_or_else(|| Error::msg("missing argument"))?.size().1 as f64)]));
    it.register("colnames", "colnames(T) — the column names, as one comma-separated string", |_, a, _| {
        Ok(vec![Value::Str(table_arg(&a, 0, "colnames")?.names.join(", "))])
    });
    it.register("summary", "summary(T) — print the type, range, median, mean and missing count of every column", |it, a, _| {
        let s = table_arg(&a, 0, "summary")?.summary("");
        it.print(&s);
        Ok(vec![])
    });
    it.register(
        "sortrows",
        "sortrows(T, \"col\") — sort table rows by one or more columns (\"a, b\"); add \"descend\" to reverse.\n  sortrows(A, c) sorts matrix rows by column c (negative c: descending).\n  sortrows(S) sorts the rows of a string array or a cell array of text by character code (\"Z\" before \"a\"); missing strings go last (\"MissingPlacement\", \"first\").",
        |_, a, _| match a.first() {
            Some(first) if !sort_args_ok(first, &a[1..]) => {
                Err(Error::msg("sortrows takes the columns, then \"ascend\" or \"descend\"").hint("e.g. sortrows(T, \"age\", \"descend\") or sortrows(A, [2 -1])"))
            }
            Some(Value::Table(t)) => {
                let desc = matches!(a.last(), Some(Value::Str(s)) if s.eq_ignore_ascii_case("descend"));
                let keys: Vec<(usize, bool)> = match a.get(1) {
                    Some(Value::Str(s)) if !s.eq_ignore_ascii_case("descend") && !s.eq_ignore_ascii_case("ascend") => {
                        t.col_list(s)?.into_iter().map(|c| (c, desc)).collect()
                    }
                    Some(v @ Value::Num(_)) => signed_cols(&v.to_matrix()?, t.ncols(), desc)?,
                    _ => (0..t.ncols()).map(|c| (c, desc)).collect(),
                };
                table_val(t.sort_by(&keys))
            }
            Some(v) => {
                let m = v.to_matrix()?;
                let desc = matches!(a.last(), Some(Value::Str(s)) if s.eq_ignore_ascii_case("descend"));
                let keys = match a.get(1) {
                    Some(c @ Value::Num(_)) => signed_cols(&c.to_matrix()?, m.cols, desc)?,
                    _ => (0..m.cols).map(|c| (c, desc)).collect(),
                };
                let t = Table::new((0..m.cols).map(|k| format!("c{k}")).collect(), (0..m.cols).map(|c| Column::Num(m.data[c * m.rows..(c + 1) * m.rows].to_vec())).collect())?;
                Ok(vec![Value::Num(t.sort_by(&keys).to_matrix()?)])
            }
            None => Err(Error::msg("missing the table or matrix to sort")),
        },
    );
    it.register(
        "groupsummary",
        "groupsummary(T, \"groupcol\") — one row per group with its GroupCount.\n  groupsummary(T, \"g\", \"mean\") adds mean_<col> for every other numeric column; groupsummary(T, \"g\", \"mean, max\", \"a, b\") picks methods and columns.\n  Methods: mean, sum, min, max, median, std, var, range, count.\n  Time bins: groupsummary(T, \"time\", \"hour\", \"mean\", \"x\") groups a datetime or duration column by the hour (or year, quarter,\n  month, week, day, minute, second) it falls in; the group column hour_time holds the start of each hour.\n  Bin edges: groupsummary(T, \"x\", [0 10 20 50], \"mean\", \"y\") groups x into [0, 10), [10, 20), [20, 50]; disc_x names\n  each bin so, in order, and rows outside the edges are left out.\n  Units are kept: a key keeps its unit, mean_v the unit of v (std and range a difference, °C → Δ°C; var its square).",
        |_, a, _| {
            let t0 = table_arg(&a, 0, "groupsummary")?;
            let by_names: Vec<String> = t0.col_list(str_arg(&a, 1, "the grouping column")?)?.into_iter().map(|c| t0.names[c].clone()).collect();
            let (bins, a) = split_time_bins(a);
            let given = by_names.clone();
            let (t, by_names) = t0.with_time_bins(&by_names, &bins)?;
            let t = &t;
            let by: Vec<usize> = by_names.iter().map(|n| t.col_index(n)).collect::<Result<_>>()?;
            let methods: Vec<String> = match a.get(2) {
                Some(Value::Str(s)) => split_list(s),
                Some(_) => return Err(Error::msg("the method must be a string such as \"mean\"")),
                None => vec![],
            };
            let data: Vec<usize> = match a.get(3) {
                Some(Value::Str(s)) => t.col_list(s)?,
                Some(_) => return Err(Error::msg("the data columns must be a string such as \"a, b\"")),
                None => (0..t.ncols()).filter(|c| !by.contains(c) && matches!(t.cols[*c], Column::Num(_))).collect(),
            };
            table_val(t.group_summary(&by, &methods, &data)?.label_edge_bins(&given, &bins))
        },
    );
    for (name, left, help) in [
        ("innerjoin", false, "innerjoin(A, B) / innerjoin(A, B, \"key\") — rows of A and B with equal keys (default: the columns they share);\n  options \"Keys\", \"LeftKeys\"/\"RightKeys\" (keys with other names), \"LeftVariables\"/\"RightVariables\" (the columns to keep)"),
        ("join", true, "join(A, B) / join(A, B, \"key\") — every row of A, with B's columns where the key matches (NaN or empty text where not);\n  options as in innerjoin;\n  join(s, delimiter) joins a string array into one string"),
    ] {
        it.register(name, help, move |_, a, _| {
            if name == "join" && !matches!(a.first(), Some(Value::Table(_))) {
                return crate::strings::join(&a);
            }
            table_val(super::apply::join_tables(&a, name, left)?)
        });
    }
    it.register(
        "matches",
        "matches(T, \"col\", value) — logical mask of the rows where the column equals value (text or number);\n  filter with T(matches(T, \"city\", \"Oslo\"), :)",
        |_, a, _| {
            let t = table_arg(&a, 0, "matches")?;
            let c = t.col_index(str_arg(&a, 1, "the column name")?)?;
            let mask = match a.get(2) {
                Some(Value::Str(s)) => t.matches(c, s, None),
                Some(v) => t.matches(c, "", Some(v.as_scalar()?)),
                None => return Err(Error::msg("missing the value to match")),
            };
            Ok(vec![Value::Bool(Matrix::col_vec(mask.into_iter().map(|b| b as u8 as f64).collect()))])
        },
    );
    super::reshape::register(it);
    super::timetable::register(it);
    super::rowtimes::register(it);
    super::apply::register(it);
    super::categorical::register(it);
    it.register("removevars", "removevars(T, \"a, b\") — the table without these columns (their units and descriptions go too)", |_, a, _| {
        let t = table_arg(&a, 0, "removevars")?;
        // "a, b", ["a" "b"] or {'a', 'b'}
        let list = match a.get(1) {
            Some(Value::Strs(s)) => s.data.join(", "),
            Some(Value::Cell(c)) => c.data.iter().map(|v| v.text().map(String::from).ok_or_else(|| Error::msg("removevars: the column names must be text"))).collect::<Result<Vec<_>>>()?.join(", "),
            _ => str_arg(&a, 1, "the column names")?.to_string(),
        };
        let cols = t.col_list(&list)?;
        if t.row_times && cols.contains(&0) {
            return Err(Error::msg(format!("removevars cannot remove the row times `{}` of a timetable", t.names[0])).hint("timetable2table(TT) turns them into a variable that can be removed"));
        }
        table_val(t.remove_cols(&cols))
    });
}

/// `groupsummary(T, by, bins, …)`: the time bins (a unit such as "hour", or one per grouping
/// column) when the third argument names them, and the arguments without them.
pub fn split_time_bins(mut a: Vec<Value>) -> (Vec<String>, Vec<Value>) {
    // numeric bin edges, [0 10 20]: carried as the text "edges:0,10,20" (see Table::with_time_bins)
    if let Some(Value::Num(m)) = a.get(2) {
        if m.numel() >= 2 {
            let spec = format!("edges:{}", m.data.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(","));
            a.remove(2);
            return (vec![spec], a);
        }
    }
    let units = match a.get(2) {
        Some(Value::Str(s)) | Some(Value::Char(s)) => split_list(s),
        Some(Value::Strs(s)) => s.data.clone(),
        _ => return (vec![], a),
    };
    let is_bin = |u: &String| {
        let u = u.trim().to_lowercase();
        u == "none" || crate::time::BIN_UNITS.contains(&u.trim_end_matches('s'))
    };
    if units.is_empty() || !units.iter().all(is_bin) {
        return (vec![], a);
    }
    a.remove(2);
    (units, a)
}

/// sortrows(x), sortrows(x, cols), sortrows(x, direction) or sortrows(x, cols, direction).
fn sort_args_ok(first: &Value, rest: &[Value]) -> bool {
    let direction = |v: &Value| matches!(v, Value::Str(s) if s.eq_ignore_ascii_case("descend") || s.eq_ignore_ascii_case("ascend"));
    let columns = |v: &Value| matches!(v, Value::Num(_)) || matches!((first, v), (Value::Table(_), Value::Str(_)));
    match rest {
        [] => true,
        [x] => direction(x) || columns(x),
        [c, d] => columns(c) && direction(d),
        _ => false,
    }
}

fn arg_matrix(a: &[Value], i: usize) -> Result<Matrix> {
    a.get(i).ok_or_else(|| Error::msg(format!("missing argument {}", i + 1)))?.to_matrix()
}

/// Column numbers (1-based, negative for descending) as (index, descending) keys.
fn signed_cols(m: &Matrix, ncols: usize, desc: bool) -> Result<Vec<(usize, bool)>> {
    m.data
        .iter()
        .map(|&x| {
            let k = x.abs();
            if k < 1.0 || k.fract() != 0.0 || k as usize > ncols {
                Err(Error::msg(format!("column {} is invalid; there are {ncols} columns", crate::value::fmt_num(x))))
            } else {
                Ok((k as usize - 1, desc ^ (x < 0.0)))
            }
        })
        .collect()
}
