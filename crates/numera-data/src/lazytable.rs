//! Lazy tables: a query over a CSV or Parquet file that is planned first and read only when
//! its result is needed.
//!
//! `L = lazytable("sales.parquet")` reads nothing but the column names. `where`, `select`,
//! `head`, `tail`, `sortrows`, `groupsummary`, `join`/`innerjoin` with a table in memory,
//! and indexing (`L(L.price > 100, ["id" "price"])`, `L(1:10, :)`) add a step to its plan
//! and return a new lazy table; `gather(L)` (or `height(L)`) runs the plan. `explain(L)`
//! shows what will be read.
//!
//! The planner works on the steps before it reads:
//! - **Columns**: only the columns the result and the steps need are read. A row filter such
//!   as `@(T) T.price > 100` is looked into: it uses `price` only. A filter that uses `T` in
//!   another way (`height(T)`, `T(:, 1)`) needs every column. Parquet files then read only
//!   those columns from disk; CSV files cut the other fields out of each line unparsed.
//! - **Row groups** (Parquet): comparisons of a column with a constant in a filter
//!   (`T.price > 100 & T.region == "north"`) are checked against each row group's minimum
//!   and maximum; row groups where they cannot hold are not read.
//! - **Rows**: the file is read a chunk at a time and each chunk goes through the filters at
//!   once, so only kept rows are held. `head` stops reading as soon as it has its rows.
//! - **Groups**: `groupsummary` adds each chunk into running sums, counts, minima and
//!   maxima per group, so only one row per group is held (`median` keeps the values of its
//!   columns). The result is the same table `groupsummary` gives on the whole file.
//! - **Joins** with a table in memory run on each chunk as it is read, like filters.
//! - **Sorting and tails**: `sortrows` followed by `head(…, n)` keeps only the first n rows
//!   in sorted order while reading; `tail(…, n)` keeps only the last n rows, and on a
//!   Parquet file with nothing but column selections before it reads only the last row
//!   groups. A `sortrows` alone keeps every row and sorts them at the end.
//!
//! `groupsummary`, `sortrows` and `tail` need every row before they give any: the steps
//! after the first of them work on what was kept, in memory.

use crate::lazy::Chunks;
use numera_core::data::{Column, Table};
use numera_core::error::{Error, Result};
use numera_core::handles::{object_ref, object_val, Object};
use numera_core::interp::Interpreter;
use numera_core::value::{Function, Value};
use parquet::arrow::arrow_reader::ParquetRecordBatchReaderBuilder;
use parquet::file::statistics::Statistics;
use std::collections::{BTreeSet, HashMap};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// A comparison operator in a pushed-down predicate.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Cmp {
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
}

