//! Lazy tables: a query over a CSV or Parquet file that is planned first and read only when
//! its result is needed.
//!
//! `L = lazytable("sales.parquet")` reads nothing but the column names. `where`, `select`,
//! `head` and `groupsummary` on a lazy table add a step to its plan and return a new lazy
//! table; `gather(L)` (or `height(L)`) runs the plan. `explain(L)` shows what will be read.
//!
//! The planner works on the steps before it reads:
//! - **Columns**: only the columns the result and the steps need are read. A row filter such
//!   as `@(T) T.price > 100` is looked into: it uses `price` only. A filter that uses `T` in
//!   another way (`height(T)`, `T(:, 1)`) needs every column. Parquet files then read only
//!   those columns from disk; CSV files drop the others as each chunk is parsed.
//! - **Row groups** (Parquet): comparisons of a column with a constant in a filter
//!   (`T.price > 100 & T.region == "north"`) are checked against each row group's minimum
//!   and maximum; row groups where they cannot hold are not read.
//! - **Rows**: the file is read a chunk at a time and each chunk goes through the filters at
//!   once, so only kept rows are held. `head` stops reading as soon as it has its rows.
//! - **Groups**: `groupsummary` adds each chunk into running sums, counts, minima and
//!   maxima per group, so only one row per group is held (`median` keeps the values of its
//!   columns). The result is the same table `groupsummary` gives on the whole file.
//!
//! Steps after a `groupsummary` work on its (small) result in memory.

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
    Group { by: Vec<String>, methods: Vec<String>, data: Vec<String> },
}

/// The columns of a lazy table at some step: names, and which are numbers.
#[derive(Clone, Debug, PartialEq)]
struct Schema {
    names: Vec<String>,
    numeric: Vec<bool>,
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
    steps: Vec<Step>,
}

