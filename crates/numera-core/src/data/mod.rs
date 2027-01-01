//! Tables: named columns of numbers or text, read from and written to CSV.
//!
//! A [`Table`] is column-oriented, like a data frame. It lives in numera-core rather
//! than a separate crate because the language needs it directly (`T.col`, `T(mask, :)`,
//! plotting from columns) and because CSV needs no dependencies. Heavier formats
//! (Parquet, Arrow IPC) live in the `numera-data` crate, which plugs a reader and writer
//! into [`register_format`]; see ARCHITECTURE.md §7.

pub mod builtins;
pub mod combine;
pub mod csv;
pub mod reshape;
pub mod timetable;
pub mod rowtimes;
pub mod apply;
pub mod categorical;

use crate::error::{Error, Result};
use std::cmp::Ordering;
use crate::units::Unit;
use std::collections::{BTreeMap, HashMap};
use std::fmt::Write;
use std::path::Path;
use std::sync::RwLock;

/// `readtable` options after the file name: lowercased names and their values as text.
pub type Options = [(String, String)];
/// A named variable, as `save` writes and `load` reads them.
pub type Var = (String, crate::Value);
/// What a variable file holds: the variables Numera can represent, and a note for each one
/// it skipped (`"s: a sparse matrix"`).
pub type Loaded = (Vec<Var>, Vec<String>);

/// A table file format other than CSV, chosen by file extension in `readtable` and
/// `writetable`.
#[derive(Clone, Copy)]
pub struct FileFormat {
    /// Lowercase extensions without the dot, e.g. `["parquet"]`.
    pub extensions: &'static [&'static str],
    /// Reads a table; the options are `readtable`'s name/value pairs after the file name,
    /// names lowercased (e.g. `("sheet", "Data")`). A format rejects options it does not know.
    pub read: fn(&Path, &Options) -> Result<Table>,
    pub write: fn(&Table, &Path) -> Result<()>,
}

/// Turn down every option: for formats that take none.
pub fn no_options(opts: &Options) -> Result<()> {
    match opts.first() {
        Some((k, _)) => Err(Error::msg(format!("unknown option \"{k}\" for this file format"))),
        None => Ok(()),
    }
}

static FORMATS: RwLock<Vec<FileFormat>> = RwLock::new(Vec::new());

/// A file format of named variables, for `save` and `load` (MAT files).
/// Writes variables (with `save`'s flags) and returns a note for each one it skipped.
pub type VarWriter = fn(&Path, &[Var], &[String]) -> Result<Vec<String>>;

#[derive(Clone, Copy)]
pub struct VarFormat {
    pub extensions: &'static [&'static str],
    /// Every variable the file holds that Numera can represent, and a note for each one it
    /// skipped (`"s: a struct"`).
    pub read: fn(&Path) -> Result<Loaded>,
    /// Writes the variables it can hold and returns a note for each one it skipped. The
    /// last argument holds `save`'s flags, such as `"-v7.3"`.
    pub write: VarWriter,
}

static VAR_FORMATS: RwLock<Vec<VarFormat>> = RwLock::new(Vec::new());

/// Make `save`/`load` handle a file format (process-wide).
pub fn register_var_format(f: VarFormat) {
    let mut all = VAR_FORMATS.write().unwrap_or_else(|e| e.into_inner());
    all.retain(|g| !g.extensions.iter().any(|e| f.extensions.contains(e)));
    all.push(f);
}

/// The registered variable format for this file name's extension.
pub fn var_format_for(path: &str) -> Option<VarFormat> {
    let ext = Path::new(path).extension().and_then(|e| e.to_str())?.to_lowercase();
    VAR_FORMATS.read().unwrap_or_else(|e| e.into_inner()).iter().find(|f| f.extensions.contains(&ext.as_str())).copied()
}

/// Make `readtable`/`writetable` handle more file formats (process-wide; registering an
/// extension again replaces the earlier format).
pub fn register_format(f: FileFormat) {
    let mut all = FORMATS.write().unwrap_or_else(|e| e.into_inner());
    all.retain(|g| !g.extensions.iter().any(|e| f.extensions.contains(e)));
    all.push(f);
}

/// The registered format for this file name's extension.
pub fn format_for(path: &str) -> Option<FileFormat> {
    let ext = Path::new(path).extension().and_then(|e| e.to_str())?.to_lowercase();
    FORMATS.read().unwrap_or_else(|e| e.into_inner()).iter().find(|f| f.extensions.contains(&ext.as_str())).copied()
}

#[derive(Clone, Debug, PartialEq)]
pub enum Column {
    Num(Vec<f64>),
    Str(Vec<String>),
    /// Datetimes or durations, in seconds (NaN is missing).
    Time(crate::time::TimeKind, Vec<f64>),
    /// Complex numbers: real parts, imaginary parts.
    Complex(Vec<f64>, Vec<f64>),
}

impl Column {
    pub fn len(&self) -> usize {
        match self {
            Column::Num(v) | Column::Time(_, v) | Column::Complex(v, _) => v.len(),
            Column::Str(v) => v.len(),
        }
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    fn take(&self, idx: &[usize]) -> Column {
        match self {
            Column::Num(v) => Column::Num(idx.iter().map(|&i| v[i]).collect()),
            Column::Str(v) => Column::Str(idx.iter().map(|&i| v[i].clone()).collect()),
            Column::Time(k, v) => Column::Time(*k, idx.iter().map(|&i| v[i]).collect()),
            Column::Complex(re, im) => Column::Complex(idx.iter().map(|&i| re[i]).collect(), idx.iter().map(|&i| im[i]).collect()),
        }
    }
    /// Rows by position, missing (NaN, NaT or "") where there is none.
    pub(crate) fn take_opt(&self, idx: &[Option<usize>]) -> Column {
        let num = |v: &[f64], miss: f64| idx.iter().map(|p| p.map_or(miss, |i| v[i])).collect::<Vec<f64>>();
        match self {
            Column::Num(v) => Column::Num(num(v, f64::NAN)),
            Column::Str(v) => Column::Str(idx.iter().map(|p| p.map(|i| v[i].clone()).unwrap_or_default()).collect()),
            Column::Time(k, v) => Column::Time(*k, num(v, f64::NAN)),
            Column::Complex(re, im) => Column::Complex(num(re, f64::NAN), num(im, 0.0)),
        }
    }
    pub fn cell(&self, r: usize) -> String {
        match self {
            Column::Num(v) => fmt_short(v[r]),
            Column::Str(v) => v[r].clone(),
            Column::Time(k, v) => crate::time::texts(&crate::time::TimeArray::new(*k, crate::Matrix::scalar(v[r]))).remove(0),
            Column::Complex(re, im) => complex_cell(re[r], im[r]),
        }
    }
    fn key(&self, r: usize) -> Key {
        match self {
            Column::Num(v) | Column::Time(_, v) => Key::Num(v[r]),
            // complex values sort by magnitude, then angle (MATLAB's order)
            Column::Complex(re, im) => Key::Num(re[r].hypot(im[r]) + im[r].atan2(re[r]) * 1e-12),
            Column::Str(v) => Key::Str(v[r].clone()),
        }
    }
    pub fn type_name(&self) -> &'static str {
        match self {
            Column::Num(_) => "numeric",
            Column::Str(_) => "text",
            Column::Time(k, _) => k.name(),
            Column::Complex(..) => "complex",
        }
    }
    /// The column as a numeric or complex value (a column vector).
    pub fn complex_value(re: &[f64], im: &[f64]) -> crate::Value {
        crate::complex::complex_val(crate::Matrix::col_vec(re.to_vec()), crate::Matrix::col_vec(im.to_vec()))
    }
}