impl Cmp {
    fn flip(self) -> Cmp {
        match self {
            Cmp::Lt => Cmp::Gt,
            Cmp::Le => Cmp::Ge,
            Cmp::Gt => Cmp::Lt,
            Cmp::Ge => Cmp::Le,
            Cmp::Eq => Cmp::Eq,
        }
    }
    fn text(self) -> &'static str {
        match self {
            Cmp::Lt => "<",
            Cmp::Le => "<=",
            Cmp::Gt => ">",
            Cmp::Ge => ">=",
            Cmp::Eq => "==",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Lit {
    Num(f64),
    Text(String),
}

/// `column op constant`, taken from a row filter, for skipping Parquet row groups.
#[derive(Clone, Debug, PartialEq)]
struct Pred {
    col: String,
    op: Cmp,
    val: Lit,
}

impl Pred {
    fn text(&self) -> String {
        let v = match &self.val {
            Lit::Num(x) => numera_core::value::fmt_num(*x),
            Lit::Text(s) => format!("\"{s}\""),
        };
        format!("{} {} {v}", self.col, self.op.text())
    }
}

#[derive(Clone, Debug)]
enum Step {
    /// Keep the rows where `f` is true. `uses`: the columns `f` reads (None: it may read any).
    Where { f: Rc<Function>, uses: Option<Vec<String>>, preds: Vec<Pred> },
    Select(Vec<String>),
    Head(usize),
    /// `bins`: time bins of the grouping columns (empty: none; see `Table::with_time_bins`).
    Group { by: Vec<String>, bins: Vec<String>, methods: Vec<String>, data: Vec<String> },
    /// `sortrows`: (column, descending) keys.
    Sort(Vec<(String, bool)>),
    Tail(usize),
    /// Join with a table in memory on the key columns; `left` keeps unmatched rows.
    Join { right: Rc<Table>, keys: Vec<String>, left: bool },
    /// `L.Properties.VariableUnits = …`: these columns get these units (None: no unit). The
    /// numbers stay as they are, as with a table's.
    Units(Vec<(String, Option<numera_core::units::Unit>)>),
}

impl Step {
    /// A step that needs every row before it can give any: the plan reads up to it, and
    /// runs it and the steps after it on what was kept.
    fn barrier(&self) -> bool {
        matches!(self, Step::Group { .. } | Step::Sort(_) | Step::Tail(_))
    }
}

/// The columns of a lazy table at some step: names, and which are numbers.
#[derive(Clone, Debug, PartialEq)]
struct Schema {
    names: Vec<String>,
    numeric: Vec<bool>,
    /// Columns of datetimes or durations (summarized by name, not by default).
    times: BTreeSet<String>,
}

impl Schema {
    fn index(&self, name: &str) -> Result<usize> {
        self.names.iter().position(|n| n == name).ok_or_else(|| {
            Error::msg(format!("the lazy table has no column `{name}`")).hint(format!("its columns are: {}", self.names.join(", ")))
        })
    }
}

/// A query over a file, run when its result is needed.
#[derive(Clone, Debug)]
pub struct LazyTable {
    path: PathBuf,
    parquet: bool,
    size: usize,
    file: Schema,
    /// The units of the file's columns (CSV headings, Parquet field metadata).
    file_units: std::collections::BTreeMap<String, numera_core::units::Unit>,
    steps: Vec<Step>,
}

/// Where `writetable(L, file)` sends each finished chunk.
type ChunkSink<'a> = &'a mut dyn FnMut(&Table) -> Result<()>;

/// What the planner decided: what to read, and how much of it.
struct Plan {
    /// Columns to read, in file order; None for all.
    read: Option<Vec<String>>,
    /// Parquet row groups to read (None: all), with the number in the file.
    groups: Option<(Vec<usize>, usize)>,
    /// The predicates the row groups were checked against.
    preds: Vec<Pred>,
    /// Row groups were chosen to hold the last this many rows (a tail).
    last: Option<usize>,
}

/// Where the rows that come through the streamed steps go.
enum Sink {
    /// Kept (or counted).
    All,
    /// Grouped as they come.
    Group(Box<Agg>),
    /// `sortrows` then `head`: only the first n rows in that order are kept.
    Top(Vec<(String, bool)>, usize),
    /// `tail`: only the last n rows are kept.
    Last(usize),
}

fn method_list(s: &str) -> Vec<String> {
    s.split([',', ' ']).map(|m| m.trim().to_lowercase()).filter(|m| !m.is_empty()).collect()
}

const METHODS: &[&str] = &["mean", "sum", "min", "max", "median", "std", "var", "range", "count"];

impl LazyTable {
    pub fn open(path: &Path, size: usize) -> Result<LazyTable> {
        let parquet = crate::lazy::is_parquet(path);
        // the column names and kinds, from the first few rows
        let mut chunks = Chunks::open(path, 64, None, None)?;
        let mut file_units = Default::default();
        let file = match chunks.next_chunk()? {
            Some(t) => {
                file_units = t.units.clone();
                let times = t.names.iter().zip(&t.cols).filter(|(_, c)| matches!(c, Column::Time(..))).map(|(n, _)| n.clone()).collect();
                Schema { numeric: t.cols.iter().map(|c| matches!(c, Column::Num(_))).collect(), names: t.names, times }
            }
            None if parquet => {
                let b = ParquetRecordBatchReaderBuilder::try_new(File::open(path).map_err(|e| Error::msg(format!("cannot open \"{}\": {e}", path.display())))?)
                    .map_err(|e| crate::io_err("not a readable Parquet file", e))?;
                let names: Vec<String> = b.schema().fields().iter().map(|f| f.name().clone()).collect();
                Schema { numeric: vec![true; names.len()], names, times: BTreeSet::new() }
            }
            None => Schema { names: vec![], numeric: vec![], times: BTreeSet::new() },
        };
        Ok(LazyTable { path: path.to_path_buf(), parquet, size, file, file_units, steps: vec![] })
    }

    fn with(&self, s: Step) -> LazyTable {
        let mut l = self.clone();
        l.steps.push(s);
        l
    }

    /// The columns after the first `n` steps.
    fn schema_at(&self, n: usize) -> Schema {
        let mut s = self.file.clone();
        for step in &self.steps[..n] {
            s = match step {
                Step::Where { .. } | Step::Head(_) | Step::Tail(_) | Step::Sort(_) | Step::Units(_) => s,
                Step::Join { right, keys, .. } => {
                    let mut s = s;
                    for (c, name) in right.names.iter().enumerate() {
                        if keys.contains(name) {
                            continue;
                        }
                        let n = if s.names.contains(name) { format!("{name}_right") } else { name.clone() };
                        if matches!(right.cols[c], Column::Time(..)) {
                            s.times.insert(n.clone());
                        }
                        s.names.push(n);
                        s.numeric.push(matches!(right.cols[c], Column::Num(_)));
                    }
                    s
                }
                Step::Select(cols) => {
                    let idx: Vec<usize> = cols.iter().filter_map(|c| s.index(c).ok()).collect();
                    Schema { names: idx.iter().map(|&i| s.names[i].clone()).collect(), numeric: idx.iter().map(|&i| s.numeric[i]).collect(), times: s.times.clone() }
                }
                Step::Group { by, bins, methods, data } => {
                    let mut names = binned_names(by, bins);
                    // a column binned by edges holds the bins' names, "[0, 10)"
                    let edges = |k: usize| bins.get(if bins.len() == 1 { 0 } else { k }).is_some_and(|u| u.trim().starts_with("edges:"));
                    let mut numeric: Vec<bool> = by.iter().enumerate().map(|(k, b)| !edges(k) && s.index(b).map(|i| s.numeric[i]).unwrap_or(true)).collect();
                    names.push("GroupCount".into());
                    numeric.push(true);
                    for m in methods.iter().filter(|m| *m != "count") {
                        for d in data {
                            names.push(format!("{m}_{d}"));
                            numeric.push(true);
                        }
                    }
                    Schema { names, numeric, times: s.times.clone() }
                }
            };
        }
        s
    }

    fn schema(&self) -> Schema {
        self.schema_at(self.steps.len())
    }

    /// The steps before this index run on each chunk as it is read: those before the first
    /// step that needs every row (or all of them).
    fn split(&self) -> usize {
        self.steps.iter().position(Step::barrier).unwrap_or(self.steps.len())
    }

    /// How the rows that come through the streamed steps are kept, and how many steps after
    /// them that takes care of.
    fn sink(&self) -> (Sink, usize) {
        let g = self.split();
        match (self.steps.get(g), self.steps.get(g + 1)) {
            (None, _) => (Sink::All, 0),
            (Some(Step::Group { by, bins, methods, data }), _) => (Sink::Group(Box::new(Agg::new(by, bins, methods, data))), 1),
            (Some(Step::Sort(keys)), Some(Step::Head(n))) => (Sink::Top(keys.clone(), *n), 2),
            (Some(Step::Sort(_)), _) => (Sink::All, 0),
            (Some(Step::Tail(n)), _) => (Sink::Last(*n), 1),
            (Some(_), _) => (Sink::All, 0),
        }
    }

    /// The units of the result's columns: the file's, through the steps (a join adds the
    /// other table's, a group summary gives its own), without reading.
    fn units(&self) -> std::collections::BTreeMap<String, numera_core::units::Unit> {
        let mut out = self.file_units.clone();
        for (k, step) in self.steps.iter().enumerate() {
            match step {
                Step::Join { right, keys, .. } => {
                    let before = self.schema_at(k).names;
                    for (n, u) in &right.units {
                        if keys.contains(n) {
                            continue;
                        }
                        let name = if before.contains(n) { format!("{n}_right") } else { n.clone() };
                        out.insert(name, u.clone());
                    }
                }
                Step::Group { by, methods, data, .. } => out = numera_core::data::summary_units(&out, by, methods, data),
                Step::Units(u) => {
                    for (c, u) in u {
                        match u {
                            Some(u) => out.insert(c.clone(), u.clone()),
                            None => out.remove(c),
                        };
                    }
                }
                _ => {}
            }
        }
        let names = self.schema().names;
        out.retain(|k, _| names.contains(k));
        out
    }

    /// `L.Properties.VariableUnits = u`: a units step, one unit per column ("" for none).
    fn with_units(&self, v: &Value) -> Result<LazyTable> {
        let s = self.schema();
        let texts: Vec<String> = match v {
            Value::Strs(a) => a.data.clone(),
            Value::Str(x) | Value::Char(x) => vec![x.clone()],
            Value::Cell(c) => c.data.iter().map(|x| x.as_str().map(str::to_string)).collect::<Result<_>>()?,
            v => return Err(Error::msg(format!("VariableUnits must be text, got a {}", v.type_name()))),
        };
        if texts.len() != s.names.len() {
            return Err(Error::msg(format!("VariableUnits needs one text per column ({}), got {}", s.names.len(), texts.len())).hint("give \"\" for a column without one"));
        }
        let now = self.units();
        let mut change = Vec::new();
        for ((name, numeric), text) in s.names.iter().zip(&s.numeric).zip(&texts) {
            let u = match text.trim() {
                "" => None,
                t => Some(numera_core::units::Unit::parse(t).map_err(|e| Error::msg(format!("column `{name}`: {e}")))?).filter(|u| !u.is_none()),
            };
            if u.is_some() && !numeric {
                return Err(Error::msg(format!("column `{name}` holds text, which cannot have a unit")));
            }
            if u.as_ref() != now.get(name) {
                change.push((name.clone(), u));
            }
        }
        Ok(if change.is_empty() { self.clone() } else { self.with(Step::Units(change)) })
    }

    /// `L.Properties = p` (as `L.Properties.VariableUnits(2) = "m/s"` sets it): only the
    /// units can change on a lazy table.
    fn with_properties(&self, v: &Value) -> Result<LazyTable> {
        let Value::Struct(new) = v else { return Err(Error::msg(format!("L.Properties must be a struct, got a {}", v.type_name()))) };
        let Value::Struct(old) = self.properties() else { unreachable!("a struct") };
        for f in &new.fields {
            if f != "VariableUnits" && new.get(0, f) != old.get(0, f) {
                return Err(Error::msg(format!("a lazy table's {f} cannot be set; only its VariableUnits"))
                    .hint("T = gather(L) reads it into a table, whose properties can all be set"));
            }
        }
        match new.get(0, "VariableUnits") {
            Some(u) => self.with_units(u),
            None => Ok(self.clone()),
        }
    }

    /// `L.Properties`: as a table's, from the plan (descriptions and row names are empty).
    fn properties(&self) -> Value {
        let s = self.schema();
        let cols = s.numeric.iter().map(|&n| if n { Column::Num(vec![]) } else { Column::Str(vec![]) }).collect();
        let t = Table { names: s.names, cols, units: self.units(), ..Default::default() };
        numera_core::data::reshape::properties(&t)
    }

    fn plan(&self) -> Result<Plan> {
        // columns: walk back from the result
        let mut need: Option<BTreeSet<String>> = Some(self.schema().names.into_iter().collect());
        for (k, step) in self.steps.iter().enumerate().rev() {
            let before = self.schema_at(k);
            need = match step {
                Step::Head(_) | Step::Select(_) | Step::Tail(_) | Step::Units(_) => need,
                Step::Sort(keys) => need.map(|mut n| {
                    n.extend(keys.iter().map(|k| k.0.clone()));
                    n
                }),
                // the joined table's columns come from memory; the keys come from the file
                Step::Join { keys, .. } => need.map(|n| n.into_iter().filter(|c| before.names.contains(c)).chain(keys.iter().cloned()).collect()),
                Step::Where { uses: Some(u), .. } => need.map(|mut n| {
                    n.extend(u.iter().cloned());
                    n
                }),
                Step::Where { uses: None, .. } => Some(before.names.iter().cloned().collect()),
                Step::Group { by, data, .. } => Some(by.iter().chain(data).cloned().collect()),
            };
        }
        let need = need.unwrap_or_default();
        let read = if need.len() < self.file.names.len() { Some(self.file.names.iter().filter(|n| need.contains(*n)).cloned().collect()) } else { None };
        // row groups: the predicates of filters that come before any step that counts rows
        // (head, tail, groupsummary), on columns that still hold the file's values
        let mut preds = Vec::new();
        let mut file_cols: Vec<String> = self.file.names.clone();
        for (k, step) in self.steps.iter().enumerate() {
            match step {
                Step::Where { preds: p, .. } => preds.extend(p.iter().filter(|p| file_cols.contains(&p.col)).cloned()),
                Step::Select(_) | Step::Sort(_) => {}
                Step::Join { .. } => {
                    let before = self.schema_at(k).names;
                    file_cols.retain(|c| before.contains(c));
                }
                // after a change of units a filter's numbers mean something else
                Step::Head(_) | Step::Tail(_) | Step::Group { .. } | Step::Units(_) => break,
            }
        }
        let mut last = None;
        let groups = if !self.parquet {
            None
        } else if !preds.is_empty() {
            Some(self.row_groups(&preds)?)
        } else if let Some(n) = self.tail_rows() {
            // a tail of the file itself: only the last row groups that hold its rows
            let (rows, total) = self.group_rows()?;
            let mut keep = Vec::new();
            let mut have = 0;
            for g in (0..rows.len()).rev() {
                if have >= n {
                    break;
                }
                have += rows[g];
                keep.push(g);
            }
            keep.reverse();
            last = Some(n);
            Some((keep, total))
        } else {
            None
        };
        Ok(Plan { read, groups, preds, last })
    }

    /// n when the plan is a `tail(n)` of the file's rows: only selections come before it.
    fn tail_rows(&self) -> Option<usize> {
        let g = self.split();
        match self.steps.get(g) {
            Some(Step::Tail(n)) if self.steps[..g].iter().all(|s| matches!(s, Step::Select(_))) => Some(*n),
            _ => None,
        }
    }

    /// The rows in each Parquet row group, and the number of groups.
    fn group_rows(&self) -> Result<(Vec<usize>, usize)> {
        let file = File::open(&self.path).map_err(|e| Error::msg(format!("cannot open \"{}\": {e}", self.path.display())))?;
        let b = ParquetRecordBatchReaderBuilder::try_new(file).map_err(|e| crate::io_err("not a readable Parquet file", e))?;
        let rows: Vec<usize> = b.metadata().row_groups().iter().map(|g| g.num_rows().max(0) as usize).collect();
        let n = rows.len();
        Ok((rows, n))
    }

    /// The row groups where every predicate may hold, by their statistics.
    fn row_groups(&self, preds: &[Pred]) -> Result<(Vec<usize>, usize)> {
        use arrow::datatypes::DataType as D;
        let file = File::open(&self.path).map_err(|e| Error::msg(format!("cannot open \"{}\": {e}", self.path.display())))?;
        let b = ParquetRecordBatchReaderBuilder::try_new(file).map_err(|e| crate::io_err("not a readable Parquet file", e))?;
        let schema = b.schema().clone();
        let meta = b.metadata().clone();
        let leaves = b.parquet_schema();
        let mut keep = Vec::new();
        for (g, rg) in meta.row_groups().iter().enumerate() {
            let may_hold = preds.iter().all(|p| {
                // only plain numbers and text: other types store values whose order differs
                let Some(field) = schema.fields().iter().find(|f| f.name() == &p.col) else { return true };
                let num_ok = matches!(field.data_type(), D::Float32 | D::Float64 | D::Int8 | D::Int16 | D::Int32 | D::Int64 | D::UInt8 | D::UInt16);
                let text_ok = matches!(field.data_type(), D::Utf8 | D::LargeUtf8);
                let Some(leaf) = leaves.columns().iter().position(|c| c.path().parts().len() == 1 && c.name() == p.col) else { return true };
                let Some(stats) = rg.column(leaf).statistics() else { return true };
                match (&p.val, stats) {
                    (Lit::Num(c), s) if num_ok => {
                        let range = match s {
                            Statistics::Double(v) => v.min_opt().zip(v.max_opt()).map(|(a, b)| (*a, *b)),
                            Statistics::Float(v) => v.min_opt().zip(v.max_opt()).map(|(a, b)| (*a as f64, *b as f64)),
                            Statistics::Int32(v) => v.min_opt().zip(v.max_opt()).map(|(a, b)| (*a as f64, *b as f64)),
                            Statistics::Int64(v) => v.min_opt().zip(v.max_opt()).map(|(a, b)| (*a as f64, *b as f64)),
                            _ => None,
                        };
                        match range {
                            Some((lo, hi)) if !lo.is_nan() && !hi.is_nan() => match p.op {
                                Cmp::Gt => hi > *c,
                                Cmp::Ge => hi >= *c,
                                Cmp::Lt => lo < *c,
                                Cmp::Le => lo <= *c,
                                Cmp::Eq => lo <= *c && *c <= hi,
                            },
                            _ => true,
                        }
                    }
                    (Lit::Text(t), Statistics::ByteArray(v)) if text_ok && p.op == Cmp::Eq => match v.min_opt().zip(v.max_opt()) {
                        Some((lo, hi)) => lo.data() <= t.as_bytes() && t.as_bytes() <= hi.data(),
                        None => true,
                    },
                    _ => true,
                }
            });
            if may_hold {
                keep.push(g);
            }
        }
        Ok((keep, meta.num_row_groups()))
    }

    /// Run the plan: the result table, or only its number of rows.
    fn run(&self, it: &mut Interpreter, count_only: bool) -> Result<(Option<Table>, usize)> {
        self.run_each(it, count_only, None)
    }

    /// Run the plan; with `each`, rows that need no later step go to it a chunk at a time
    /// instead of being kept (`writetable(L, file)`), and the result is None.
    fn run_each(&self, it: &mut Interpreter, count_only: bool, mut each: Option<ChunkSink>) -> Result<(Option<Table>, usize)> {
        let plan = self.plan()?;
        let g = self.split();
        let (stream, rest) = self.steps.split_at(g);
        let (mut sink, used) = self.sink();
        let count_only = count_only && rest.is_empty();
        // chunks can go straight out when nothing after the streamed steps needs them all
        let streaming = each.is_some() && rest.is_empty() && matches!(sink, Sink::All);
        let select = if self.parquet { None } else { plan.read.clone() };
        let mut chunks = crate::lazy::Chunks::open_groups(&self.path, self.size, plan.read.as_deref(), select, plan.groups.map(|(k, _)| k))?;
        let mut seen = vec![0usize; stream.len()];
        let mut out: Option<Table> = None;
        let mut count = 0;
        while let Some(mut t) = chunks.next_chunk()? {
            numera_core::interrupt::check()?;
            let mut full = false;
            for (k, step) in stream.iter().enumerate() {
                t = match step {
                    Step::Head(n) => {
                        let t = t.head(n - seen[k]);
                        seen[k] += t.nrows();
                        full |= seen[k] >= *n;
                        t
                    }
                    step => apply(it, step, t)?,
                };
            }
            match &mut sink {
                Sink::Group(a) => a.add(&t)?,
                Sink::All if count_only => count += t.nrows(),
                Sink::All if streaming => {
                    count += t.nrows();
                    if t.nrows() > 0 || count == 0 {
                        (each.as_mut().expect("streaming"))(&t)?;
                    }
                }
                sink => {
                    match &mut out {
                        None => out = Some(t),
                        Some(o) => crate::lazy::append(o, t)?,
                    }
                    // keep only what the sink needs
                    match sink {
                        Sink::Top(keys, n) => {
                            let o = out.take().expect("just set");
                            out = Some(sort_rows(&o, keys)?.head(*n));
                        }
                        Sink::Last(n) => {
                            let o = out.take().expect("just set");
                            out = Some(o.tail(*n));
                        }
                        _ => {}
                    }
                }
            }
            // a full head lets nothing more through: stop reading
            if full {
                break;
            }
        }
        if count_only || streaming {
            return Ok((None, count));
        }
        let mut t = match sink {
            Sink::Group(a) => a.finish()?,
            _ => out.unwrap_or_else(|| {
                let s = self.schema_at(g);
                Table { names: s.names.clone(), cols: s.names.iter().map(|_| Column::Num(vec![])).collect(), ..Default::default() }
            }),
        };
        // the steps after the first that needs every row: on what was kept, in memory
        for step in &rest[used..] {
            t = apply(it, step, t)?;
        }
        // an empty result still carries the units of joined columns
        if t.nrows() == 0 {
            t.units = self.units();
        }
        let n = t.nrows();
        // a plan that needed every row: what was kept goes out at once
        if let Some(f) = each {
            f(&t)?;
            return Ok((None, n));
        }
        Ok((Some(t), n))
    }

    fn height(&self, it: &mut Interpreter) -> Result<usize> {
        // without filters or groups a Parquet file knows its height
        if self.parquet && self.steps.iter().all(|s| matches!(s, Step::Select(_) | Step::Head(_) | Step::Tail(_))) {
            let file = File::open(&self.path).map_err(|e| Error::msg(format!("cannot open \"{}\": {e}", self.path.display())))?;
            let b = ParquetRecordBatchReaderBuilder::try_new(file).map_err(|e| crate::io_err("not a readable Parquet file", e))?;
            let rows: i64 = b.metadata().row_groups().iter().map(|g| g.num_rows()).sum();
            let heads = self.steps.iter().filter_map(|s| if let Step::Head(n) | Step::Tail(n) = s { Some(*n) } else { None });
            return Ok(heads.fold(rows.max(0) as usize, usize::min));
        }
        Ok(self.run(it, true)?.1)
    }

    fn step_text(s: &Step) -> String {
        match s {
            Step::Where { f, .. } => format!("where {}", func_text(f)),
            Step::Select(c) => format!("select {}", c.join(", ")),
            Step::Head(n) => format!("head {n}"),
            Step::Tail(n) => format!("tail {n}"),
            Step::Units(u) => {
                let u: Vec<String> = u.iter().map(|(c, u)| format!("{c} ({})", u.as_ref().map_or("none".into(), |u| u.text()))).collect();
                format!("units {}", u.join(", "))
            }
            Step::Sort(keys) => {
                let k: Vec<String> = keys.iter().map(|(c, d)| if *d { format!("{c} (descending)") } else { c.clone() }).collect();
                format!("sortrows by {}", k.join(", "))
            }
            Step::Join { right, keys, left } => {
                format!("{} with a {}×{} table on {}", if *left { "join" } else { "innerjoin" }, right.nrows(), right.ncols(), keys.join(", "))
            }
            Step::Group { by, bins, methods, data } => {
                let m: Vec<&str> = methods.iter().map(String::as_str).filter(|m| *m != "count").collect();
                let by = binned_names(by, bins).join(", ");
                if m.is_empty() || data.is_empty() {
                    format!("groupsummary by {by}: counts")
                } else {
                    format!("groupsummary by {by}: {} of {}", m.join(", "), data.join(", "))
                }
            }
        }
    }

    fn file_name(&self) -> String {
        self.path.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_else(|| self.path.display().to_string())
    }

    /// What `explain` prints.
    pub fn explain(&self) -> Result<String> {
        let plan = self.plan()?;
        let mut s = format!("lazy table over {} ({})\n", self.file_name(), if self.parquet { "Parquet" } else { "CSV" });
        if self.steps.is_empty() {
            s.push_str("  no steps: gather reads the whole file\n");
        }
        for (k, step) in self.steps.iter().enumerate() {
            s.push_str(&format!("  {}. {}\n", k + 1, Self::step_text(step)));
        }
        s.push_str("plan:\n");
        match &plan.read {
            Some(r) if self.parquet => s.push_str(&format!("  read columns {} ({} of {})\n", r.join(", "), r.len(), self.file.names.len())),
            // a CSV file is read line by line in any case; the other fields are cut out unparsed
            Some(r) => s.push_str(&format!("  parse columns {} ({} of {}; the other fields of each line are skipped)\n", r.join(", "), r.len(), self.file.names.len())),
            None => s.push_str(&format!("  read all {} columns\n", self.file.names.len())),
        }
        if let Some((keep, total)) = &plan.groups {
            match plan.last {
                Some(n) => s.push_str(&format!("  read the last {} of {} row groups (they hold the last {n} rows)\n", keep.len(), total)),
                None => {
                    let p: Vec<String> = plan.preds.iter().map(Pred::text).collect();
                    s.push_str(&format!("  read {} of {} row groups (the others cannot hold {})\n", keep.len(), total, p.join(" and ")));
                }
            }
        }
        let g = self.split();
        s.push_str(&format!("  a chunk of {} rows at a time", self.size));
        let stream = &self.steps[..g];
        let mut doing = Vec::new();
        if stream.iter().any(|s| matches!(s, Step::Where { .. })) {
            doing.push("filtered");
        }
        if stream.iter().any(|s| matches!(s, Step::Join { .. })) {
            doing.push("joined");
        }
        if !doing.is_empty() {
            s.push_str(&format!(", {} as it is read", doing.join(" and ")));
        }
        s.push('\n');
        if let Some(n) = stream.iter().find_map(|s| if let Step::Head(n) = s { Some(*n) } else { None }) {
            s.push_str(&format!("  stop reading after {n} rows\n"));
        }
        let (sink, used) = self.sink();
        match sink {
            Sink::Group(_) => s.push_str("  group while reading: only one row per group is kept\n"),
            Sink::Top(_, n) => s.push_str(&format!("  sort while reading: only the first {n} rows in sorted order are kept\n")),
            Sink::Last(n) => s.push_str(&format!("  only the last {n} rows are kept while reading\n")),
            Sink::All if g < self.steps.len() => s.push_str("  every row that comes through is kept\n"),
            Sink::All => {}
        }
        let from = g + used;
        if from < self.steps.len() {
            let what = if from + 1 == self.steps.len() { format!("step {}", from + 1) } else { format!("steps {} to {}", from + 1, self.steps.len()) };
            s.push_str(&format!("  then {what} on what was kept, in memory\n"));
        }
        Ok(s)
    }
}

impl Object for LazyTable {
    fn class(&self) -> &'static str {
        "lazytable"
    }
    fn display(&self, name: &str) -> String {
        let s = self.schema();
        let mut out = format!("{name} =\n  lazy table over {} with {} columns: {}\n", self.file_name(), s.names.len(), s.names.join(", "));
        for (k, step) in self.steps.iter().enumerate() {
            out.push_str(&format!("    {}. {}\n", k + 1, Self::step_text(step)));
        }
        out.push_str("  Nothing is read yet: gather(L) runs it, explain(L) shows the plan.\n");
        out
    }
    fn describe(&self) -> String {
        format!("lazy table over {} ({} steps)", self.file_name(), self.steps.len())
    }
    fn property(&self, name: &str) -> Option<Value> {
        match name {
            "VariableNames" => {
                let s = self.schema();
                Some(numera_core::strings::value(1, s.names.len(), s.names))
            }
            "Source" => Some(Value::Str(self.path.display().to_string())),
            "Properties" => Some(self.properties()),
            "VariableUnits" => {
                let (s, u) = (self.schema(), self.units());
                let texts: Vec<String> = s.names.iter().map(|n| u.get(n).map(|u| u.text()).unwrap_or_default()).collect();
                Some(numera_core::strings::value(1, texts.len(), texts))
            }
            _ => None,
        }
    }
    fn index(&self, _: &mut Interpreter, args: Vec<Value>) -> Option<Result<Value>> {
        Some(self.index_steps(args).map(object_val))
    }
    fn replaced(&self, name: &str, v: &Value) -> Option<Result<Rc<dyn Object>>> {
        match name {
            "VariableUnits" => Some(self.with_units(v).map(|l| Rc::new(l) as Rc<dyn Object>)),
            "Properties" => Some(self.with_properties(v).map(|l| Rc::new(l) as Rc<dyn Object>)),
            _ => None,
        }
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

impl LazyTable {
    /// `L(rows, cols)` as steps: rows `L.x > 1` (a filter), `1:n` (a head) or `:`; columns by
    /// name, by number or `:`.
    fn index_steps(&self, args: Vec<Value>) -> Result<LazyTable> {
        let hint = "e.g. L(L.price > 100, :), L(1:10, :) or L(:, [\"price\" \"region\"])";
        let [rows, cols] = <[Value; 2]>::try_from(args).map_err(|_| Error::msg("index a lazy table with rows and columns: L(rows, cols)").hint(hint))?;
        let colon = |v: &Value| matches!(v, Value::Str(s) | Value::Char(s) if s == ":");
        let mut l = self.clone();
        match &rows {
            v if colon(v) => {}
            Value::Func(f) => l = l.where_step(f.clone())?,
            Value::Num(m) if m.data.iter().enumerate().all(|(k, &x)| x == (k + 1) as f64) => l.steps.push(Step::Head(m.numel())),
            Value::Bool(_) => {
                return Err(Error::msg("a lazy table has no rows to mask yet").hint("write the condition with the lazy table itself, as in L(L.price > 100, :), and it becomes a step"))
            }
            _ => return Err(Error::msg("the rows of a lazy table are a condition on it, 1:n, or :").hint(hint)),
        }
        if !colon(&cols) {
            let s = l.schema();
            let names = match &cols {
                Value::Num(m) => m
                    .data
                    .iter()
                    .map(|&x| match s.names.get((x as usize).wrapping_sub(1)) {
                        Some(n) if x.fract() == 0.0 => Ok(n.clone()),
                        _ => Err(Error::msg(format!("there is no column {} (the lazy table has {})", numera_core::value::fmt_num(x), s.names.len()))),
                    })
                    .collect::<Result<Vec<_>>>()?,
                Value::Bool(m) if m.numel() == s.names.len() => (0..m.numel()).filter(|&k| m.data[k] != 0.0).map(|k| s.names[k].clone()).collect(),
                v => names_of(v)?,
            };
            for c in &names {
                s.index(c)?;
            }
            l.steps.push(Step::Select(names));
        }
        Ok(l)
    }

    fn where_step(&self, f: Rc<Function>) -> Result<LazyTable> {
        let (uses, preds) = analyse(&f);
        if let Some(u) = &uses {
            let s = self.schema();
            for c in u {
                s.index(c)?;
            }
        }
        Ok(self.with(Step::Where { f, uses, preds }))
    }
}

fn func_text(f: &Function) -> String {
    match f {
        Function::Named(n) => format!("@{n}"),
        Function::Anon { params, body, .. } => format!("@({}) {}", params.join(", "), numera_core::unparse::expr(body)),
    }
}

/// The columns a row filter reads (None when it may read any), and the comparisons of a
/// column with a constant that all must hold.
fn analyse(f: &Function) -> (Option<Vec<String>>, Vec<Pred>) {
    use numera_core::ast::Expr;
    let Function::Anon { params, body, captured, .. } = f else { return (None, vec![]) };
    let [p] = params.as_slice() else { return (None, vec![]) };

    fn is_param(e: &Expr, p: &str) -> bool {
        matches!(e.strip(), Expr::Ident(n) if n == p)
    }
    fn walk(e: &Expr, p: &str, out: &mut BTreeSet<String>, ok: &mut bool) {
        let all = |es: &[Expr], out: &mut BTreeSet<String>, ok: &mut bool| es.iter().for_each(|e| walk(e, p, out, ok));
        match e {
            Expr::Ident(n) if n == p => *ok = false,
            Expr::Field(inner, name) if is_param(inner, p) => {
                out.insert(name.clone());
            }
            Expr::Field(inner, _) | Expr::Unary(_, inner) | Expr::Transpose(inner) | Expr::DotTranspose(inner) | Expr::At(_, inner) => walk(inner, p, out, ok),
            Expr::DynField(a, b) | Expr::Binary(_, a, b) => {
                walk(a, p, out, ok);
                walk(b, p, out, ok);
            }
            Expr::Range(a, b, c) => {
                walk(a, p, out, ok);
                if let Some(b) = b {
                    walk(b, p, out, ok);
                }
                walk(c, p, out, ok);
            }
            Expr::Call(f, args) | Expr::CellIndex(f, args) => {
                walk(f, p, out, ok);
                all(args, out, ok);
            }
            Expr::Matrix(rows) | Expr::Cell(rows) => rows.iter().for_each(|r| all(r, out, ok)),
            // a nested function that does not rebind the parameter may still read it
            Expr::AnonFn(ps, b) if !ps.iter().any(|q| q == p) => walk(b, p, out, ok),
            _ => {}
        }
    }
    let mut cols = BTreeSet::new();
    let mut ok = true;
    walk(body, p, &mut cols, &mut ok);

    let lit = |e: &Expr| -> Option<Lit> {
        match e.strip() {
            Expr::Num(x) => Some(Lit::Num(*x)),
            Expr::Unary(numera_core::ast::UnOp::Neg, a) => match a.strip() {
                Expr::Num(x) => Some(Lit::Num(-x)),
                _ => None,
            },
            Expr::Str(s) | Expr::DStr(s) => Some(Lit::Text(s.clone())),
            Expr::Ident(n) if n != p => match captured.get(n)? {
                Value::Num(m) if m.is_scalar() => Some(Lit::Num(m.data[0])),
                Value::Str(s) | Value::Char(s) => Some(Lit::Text(s.clone())),
                _ => None,
            },
            _ => None,
        }
    };
    let col = |e: &Expr| -> Option<String> {
        match e.strip() {
            Expr::Field(inner, name) if is_param(inner, p) => Some(name.clone()),
            _ => None,
        }
    };
    fn conj<'a>(e: &'a Expr, out: &mut Vec<&'a Expr>) {
        use numera_core::ast::BinOp;
        match e.strip() {
            Expr::Binary(BinOp::And | BinOp::AndAnd, a, b) => {
                conj(a, out);
                conj(b, out);
            }
            e => out.push(e),
        }
    }
    let mut terms = Vec::new();
    conj(body, &mut terms);
    let mut preds = Vec::new();
    for t in terms {
        use numera_core::ast::BinOp;
        let Expr::Binary(op, a, b) = t else { continue };
        let op = match op {
            BinOp::Lt => Cmp::Lt,
            BinOp::Le => Cmp::Le,
            BinOp::Gt => Cmp::Gt,
            BinOp::Ge => Cmp::Ge,
            BinOp::Eq => Cmp::Eq,
            _ => continue,
        };
        if let (Some(c), Some(v)) = (col(a), lit(b)) {
            preds.push(Pred { col: c, op, val: v });
        } else if let (Some(v), Some(c)) = (lit(a), col(b)) {
            preds.push(Pred { col: c, op: op.flip(), val: v });
        }
    }
    (ok.then(|| cols.into_iter().collect()), preds)
}

/// The rows of `t` where `f` is true.
fn filter(it: &mut Interpreter, f: &Function, t: Table) -> Result<Table> {
    let mask = it.call_function(f, vec![Value::Table(Rc::new(t.clone()))], 1)?.into_iter().next().ok_or_else(|| Error::msg("the row filter returned nothing"))?;
    let m = mask.to_matrix().map_err(|_| Error::msg("the row filter must return true or false for each row"))?;
    if m.numel() != t.nrows() {
        return Err(Error::msg(format!("the row filter returned {} values for {} rows", m.numel(), t.nrows())).hint("e.g. @(T) T.price > 100 & T.year == 2024"));
    }
    let idx: Vec<usize> = m.data.iter().enumerate().filter(|(_, v)| **v != 0.0 && !v.is_nan()).map(|(k, _)| k).collect();
    Ok(t.take_rows(&idx))
}

/// One step on a table in memory.
fn apply(it: &mut Interpreter, step: &Step, t: Table) -> Result<Table> {
    Ok(match step {
        Step::Where { f, .. } => filter(it, f, t)?,
        Step::Select(cols) => select_cols(&t, cols)?,
        Step::Head(n) => t.head(*n),
        Step::Tail(n) => t.tail(*n),
        Step::Sort(keys) => sort_rows(&t, keys)?,
        Step::Join { right, keys, left } => t.join(right, keys, *left)?,
        Step::Units(u) => {
            let mut t = t;
            for (c, u) in u {
                match u {
                    Some(u) => t.units.insert(c.clone(), u.clone()),
                    None => t.units.remove(c),
                };
            }
            t
        }
        Step::Group { by, bins, methods, data } => {
            let given = by;
            let (t, by) = t.with_time_bins(by, bins)?;
            let b: Vec<usize> = by.iter().map(|c| t.col_index(c)).collect::<Result<_>>()?;
            let d: Vec<usize> = data.iter().map(|c| t.col_index(c)).collect::<Result<_>>()?;
            t.group_summary(&b, methods, &d)?.label_edge_bins(given, bins)
        }
    })
}

fn sort_rows(t: &Table, keys: &[(String, bool)]) -> Result<Table> {
    let k = keys.iter().map(|(c, d)| Ok((t.col_index(c)?, *d))).collect::<Result<Vec<_>>>()?;
    Ok(t.sort_by(&k))
}

fn select_cols(t: &Table, cols: &[String]) -> Result<Table> {
    let idx = cols.iter().map(|c| t.col_index(c)).collect::<Result<Vec<_>>>()?;
    Ok(t.select_cols(&idx))
}

/// A group key cell: numbers by their bits (all NaNs one key, -0 as 0), text as itself.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum KeyPart {
    Num(u64),
    Text(String),
}

fn norm(x: f64) -> u64 {
    if x.is_nan() {
        u64::MAX
    } else if x == 0.0 {
        0
    } else {
        x.to_bits()
    }
}

fn key_part(c: &Column, r: usize) -> KeyPart {
    match c {
        Column::Num(v) | Column::Time(_, v) => KeyPart::Num(norm(v[r])),
        Column::Str(v) => KeyPart::Text(v[r].clone()),
        Column::Complex(re, im) => KeyPart::Text(format!("{:x},{:x}", norm(re[r]), norm(im[r]))),
    }
}

/// Running statistics of one data column in one group (NaNs left out).
#[derive(Clone, Default)]
struct Acc {
    n: usize,
    sum: f64,
    mean: f64,
    m2: f64,
    min: f64,
    max: f64,
    vals: Vec<f64>,
}

impl Acc {
    fn new() -> Acc {
        Acc { min: f64::NAN, max: f64::NAN, ..Default::default() }
    }
    fn push(&mut self, x: f64, keep: bool) {
        self.n += 1;
        self.sum += x;
        let d = x - self.mean;
        self.mean += d / self.n as f64;
        self.m2 += d * (x - self.mean);
        self.min = self.min.min(x);
        self.max = self.max.max(x);
        if keep {
            self.vals.push(x);
        }
    }
    fn var(&self) -> f64 {
        match self.n {
            0 => f64::NAN,
            1 => 0.0,
            n => self.m2 / (n - 1) as f64,
        }
    }
    fn result(&self, m: &str) -> f64 {
        match m {
            "mean" => {
                if self.n == 0 {
                    f64::NAN
                } else {
                    self.sum / self.n as f64
                }
            }
            "sum" => self.sum,
            "min" => self.min,
            "max" => self.max,
            "range" => self.max - self.min,
            "var" => self.var(),
            "std" => self.var().sqrt(),
            _ => {
                // median
                let mut s = self.vals.clone();
                s.sort_by(f64::total_cmp);
                match s.len() {
                    0 => f64::NAN,
                    n if n % 2 == 1 => s[n / 2],
                    n => (s[n / 2 - 1] + s[n / 2]) / 2.0,
                }
            }
        }
    }
}

/// `groupsummary` a chunk at a time.
struct Agg {
    by: Vec<String>,
    bins: Vec<String>,
    methods: Vec<String>,
    data: Vec<String>,
    index: HashMap<Vec<KeyPart>, usize>,
    keys: Option<Table>,
    count: Vec<f64>,
    acc: Vec<Vec<Acc>>,
    median: bool,
    /// The units of the columns read, for the result's units.
    units: std::collections::BTreeMap<String, numera_core::units::Unit>,
    /// Data columns of datetimes or durations, and the time zones of datetimes.
    kinds: Vec<Option<numera_core::time::TimeKind>>,
    zones: HashMap<String, std::rc::Rc<numera_core::tz::Zone>>,
}

impl Agg {
    fn new(by: &[String], bins: &[String], methods: &[String], data: &[String]) -> Agg {
        Agg {
            by: by.to_vec(),
            bins: bins.to_vec(),
            methods: methods.to_vec(),
            data: data.to_vec(),
            index: HashMap::new(),
            keys: None,
            count: vec![],
            acc: vec![],
            units: Default::default(),
            median: methods.iter().any(|m| m == "median"),
            kinds: Vec::new(),
            zones: HashMap::new(),
        }
    }