/// What the planner decided: what to read, and how much of it.
struct Plan {
    /// Columns to read, in file order; None for all.
    read: Option<Vec<String>>,
    /// Parquet row groups to read (None: all), with the number in the file.
    groups: Option<(Vec<usize>, usize)>,
    /// The predicates the row groups were checked against.
    preds: Vec<Pred>,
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
        let file = match chunks.next_chunk()? {
            Some(t) => Schema { numeric: t.cols.iter().map(|c| matches!(c, Column::Num(_))).collect(), names: t.names },
            None if parquet => {
                let b = ParquetRecordBatchReaderBuilder::try_new(File::open(path).map_err(|e| Error::msg(format!("cannot open \"{}\": {e}", path.display())))?)
                    .map_err(|e| crate::io_err("not a readable Parquet file", e))?;
                let names: Vec<String> = b.schema().fields().iter().map(|f| f.name().clone()).collect();
                Schema { numeric: vec![true; names.len()], names }
            }
            None => Schema { names: vec![], numeric: vec![] },
        };
        Ok(LazyTable { path: path.to_path_buf(), parquet, size, file, steps: vec![] })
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
                Step::Where { .. } | Step::Head(_) => s,
                Step::Select(cols) => {
                    let idx: Vec<usize> = cols.iter().filter_map(|c| s.index(c).ok()).collect();
                    Schema { names: idx.iter().map(|&i| s.names[i].clone()).collect(), numeric: idx.iter().map(|&i| s.numeric[i]).collect() }
                }
                Step::Group { by, methods, data } => {
                    let mut names = by.clone();
                    let mut numeric: Vec<bool> = by.iter().map(|b| s.index(b).map(|i| s.numeric[i]).unwrap_or(true)).collect();
                    names.push("GroupCount".into());
                    numeric.push(true);
                    for m in methods.iter().filter(|m| *m != "count") {
                        for d in data {
                            names.push(format!("{m}_{d}"));
                            numeric.push(true);
                        }
                    }
                    Schema { names, numeric }
                }
            };
        }
        s
    }

    fn schema(&self) -> Schema {
        self.schema_at(self.steps.len())
    }

    /// Steps that run while reading, and the index of the first `groupsummary` (or the end).
    fn split(&self) -> usize {
        self.steps.iter().position(|s| matches!(s, Step::Group { .. })).unwrap_or(self.steps.len())
    }

    fn plan(&self) -> Result<Plan> {
        // columns: walk back from the result
        let mut need: Option<BTreeSet<String>> = Some(self.schema().names.into_iter().collect());
        for (k, step) in self.steps.iter().enumerate().rev() {
            let before = self.schema_at(k);
            need = match step {
                Step::Head(_) | Step::Select(_) => need,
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
        // row groups: the predicates of filters that come before any head or groupsummary
        let mut preds = Vec::new();
        for step in &self.steps {
            match step {
                Step::Where { preds: p, .. } => preds.extend(p.iter().cloned()),
                Step::Select(_) => {}
                Step::Head(_) | Step::Group { .. } => break,
            }
        }
        let groups = if self.parquet && !preds.is_empty() { Some(self.row_groups(&preds)?) } else { None };
        Ok(Plan { read, groups, preds })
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
        let plan = self.plan()?;
        let g = self.split();
        let (stream, rest) = self.steps.split_at(g);
        let select = if self.parquet { None } else { plan.read.clone() };
        let mut chunks = crate::lazy::Chunks::open_groups(&self.path, self.size, plan.read.as_deref(), select, plan.groups.map(|(k, _)| k))?;
        let mut seen = vec![0usize; stream.len()];
        let mut out: Option<Table> = None;
        let mut count = 0;
        let mut agg = match rest.first() {
            Some(Step::Group { by, methods, data }) => Some(Agg::new(by, methods, data)),
            _ => None,
        };
        while let Some(mut t) = chunks.next_chunk()? {
            numera_core::interrupt::check()?;
            let mut full = false;
            for (k, step) in stream.iter().enumerate() {
                t = match step {
                    Step::Where { f, .. } => filter(it, f, t)?,
                    Step::Select(cols) => select_cols(&t, cols)?,
                    Step::Head(n) => {
                        let t = t.head(n - seen[k]);
                        seen[k] += t.nrows();
                        full |= seen[k] >= *n;
                        t
                    }
                    Step::Group { .. } => unreachable!("the stream ends before the first groupsummary"),
                };
            }
            if let Some(a) = &mut agg {
                a.add(&t)?;
            } else if count_only {
                count += t.nrows();
            } else {
                match &mut out {
                    None => out = Some(t),
                    Some(o) => crate::lazy::append(o, t)?,
                }
            }
            // a full head lets nothing more through: stop reading
            if full {
                break;
            }
        }
        let Some(agg) = agg else {
            if count_only {
                return Ok((None, count));
            }
            let t = out.unwrap_or_else(|| {
                let s = self.schema();
                Table { names: s.names.clone(), cols: s.names.iter().map(|_| Column::Num(vec![])).collect(), units: Default::default() }
            });
            return Ok((Some(t), 0));
        };
        // after the groupsummary: the rest in memory
        let mut t = agg.finish()?;
        for step in &rest[1..] {
            t = match step {
                Step::Where { f, .. } => filter(it, f, t)?,
                Step::Select(cols) => select_cols(&t, cols)?,
                Step::Head(n) => t.head(*n),
                Step::Group { by, methods, data } => {
                    let b: Vec<usize> = by.iter().map(|c| t.col_index(c)).collect::<Result<_>>()?;
                    let d: Vec<usize> = data.iter().map(|c| t.col_index(c)).collect::<Result<_>>()?;
                    t.group_summary(&b, methods, &d)?
                }
            };
        }
        let n = t.nrows();
        Ok((Some(t), n))
    }

    fn height(&self, it: &mut Interpreter) -> Result<usize> {
        // without filters or groups a Parquet file knows its height
        if self.parquet && self.steps.iter().all(|s| matches!(s, Step::Select(_) | Step::Head(_))) {
            let file = File::open(&self.path).map_err(|e| Error::msg(format!("cannot open \"{}\": {e}", self.path.display())))?;
            let b = ParquetRecordBatchReaderBuilder::try_new(file).map_err(|e| crate::io_err("not a readable Parquet file", e))?;
            let rows: i64 = b.metadata().row_groups().iter().map(|g| g.num_rows()).sum();
            let heads = self.steps.iter().filter_map(|s| if let Step::Head(n) = s { Some(*n) } else { None });
            return Ok(heads.fold(rows.max(0) as usize, usize::min));
        }
        Ok(self.run(it, true)?.1)
    }

    fn step_text(s: &Step) -> String {
        match s {
            Step::Where { f, .. } => format!("where {}", func_text(f)),
            Step::Select(c) => format!("select {}", c.join(", ")),
            Step::Head(n) => format!("head {n}"),
            Step::Group { by, methods, data } => {
                let m: Vec<&str> = methods.iter().map(String::as_str).filter(|m| *m != "count").collect();
                if m.is_empty() || data.is_empty() {
                    format!("groupsummary by {}: counts", by.join(", "))
                } else {
                    format!("groupsummary by {}: {} of {}", by.join(", "), m.join(", "), data.join(", "))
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
            // a CSV file is parsed line by line in any case; the other columns are dropped at once
            Some(r) => s.push_str(&format!("  keep columns {} ({} of {}; the others are dropped as each chunk is parsed)\n", r.join(", "), r.len(), self.file.names.len())),
            None => s.push_str(&format!("  read all {} columns\n", self.file.names.len())),
        }
        if let Some((keep, total)) = &plan.groups {
            let p: Vec<String> = plan.preds.iter().map(Pred::text).collect();
            s.push_str(&format!("  read {} of {} row groups (the others cannot hold {})\n", keep.len(), total, p.join(" and ")));
        }
        let g = self.split();
        s.push_str(&format!("  a chunk of {} rows at a time", self.size));
        let stream = &self.steps[..g];
        if stream.iter().any(|s| matches!(s, Step::Where { .. })) {
            s.push_str(", filtered as it is read");
        }
        s.push('\n');
        if let Some(n) = stream.iter().find_map(|s| if let Step::Head(n) = s { Some(*n) } else { None }) {
            s.push_str(&format!("  stop reading after {n} rows\n"));
        }
        if g < self.steps.len() {
            s.push_str("  group while reading: only one row per group is kept\n");
            if g + 1 < self.steps.len() {
                s.push_str(&format!("  then steps {} to {} on the groups, in memory\n", g + 2, self.steps.len()));
            }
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
            _ => None,
        }
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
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
    let Function::Anon { params, body, captured } = f else { return (None, vec![]) };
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
    methods: Vec<String>,
    data: Vec<String>,
    index: HashMap<Vec<KeyPart>, usize>,
    keys: Option<Table>,
    count: Vec<f64>,
    acc: Vec<Vec<Acc>>,
    median: bool,
}

impl Agg {
    fn new(by: &[String], methods: &[String], data: &[String]) -> Agg {
        Agg {
            by: by.to_vec(),
            methods: methods.to_vec(),
            data: data.to_vec(),
            index: HashMap::new(),
            keys: None,
            count: vec![],
            acc: vec![],
            median: methods.iter().any(|m| m == "median"),
        }
    }

    fn add(&mut self, t: &Table) -> Result<()> {
        let by: Vec<usize> = self.by.iter().map(|c| t.col_index(c)).collect::<Result<_>>()?;
        let mut data: Vec<&[f64]> = Vec::new();
        for name in &self.data {
            match &t.cols[t.col_index(name)?] {
                Column::Num(v) => data.push(v),
                _ => {
                    return Err(Error::msg(format!("column `{name}` holds text, not numbers"))
                        .hint("leave it out of the data columns, or group by it"))
                }
            }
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
        let keys = self.keys.unwrap_or_else(|| Table { names: self.by.clone(), cols: self.by.iter().map(|_| Column::Num(vec![])).collect(), units: Default::default() });
        let mut names = keys.names.clone();
        let mut cols = keys.cols.clone();
        names.push("GroupCount".into());
        cols.push(Column::Num(self.count.clone()));
        for m in self.methods.iter().filter(|m| *m != "count") {
            for (j, d) in self.data.iter().enumerate() {
                names.push(format!("{m}_{d}"));
                cols.push(Column::Num(self.acc.iter().map(|a| a[j].result(m)).collect()));
            }
        }
        // in the order groupsummary gives: by the group keys
        let t = Table::new(names, cols)?;
        let order: Vec<(usize, bool)> = (0..self.by.len()).map(|c| (c, false)).collect();
        Ok(t.sort_by(&order))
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
                (Some(l), _) => {
                    let (uses, preds) = analyse(&f);
                    if let Some(u) = &uses {
                        let s = l.schema();
                        for c in u {
                            s.index(c)?;
                        }
                    }
                    Ok(vec![object_val(l.with(Step::Where { f, uses, preds }))])
                }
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
    extend(it, "head", "head(L, n) on a lazy table adds a step: reading stops after n rows", |_, l, a, _| {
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
        Ok(vec![object_val(l.with(Step::Head(n)))])
    });
    extend(it, "height", "height(L) of a lazy table runs its plan, counting rows (a Parquet file without filters is not read)", |it, l, _, _| {
        Ok(vec![Value::scalar(l.height(it)? as f64)])
    });
    extend(it, "width", "width(L) of a lazy table: its columns, without reading", |_, l, _, _| Ok(vec![Value::scalar(l.schema().names.len() as f64)]));
    extend(it, "colnames", "colnames(L) of a lazy table, without reading", |_, l, _, _| Ok(vec![Value::Str(l.schema().names.join(", "))]));
    extend(
        it,
        "groupsummary",
        "groupsummary(L, …) on a lazy table adds a step: the file is grouped as it is read, keeping one row per group",
        |_, l, a, _| {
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
                        if !s.numeric[i] {
                            return Err(Error::msg(format!("column `{c}` holds text, not numbers")));
                        }
                    }
                    d
                }
                None => (0..s.names.len()).filter(|c| !by_idx.contains(c) && s.numeric[*c]).map(|c| s.names[c].clone()).collect(),
            };
            Ok(vec![object_val(l.with(Step::Group { by, methods, data }))])
        },
    );
}