/// A complex cell in a table: `3 + 4i`, `-2i`, `1.5 - 0.5i`.
/// Real entries keep their `+ 0i`, so the column reads as one type (MATLAB shows them so).
fn complex_cell(re: f64, im: f64) -> String {
    if re.is_nan() && im == 0.0 {
        return fmt_short(re);
    }
    let sign = if im < 0.0 { '-' } else { '+' };
    format!("{} {sign} {}i", fmt_short(re + 0.0), fmt_short(im.abs()))
}

/// One cell used as a sort, group or join key. NaN sorts last and groups with NaN.
#[derive(Clone, Debug)]
enum Key {
    Num(f64),
    Str(String),
}

impl Key {
    fn bits(&self) -> (u8, u64, &str) {
        match self {
            Key::Num(v) if v.is_nan() => (1, 0, ""),
            Key::Num(v) => (0, (*v + 0.0).to_bits(), ""),
            Key::Str(s) => (2, 0, s),
        }
    }
}
impl PartialEq for Key {
    fn eq(&self, o: &Key) -> bool {
        self.bits() == o.bits()
    }
}
impl Eq for Key {}
impl std::hash::Hash for Key {
    fn hash<H: std::hash::Hasher>(&self, h: &mut H) {
        self.bits().hash(h)
    }
}
impl PartialOrd for Key {
    fn partial_cmp(&self, o: &Key) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Key {
    fn cmp(&self, o: &Key) -> Ordering {
        match (self, o) {
            (Key::Num(a), Key::Num(b)) => match (a.is_nan(), b.is_nan()) {
                (false, false) => a.total_cmp(b),
                (a, b) => a.cmp(&b),
            },
            (Key::Str(a), Key::Str(b)) => a.cmp(b),
            (Key::Num(_), Key::Str(_)) => Ordering::Less,
            (Key::Str(_), Key::Num(_)) => Ordering::Greater,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Table {
    pub names: Vec<String>,
    pub cols: Vec<Column>,
    /// Units of numeric columns, by column name (MATLAB's `VariableUnits`): the numbers are
    /// stored plain, `T.v` reads them back as a quantity, and displays and plots show the unit.
    pub units: std::collections::BTreeMap<String, crate::units::Unit>,
    /// Column descriptions by column name (MATLAB's `VariableDescriptions`).
    pub descriptions: BTreeMap<String, String>,
    /// The table's description (`T.Properties.Description`).
    pub description: String,
    /// Row names (`T.Properties.RowNames`), one per row, or none.
    pub row_names: Vec<String>,
    /// `T.Properties.DimensionNames`; empty for the default, `Row` and `Variables`.
    pub dim_names: Vec<String>,
    /// `T.Properties.UserData`: anything the user keeps with the table.
    pub user_data: Option<Box<crate::value::Value>>,
    /// The time zones of zoned datetime columns, by column name. The column holds clock
    /// times in that zone; `T.t` gives the zoned datetimes back.
    pub zones: BTreeMap<String, std::rc::Rc<crate::tz::Zone>>,
    /// A timetable: the first column holds the row times (MATLAB's `RowTimes`, named by
    /// the first dimension). It is not one of the variables: `width`, `T(:, 1)` and
    /// `T.Properties.VariableNames` leave it out, and every row selection keeps it.
    pub row_times: bool,
    /// The categories of categorical columns, by column name. The column holds the text
    /// of each value (empty for undefined); `T.c` gives the categorical array back.
    pub categories: BTreeMap<String, std::rc::Rc<categorical::Cats>>,
    /// The calendar-duration columns, by name. The column holds the text of each value
    /// (`1y 2mo 3d 04:05:06`); `T.c` gives the calendar durations back.
    pub caldurs: std::collections::BTreeSet<String>,
}


/// The unit of a groupsummary column: mean, median, min and max keep the column's unit;
/// sum keeps it too (but a sum of absolute temperatures has none); std and range are
/// differences (°C becomes Δ°C) and var is the square of that. `None`: no unit.
pub fn summary_unit(u: &Unit, method: &str) -> Option<Unit> {
    let out = match method {
        "mean" | "median" | "min" | "max" => u.clone(),
        "sum" if u.is_absolute() => return None,
        "sum" => u.clone(),
        "std" | "range" => u.difference(),
        "var" => u.difference().pow(2.0).ok()?,
        _ => return None,
    };
    (!out.is_none()).then_some(out)
}

/// The units of groupsummary's result: the keys keep theirs, `{method}_{col}` gets
/// [`summary_unit`], GroupCount has none.
pub fn summary_units(units: &BTreeMap<String, Unit>, by: &[String], methods: &[String], data: &[String]) -> BTreeMap<String, Unit> {
    let mut out = BTreeMap::new();
    for b in by {
        if let Some(u) = units.get(b) {
            out.insert(b.clone(), u.clone());
        }
    }
    for m in methods {
        let m = m.trim().to_lowercase();
        for d in data {
            if let Some(u) = units.get(d).and_then(|u| summary_unit(u, &m)) {
                out.insert(format!("{m}_{d}"), u);
            }
        }
    }
    out
}

impl Table {
    /// `groupsummary`'s time bins: each grouping column `by[k]` with a unit in `bins` (one for
    /// all, or one per column; `None` or "none" leaves it as it is) is replaced by the start of
    /// the year, month, day, hour… its times fall in, and renamed `unit_col` as in MATLAB.
    /// Gives the table and the new grouping names.
    pub fn with_time_bins(&self, by: &[String], bins: &[String]) -> Result<(Table, Vec<String>)> {
        if bins.is_empty() {
            return Ok((self.clone(), by.to_vec()));
        }
        if bins.len() != 1 && bins.len() != by.len() {
            return Err(Error::msg(format!("give one time bin for all {} grouping columns or one each, got {}", by.len(), bins.len())));
        }
        let mut t = self.clone();
        let mut names = by.to_vec();
        for (k, col) in by.iter().enumerate() {
            let unit = bins[if bins.len() == 1 { 0 } else { k }].trim().to_lowercase();
            if unit == "none" {
                continue;
            }
            if let Some(list) = unit.strip_prefix("edges:") {
                let name = format!("disc_{col}");
                t = t.with_edges(col, list, &name)?;
                names[k] = name;
                continue;
            }
            let unit = unit.trim_end_matches('s').to_string();
            if !crate::time::BIN_UNITS.contains(&unit.as_str()) {
                return Err(Error::msg(format!("unknown time bin \"{unit}\"")).hint("use year, quarter, month, week, day, hour, minute, second or none"));
            }
            let c = t.col_index(col)?;
            let Column::Time(kind, v) = &t.cols[c] else {
                return Err(Error::msg(format!("column `{col}` holds no times, so it cannot be binned by {unit}")).hint("bin a datetime or duration column, or use \"none\" for this one"));
            };
            let kind = *kind;
            t.cols[c] = Column::Time(kind, v.iter().map(|&s| crate::time::bin_start(s, &unit, kind)).collect());
            let name = format!("{unit}_{col}");
            // the unit, description and zone go with the new name
            t.rename_col(c, &name)?;
            names[k] = name;
        }
        Ok((t, names))
    }

    /// After `groupsummary` with bin edges: the `disc_<col>` columns, grouped by each bin's lower
    /// edge (so the bins stay in order), get MATLAB's interval names, "[0, 10)", …, the last bin
    /// closed, "[20, 50]". `by` and `bins` are as given to [`Table::with_time_bins`].
    pub fn label_edge_bins(mut self, by: &[String], bins: &[String]) -> Table {
        for (k, col) in by.iter().enumerate() {
            let Some(spec) = bins.get(if bins.len() == 1 { 0 } else { k }) else { continue };
            let Some(list) = spec.trim().strip_prefix("edges:") else { continue };
            let Ok(edges) = list.split(',').map(|s| s.parse::<f64>()).collect::<std::result::Result<Vec<f64>, _>>() else { continue };
            let Ok(c) = self.col_index(&format!("disc_{col}")) else { continue };
            let Column::Num(v) = &self.cols[c] else { continue };
            self.cols[c] = Column::Str(v.iter().map(|&lo| interval_label(&edges, lo)).collect());
        }
        self
    }

    /// Column `col` binned by the edges in `list` ("0,10,20"): each value becomes the lower edge
    /// of its bin, [e₀, e₁), [e₁, e₂), …, the last bin closed on the right; rows outside the
    /// edges (and NaN) are left out. The column is renamed `name` and keeps its unit.
    fn with_edges(mut self, col: &str, list: &str, name: &str) -> Result<Table> {
        let edges: Vec<f64> = list.split(',').map(|s| s.parse::<f64>()).collect::<std::result::Result<_, _>>().map_err(|_| Error::msg("the bin edges must be numbers"))?;
        if edges.len() < 2 || edges.iter().any(|e| !e.is_finite()) || edges.windows(2).any(|w| w[0] >= w[1]) {
            return Err(Error::msg("the bin edges must be at least two numbers, increasing").hint("e.g. groupsummary(T, \"x\", [0 10 20 50], \"mean\", \"y\")"));
        }
        let c = self.col_index(col)?;
        let Column::Num(v) = &self.cols[c] else {
            return Err(Error::msg(format!("column `{col}` holds no numbers, so it cannot be binned by edges")).hint("give a time bin such as \"day\" for a time column"));
        };
        let last = edges.len() - 1;
        let bin = |x: f64| -> Option<f64> {
            if !(x >= edges[0] && x <= edges[last]) {
                return None;
            }
            // the last edge at or below x, the top edge counting in the last bin
            let k = edges.partition_point(|e| *e <= x).saturating_sub(1).min(last - 1);
            Some(edges[k])
        };
        let binned: Vec<Option<f64>> = v.iter().map(|&x| bin(x)).collect();
        if binned.iter().any(Option::is_none) {
            let keep: Vec<usize> = (0..binned.len()).filter(|&r| binned[r].is_some()).collect();
            self = self.take_rows(&keep);
        }
        self.cols[c] = Column::Num(binned.into_iter().flatten().collect());
        self.rename_col(c, name)?;
        Ok(self)
    }

    pub fn new(names: Vec<String>, cols: Vec<Column>) -> Result<Table> {
        if names.len() != cols.len() {
            return Err(Error::msg(format!("{} names for {} columns", names.len(), cols.len())));
        }
        if let Some(c) = cols.iter().find(|c| c.len() != cols[0].len()) {
            return Err(Error::msg(format!("columns have different lengths ({} and {})", cols[0].len(), c.len()))
                .hint("every column of a table needs the same number of rows"));
        }
        for (i, n) in names.iter().enumerate() {
            if names[..i].contains(n) {
                return Err(Error::msg(format!("column name `{n}` is used twice")));
            }
        }
        Ok(Table { names, cols, ..Default::default() })
    }

    /// An empty table with this one's properties (units, descriptions, names of dimensions,
    /// user data); for building a table from this one.
    fn meta(&self) -> Table {
        Table {
            units: self.units.clone(),
            descriptions: self.descriptions.clone(),
            description: self.description.clone(),
            dim_names: self.dim_names.clone(),
            user_data: self.user_data.clone(),
            zones: self.zones.clone(),
            row_times: self.row_times,
            categories: self.categories.clone(),
            caldurs: self.caldurs.clone(),
            ..Default::default()
        }
    }

    /// The number of variables: the columns, without the row times of a timetable.
    pub fn width(&self) -> usize {
        self.ncols() - usize::from(self.row_times && self.ncols() > 0)
    }
    /// The index of the first variable (1 in a timetable, after its row times).
    pub fn first_var(&self) -> usize {
        usize::from(self.row_times)
    }
    /// "table" or "timetable".
    pub fn kind(&self) -> &'static str {
        if self.row_times { "timetable" } else { "table" }
    }

    /// The unit of a numeric column, if it has one.
    pub fn unit(&self, name: &str) -> Option<&crate::units::Unit> {
        self.units.get(name).filter(|_| matches!(self.column(name), Ok(Column::Num(_))))
    }

    /// A column's heading: its name, with the unit after it, "v (km/h)".
    pub fn heading(&self, i: usize) -> String {
        let n = &self.names[i];
        match self.unit(n) {
            Some(u) => format!("{n} ({})", u.text()),
            None => n.clone(),
        }
    }

    /// The units of the columns in `names` that are still in the table.
    fn units_for(&self, names: &[String]) -> std::collections::BTreeMap<String, crate::units::Unit> {
        self.units.iter().filter(|(n, _)| names.contains(n)).map(|(n, u)| (n.clone(), u.clone())).collect()
    }
    pub fn nrows(&self) -> usize {
        self.cols.first().map_or(0, Column::len)
    }
    pub fn ncols(&self) -> usize {
        self.cols.len()
    }

    /// The index of a column, with a friendly error listing the columns.
    pub fn col_index(&self, name: &str) -> Result<usize> {
        self.names.iter().position(|n| n == name).ok_or_else(|| {
            let near = self.names.iter().find(|n| n.eq_ignore_ascii_case(name));
            let hint = match near {
                Some(n) => format!("did you mean `{n}`? (names are case-sensitive)"),
                None => format!("the columns are: {}", self.names.join(", ")),
            };
            Error::msg(format!("the table has no column `{name}`")).hint(hint)
        })
    }
    pub fn column(&self, name: &str) -> Result<&Column> {
        Ok(&self.cols[self.col_index(name)?])
    }
    /// A numeric column's values.
    pub fn numeric(&self, name: &str) -> Result<&[f64]> {
        match self.column(name)? {
            Column::Num(v) => Ok(v),
            Column::Str(_) => Err(text_column(name)),
            Column::Time(k, _) => Err(Error::msg(format!("column `{name}` holds {}s, not numbers", k.name()))),
            Column::Complex(..) => Err(Error::msg(format!("column `{name}` holds complex numbers")).hint(format!("use T.{name} for the complex values, or real(T.{name}) and abs(T.{name})"))),
        }
    }
    /// Column indices from a list such as `"a, b"` (whitespace and commas separate names).
    pub fn col_list(&self, spec: &str) -> Result<Vec<usize>> {
        spec.split([',', ' ']).filter(|s| !s.is_empty()).map(|n| self.col_index(n)).collect()
    }

    pub fn take_rows(&self, idx: &[usize]) -> Table {
        let row_names = if self.row_names.is_empty() { Vec::new() } else { idx.iter().map(|&i| self.row_names[i].clone()).collect() };
        Table { names: self.names.clone(), cols: self.cols.iter().map(|c| c.take(idx)).collect(), row_names, ..self.meta() }
    }
    pub fn select_cols(&self, idx: &[usize]) -> Table {
        let names: Vec<String> = idx.iter().map(|&i| self.names[i].clone()).collect();
        let descriptions = self.descriptions.iter().filter(|(n, _)| names.contains(n)).map(|(n, d)| (n.clone(), d.clone())).collect();
        // a timetable stays one while its row times stay first
        let row_times = self.row_times && idx.first() == Some(&0);
        let zones = self.zones.iter().filter(|(n, _)| names.contains(n)).map(|(n, z)| (n.clone(), z.clone())).collect();
        let categories = self.categories.iter().filter(|(n, _)| names.contains(n)).map(|(n, c)| (n.clone(), c.clone())).collect();
        let caldurs = self.caldurs.iter().filter(|n| names.contains(n)).cloned().collect();
        Table { units: self.units_for(&names), descriptions, zones, categories, caldurs, row_names: self.row_names.clone(), names, cols: idx.iter().map(|&i| self.cols[i].clone()).collect(), row_times, ..self.meta() }
    }
    pub fn head(&self, n: usize) -> Table {
        self.take_rows(&(0..n.min(self.nrows())).collect::<Vec<_>>())
    }
    pub fn tail(&self, n: usize) -> Table {
        let r = self.nrows();
        self.take_rows(&(r - n.min(r)..r).collect::<Vec<_>>())
    }

    /// Add or replace a column.
    pub fn set_column(&mut self, name: &str, c: Column) -> Result<()> {
        if !self.cols.is_empty() && c.len() != self.nrows() {
            return Err(Error::msg(format!("the new column has {} rows but the table has {}", c.len(), self.nrows())));
        }
        match self.names.iter().position(|n| n == name) {
            Some(i) => self.cols[i] = c,
            None => {
                self.names.push(name.to_string());
                self.cols.push(c);
            }
        }
        Ok(())
    }
    /// Rename column `i`; its unit and description go with it.
    pub fn rename_col(&mut self, i: usize, new: &str) -> Result<()> {
        let old = self.names[i].clone();
        if old == new {
            return Ok(());
        }
        if self.names.iter().any(|n| n == new) {
            return Err(Error::msg(format!("the table already has a column `{new}`")).hint("column names must be unique"));
        }
        if let Some(u) = self.units.remove(&old) {
            self.units.insert(new.to_string(), u);
        }
        if let Some(d) = self.descriptions.remove(&old) {
            self.descriptions.insert(new.to_string(), d);
        }
        if let Some(z) = self.zones.remove(&old) {
            self.zones.insert(new.to_string(), z);
        }
        if let Some(c) = self.categories.remove(&old) {
            self.categories.insert(new.to_string(), c);
        }
        if self.caldurs.remove(&old) {
            self.caldurs.insert(new.to_string());
        }
        self.names[i] = new.to_string();
        Ok(())
    }

    pub fn remove_cols(&self, idx: &[usize]) -> Table {
        let keep: Vec<usize> = (0..self.ncols()).filter(|i| !idx.contains(i)).collect();
        self.select_cols(&keep)
    }

    /// Rows sorted by the given (column, descending) keys; stable.
    pub fn sort_by(&self, keys: &[(usize, bool)]) -> Table {
        let mut idx: Vec<usize> = (0..self.nrows()).collect();
        // categorical columns sort in category order, undefined last (first when descending)
        let ranks: Vec<Option<Vec<usize>>> = keys
            .iter()
            .map(|&(c, _)| match (&self.cols[c], self.categories.get(&self.names[c])) {
                (Column::Str(v), Some(cats)) => Some(v.iter().map(|s| cats.names.iter().position(|n| n == s).unwrap_or(usize::MAX)).collect()),
                _ => None,
            })
            .collect();
        idx.sort_by(|&a, &b| {
            for (k, &(c, desc)) in keys.iter().enumerate() {
                let o = match &ranks[k] {
                    Some(r) => r[a].cmp(&r[b]),
                    None => self.cols[c].key(a).cmp(&self.cols[c].key(b)),
                };
                let o = if desc { o.reverse() } else { o };
                if o != Ordering::Equal {
                    return o;
                }
            }
            Ordering::Equal
        });
        self.take_rows(&idx)
    }

    /// Rows where column `c` equals `value` (a number or text).
    pub fn matches(&self, c: usize, value: &str, num: Option<f64>) -> Vec<bool> {
        match (&self.cols[c], num) {
            (Column::Num(v), Some(x)) => v.iter().map(|&y| y == x).collect(),
            (Column::Num(v), None) => {
                let x = csv::parse_number(value);
                v.iter().map(|&y| Some(y) == x).collect()
            }
            (Column::Str(v), Some(x)) => v.iter().map(|s| csv::parse_number(s) == Some(x)).collect(),
            (Column::Str(v), None) => v.iter().map(|s| s == value).collect(),
            (Column::Time(k, v), _) => {
                let x = match k {
                    crate::time::TimeKind::Datetime => crate::time::parse_datetime(value),
                    crate::time::TimeKind::Duration => crate::time::parse_duration(value),
                };
                v.iter().map(|&y| Some(y) == x).collect()
            }
            (Column::Complex(re, im), x) => {
                let x = x.or_else(|| csv::parse_number(value));
                re.iter().zip(im).map(|(&a, &b)| b == 0.0 && Some(a) == x).collect()
            }
        }
    }

    /// Group rows by the key columns; returns the distinct keys in sorted order with their rows.
    fn groups(&self, by: &[usize]) -> Vec<(Vec<Key>, Vec<usize>)> {
        let mut map: HashMap<Vec<Key>, Vec<usize>> = HashMap::new();
        for r in 0..self.nrows() {
            map.entry(by.iter().map(|&c| self.cols[c].key(r)).collect()).or_default().push(r);
        }
        let mut v: Vec<_> = map.into_iter().collect();
        // categorical keys in category order (undefined last), others by value
        let ranks: Vec<Option<&std::rc::Rc<categorical::Cats>>> = by.iter().map(|&c| self.categories.get(&self.names[c])).collect();
        if ranks.iter().any(Option::is_some) {
            let rank = |k: usize, key: &Key| -> usize {
                match (ranks[k], key) {
                    (Some(cats), Key::Str(s)) => cats.names.iter().position(|n| n == s).unwrap_or(usize::MAX),
                    _ => 0,
                }
            };
            v.sort_by(|a, b| {
                (0..by.len()).map(|k| rank(k, &a.0[k]).cmp(&rank(k, &b.0[k])).then_with(|| a.0[k].cmp(&b.0[k]))).find(|o| o.is_ne()).unwrap_or(std::cmp::Ordering::Equal)
            });
        } else {
            v.sort_by(|a, b| a.0.cmp(&b.0));
        }
        v
    }

    /// One row per group: the group keys, `GroupCount`, and `method_column` for each method
    /// and data column. Methods: mean, sum, min, max, median, std, var, range, count.
    pub fn group_summary(&self, by: &[usize], methods: &[String], data: &[usize]) -> Result<Table> {
        let groups = self.groups(by);
        let mut names: Vec<String> = by.iter().map(|&c| self.names[c].clone()).collect();
        let mut cols: Vec<Column> = by
            .iter()
            .enumerate()
            .map(|(k, &c)| match &self.cols[c] {
                Column::Num(_) => Column::Num(groups.iter().map(|g| if let Key::Num(v) = g.0[k] { v } else { f64::NAN }).collect()),
                Column::Str(_) => Column::Str(groups.iter().map(|g| if let Key::Str(s) = &g.0[k] { s.clone() } else { String::new() }).collect()),
                Column::Time(kind, _) => Column::Time(*kind, groups.iter().map(|g| if let Key::Num(v) = g.0[k] { v } else { f64::NAN }).collect()),
                // a complex key column: each group's value is the one in its first row
                col @ Column::Complex(..) => col.take(&groups.iter().map(|g| g.1[0]).collect::<Vec<_>>()),
            })
            .collect();
        names.push("GroupCount".into());
        cols.push(Column::Num(groups.iter().map(|g| g.1.len() as f64).collect()));
        for m in methods {
            let m = m.trim().to_lowercase();
            if m == "count" || m.is_empty() {
                continue;
            }
            let f: fn(&[f64]) -> f64 = match m.as_str() {
                "mean" => stats::mean,
                "sum" => |v| v.iter().sum(),
                "min" => |v| v.iter().copied().fold(f64::NAN, f64::min),
                "max" => |v| v.iter().copied().fold(f64::NAN, f64::max),
                "median" => stats::median,
                "std" => |v| stats::var(v).sqrt(),
                "var" => stats::var,
                "range" => |v| v.iter().copied().fold(f64::NAN, f64::max) - v.iter().copied().fold(f64::NAN, f64::min),
                _ => {
                    return Err(Error::msg(format!("unknown method \"{m}\""))
                        .hint("use mean, sum, min, max, median, std, var, range or count"))
                }
            };
            for &c in data {
                // datetimes and durations too: the max of dates is a date, their range a duration
                let (v, kind) = match &self.cols[c] {
                    Column::Num(v) => (v, None),
                    Column::Time(k, v) => (v, Some(*k)),
                    _ => return Err(text_column(&self.names[c])),
                };
                let out = summary_kind(kind, &m, &self.names[c])?;
                names.push(format!("{m}_{}", self.names[c]));
                let vals: Vec<f64> = groups
                    .iter()
                    .map(|g| {
                        let vals: Vec<f64> = g.1.iter().map(|&r| v[r]).filter(|x| !x.is_nan()).collect();
                        f(&vals)
                    })
                    .collect();
                cols.push(match out {
                    Some(k) => Column::Time(k, vals),
                    None => Column::Num(vals),
                });
            }
        }
        let mut t = Table::new(names, cols)?;
        let by_names: Vec<String> = by.iter().map(|&c| self.names[c].clone()).collect();
        let data_names: Vec<String> = data.iter().map(|&c| self.names[c].clone()).collect();
        t.units = summary_units(&self.units, &by_names, methods, &data_names);
        // the table's description and user data stay; the keys keep their descriptions and
        // zones, and a summary of a described column says what it summarizes: "mean of …"
        t.description = self.description.clone();
        t.user_data = self.user_data.clone();
        for k in &by_names {
            if let Some(d) = self.descriptions.get(k) {
                t.descriptions.insert(k.clone(), d.clone());
            }
            if let Some(z) = self.zones.get(k) {
                t.zones.insert(k.clone(), z.clone());
            }
            if let Some(c) = self.categories.get(k) {
                t.categories.insert(k.clone(), c.clone());
            }
            if self.caldurs.contains(k) {
                t.caldurs.insert(k.clone());
            }
        }
        for m in methods.iter().map(|m| m.trim().to_lowercase()).filter(|m| !m.is_empty() && m != "count") {
            for d in &data_names {
                if let Some(desc) = self.descriptions.get(d) {
                    t.descriptions.insert(format!("{m}_{d}"), format!("{m} of {desc}"));
                }
                // a datetime result keeps the column's time zone
                if let (Some(z), Some(Column::Time(crate::time::TimeKind::Datetime, _))) = (self.zones.get(d), t.col_index(&format!("{m}_{d}")).ok().map(|i| &t.cols[i])) {
                    t.zones.insert(format!("{m}_{d}"), z.clone());
                }
            }
        }
        Ok(t)
    }

    /// Join on equal values of the key columns. `left` keeps unmatched rows of `self`
    /// (with NaN or empty text for the other table's columns); otherwise only matches.
    pub fn join(&self, other: &Table, keys: &[String], left: bool) -> Result<Table> {
        let ka: Vec<usize> = keys.iter().map(|k| self.col_index(k)).collect::<Result<_>>()?;
        let kb: Vec<usize> = keys.iter().map(|k| other.col_index(k)).collect::<Result<_>>()?;
        // keys with units are matched in this table's unit (100 cm finds 1 m)
        let mut owned: Option<Table> = None;
        for (k, &c) in keys.iter().zip(&kb) {
            combine::agree(k, self.unit(k), other.unit(k))?;
            if let (Some(to), Some(from), Column::Num(v)) = (self.unit(k), other.unit(k), &other.cols[c]) {
                if to != from {
                    let v = combine::convert(v, from, to, k)?;
                    let t = owned.get_or_insert_with(|| other.clone());
                    t.cols[c] = Column::Num(v);
                    t.units.insert(k.clone(), to.clone());
                }
            }
        }
        let other = owned.as_ref().unwrap_or(other);
        let mut index: HashMap<Vec<Key>, Vec<usize>> = HashMap::new();
        for r in 0..other.nrows() {
            index.entry(kb.iter().map(|&c| other.cols[c].key(r)).collect()).or_default().push(r);
        }
        let (mut ra, mut rb): (Vec<usize>, Vec<Option<usize>>) = (Vec::new(), Vec::new());
        for r in 0..self.nrows() {
            let key: Vec<Key> = ka.iter().map(|&c| self.cols[c].key(r)).collect();
            match index.get(&key) {
                Some(rows) => {
                    for &b in rows {
                        ra.push(r);
                        rb.push(Some(b));
                    }
                }
                None if left => {
                    ra.push(r);
                    rb.push(None);
                }
                None => {}
            }
        }
        let mut out = self.take_rows(&ra);
        for (c, name) in other.names.iter().enumerate() {
            if kb.contains(&c) {
                continue;
            }
            let col = match &other.cols[c] {
                Column::Num(v) => Column::Num(rb.iter().map(|b| b.map_or(f64::NAN, |b| v[b])).collect()),
                Column::Str(v) => Column::Str(rb.iter().map(|b| b.map_or(String::new(), |b| v[b].clone())).collect()),
                Column::Time(k, v) => Column::Time(*k, rb.iter().map(|b| b.map_or(f64::NAN, |b| v[b])).collect()),
                Column::Complex(re, im) => Column::Complex(
                    rb.iter().map(|b| b.map_or(f64::NAN, |b| re[b])).collect(),
                    rb.iter().map(|b| b.map_or(0.0, |b| im[b])).collect(),
                ),
            };
            let mut n = name.clone();
            if out.names.contains(&n) {
                n = format!("{name}_right");
            }
            // the other table's units, descriptions and zones go with its columns
            match other.unit(name) {
                Some(u) => out.units.insert(n.clone(), u.clone()),
                None => out.units.remove(&n),
            };
            match other.descriptions.get(name) {
                Some(d) => out.descriptions.insert(n.clone(), d.clone()),
                None => out.descriptions.remove(&n),
            };
            match other.zones.get(name) {
                Some(z) => out.zones.insert(n.clone(), z.clone()),
                None => out.zones.remove(&n),
            };
            match other.categories.get(name) {
                Some(c) => out.categories.insert(n.clone(), c.clone()),
                None => out.categories.remove(&n),
            };
            if other.caldurs.contains(name) {
                out.caldurs.insert(n.clone());
            } else {
                out.caldurs.remove(&n);
            }
            out.names.push(n);
            out.cols.push(col);
        }
        Ok(out)
    }

    /// Numeric columns as a matrix (rows × columns).
    pub fn to_matrix(&self) -> Result<crate::Matrix> {
        let mut data = Vec::with_capacity(self.nrows() * self.ncols());
        for (c, n) in self.cols.iter().zip(&self.names) {
            match c {
                Column::Num(v) => data.extend_from_slice(v),
                Column::Str(_) => return Err(text_column(n)),
                Column::Time(k, _) => return Err(Error::msg(format!("column `{n}` holds {}s, not numbers", k.name())).hint("convert it first, e.g. T.t = hours(T.t - T.t(1))")),
                Column::Complex(..) => return Err(Error::msg(format!("column `{n}` holds complex numbers")).hint(format!("take its parts first, e.g. T.{n} = abs(T.{n})"))),
            }
        }
        Ok(crate::Matrix::new(self.nrows(), self.ncols(), data))
    }

    /// The REPL view: a header line and the first rows, aligned.
    pub fn display(&self, name: &str) -> String {
        const MAX: usize = 20;
        let (r, c) = (self.nrows(), self.ncols());
        let mut s = if name.is_empty() { String::new() } else { format!("{name} = {r}×{} {}\n\n", self.width(), self.kind()) };
        if c == 0 {
            return s;
        }
        let shown = if r > MAX { 10 } else { r };
        // a missing string shows as <missing>, an undefined categorical value as <undefined>
        let mut cells: Vec<Vec<String>> = self
            .cols
            .iter()
            .zip(&self.names)
            .map(|(col, name)| {
                let categorical = self.categories.contains_key(name);
                (0..shown)
                    .map(|i| match col.cell(i) {
                        s if crate::strings::is_missing(&s) => "<missing>".to_string(),
                        s if categorical && s.is_empty() => "<undefined>".to_string(),
                        s => s,
                    })
                    .collect()
            })
            .collect();
        let mut heads: Vec<String> = (0..c).map(|i| self.heading(i)).collect();
        // row names: a first column without a heading
        let mut cols: Vec<&Column> = self.cols.iter().collect();
        let names_col = Column::Str(self.row_names.iter().take(shown).cloned().collect());
        if !self.row_names.is_empty() {
            cells.insert(0, self.row_names[..shown].to_vec());
            heads.insert(0, String::new());
            cols.insert(0, &names_col);
        }
        let widths: Vec<usize> = heads.iter().zip(&cells).map(|(n, cs)| cs.iter().map(|x| x.chars().count()).chain([n.chars().count()]).max().unwrap_or(1)).collect();
        let line = |parts: Vec<String>| format!("    {}\n", parts.join("    ").trim_end());
        s.push_str(&line(heads.iter().zip(&widths).map(|(n, w)| format!("{n:^w$}")).collect()));
        s.push_str(&line(widths.iter().map(|w| "─".repeat(*w)).collect()));
        for i in 0..shown {
            s.push_str(&line(
                cols
                    .iter()
                    .zip(&cells)
                    .zip(&widths)
                    .map(|((col, cs), w)| match col {
                        Column::Num(_) | Column::Time(..) | Column::Complex(..) => format!("{:>w$}", cs[i]),
                        Column::Str(_) => format!("{:<w$}", cs[i]),
                    })
                    .collect(),
            ));
        }
        if shown < r {
            let _ = writeln!(s, "    … {} more rows", r - shown);
        }
        s
    }

    /// Per-column statistics, as printed by `summary(T)`.
    pub fn summary(&self, name: &str) -> String {
        let mut s = format!("{}{}×{} {}\n\n", if name.is_empty() { String::new() } else { format!("{name}: ") }, self.nrows(), self.width(), self.kind());
        let w = self.names.iter().map(|n| n.chars().count()).max().unwrap_or(4);
        for (n, c) in self.names.iter().zip(&self.cols) {
            match c {
                Column::Num(v) => {
                    let ok: Vec<f64> = v.iter().copied().filter(|x| !x.is_nan()).collect();
                    let missing = v.len() - ok.len();
                    let min = ok.iter().copied().fold(f64::NAN, f64::min);
                    let max = ok.iter().copied().fold(f64::NAN, f64::max);
                    let _ = write!(
                        s,
                        "  {n:<w$}  numeric  min {}  median {}  max {}  mean {}",
                        fmt_short(min),
                        fmt_short(stats::median(&ok)),
                        fmt_short(max),
                        fmt_short(stats::mean(&ok))
                    );
                    if missing > 0 {
                        let _ = write!(s, "  missing {missing}");
                    }
                    s.push('\n');
                }
                Column::Time(k, v) => {
                    let ok: Vec<f64> = v.iter().copied().filter(|x| !x.is_nan()).collect();
                    let missing = v.len() - ok.len();
                    let min = ok.iter().copied().fold(f64::NAN, f64::min);
                    let max = ok.iter().copied().fold(f64::NAN, f64::max);
                    let tx = crate::time::texts(&crate::time::TimeArray::new(*k, crate::Matrix::row_vec(vec![min, max])));
                    let _ = write!(s, "  {n:<w$}  {:<8} min {}  max {}", k.name(), tx[0], tx[1]);
                    if missing > 0 {
                        let _ = write!(s, "  missing {missing}");
                    }
                    s.push('\n');
                }
                Column::Str(v) => {
                    let mut counts: HashMap<&str, usize> = HashMap::new();
                    for x in v {
                        *counts.entry(x.as_str()).or_default() += 1;
                    }
                    let top = counts.iter().max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0)));
                    let _ = write!(s, "  {n:<w$}  text     {} unique", counts.len());
                    if let Some((t, k)) = top {
                        let _ = write!(s, "  most common \"{t}\" ({k})");
                    }
                    s.push('\n');
                }
                Column::Complex(re, im) => {
                    let mag: Vec<f64> = re.iter().zip(im).map(|(a, b)| a.hypot(*b)).filter(|x| !x.is_nan()).collect();
                    let min = mag.iter().copied().fold(f64::NAN, f64::min);
                    let max = mag.iter().copied().fold(f64::NAN, f64::max);
                    let _ = writeln!(s, "  {n:<w$}  complex  |min| {}  |max| {}", fmt_short(min), fmt_short(max));
                }
            }
        }
        s
    }
}