    fn add(&mut self, t: &Table) -> Result<()> {
        // time bins first: a chunk's times become the start of their hour, day, …
        let (binned, names) = t.with_time_bins(&self.by, &self.bins)?;
        let t = &binned;
        let by: Vec<usize> = names.iter().map(|c| t.col_index(c)).collect::<Result<_>>()?;
        let mut data: Vec<&[f64]> = Vec::new();
        let mut kinds = Vec::new();
        for name in &self.data {
            match &t.cols[t.col_index(name)?] {
                Column::Num(v) => {
                    data.push(v);
                    kinds.push(None);
                }
                // datetimes and durations are numbers underneath (seconds)
                Column::Time(k, v) => {
                    data.push(v);
                    kinds.push(Some(*k));
                }
                _ => {
                    return Err(Error::msg(format!("column `{name}` holds text, not numbers"))
                        .hint("leave it out of the data columns, or group by it"))
                }
            }
        }
        if self.kinds.is_empty() {
            for m in self.methods.iter().filter(|m| *m != "count") {
                for (name, k) in self.data.iter().zip(&kinds) {
                    numera_core::data::summary_kind(*k, m, name)?;
                }
            }
            for name in &self.data {
                if let Some(z) = t.zones.get(name) {
                    self.zones.insert(name.clone(), z.clone());
                }
            }
            self.kinds = kinds;
        }
        for (k, u) in &t.units {
            self.units.entry(k.clone()).or_insert_with(|| u.clone());
        }
        let mut new_rows = Vec::new();
        for r in 0..t.nrows() {
            let key: Vec<KeyPart> = by.iter().map(|&c| key_part(&t.cols[c], r)).collect();
            let g = match self.index.get(&key) {
                Some(&g) => g,
                None => {
                    let g = self.count.len();
                    self.index.insert(key, g);
                    self.count.push(0.0);
                    self.acc.push(vec![Acc::new(); data.len()]);
                    new_rows.push(r);
                    g
                }
            };
            self.count[g] += 1.0;
            for (j, v) in data.iter().enumerate() {
                if !v[r].is_nan() {
                    self.acc[g][j].push(v[r], self.median);
                }
            }
        }
        if !new_rows.is_empty() || self.keys.is_none() {
            let k = t.select_cols(&by).take_rows(&new_rows);
            match &mut self.keys {
                None => self.keys = Some(k),
                Some(a) => crate::lazy::append(a, k)?,
            }
        }
        Ok(())
    }