/// Up to six significant digits without trailing zeros: 2021.5, 633303, 0.00123, 1.5e-7.
pub fn fmt_short(x: f64) -> String {
    if !x.is_finite() {
        return crate::value::fmt_num(x);
    }
    if x == x.trunc() && x.abs() < 1e15 {
        return format!("{}", x as i64);
    }
    let mag = x.abs().log10().floor();
    if !(-4.0..15.0).contains(&mag) {
        let s = format!("{x:.5e}");
        let (m, e) = s.split_once('e').unwrap_or((&s, "0"));
        let m = if m.contains('.') { m.trim_end_matches('0').trim_end_matches('.') } else { m };
        return format!("{m}e{e}");
    }
    let decimals = (5.0 - mag).clamp(0.0, 9.0) as usize;
    let s = format!("{x:.decimals$}");
    if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s }
}

/// What a `groupsummary` method gives for a column of datetimes or durations: the kind of
/// its result (`range` of datetimes is a duration), or an error for a method that means
/// nothing for them (the sum of dates). `None` for a column of numbers.
pub fn summary_kind(kind: Option<crate::time::TimeKind>, method: &str, name: &str) -> Result<Option<crate::time::TimeKind>> {
    use crate::time::TimeKind::{Datetime, Duration};
    match (kind, method) {
        (None, _) => Ok(None),
        (Some(Datetime), "mean" | "min" | "max" | "median") => Ok(Some(Datetime)),
        (Some(Datetime), "range" | "std") => Ok(Some(Duration)),
        (Some(Duration), "var") | (Some(Datetime), _) => Err(Error::msg(format!("groupsummary: \"{method}\" of column `{name}` is not defined: it holds {}s", kind.map_or("", |k| k.name())))
            .hint(if kind == Some(Datetime) { "datetimes take mean, min, max, median, range and std" } else { "durations take every method but var" })),
        (Some(Duration), _) => Ok(Some(Duration)),
    }
}

pub(crate) fn text_column(name: &str) -> Error {
    Error::msg(format!("column `{name}` holds text, not numbers"))
        .hint(format!("filter its rows with T(matches(T, \"{name}\", \"value\"), :), or group by it with groupsummary"))
}

pub(crate) mod stats {
    pub fn mean(v: &[f64]) -> f64 {
        if v.is_empty() { f64::NAN } else { v.iter().sum::<f64>() / v.len() as f64 }
    }
    pub fn median(v: &[f64]) -> f64 {
        let mut s: Vec<f64> = v.iter().copied().filter(|x| !x.is_nan()).collect();
        s.sort_by(f64::total_cmp);
        crate::plot::quantile(&s, 0.5)
    }
    /// Sample variance (n − 1).
    pub fn var(v: &[f64]) -> f64 {
        if v.len() < 2 {
            return if v.len() == 1 { 0.0 } else { f64::NAN };
        }
        let m = mean(v);
        v.iter().map(|x| (x - m).powi(2)).sum::<f64>() / (v.len() - 1) as f64
    }
}

/// The name of the bin starting at `lo`: "[lo, hi)", the last one "[lo, hi]".
fn interval_label(edges: &[f64], lo: f64) -> String {
    let n = crate::strings::short_num;
    match edges.iter().position(|&e| e == lo) {
        Some(k) if k + 2 == edges.len() => format!("[{}, {}]", n(lo), n(edges[k + 1])),
        Some(k) if k + 1 < edges.len() => format!("[{}, {})", n(lo), n(edges[k + 1])),
        _ => n(lo),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn people() -> Table {
        csv::parse("name,city,age,score\nAnn,Paris,31,7.5\nBob,Oslo,25,6\nCyd,Paris,40,9\nDan,Rome,25,\nEve,Oslo,35,8\n", None).unwrap()
    }

    #[test]
    fn sort_group_join() {
        let t = people();
        assert_eq!((t.nrows(), t.ncols()), (5, 4));
        let s = t.sort_by(&[(2, false), (0, true)]);
        assert_eq!(s.cols[0], Column::Str(vec!["Dan".into(), "Bob".into(), "Ann".into(), "Eve".into(), "Cyd".into()]));
        let g = t.group_summary(&[1], &["mean".into(), "max".into()], &[2, 3]).unwrap();
        assert_eq!(g.names, ["city", "GroupCount", "mean_age", "mean_score", "max_age", "max_score"]);
        assert_eq!(g.cols[0], Column::Str(vec!["Oslo".into(), "Paris".into(), "Rome".into()]));
        assert_eq!(g.cols[1], Column::Num(vec![2.0, 2.0, 1.0]));
        assert_eq!(g.cols[2], Column::Num(vec![30.0, 35.5, 25.0]));
        match &g.cols[3] {
            Column::Num(v) => assert!(v[0] == 7.0 && v[1] == 8.25 && v[2].is_nan()),
            c => panic!("{c:?}"),
        }
        let cities = csv::parse("city,country\nParis,FR\nOslo,NO\n", None).unwrap();
        let j = t.join(&cities, &["city".into()], false).unwrap();
        assert_eq!(j.nrows(), 4);
        assert_eq!(j.cols[4], Column::Str(vec!["FR".into(), "NO".into(), "FR".into(), "NO".into()]));
        let l = t.join(&cities, &["city".into()], true).unwrap();
        assert_eq!(l.nrows(), 5);
        assert_eq!(l.cols[4], Column::Str(vec!["FR".into(), "NO".into(), "FR".into(), "".into(), "NO".into()]));
        assert_eq!(t.matches(1, "Oslo", None), [false, true, false, false, true]);
    }

    #[test]
    fn display_and_summary() {
        let t = people();
        let d = t.display("T");
        assert!(d.starts_with("T = 5×4 table"), "{d}");
        assert!(d.contains("Ann") && d.contains("NaN"));
        let s = t.summary("T");
        assert!(s.contains("age") && s.contains("median 31") && s.contains("missing 1"), "{s}");
        assert!(s.contains("3 unique"), "{s}");
        assert_eq!(fmt_short(2021.5), "2021.5");
        assert_eq!(fmt_short(633302.857), "633303");
        assert_eq!(fmt_short(0.000123456), "0.000123456");
        assert_eq!(fmt_short(1.5e-7), "1.5e-7");
        let e = t.col_index("Age").unwrap_err();
        assert!(e.hint.unwrap().contains("did you mean `age`"));
    }
}