    fn finish(self) -> Result<Table> {
        let names = binned_names(&self.by, &self.bins);
        let keys = self.keys.unwrap_or_else(|| Table { cols: names.iter().map(|_| Column::Num(vec![])).collect(), names, ..Default::default() });
        let mut names = keys.names.clone();
        let mut cols = keys.cols.clone();
        names.push("GroupCount".into());
        cols.push(Column::Num(self.count.clone()));
        for m in self.methods.iter().filter(|m| *m != "count") {
            for (j, d) in self.data.iter().enumerate() {
                names.push(format!("{m}_{d}"));
                let vals: Vec<f64> = self.acc.iter().map(|a| a[j].result(m)).collect();
                cols.push(match numera_core::data::summary_kind(self.kinds.get(j).copied().flatten(), m, d)? {
                    Some(k) => Column::Time(k, vals),
                    None => Column::Num(vals),
                });
            }
        }
        // in the order groupsummary gives: by the group keys
        let mut t = Table::new(names, cols)?;
        for m in self.methods.iter().filter(|m| *m != "count") {
            for (j, d) in self.data.iter().enumerate() {
                if let (Some(z), Some(numera_core::time::TimeKind::Datetime)) = (self.zones.get(d), numera_core::data::summary_kind(self.kinds.get(j).copied().flatten(), m, d)?) {
                    t.zones.insert(format!("{m}_{d}"), z.clone());
                }
            }
        }
        t.units = numera_core::data::summary_units(&self.units, &self.by, &self.methods, &self.data);
        // categorical keys stay categorical (and sort in category order)
        t.categories = keys.categories.clone();
        // and calendar-duration keys stay calendar durations
        t.caldurs = keys.caldurs.clone();
        let order: Vec<(usize, bool)> = (0..self.by.len()).map(|c| (c, false)).collect();
        Ok(t.sort_by(&order).label_edge_bins(&self.by, &self.bins))
    }
}

/// The grouping column names after time bins (`hour_time` for `time` binned by hour).
fn binned_names(by: &[String], bins: &[String]) -> Vec<String> {
    by.iter()
        .enumerate()
        .map(|(k, c)| match bins.get(if bins.len() == 1 { 0 } else { k }).map(|u| u.trim().to_lowercase()) {
            Some(u) if u.starts_with("edges:") => format!("disc_{c}"),
            Some(u) if u != "none" => format!("{}_{c}", u.trim_end_matches('s')),
            _ => c.clone(),
        })
        .collect()
}

/// The n of head(L, n) and tail(L, n) (5 when left out).
fn row_count(v: Option<&Value>) -> Result<usize> {
    match v {
        Some(v) => {
            let x = v.as_scalar()?;
            if x < 0.0 || x.fract() != 0.0 {
                return Err(Error::msg("the row count must be a non-negative whole number"));
            }
            Ok(x as usize)
        }
        None => Ok(5),
    }
}

fn lazy_arg(v: Option<&Value>) -> Option<LazyTable> {
    v.and_then(object_ref::<LazyTable>)
}

fn names_of(v: &Value) -> Result<Vec<String>> {
    match v {
        Value::Str(s) | Value::Char(s) => Ok(s.split([',', ' ']).filter(|x| !x.is_empty()).map(String::from).collect()),
        Value::Strs(a) => Ok(a.data.clone()),
        Value::Cell(c) => c.data.iter().map(|v| v.text().map(String::from).ok_or_else(|| Error::msg("the column names must be text"))).collect(),
        _ => Err(Error::msg("give the column names as text, e.g. [\"price\" \"region\"]")),
    }
}

/// Wrap a table builtin so that it also takes a lazy table first.
fn extend(it: &mut Interpreter, name: &'static str, help_extra: &str, f: impl Fn(&mut Interpreter, LazyTable, Vec<Value>, usize) -> Result<Vec<Value>> + 'static) {
    let Some(orig) = it.builtin_fn(name) else { return };
    let help: &'static str = Box::leak(format!("{}\n  {help_extra}", it.builtin_help(name).unwrap_or("")).into_boxed_str());
    it.register(name, help, move |it, a, nargout| match lazy_arg(a.first()) {
        Some(l) => f(it, l, a, nargout),
        None => orig(it, a, nargout),
    });
}

pub fn register(it: &mut Interpreter) {
    it.register(
        "lazytable",
        "L = lazytable(\"file\") — a table over a CSV or Parquet file that is read only when needed. where(L, @(T) …), select(L, cols), head(L, n)\n  and groupsummary(L, …) add steps to its plan; gather(L) runs it, explain(L) shows what will be read. Only the columns the steps use\n  are read, Parquet row groups that cannot match a filter are skipped, and the file is read a chunk at a time.\n  Option \"ReadSize\", rows per chunk (100000). Example:\n    L = lazytable(\"sales.parquet\");\n    L = where(L, @(T) T.price > 100);\n    S = gather(groupsummary(L, \"region\", \"mean\", \"price\"))",
        |_, a, _| {
            let file = a.first().and_then(|v| v.text()).ok_or_else(|| Error::msg("give the file name: lazytable(\"sales.parquet\")"))?;
            let mut size = crate::lazy::READ_SIZE;
            for kv in a[1..].chunks(2) {
                let key = kv[0].text().unwrap_or("").to_lowercase();
                let v = kv.get(1).ok_or_else(|| Error::msg(format!("option \"{key}\" needs a value")))?;
                match key.as_str() {
                    "readsize" => {
                        let n = v.as_scalar()?;
                        if !(n >= 1.0 && n.is_finite()) {
                            return Err(Error::msg("ReadSize is a number of rows, at least 1"));
                        }
                        size = n as usize;
                    }
                    _ => return Err(Error::msg(format!("unknown option \"{key}\"")).hint("the option is \"ReadSize\"")),
                }
            }
            Ok(vec![object_val(LazyTable::open(Path::new(file), size)?)])
        },
    );
    it.register(
        "where",
        "where(L, @(T) T.price > 100) — keep the rows where the function is true. On a lazy table it adds a step (nothing is read);\n  on a table it gives the rows at once. Comparisons of columns with constants joined by & let a lazy Parquet table skip row groups",
        |it, a, _| {
            let f = match a.get(1) {
                Some(Value::Func(f)) => f.clone(),
                _ => return Err(Error::msg("give a row filter: where(L, @(T) T.price > 100)")),
            };
            match (lazy_arg(a.first()), a.first()) {
                (Some(l), _) => Ok(vec![object_val(l.where_step(f)?)]),
                (None, Some(Value::Table(t))) => Ok(vec![Value::Table(Rc::new(filter(it, &f, (**t).clone())?))]),
                _ => Err(Error::msg("where takes a lazy table or a table")),
            }
        },
    );
    it.register("select", "select(L, [\"a\" \"b\"]) — only these columns, in this order (a lazy table or a table)", |_, a, _| {
        let cols = names_of(a.get(1).ok_or_else(|| Error::msg("give the columns: select(L, [\"price\" \"region\"])"))?)?;
        match (lazy_arg(a.first()), a.first()) {
            (Some(l), _) => {
                let s = l.schema();
                for c in &cols {
                    s.index(c)?;
                }
                Ok(vec![object_val(l.with(Step::Select(cols)))])
            }
            (None, Some(Value::Table(t))) => Ok(vec![Value::Table(Rc::new(select_cols(t, &cols)?))]),
            _ => Err(Error::msg("select takes a lazy table or a table")),
        }
    });
    it.register("gather", "T = gather(L) — run a lazy table's plan and give the table (any other value is given back as it is)", |it, a, _| {
        let v = a.first().ok_or_else(|| Error::msg("gather needs a lazy table"))?;
        match lazy_arg(Some(v)) {
            Some(l) => Ok(vec![Value::Table(Rc::new(l.run(it, false)?.0.unwrap_or_default()))]),
            None => Ok(vec![v.clone()]),
        }
    });
    it.register("explain", "explain(L) — the steps of a lazy table and the plan: which columns and row groups will be read", |it, a, nargout| {
        let l = lazy_arg(a.first()).ok_or_else(|| Error::msg("explain needs a lazy table, from lazytable(\"file\")"))?;
        let s = l.explain()?;
        if nargout > 0 {
            return Ok(vec![Value::Str(s)]);
        }
        it.print(&s);
        Ok(vec![])
    });
    extend(it, "head", "head(L, n) on a lazy table adds a step: reading stops after n rows", |_, l, a, _| Ok(vec![object_val(l.with(Step::Head(row_count(a.get(1))?)))]));
    extend(it, "tail", "tail(L, n) on a lazy table adds a step: only the last n rows are kept while reading (a Parquet file reads only its last row groups)", |_, l, a, _| {
        Ok(vec![object_val(l.with(Step::Tail(row_count(a.get(1))?)))])
    });
    extend(it, "sortrows", "sortrows(L, \"col\") on a lazy table adds a step; followed by head(…, n) only the first n rows are kept while reading", |_, l, a, _| {
        let s = l.schema();
        let dir = |v: &Value| v.text().map(|t| t.to_lowercase()).filter(|t| t == "ascend" || t == "descend");
        let mut rest = &a[1..];
        let desc = match rest.last().and_then(dir) {
            Some(d) => {
                rest = &rest[..rest.len() - 1];
                d == "descend"
            }
            None => false,
        };
        let names = match rest {
            [] => s.names.clone(),
            [Value::Num(m)] => {
                // column numbers; a negative one sorts that column in descending order
                let mut keys = Vec::new();
                for &x in &m.data {
                    let c = x.abs() as usize;
                    if x.fract() != 0.0 || c == 0 || c > s.names.len() {
                        return Err(Error::msg(format!("there is no column {} (the lazy table has {})", numera_core::value::fmt_num(x), s.names.len())));
                    }
                    keys.push((s.names[c - 1].clone(), desc != (x < 0.0)));
                }
                return Ok(vec![object_val(l.with(Step::Sort(keys)))]);
            }
            [v] => names_of(v)?,
            _ => return Err(Error::msg("sortrows takes the columns, then \"ascend\" or \"descend\"").hint("e.g. sortrows(L, \"price\", \"descend\")")),
        };
        for c in &names {
            s.index(c)?;
        }
        Ok(vec![object_val(l.with(Step::Sort(names.into_iter().map(|c| (c, desc)).collect())))])
    });
    for (name, left) in [("join", true), ("innerjoin", false)] {
        let help = if left {
            "join(L, T, \"key\") on a lazy table adds a step: each chunk is joined with the table T (in memory) as it is read"
        } else {
            "innerjoin(L, T, \"key\") on a lazy table adds a step: each chunk is joined with the table T (in memory) as it is read"
        };
        extend(it, name, help, move |_, l, a, _| {
            let right = match a.get(1) {
                Some(Value::Table(t)) => t.clone(),
                Some(v) if lazy_arg(Some(v)).is_some() => {
                    return Err(Error::msg("only one side of a join can be lazy").hint(format!("gather the smaller one first: {name}(L, gather(L2))")))
                }
                _ => return Err(Error::msg(format!("{name}(L, T) joins a lazy table with a table"))),
            };
            let s = l.schema();
            let keys = match a.get(2) {
                Some(v) => names_of(v)?,
                None => s.names.iter().filter(|n| right.names.contains(n)).cloned().collect(),
            };
            if keys.is_empty() {
                return Err(Error::msg("the tables share no column to join on").hint(format!("name the key: {name}(L, T, \"id\")")));
            }
            for k in &keys {
                s.index(k)?;
                right.col_index(k)?;
            }
            Ok(vec![object_val(l.with(Step::Join { right, keys, left }))])
        });
    }
    extend(it, "height", "height(L) of a lazy table runs its plan, counting rows (a Parquet file without filters is not read)", |it, l, _, _| {
        Ok(vec![Value::scalar(l.height(it)? as f64)])
    });
    extend(it, "width", "width(L) of a lazy table: its columns, without reading", |_, l, _, _| Ok(vec![Value::scalar(l.schema().names.len() as f64)]));
    extend(it, "colnames", "colnames(L) of a lazy table, without reading", |_, l, _, _| Ok(vec![Value::Str(l.schema().names.join(", "))]));
    extend(
        it,
        "writetable",
        "writetable(L, \"out.csv\") on a lazy table runs its plan and writes the rows a chunk at a time (CSV, TSV, Parquet, Arrow), so the\n  result never has to fit in memory; .xlsx and .mat files are written whole",
        |it, l, a, _| {
            let path = a.get(1).and_then(Value::text).ok_or_else(|| Error::msg("give writetable(L, \"file.csv\")"))?.to_string();
            let delim = match (a.get(2).and_then(Value::text), a.get(3).and_then(Value::text)) {
                (Some(k), Some(d)) if k.eq_ignore_ascii_case("delimiter") => Some(match d {
                    "tab" | "\\t" | "\t" => '\t',
                    d if d.chars().count() == 1 => d.chars().next().expect("one char"),
                    d => return Err(Error::msg(format!("the delimiter is one character, got \"{d}\""))),
                }),
                (None, _) => None,
                _ => return Err(Error::msg("the only option is \"Delimiter\"")),
            };
            match crate::ChunkWriter::for_path(Path::new(&path), delim)? {
                Some(mut w) => {
                    l.run_each(it, false, Some(&mut |t: &Table| w.write(t)))?;
                    w.finish()?;
                }
                None => {
                    // formats written whole: gather, then the usual writetable
                    let t = l.run(it, false)?.0.unwrap_or_default();
                    let mut args = a;
                    args[0] = Value::Table(Rc::new(t));
                    let f = it.builtin_fn("writetable").ok_or_else(|| Error::msg("writetable is not available"))?;
                    return f(it, args, 0);
                }
            }
            Ok(vec![])
        },
    );
    extend(
        it,
        "groupsummary",
        "groupsummary(L, …) on a lazy table adds a step: the file is grouped as it is read, keeping one row per group;\n  groupsummary(L, \"time\", \"hour\", \"mean\", \"x\") bins a time column by year, quarter, month, week, day, hour, minute or second,\n  groupsummary(L, \"x\", [0 10 20], \"mean\", \"y\") a numeric column by those edges",
        |_, l, a, _| {
            let (bins, a) = numera_core::data::builtins::split_time_bins(a);
            let s = l.schema();
            let by = names_of(a.get(1).ok_or_else(|| Error::msg("give the grouping column"))?)?;
            let mut by_idx = Vec::new();
            for b in &by {
                by_idx.push(s.index(b)?);
            }
            let methods = match a.get(2) {
                Some(v) => method_list(v.text().ok_or_else(|| Error::msg("the method must be a string such as \"mean\""))?),
                None => vec![],
            };
            if let Some(m) = methods.iter().find(|m| !METHODS.contains(&m.as_str())) {
                return Err(Error::msg(format!("unknown method \"{m}\"")).hint("use mean, sum, min, max, median, std, var, range or count"));
            }
            let data = match a.get(3) {
                Some(v) => {
                    let d = names_of(v)?;
                    for c in &d {
                        let i = s.index(c)?;
                        if !s.numeric[i] && !s.times.contains(c) {
                            return Err(Error::msg(format!("column `{c}` holds text, not numbers")));
                        }
                    }
                    d
                }
                None => (0..s.names.len()).filter(|c| !by_idx.contains(c) && s.numeric[*c]).map(|c| s.names[c].clone()).collect(),
            };
            if !bins.is_empty() && bins.len() != 1 && bins.len() != by.len() {
                return Err(Error::msg(format!("give one time bin for all {} grouping columns or one each, got {}", by.len(), bins.len())));
            }
            Ok(vec![object_val(l.with(Step::Group { by, bins, methods, data }))])
        },
    );
}
