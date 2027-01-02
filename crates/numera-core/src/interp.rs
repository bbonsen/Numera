//! Tree-walking interpreter.

use crate::ast::*;
use crate::containers::{self, cell_val, struct_val, CellArray, StructArray};
use crate::error::{Error, Result};
use crate::matrix::Matrix;
use crate::parser::parse_with_positions as parse;
use crate::plot::Figure;
use crate::search_path::Origin;
use crate::fxhash::FxMap;
use crate::value::{Function, Value};
use std::collections::HashMap;
use std::rc::Rc;

/// The functions of one function file, visible to each other.
/// Receives printed text as it is printed.
type OutputSink = Box<dyn FnMut(&str)>;

pub(crate) type LocalFunctions = Rc<HashMap<String, Rc<FuncDef>>>;

pub type BuiltinFn = Rc<dyn Fn(&mut Interpreter, Vec<Value>, usize) -> Result<Vec<Value>>>;

#[derive(Clone)]
pub struct Builtin {
    pub f: BuiltinFn,
    pub help: &'static str,
    /// The most arguments it takes (from arity.rs, looked up once at registration).
    max_args: Option<usize>,
}

enum Flow {
    Normal,
    Break,
    Continue,
    Return,
}

/// One workspace: the base workspace, or a running function's.
#[derive(Default)]
pub(crate) struct Frame {
    vars: FxMap<String, Value>,
    /// Names declared `global` or `persistent` in this workspace; their values live in
    /// the interpreter's stores, not in `vars`.
    links: FxMap<String, Link>,
    /// The user function running in this frame (persistent variables belong to it).
    func: Option<Rc<FuncDef>>,
    /// An anonymous function's captured values, read where `vars` has no such name
    /// (shared with the function value, not copied per call).
    captured: Option<Rc<HashMap<String, Value>>>,
    /// `nargin` and `nargout` of a user function call, made into values only when read.
    counts: Option<[usize; 2]>,
    count_vals: [std::cell::OnceCell<Box<Value>>; 2],
    /// For a function that uses `inputname`: the variable name of each argument.
    arg_names: Option<Vec<Option<String>>>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Link {
    Global,
    Persistent,
}

impl Frame {
    /// The name persistent variables of this workspace are stored under.
    fn func_key(&self) -> Rc<str> {
        self.func.as_ref().map_or_else(|| "".into(), |f| f.name.as_str().into())
    }
    /// A name this workspace has without holding it in `vars`: an anonymous function's
    /// captured value, or a user function's `nargin`/`nargout`.
    fn implicit(&self, name: &str) -> Option<&Value> {
        if let Some(v) = self.captured.as_ref().and_then(|c| c.get(name)) {
            return Some(v);
        }
        let counts = self.counts?;
        let k = match name {
            "nargin" => 0,
            "nargout" => 1,
            _ => return None,
        };
        Some(self.count_vals[k].get_or_init(|| Box::new(Value::scalar(counts[k] as f64))))
    }
}

use crate::nd::Idx;

pub struct Interpreter {
    frames: Vec<Frame>,
    /// Values of `global` variables, shared by every workspace that declares them.
    globals: HashMap<String, Value>,
    /// Values of `persistent` variables, by function name and variable name.
    persistents: HashMap<(Rc<str>, String), Value>,
    pub(crate) functions: FxMap<String, Rc<FuncDef>>,
    /// Classes from `classdef`, by name.
    pub(crate) classes: FxMap<String, Rc<crate::classes::ClassInfo>>,
    /// A variable the next user call starts with: a constructor's output, holding the new object.
    pub(crate) preset: Option<(String, Value)>,
    /// The class method running now (for private access, `get.`/`set.` methods and
    /// `obj@Super`), and the one the next user call runs as.
    pub(crate) method_ctx: Option<Rc<crate::classes::MethodCtx>>,
    pub(crate) next_ctx: Option<Rc<crate::classes::MethodCtx>>,
    builtins: FxMap<String, Builtin>,
    output: String,
    /// Where printed text goes as it is printed (see [`Interpreter::set_output_sink`]);
    /// None keeps it in `output` until the run ends.
    sink: Option<OutputSink>,
    /// Who answers `ginput` and `gtext`: a window that shows the figure and waits for clicks
    /// (see [`Interpreter::set_click_source`]); None where there is no window.
    pub(crate) clicks: Option<crate::plot_clicks::ClickSource>,
    /// Who shows the current figure while code runs (`drawnow`, `pause`); None: nobody.
    pub(crate) figure_sink: Option<crate::plot_clicks::FigureSink>,
    /// Figures produced by plot commands since the last `take_figures`.
    pub figures: Vec<Figure>,
    /// The code comes line by line from a prompt: `hold` and `subplot` then go on with a plot
    /// that was already shown. Notebook cells each start their own.
    pub interactive: bool,
    end_ctx: Vec<usize>,
    pub(crate) rng_state: u64,
    depth: usize,
    /// `hold`, `subplot` and figure-size state of the plot commands.
    pub(crate) plot_state: crate::plot_cmds::PlotState,
    /// Message of the most recent error caught by `try` (for `lasterr`).
    pub(crate) last_error: String,
    /// Folders searched for function files (`addpath`), after the current folder.
    pub(crate) search_path: Vec<std::path::PathBuf>,
    pub(crate) file_cache: HashMap<std::path::PathBuf, Rc<crate::search_path::Loaded>>,
    /// Function files by name, listed from the folders (built on first lookup).
    pub(crate) path_index: Option<HashMap<String, std::path::PathBuf>>,
    /// Local functions visible to the running function file (None outside one).
    local_scopes: Vec<Option<LocalFunctions>>,
    /// Memory of finished function calls, reused by the next calls.
    spare: Spares,
    /// The code being run, innermost last; errors take their source line from it.
    origins: Vec<Rc<Origin>>,
    /// Where each function defined in running code came from.
    pub(crate) func_origins: FxMap<String, Rc<Origin>>,
    /// Set from another thread to stop the running code (see [`crate::interrupt`]).
    interrupt: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// `typeset on`: results are shown as typeset formulas (see [`crate::notebook::values`]).
    pub(crate) typeset_results: bool,
    /// Assumptions on symbols (`assume(x > 0)`), installed while this interpreter runs so
    /// that two interpreters on one thread do not share them.
    assumptions: numera_sym::assume::Table,
    /// Whether `assumptions` is installed as the thread's table now (it is then empty here).
    assumptions_active: bool,
    /// For a builtin in [`WANTS_INPUT_NAMES`]: the variable name of each argument (None when
    /// it is not a plain variable), as MATLAB's `inputname`. Empty otherwise.
    input_names: Vec<Option<String>>,
    /// The file the next `run` runs (see [`Interpreter::set_script_path`]).
    script_path: Option<Rc<std::path::Path>>,
    /// The argument names of the user function about to be called, for `inputname`:
    /// (function name, names). The function keeps them only if it uses `inputname`.
    pending_arg_names: Option<(String, Vec<Option<String>>)>,
    /// The last warning's message and identifier, for `lastwarn`.
    pub(crate) last_warning: (String, String),
    /// The first parts of builtins with dotted names (`matlab` for `matlab.lang.makeValidName`),
    /// so a call like `s.f(k)` is told apart from one by comparing short names, with no lookup.
    dotted_roots: Vec<String>,
}

/// Builtins that see the variable names of their arguments (`table(id, g)` names its
/// columns `id` and `g`, `display(x)` shows `x = …`).
const WANTS_INPUT_NAMES: &[&str] = &["table", "timetable", "synchronize", "outerjoin", "display", "celldisp", "compare"];

impl Default for Interpreter {
    fn default() -> Self {
        Self::new()
    }
}

impl Interpreter {
    pub fn new() -> Self {
        let mut it = Interpreter {
            frames: vec![Frame::default()],
            globals: HashMap::new(),
            persistents: HashMap::new(),
            functions: FxMap::default(),
            classes: FxMap::default(),
            preset: None,
            method_ctx: None,
            next_ctx: None,
            builtins: FxMap::default(),
            output: String::new(),
            sink: None,
            clicks: None,
            figure_sink: None,
            figures: Vec::new(),
            interactive: false,
            end_ctx: Vec::new(),
            rng_state: 0x2545_F491_4F6C_DD1D,
            depth: 0,
            plot_state: Default::default(),
            last_error: String::new(),
            search_path: Vec::new(),
            file_cache: HashMap::new(),
            path_index: None,
            local_scopes: Vec::new(),
            spare: Spares::default(),
            origins: Vec::new(),
            func_origins: FxMap::default(),
            interrupt: Default::default(),
            typeset_results: false,
            assumptions: Default::default(),
            assumptions_active: false,
            input_names: Vec::new(),
            script_path: None,
            pending_arg_names: None,
            last_warning: Default::default(),
            dotted_roots: Vec::new(),
        };
        // a new session shows numbers in the default format again
        crate::value::set_num_format(crate::value::NumFormat::Short);
        crate::builtins::register_all(&mut it);
        crate::numeric::register(&mut it);
        crate::containers::register(&mut it);
        crate::handles::register(&mut it);
        crate::types::register(&mut it);
        crate::workspace::register(&mut it);
        crate::search_path::register(&mut it);
        crate::complex::register(&mut it);
        crate::symbolic::register(&mut it);
        crate::time::register(&mut it);
        crate::calendar::register(&mut it);
        crate::units::register(&mut it);
        crate::stats::register_all(&mut it);
        crate::everyday::register(&mut it);
        crate::everyday_numeric::register(&mut it);
        crate::everyday_data::register(&mut it);
        crate::everyday_more::register(&mut it);
        crate::everyday_text::register(&mut it);
        crate::everyday_lang::register(&mut it);
        crate::deltri::register(&mut it);
        crate::scattered::register(&mut it);
        crate::optim::register(&mut it);
        crate::numtype::register(&mut it);
        crate::sparse::cmds::register(&mut it);
        crate::pde::register(&mut it);
        crate::containers::wrap_shapes(&mut it);
        crate::classes::register(&mut it);
        // text in front of the numeric sort, issorted and sortrows (after every other wrapper)
        crate::string_order::register(&mut it);
        crate::cleanup::register(&mut it);
        crate::dict::register(&mut it);
        crate::pattern::register(&mut it);
        it
    }

    /// Register a builtin function (used by other crates, e.g. `numera-sim`).
    pub fn register(
        &mut self,
        name: &str,
        help: &'static str,
        f: impl Fn(&mut Interpreter, Vec<Value>, usize) -> Result<Vec<Value>> + 'static,
    ) {
        if let Some((root, _)) = name.split_once('.') {
            if !self.dotted_roots.iter().any(|r| r == root) {
                self.dotted_roots.push(root.to_string());
            }
        }
        self.builtins.insert(name.to_string(), Builtin { f: Rc::new(f), help, max_args: crate::arity::limit(name) });
    }

    /// The function behind a builtin, e.g. to wrap it with an extended version.
    pub fn builtin_fn(&self, name: &str) -> Option<BuiltinFn> {
        self.builtins.get(name).map(|b| b.f.clone())
    }

    pub fn builtin_help(&self, name: &str) -> Option<&'static str> {
        self.builtins.get(name).map(|b| b.help)
    }
    pub fn builtin_names(&self) -> Vec<String> {
        let mut v: Vec<String> = self.builtins.keys().cloned().collect();
        v.sort();
        v
    }

    /// Run source code; returns everything it printed, or the error.
    /// Use [`Interpreter::run`] to also get output printed before an error.
    pub fn eval(&mut self, src: &str) -> Result<String> {
        match self.run(src) {
            (out, None) => Ok(out),
            (_, Some(e)) => Err(e),
        }
    }

    /// The flag that stops the running code: set it from any thread (the Stop button,
    /// Ctrl+C, a time limit) and the run ends with the error "Interrupted", keeping the
    /// workspace. [`Interpreter::run`] clears it when it starts.
    pub fn interrupt_flag(&self) -> std::sync::Arc<std::sync::atomic::AtomicBool> {
        self.interrupt.clone()
    }

    /// Has the running code been asked to stop?
    #[inline]
    pub fn interrupted(&self) -> bool {
        self.interrupt.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// `Err(Interrupted)` once the running code has been asked to stop; long builtins call
    /// it once per step.
    #[inline]
    pub fn check_interrupt(&self) -> Result<()> {
        if self.interrupted() {
            Err(crate::interrupt::error())
        } else {
            Ok(())
        }
    }

    /// Run source code; returns the printed output and the error, if any.
    pub fn run(&mut self, src: &str) -> (String, Option<Error>) {
        self.interrupt.store(false, std::sync::atomic::Ordering::Relaxed);
        let _installed = crate::interrupt::install(&self.interrupt);
        self.refresh_path();
        let origin = Rc::new(Origin { text: src.into(), file: None, path: self.script_path.take() });
        let res = self.with_assumptions(|it| parse(src).and_then(|stmts| it.with_origin(origin, |it| it.exec_stmts(&stmts))));
        self.frames.truncate(1);
        self.depth = 0;
        self.end_ctx.clear();
        self.origins.clear();
        self.local_scopes.clear();
        (std::mem::take(&mut self.output), res.err().map(|e| e.with_source(src)))
    }

    /// Execute source in the current workspace, keeping output buffered — for builtins
    /// such as `run("script.nm")` that execute code from inside a running program.
    pub fn exec_source(&mut self, src: &str) -> Result<()> {
        if !self.assumptions_active {
            return self.with_assumptions(|it| it.exec_source(src));
        }
        self.exec_source_at(src, None)
    }

    /// [`Interpreter::exec_source`] for the text of the file `path` (`run("script.m")`), so
    /// that `mfilename` names it.
    pub fn exec_source_at(&mut self, src: &str, path: Option<&std::path::Path>) -> Result<()> {
        if !self.assumptions_active {
            return self.with_assumptions(|it| it.exec_source_at(src, path));
        }
        let stmts = parse(src).map_err(|e| e.with_source(src))?;
        let path = path.map(|p| Rc::from(std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf()).as_path()));
        let origin = Rc::new(Origin { text: src.into(), file: None, path });
        self.with_origin(origin, |it| it.exec_stmts(&stmts))
    }

    /// Say which file the next [`Interpreter::run`] runs the text of (`numera script.m`), so
    /// that `mfilename` names it.
    pub fn set_script_path(&mut self, path: &std::path::Path) {
        self.script_path = Some(Rc::from(std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf()).as_path()));
    }

    /// The file of the code running now (a function file, or a script run from a file).
    pub(crate) fn running_file(&self) -> Option<Rc<std::path::Path>> {
        self.origins.iter().rev().find_map(|o| o.path.clone())
    }

    /// Run `f` with printed text collected apart and given back (`evalc`).
    pub(crate) fn capture_output<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> (T, String) {
        let sink = self.sink.take();
        let saved = std::mem::take(&mut self.output);
        let r = f(self);
        let out = std::mem::replace(&mut self.output, saved);
        self.sink = sink;
        (r, out)
    }

    /// Run `f` with this interpreter's assumptions as the thread's table, so that every entry
    /// point (a run, a UI callback through `call_function`, a simulation script) sees its own
    /// `assume` calls and no other interpreter's. Nested calls reuse the installed table.
    pub(crate) fn with_assumptions<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        if self.assumptions_active {
            return f(self);
        }
        let outer = numera_sym::assume::swap_table(std::mem::take(&mut self.assumptions));
        self.assumptions_active = true;
        let r = f(self);
        self.assumptions_active = false;
        self.assumptions = numera_sym::assume::swap_table(outer);
        r
    }

    pub(crate) fn exec_stmts(&mut self, stmts: &[Stmt]) -> Result<()> {
        // the functions of a script are known from its first line, so they can come after
        // the code that calls them (where MATLAB wants them)
        for s in stmts {
            if let StmtKind::Function(f) = &s.kind {
                self.functions.insert(f.name.clone(), f.clone());
                if let Some(o) = self.origins.last() {
                    self.func_origins.insert(f.name.clone(), o.clone());
                }
            }
        }
        self.exec_block(stmts).map(|_| ())
    }

    /// Run `f` as code from `origin`: an error located on a line inside it gets that
    /// line's text (and file name) for display.
    pub(crate) fn with_origin<T>(&mut self, origin: Rc<Origin>, f: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        self.origins.push(origin.clone());
        let r = f(self);
        self.origins.pop();
        r.map_err(|mut e| {
            if e.line.is_some() && e.info.source.is_none() {
                e.info.file = origin.file.clone();
                e.with_source(&origin.text)
            } else {
                e
            }
        })
    }

    /// True if `name` is a builtin.
    pub(crate) fn has_builtin(&self, name: &str) -> bool {
        self.builtins.contains_key(name)
    }

    /// True if `name` is a function defined in the running code.
    pub fn has_function(&self, name: &str) -> bool {
        self.functions.contains_key(name)
    }

    pub fn print(&mut self, s: &str) {
        match &mut self.sink {
            Some(sink) => sink(s),
            None => self.output.push_str(s),
        }
    }

    /// Send printed text to `sink` as it is printed (`disp` in a long loop shows at once),
    /// instead of collecting it for [`Interpreter::run`] to return. The console sets one;
    /// the notebook kernel and the MCP server collect output per run.
    pub fn set_output_sink(&mut self, sink: impl FnMut(&str) + 'static) {
        let pending = std::mem::take(&mut self.output);
        let mut sink: OutputSink = Box::new(sink);
        if !pending.is_empty() {
            sink(&pending);
        }
        self.sink = Some(sink);
    }

    /// Collect printed text again (the default).
    pub fn clear_output_sink(&mut self) {
        self.sink = None;
    }

    /// Let `ginput` and `gtext` ask `source` for clicks in a figure: the app shows the figure
    /// and waits. Without one (the command line, scripts, the MCP server) they fail at once.
    pub fn set_click_source(&mut self, source: impl FnMut(&crate::plot_clicks::ClickAsk) -> std::result::Result<Vec<crate::plot_clicks::Click>, String> + 'static) {
        self.clicks = Some(Box::new(source));
    }

    /// Let `drawnow` (and `pause`) show the current figure while the code runs: `sink` gets it
    /// each time (the app keeps the latest and draws it when it next asks).
    pub fn set_figure_sink(&mut self, sink: impl FnMut(&crate::plot::Figure) + 'static) {
        self.figure_sink = Some(Box::new(sink));
    }

    /// Nobody shows figures while code runs: `drawnow` does nothing.
    pub fn clear_figure_sink(&mut self) {
        self.figure_sink = None;
    }

    /// No more clicks: `ginput` fails again.
    pub fn clear_click_source(&mut self) {
        self.clicks = None;
    }

    /// Before reading from the console (`input`): text printed so far is shown first.
    pub(crate) fn flush_output(&mut self) {
        if self.sink.is_none() && !self.output.is_empty() {
            print!("{}", std::mem::take(&mut self.output));
        }
    }

    // ---------------- variables ----------------

    pub fn get_var(&self, name: &str) -> Option<&Value> {
        self.lookup(self.frames.last().unwrap(), name)
    }
    /// A variable of `frame`, following `global` and `persistent` links.
    fn lookup<'a>(&'a self, frame: &'a Frame, name: &str) -> Option<&'a Value> {
        if !frame.links.is_empty() {
            match frame.links.get(name) {
                Some(Link::Global) => return self.globals.get(name),
                Some(Link::Persistent) => return self.persistents.get(&(frame.func_key(), name.to_string())),
                None => {}
            }
        }
        match frame.vars.get(name) {
            Some(v) => Some(v),
            None => frame.implicit(name),
        }
    }
    pub fn set_var(&mut self, name: &str, v: Value) {
        let frame = self.frames.last_mut().unwrap();
        if !frame.links.is_empty() {
            match frame.links.get(name) {
                Some(Link::Global) => {
                    self.globals.insert(name.to_string(), v);
                    return;
                }
                Some(Link::Persistent) => {
                    self.persistents.insert((frame.func_key(), name.to_string()), v);
                    return;
                }
                None => {}
            }
        }
        // look up before inserting: most assignments replace an existing variable
        match frame.vars.get_mut(name) {
            Some(slot) => *slot = v,
            None => {
                frame.vars.insert(self.spare.name(name), v);
            }
        }
    }
    pub fn clear_vars(&mut self) {
        let frame = self.frames.last_mut().unwrap();
        frame.vars.clear();
        frame.links.clear();
    }
    /// A variable to change in place, following `global` and `persistent` links.
    fn var_mut(&mut self, name: &str) -> Option<&mut Value> {
        let frame = self.frames.last_mut().unwrap();
        match frame.links.get(name).copied() {
            Some(Link::Global) => self.globals.get_mut(name),
            Some(Link::Persistent) => self.persistents.get_mut(&(frame.func_key(), name.to_string())),
            None => {
                // a captured value or nargin changed in place becomes the workspace's own
                if (frame.captured.is_some() || frame.counts.is_some()) && !frame.vars.contains_key(name) {
                    if let Some(v) = frame.implicit(name).cloned() {
                        frame.vars.insert(name.to_string(), v);
                    }
                }
                frame.vars.get_mut(name)
            }
        }
    }

    /// `target = rhs` with one target. A real scalar value is stored without allocating
    /// where possible: into the variable's own storage, `x(i)` or `s.f`.
    fn assign_single(&mut self, lv: &LValue, rhs: &Expr, print: bool) -> Result<()> {
        let (LValue::Var(n) | LValue::Path(n, _)) = lv else {
            // `[~] = f()` still runs f
            self.eval_expr(rhs)?;
            return Ok(());
        };
        let path = match lv {
            LValue::Path(_, p) => p.as_slice(),
            _ => &[],
        };
        let v = match (self.eval_operand(rhs)?, path) {
            (Operand::Real(x, is_bool), []) => {
                self.store_scalar(n, x, is_bool);
                None
            }
            (Operand::Real(x, is_bool), [Access::Paren(args)]) => {
                if self.assign_in_place(n, args, x, is_bool)? { None } else { Some(Operand::Real(x, is_bool).into_value()) }
            }
            (op, [Access::Field(f)]) => self.set_field_in_place(n, f, op).err().map(Operand::into_value),
            (op, _) => Some(op.into_value()),
        };
        match v {
            Some(v) => self.assign_one(lv, v, print),
            None => {
                if print {
                    let d = self.display_result(n, &self.get_var(n).unwrap().clone());
                    self.print(&d);
                }
                Ok(())
            }
        }
    }

    /// `target op= e`: `value` is `target op (e)`. When every subscript of the target can
    /// be evaluated twice unnoticed (variables, numbers, `end`, arithmetic) this is the plain
    /// assignment; otherwise each such subscript (`x(randi(3)) += 1`) is evaluated once
    /// first, into a hidden variable, so the element read is the element written.
    fn op_assign(&mut self, lv: &LValue, value: &Expr, print: bool) -> Result<()> {
        let LValue::Path(n, path) = lv else { return self.assign_single(lv, value, print) };
        let pure = |it: &mut Self, a: &Access| match a {
            Access::Paren(args) | Access::Brace(args) => args.iter().all(|e| matches!(e, Expr::Colon) || it.pure_index(e)),
            Access::Field(_) => true,
            Access::DynField(e) => it.pure_index(e),
        };
        let Expr::Binary(op, _, rhs) = value.strip() else { return self.assign_single(lv, value, print) };
        if path.iter().all(|a| pure(self, a)) {
            if let [Access::Paren(args)] = path.as_slice() {
                return self.op_assign_element(n, args, *op, rhs, print);
            }
            return self.assign_single(lv, value, print);
        }
        let mut temps: Vec<String> = Vec::new();
        let r = (|| {
            let mut new_path: Vec<Access> = Vec::new();
            for a in path {
                let read = path_expr(n, &new_path);
                let mut hold = |it: &mut Self, e: &Expr, extent: Option<usize>| -> Result<Expr> {
                    if matches!(e, Expr::Colon) || it.pure_index(e) {
                        return Ok(e.clone());
                    }
                    if let Some(x) = extent {
                        it.end_ctx.push(x);
                    }
                    let v = it.eval_expr(e);
                    if extent.is_some() {
                        it.end_ctx.pop();
                    }
                    let t = format!("#subscript{}", temps.len());
                    it.set_var(&t, v?);
                    temps.push(t.clone());
                    Ok(Expr::Ident(t))
                };
                new_path.push(match a {
                    Access::Field(f) => Access::Field(f.clone()),
                    Access::DynField(e) => Access::DynField(hold(self, e, None)?),
                    Access::Paren(args) | Access::Brace(args) => {
                        let dims = self.eval_expr(&read)?.dims();
                        let ext = crate::nd::folded(&dims, args.len().max(1));
                        let args = args.iter().enumerate().map(|(k, e)| hold(self, e, ext.get(k).copied())).collect::<Result<Vec<_>>>()?;
                        if matches!(a, Access::Paren(_)) { Access::Paren(args) } else { Access::Brace(args) }
                    }
                });
            }
            if let [Access::Paren(args)] = new_path.as_slice() {
                return self.op_assign_element(n, args, *op, rhs, print);
            }
            let value = Expr::Binary(*op, Box::new(path_expr(n, &new_path)), rhs.clone());
            self.assign_single(&LValue::Path(n.clone(), new_path), &value, print)
        })();
        for t in temps {
            self.clear_var(&t);
        }
        r
    }

    /// `x(args) op= rhs` with subscripts that can be evaluated twice unnoticed: one element
    /// of a numeric array is updated where it is, with its subscripts evaluated once;
    /// anything else is `x(args) = x(args) op rhs`, with `rhs` evaluated once.
    fn op_assign_element(&mut self, n: &str, args: &[Expr], op: BinOp, rhs: &Expr, print: bool) -> Result<()> {
        let r = self.eval_operand(rhs)?;
        if let (Operand::Real(q, _), Some(Value::Num(m))) = (&r, self.get_var(n)) {
            if !m.is_nd() {
                let (rows, cols) = (m.rows, m.cols);
                if let Subs::One(sub, k) = self.eval_subscripts(args, rows, cols)? {
                    let pos = if k == 1 { sub[0] } else if sub[0] < rows && sub[1] < cols { sub[0] + sub[1] * rows } else { usize::MAX };
                    if let Some(Value::Num(m)) = self.var_mut(n) {
                        if let Some((x, _)) = m.data.get(pos).and_then(|&p| scalar_op(op, p, *q)) {
                            m.data[pos] = x;
                            if print {
                                let d = self.display_result(n, &self.get_var(n).unwrap().clone());
                                self.print(&d);
                            }
                            return Ok(());
                        }
                    }
                }
            }
        }
        let target = Expr::Call(Box::new(Expr::Ident(n.to_string())), args.to_vec());
        let old = self.eval_expr(&target)?;
        let r = r.into_value();
        let v = if crate::classes::is_object(&old) || crate::classes::is_object(&r) { self.object_binary(op, old, r)? } else { binary(op, &old, &r)? };
        self.assign_one(&LValue::Path(n.to_string(), vec![Access::Paren(args.to_vec())]), v, print)
    }

    /// Store `v` into one assignment target, printing it when asked.
    fn assign_one(&mut self, lv: &LValue, v: Value, print: bool) -> Result<()> {
        match lv {
            LValue::Ignore => {}
            LValue::Var(n) => {
                if print {
                    let d = self.display_result(n, &v);
                    self.print(&d);
                }
                self.set_var(n, v);
            }
            LValue::Path(n, path) => {
                let scalar = match &v {
                    Value::Num(m) if m.is_scalar() => Some((m.data[0], false)),
                    Value::Bool(m) if m.is_scalar() => Some((m.data[0], true)),
                    _ => None,
                };
                let in_place = match (path.as_slice(), scalar) {
                    ([Access::Paren(args)], Some((x, b))) => self.assign_in_place(n, args, x, b)?,
                    _ => false,
                };
                let in_place = in_place || self.assign_dict_in_place(n, path, &v)?;
                if !in_place {
                    if let Err(v) = self.assign_element_in_place(n, path, v)? {
                        let cur = self.get_var(n).cloned();
                        let new = self.assign_path(cur, path, v)?;
                        self.set_var(n, new);
                    }
                }
                if print {
                    let d = self.display_result(n, &self.get_var(n).unwrap().clone());
                    self.print(&d);
                }
            }
        }
        Ok(())
    }

    /// `d(key) = v` on a dictionary variable that alone holds its dictionary, changed where
    /// it is instead of copied (building a dictionary in a loop). False when the general
    /// path must handle it.
    fn assign_dict_in_place(&mut self, name: &str, path: &[Access], v: &Value) -> Result<bool> {
        let [Access::Paren(args)] = path else { return Ok(false) };
        match self.get_var(name) {
            Some(val @ Value::Handle(h)) if Rc::strong_count(h) == 1 && crate::dict::of(val).is_some() => {}
            _ => return Ok(false),
        }
        let keys = self.eval_args(args)?;
        let Some(val) = self.get_var(name) else { return Ok(false) };
        match crate::dict::assign_in_place(val, &keys, v) {
            Some(r) => r.map(|_| true),
            None => Ok(false),
        }
    }

    /// `s.f = v` on a 1×1 struct variable that already has the field `f`, changed where
    /// it is (copied first only when another variable shares the struct). Gives the value
    /// back when the general path must handle it.
    fn set_field_in_place(&mut self, name: &str, f: &str, v: Operand) -> std::result::Result<(), Operand> {
        let Some(Value::Struct(st)) = self.var_mut(name) else { return Err(v) };
        // an object's property may have a set method, validation or restricted access
        let Some(k) = st.field_index(f).filter(|_| st.numel() == 1 && st.class.is_none()) else { return Err(v) };
        let slot = &mut Rc::make_mut(st).elems[0][k];
        match (slot, v) {
            (Value::Num(m), Operand::Real(x, false)) | (Value::Bool(m), Operand::Real(x, true)) if m.rows == 1 && m.cols == 1 => m.data[0] = x,
            (slot, v) => *slot = v.into_value(),
        }
        Ok(())
    }

    /// `x(i) = v` and `x(r, c) = v` for a real scalar v into a numeric variable, done in
    /// place: within bounds, or appending one element to a vector (`x(end + 1) = v`).
    /// Returns false (having changed nothing and run nothing with side effects) when the
    /// general path must handle it.
    fn assign_in_place(&mut self, name: &str, args: &[Expr], x: f64, rhs_bool: bool) -> Result<bool> {
        let (rows, cols) = match self.get_var(name) {
            // a logical stays logical only when a logical is stored
            Some(Value::Num(m)) if !m.is_nd() => (m.rows, m.cols),
            Some(Value::Bool(m)) if rhs_bool && !m.is_nd() => (m.rows, m.cols),
            _ => return Ok(false),
        };
        // the index is evaluated here and must not be evaluated again by the general path
        if !args.iter().all(|a| self.pure_index(a)) {
            return Ok(false);
        }
        let Subs::One(sub, n) = self.eval_subscripts(args, rows, cols)? else { return Ok(false) };
        let Some(Value::Num(m) | Value::Bool(m)) = self.var_mut(name) else { return Ok(false) };
        let len = m.data.len();
        match (n, sub) {
            (1, [k, _]) if k < len => m.data[k] = x,
            // growing a vector by one element (amortized: the elements grow by doubling)
            (1, [k, _]) if k == len && (m.rows == 1 || len == 0 && m.rows == 0) => {
                m.data.push(x);
                m.rows = 1;
                m.cols = len + 1;
            }
            (1, [k, _]) if k == len && m.cols == 1 => {
                m.data.push(x);
                m.rows = len + 1;
            }
            (2, [r, c]) if r < m.rows && c < m.cols => m.set(r, c, x),
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// One element of a cell, struct or integer array variable set where it is: `c{k} = v`,
    /// `c{k}(j) = v`, `c(k) = {v}`, `s(k).f = v`, `s(k).f.g(j) = v`, `x(k) = v`, and `c{end + 1} = v`
    /// on a cell vector. Without this every such assignment copied the whole array, so a
    /// loop filling one took time growing with the square of its length. The value comes
    /// back (with nothing changed) when the general path must handle it.
    fn assign_element_in_place(&mut self, name: &str, path: &[Access], v: Value) -> Result<std::result::Result<(), Value>> {
        let (Some(Access::Paren(args) | Access::Brace(args)), rest) = (path.first(), &path[1..]) else { return Ok(Err(v)) };
        let brace = matches!(path[0], Access::Brace(_));
        let mut is_struct = false;
        let (rows, cols, len) = match self.get_var(name) {
            Some(Value::Cell(c)) if !c.data.is_empty() => (c.rows, c.cols, c.data.len()),
            // object arrays take the general path, which checks the class of what goes in
            Some(Value::Struct(st)) if !brace && st.numel() > 0 && st.class.is_none() => {
                is_struct = true;
                (st.rows, st.cols, st.numel())
            }
            Some(Value::Typed(t)) if !brace && rest.is_empty() && t.exact.is_none() && !t.m.is_nd() && t.m.numel() > 0 => (t.m.rows, t.m.cols, t.m.numel()),
            _ => return Ok(Err(v)),
        };
        // a cell or struct value that is itself an array has dims beyond rows × cols
        if rows * cols != len {
            return Ok(Err(v));
        }
        // the index is evaluated here and must not be evaluated again by the general path
        if !args.iter().all(|a| self.pure_index(a)) {
            return Ok(Err(v));
        }
        let k = match self.eval_subscripts(args, rows, cols)? {
            Subs::One([k, _], 1) => k,
            Subs::One([r, c], 2) if r < rows && c < cols => r + c * rows,
            _ => return Ok(Err(v)),
        };
        // growing a cell vector by one, c{end + 1} = v, or a struct vector, s(end + 1).f = v
        let whole = is_struct && rest.is_empty() && matches!(&v, Value::Struct(n) if n.numel() == 1);
        let nd = matches!(self.get_var(name), Some(Value::Cell(c)) if !c.nd.is_empty()) || matches!(self.get_var(name), Some(Value::Struct(s)) if !s.nd.is_empty());
        let grow = !nd && k == len && (rows == 1 || cols == 1) && if brace { rest.is_empty() } else { is_struct && (whole || matches!(rest.first(), Some(Access::Field(_)))) };
        if k >= len && !grow {
            return Ok(Err(v));
        }
        match self.var_mut(name) {
            Some(Value::Cell(c)) => {
                let item = match (brace, v) {
                    (true, v) => v,
                    (false, Value::Cell(n)) if n.data.len() == 1 && rest.is_empty() => n.data[0].clone(),
                    (false, v) => return Ok(Err(v)),
                };
                let c = Rc::make_mut(c);
                if grow {
                    c.data.push(item);
                    if c.rows == 1 {
                        c.cols += 1;
                    } else {
                        c.rows += 1;
                    }
                    return Ok(Ok(()));
                }
                if rest.is_empty() {
                    c.data[k] = item;
                    return Ok(Ok(()));
                }
                // c{k}<rest> = v: the element comes out, is changed, and goes back
                let old = std::mem::replace(&mut c.data[k], containers::empty());
                let keep = old.clone();
                let (new, res) = match self.assign_path(Some(old), rest, item) {
                    Ok(new) => (new, Ok(Ok(()))),
                    Err(e) => (keep, Err(e)),
                };
                if let Some(Value::Cell(c)) = self.var_mut(name) {
                    Rc::make_mut(c).data[k] = new;
                }
                res
            }
            Some(Value::Struct(st)) => {
                // s(k) = t for a 1×1 struct t with the same fields, in any order
                if whole {
                    let Value::Struct(n) = &v else { return Ok(Err(v)) };
                    if n.fields.len() != st.fields.len() {
                        return Ok(Err(v));
                    }
                    let Some(elem) = st.fields.iter().map(|f| n.get(0, f).cloned()).collect::<Option<Vec<Value>>>() else { return Ok(Err(v)) };
                    let st = Rc::make_mut(st);
                    if grow {
                        st.elems.push(elem);
                        if st.rows == 1 {
                            st.cols += 1;
                        } else {
                            st.rows += 1;
                        }
                    } else {
                        st.elems[k] = elem;
                    }
                    return Ok(Ok(()));
                }
                // s(k).f<rest> = v; a new field is added to every element first, and a new
                // element (s(end + 1).f = v) is added at the end with every field empty
                let [Access::Field(f), rest @ ..] = rest else { return Ok(Err(v)) };
                if st.class.is_some() {
                    return Ok(Err(v));
                }
                let st = Rc::make_mut(st);
                let added = st.field_index(f).is_none();
                if added {
                    st.fields.push(f.clone());
                    st.elems.iter_mut().for_each(|e| e.push(containers::empty()));
                }
                let fi = st.field_index(f).unwrap_or_default();
                if grow {
                    st.elems.push(st.blank());
                    if st.rows == 1 {
                        st.cols += 1;
                    } else {
                        st.rows += 1;
                    }
                }
                let old = std::mem::replace(&mut st.elems[k][fi], containers::empty());
                let keep = old.clone();
                let result = self.assign_path(Some(old), rest, v);
                let Some(Value::Struct(st)) = self.var_mut(name) else { return result.map(|_| Ok(())) };
                let st = Rc::make_mut(st);
                match result {
                    Ok(new) => {
                        st.elems[k][fi] = new;
                        Ok(Ok(()))
                    }
                    Err(e) => {
                        // the variable is left as it was
                        if grow {
                            st.elems.pop();
                            if st.rows == 1 {
                                st.cols -= 1;
                            } else {
                                st.rows -= 1;
                            }
                        }
                        if added {
                            st.fields.pop();
                            st.elems.iter_mut().for_each(|e| {
                                e.pop();
                            });
                        } else if !grow {
                            st.elems[k][fi] = keep;
                        }
                        Err(e)
                    }
                }
            }
            Some(Value::Typed(t)) => {
                let x = match &v {
                    Value::Num(m) | Value::Bool(m) if m.is_scalar() => m.data[0],
                    Value::Typed(n) if n.m.is_scalar() && n.class == t.class && n.exact.is_none() => n.m.data[0],
                    _ => return Ok(Err(v)),
                };
                let t = Rc::make_mut(t);
                t.m.data[k] = t.class.convert(x);
                Ok(Ok(()))
            }
            _ => Ok(Err(v)),
        }
    }

    /// Can `e` be evaluated twice without anyone noticing? Numbers, variables, `end`, `:`,
    /// arithmetic and indexing into variables are; function calls are not.
    fn pure_index(&mut self, e: &Expr) -> bool {
        match e {
            Expr::At(_, a) | Expr::Unary(_, a) | Expr::Transpose(a) | Expr::DotTranspose(a) => self.pure_index(a),
            Expr::Num(_) | Expr::End | Expr::Colon => true,
            Expr::Ident(n) => self.get_var(n).is_some(),
            Expr::Binary(_, a, b) => self.pure_index(a) && self.pure_index(b),
            Expr::Range(a, s, b) => self.pure_index(a) && s.as_deref().is_none_or(|s| self.pure_index(s)) && self.pure_index(b),
            Expr::Call(f, args) => {
                let Expr::Ident(n) = f.strip() else { return false };
                let callee_ok = match self.get_var(n) {
                    Some(v) => matches!(v, Value::Num(_) | Value::Bool(_)),
                    // a pure builtin, not shadowed by a function of the user's
                    None => PURE.contains(&n.as_str()) && self.builtins.contains_key(n.as_str()) && self.find_user_function(n).is_none(),
                };
                callee_ok && args.iter().all(|a| self.pure_index(a))
            }
            _ => false,
        }
    }

    /// `clear x`: removes the variable, or this workspace's link to a global or persistent one.
    pub fn clear_var(&mut self, name: &str) {
        let frame = self.frames.last_mut().unwrap();
        frame.vars.remove(name);
        frame.links.remove(name);
    }
    /// `clear global`: forget every global value and link.
    pub(crate) fn clear_globals(&mut self) {
        self.globals.clear();
        for f in &mut self.frames {
            f.links.retain(|_, l| *l != Link::Global);
        }
    }
    /// `clear functions` / `clear all`: forget persistent values.
    pub(crate) fn clear_persistents(&mut self) {
        self.persistents.clear();
    }
    /// Declare `name` global in the current workspace (`global x`). A global that has no
    /// value yet starts as []; a local variable of that name is replaced by the global.
    pub(crate) fn declare_global(&mut self, name: &str) {
        self.globals.entry(name.to_string()).or_insert_with(crate::containers::empty);
        let frame = self.frames.last_mut().unwrap();
        frame.vars.remove(name);
        frame.links.insert(name.to_string(), Link::Global);
    }
    /// Declare `name` persistent in the running function (`persistent n`): it keeps its
    /// value between calls and starts as [].
    pub(crate) fn declare_persistent(&mut self, name: &str) -> Result<()> {
        let frame = self.frames.last_mut().unwrap();
        if frame.func.is_none() {
            return Err(Error::msg("persistent variables can only be declared inside a function").hint("use a global variable, or a plain variable in a script"));
        }
        let f = frame.func_key();
        if frame.vars.contains_key(name) {
            return Err(Error::msg(format!("`{name}` already has a value in this function; declare it persistent before using it")));
        }
        frame.links.insert(name.to_string(), Link::Persistent);
        self.persistents.entry((f, name.to_string())).or_insert_with(crate::containers::empty);
        Ok(())
    }
    /// Names declared global in the current workspace.
    pub(crate) fn global_names(&self) -> Vec<String> {
        let mut v: Vec<String> = self.frames.last().unwrap().links.iter().filter(|(_, l)| **l == Link::Global).map(|(n, _)| n.clone()).collect();
        v.sort();
        v
    }
    /// Run `f` with the workspace `level` frames below the current one as the current
    /// workspace (`evalin("caller", …)`); `None` for the base workspace.
    pub(crate) fn in_workspace<T>(&mut self, level: Option<usize>, f: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        let n = self.frames.len();
        let target = match level {
            None => 0,
            Some(k) => n.checked_sub(1 + k).ok_or_else(|| Error::msg("there is no caller workspace here").hint("evalin(\"caller\", …) works inside a function"))?,
        };
        let above = self.frames.split_off(target + 1);
        let r = f(self);
        self.frames.truncate(target + 1);
        self.frames.extend(above);
        r
    }
    /// Workspace variables, sorted by name.
    pub fn variables(&self) -> Vec<(String, Value)> {
        let frame = self.frames.last().unwrap();
        let mut v: Vec<_> = frame.vars.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        v.extend(frame.links.keys().filter_map(|k| self.lookup(frame, k).map(|v| (k.clone(), v.clone()))));
        v.sort_by(|a, b| a.0.cmp(&b.0));
        v
    }

    // ---------------- statements ----------------

    fn exec_block(&mut self, stmts: &[Stmt]) -> Result<Flow> {
        // every loop iteration enters its body, even an empty one
        self.check_interrupt()?;
        for s in stmts {
            let r = self.exec(s);
            // an onCleanup object that went in this statement runs its function now
            if crate::cleanup::pending() {
                crate::cleanup::run(self);
            }
            match r.map_err(|e| e.at_line(s.line))? {
                Flow::Normal => {}
                f => return Ok(f),
            }
        }
        Ok(Flow::Normal)
    }

    fn exec(&mut self, s: &Stmt) -> Result<Flow> {
        match &s.kind {
            StmtKind::Expr(e) => {
                // A bare call like `disp(x)` may return nothing.
                // nargout = 0 lets functions like `step(G)` plot instead of returning.
                let vals = self.eval_multi(e, 0)?;
                if let Some(v) = vals.into_iter().next() {
                    let var_name = match e.strip() {
                        Expr::Ident(n) if self.get_var(n).is_some() => Some(n.clone()),
                        _ => None,
                    };
                    let is_var = var_name.is_some();
                    let name = var_name.unwrap_or_else(|| "ans".into());
                    if !is_var {
                        self.set_var("ans", v.clone());
                    }
                    if s.print {
                        let d = self.display_result(&name, &v);
                        self.print(&d);
                    }
                }
            }
            StmtKind::Assign(lvs, rhs) => {
                if let [lv @ (LValue::Var(_) | LValue::Path(..))] = lvs.as_slice() {
                    self.assign_single(lv, rhs, s.print)?;
                    return Ok(Flow::Normal);
                }
                let vals = if lvs.len() == 1 {
                    vec![self.eval_expr(rhs)?]
                } else {
                    let v = self.eval_multi(rhs, lvs.len())?;
                    if v.len() < lvs.iter().filter(|l| !matches!(l, LValue::Ignore)).count() {
                        return Err(Error::msg(format!("Expected {} outputs but got {}", lvs.len(), v.len())));
                    }
                    v
                };
                for (lv, v) in lvs.iter().zip(vals) {
                    self.assign_one(lv, v, s.print)?;
                }
            }
            StmtKind::OpAssign(lv, value) => self.op_assign(lv, value, s.print)?,
            StmtKind::If(arms, els) => {
                for (cond, body) in arms {
                    if self.eval_cond(cond)? {
                        return self.exec_block(body);
                    }
                }
                if let Some(b) = els {
                    return self.exec_block(b);
                }
            }
            StmtKind::For(var, range, body) => {
                // `for k = a:s:b` counts without building the range (integer ranges
                // are built, so the loop variable keeps their class)
                if let Expr::Range(a, st, b) = range.strip() {
                    let a = self.eval_expr(a)?;
                    let st = match st {
                        Some(e) => Some(self.eval_expr(e)?),
                        None => None,
                    };
                    let b = self.eval_expr(b)?;
                    if let Some(c) = range_class(&a, st.as_ref(), &b)? {
                        let r = make_range(a.as_scalar()?, st.as_ref().map_or(Ok(1.0), Value::as_scalar)?, b.as_scalar()?)?;
                        let Value::Typed(t) = crate::numtype::typed(c, &r) else { unreachable!() };
                        for k in 0..t.m.data.len() {
                            self.set_var(var, crate::numtype::rewrap(&t, Matrix::scalar(t.m.data[k])));
                            match self.exec_block(body)? {
                                Flow::Break => break,
                                Flow::Return => return Ok(Flow::Return),
                                _ => {}
                            }
                        }
                        return Ok(Flow::Normal);
                    }
                    let (a, st, b) = (a.as_scalar()?, st.as_ref().map_or(Ok(1.0), Value::as_scalar)?, b.as_scalar()?);
                    // the values are made one at a time: `for k = 1:1e12 … break` needs no memory
                    let c = Colon::new(a, st, b);
                    if c.len() == 0 {
                        // MATLAB leaves an empty loop variable
                        self.set_var(var, Value::Num(Matrix::zeros(1, 0)));
                    }
                    for i in 0..c.len() {
                        self.store_scalar(var, c.at(i), false);
                        match self.exec_block(body)? {
                            Flow::Break => break,
                            Flow::Return => return Ok(Flow::Return),
                            _ => {}
                        }
                    }
                    return Ok(Flow::Normal);
                }
                let r = self.eval_expr(range)?;
                // a matrix: one column at a time, made as the loop gets there
                if let Value::Num(m) | Value::Bool(m) = &r {
                    for c in 0..m.cols {
                        self.set_var(var, Value::Num(Matrix::col_vec((0..m.rows).map(|r| m.get(r, c)).collect())));
                        match self.exec_block(body)? {
                            Flow::Break => break,
                            Flow::Return => return Ok(Flow::Return),
                            _ => {}
                        }
                    }
                    return Ok(Flow::Normal);
                }
                let items: Vec<Value> = match &r {
                    Value::Num(_) | Value::Bool(_) => unreachable!(),
                    Value::Typed(t) => (0..t.m.cols)
                        .map(|c| crate::numtype::restructure(t, |m| Ok(Matrix::col_vec((0..m.rows).map(|r| m.get(r, c)).collect()))))
                        .collect::<Result<_>>()?,
                    Value::Sparse(sp) => (0..sp.cols).map(|c| crate::sparse::cmds::index(sp, &[Idx::All, Idx::List(vec![c], vec![1, 1])])).collect::<Result<_>>()?,
                    Value::SparseComplex(z) => (0..z.cols()).map(|c| crate::sparse::complex::index(z, &[Idx::All, Idx::List(vec![c], vec![1, 1])])).collect::<Result<_>>()?,
                    Value::Char(s) => s.chars().map(|c| Value::Char(c.to_string())).collect(),
                    // a character matrix: one column at a time, like a matrix
                    Value::CharMat(m) => (0..m.cols).map(|c| crate::value::char_value(&Matrix::col_vec((0..m.rows).map(|r| m.get(r, c)).collect()))).collect(),
                    // a string scalar is one element
                    Value::Str(_) => vec![r.clone()],
                    Value::Strs(a) => (0..a.cols)
                        .map(|c| crate::strings::value(a.rows, 1, (0..a.rows).map(|r| a.get(r, c).to_string()).collect()))
                        .collect(),
                    Value::Func(_) => return Err(Error::msg("Cannot iterate over a function handle")),
                    Value::Handle(_) => return Err(Error::msg(format!("Cannot iterate over a {}", r.type_name())).hint("loop over its keys: for k = keys(m)")),
                    Value::Sys(_) => return Err(Error::msg("Cannot iterate over a system")),
                    Value::Table(_) => {
                        return Err(Error::msg("Cannot iterate over a table").hint("loop over row numbers: for k = 1:height(T)"))
                    }
                    Value::Sym(m) => (0..m.cols)
                        .map(|c| crate::symbolic::sym_val(numera_sym::SymMatrix::new(m.rows, 1, (0..m.rows).map(|r| m.get(r, c).clone()).collect())))
                        .collect(),
                    Value::Cell(c) => (0..c.cols)
                        .map(|col| cell_val(CellArray::column((0..c.rows).map(|r| c.get(r, col).clone()).collect())))
                        .collect(),
                    Value::Struct(st) => (0..st.numel()).map(|k| struct_val(st.element(k))).collect(),
                    Value::Complex(z) => {
                        let col = |m: &Matrix, c: usize| Matrix::col_vec((0..m.rows).map(|r| m.get(r, c)).collect());
                        (0..z.re.cols).map(|c| crate::complex::complex_val(col(&z.re, c), col(&z.im, c))).collect()
                    }
                    Value::Time(t) => (0..t.secs.cols)
                        .map(|c| t.with_secs(Matrix::col_vec((0..t.secs.rows).map(|r| t.secs.get(r, c)).collect())))
                        .collect(),
                    Value::Quantity(q) => (0..q.value.cols)
                        .map(|c| crate::units::quantity(Matrix::col_vec((0..q.value.rows).map(|r| q.value.get(r, c)).collect()), q.unit.clone()))
                        .collect(),
                };
                for it in items {
                    self.set_var(var, it);
                    match self.exec_block(body)? {
                        Flow::Break => break,
                        Flow::Return => return Ok(Flow::Return),
                        _ => {}
                    }
                }
            }
            StmtKind::Switch(subject, cases, otherwise) => {
                let v = self.eval_expr(subject)?;
                for (case, body) in cases {
                    let c = self.eval_expr(case)?;
                    if case_matches(&v, &c) {
                        return self.exec_block(body);
                    }
                }
                if let Some(b) = otherwise {
                    return self.exec_block(b);
                }
            }
            StmtKind::Try(body, var, handler) => {
                let depth = (self.frames.len(), self.depth, self.end_ctx.len());
                match self.exec_block(body) {
                    Ok(flow) => return Ok(flow),
                    // a stop is not an error of the code: `catch` does not get it
                    Err(e) if self.interrupted() => return Err(e),
                    Err(e) => {
                        // an error deep inside calls has already unwound their frames;
                        // this guards the bookkeeping anyway
                        self.frames.truncate(depth.0);
                        self.depth = depth.1;
                        self.end_ctx.truncate(depth.2);
                        self.last_error = e.full_message();
                        if let Some(n) = var {
                            self.set_var(n, error_struct(&e));
                        }
                        return self.exec_block(handler);
                    }
                }
            }
            StmtKind::DoUntil(body, cond) => loop {
                match self.exec_block(body)? {
                    Flow::Break => break,
                    Flow::Return => return Ok(Flow::Return),
                    _ => {}
                }
                if self.eval_cond(cond)? {
                    break;
                }
            },
            StmtKind::Unwind(body, cleanup) => {
                let depth = (self.frames.len(), self.depth, self.end_ctx.len());
                let r = self.exec_block(body);
                if r.is_err() {
                    self.frames.truncate(depth.0);
                    self.depth = depth.1;
                    self.end_ctx.truncate(depth.2);
                }
                // a stopped body still gets its cleanup, which a second stop can end
                let stopped = self.interrupted();
                if stopped {
                    self.interrupt.store(false, std::sync::atomic::Ordering::Relaxed);
                }
                let c = self.exec_block(cleanup);
                if stopped {
                    self.interrupt.store(true, std::sync::atomic::Ordering::Relaxed);
                    c?;
                    return r;
                }
                // the cleanup's own error or break/return wins; otherwise the body's outcome stands
                match c? {
                    Flow::Normal => return r,
                    f => return Ok(f),
                }
            }
            StmtKind::While(cond, body) => {
                while self.eval_cond(cond)? {
                    match self.exec_block(body)? {
                        Flow::Break => break,
                        Flow::Return => return Ok(Flow::Return),
                        _ => {}
                    }
                }
            }
            StmtKind::Break => return Ok(Flow::Break),
            StmtKind::Continue => return Ok(Flow::Continue),
            StmtKind::Return => return Ok(Flow::Return),
            StmtKind::Classdef(c) => {
                let origin = self.origins.last().cloned();
                self.define_class(c, origin, None, false)?;
            }
            StmtKind::Function(f) => {
                self.functions.insert(f.name.clone(), f.clone());
                if let Some(o) = self.origins.last() {
                    self.func_origins.insert(f.name.clone(), o.clone());
                }
            }
        }
        Ok(Flow::Normal)
    }

    // ---------------- expressions ----------------

    pub fn eval_expr(&mut self, e: &Expr) -> Result<Value> {
        if !self.assumptions_active {
            return self.with_assumptions(|it| it.eval_expr(e));
        }
        // the common nodes without the Vec that eval_multi returns
        match e {
            Expr::At(col, inner) => return self.eval_expr(inner).map_err(|err| err.at_col(*col)),
            Expr::Num(v) => return Ok(Value::scalar(*v)),
            Expr::Ident(n) => {
                if let Some(v) = self.get_var(n) {
                    return Ok(v.clone());
                }
            }
            Expr::Binary(..) | Expr::Unary(..) => return Ok(self.eval_operand(e)?.into_value()),
            _ => {}
        }
        first_value(self.eval_multi(e, 1)?)
    }

    /// Evaluate `e`, keeping a real scalar result as a plain number: arithmetic,
    /// comparisons and element reads on scalars then allocate nothing along the way.
    /// Every node is evaluated exactly once, as [`Self::eval_expr`] would.
    pub(crate) fn eval_operand(&mut self, e: &Expr) -> Result<Operand> {
        Ok(match e {
            Expr::At(col, inner) => return self.eval_operand(inner).map_err(|err| err.at_col(*col)),
            Expr::Num(v) => Operand::Real(*v, false),
            Expr::End => match self.end_ctx.last() {
                Some(&n) => Operand::Real(n as f64, false),
                None => Operand::from(self.eval_expr(e)?),
            },
            Expr::Ident(n) => match self.get_var(n) {
                Some(Value::Num(m)) if m.rows == 1 && m.cols == 1 => Operand::Real(m.data[0], false),
                Some(Value::Bool(m)) if m.rows == 1 && m.cols == 1 => Operand::Real(m.data[0], true),
                Some(v) => Operand::Val(v.clone()),
                None => Operand::from(self.eval_expr(e)?),
            },
            Expr::Binary(BinOp::AndAnd, a, b) => Operand::Real((self.eval_cond(a)? && self.eval_cond(b)?) as u8 as f64, true),
            Expr::Binary(BinOp::OrOr, a, b) => Operand::Real((self.eval_cond(a)? || self.eval_cond(b)?) as u8 as f64, true),
            Expr::Binary(op, a, b) => {
                // a long left-associative chain (`1 + 2 + … + n`) is walked in a loop, not
                // by recursion, so it cannot overflow the stack
                if left_spine(a) >= 32 {
                    return self.eval_chain(e);
                }
                let x = self.eval_operand(a)?;
                let y = self.eval_operand(b)?;
                self.combine(*op, x, y)?
            }
            Expr::Unary(op, a) => match (op, self.eval_operand(a)?) {
                (UnOp::Neg, Operand::Real(p, _)) => Operand::Real(-p, false),
                (UnOp::Not, Operand::Real(p, _)) if !p.is_nan() => Operand::Real((p == 0.0) as u8 as f64, true),
                (UnOp::Plus, r @ Operand::Real(..)) => r,
                (op, Operand::Val(v)) if crate::classes::is_object(&v) => Operand::from(self.object_unary(*op, v)?),
                (op, v) => Operand::from(crate::alloc::guard(|| unary(*op, v.into_value()))?),
            },
            // `s.f` of a 1×1 struct variable, read where it is
            Expr::Field(base, f)
                if matches!(base.strip(), Expr::Ident(n) if matches!(self.get_var(n), Some(Value::Struct(st)) if st.numel() == 1 && st.field_index(f).is_some()
                    && st.class.as_deref().is_none_or(|c| !self.guarded_class(c)))) =>
            {
                let Expr::Ident(n) = base.strip() else { unreachable!() };
                let Some(Value::Struct(st)) = self.get_var(n) else { unreachable!() };
                match st.get(0, f) {
                    Some(Value::Num(m)) if m.rows == 1 && m.cols == 1 => Operand::Real(m.data[0], false),
                    Some(Value::Bool(m)) if m.rows == 1 && m.cols == 1 => Operand::Real(m.data[0], true),
                    Some(v) => Operand::Val(v.clone()),
                    None => unreachable!(),
                }
            }
            Expr::Call(callee, args) => match callee.strip() {
                Expr::Ident(name) => match self.index_var(name, args)? {
                    Some(op) => op,
                    None => match self.scalar_builtin(name, args)? {
                        Some(op) => op,
                        None => match self.get_var(name) {
                            // `f(x)` of an anonymous function variable: its body as an operand
                            Some(Value::Func(f)) => {
                                let f = f.clone();
                                let a = self.eval_args(args)?;
                                self.call_anon_operand(&f, a)?
                            }
                            Some(_) => Operand::from(self.eval_expr(e)?),
                            // builtins that see their arguments' names, and user functions (which may
                            // ask inputname), take the general path
                            None if WANTS_INPUT_NAMES.contains(&name.as_str()) || !self.has_builtin(name) => Operand::from(self.eval_expr(e)?),
                            None => {
                                let a = self.eval_args(args)?;
                                // a method that shares a builtin's name may ask inputname
                                let saved = if a.iter().any(crate::classes::is_object) {
                                    let names = arg_names(args, a.len());
                                    Some(self.pending_arg_names.replace((name.clone(), names)))
                                } else {
                                    None
                                };
                                let out = self.call_named(name, a, 1);
                                if let Some(saved) = saved {
                                    self.pending_arg_names = saved;
                                }
                                let mut out = out?;
                                let v = (!out.is_empty()).then(|| out.swap_remove(0));
                                self.spare.keep_args(out);
                                Operand::from(v.ok_or_else(no_value)?)
                            }
                        },
                    },
                },
                _ => Operand::from(self.eval_expr(e)?),
            },
            _ => Operand::from(self.eval_expr(e)?),
        })
    }

    /// `x op y` on two operands.
    fn combine(&mut self, op: BinOp, x: Operand, y: Operand) -> Result<Operand> {
        if let (Operand::Real(p, _), Operand::Real(q, _)) = (&x, &y) {
            if let Some((r, is_bool)) = scalar_op(op, *p, *q) {
                return Ok(Operand::Real(r, is_bool));
            }
        }
        let obj = |o: &Operand| matches!(o, Operand::Val(v) if crate::classes::is_object(v));
        if obj(&x) || obj(&y) {
            return Ok(Operand::from(self.object_binary(op, x.into_value(), y.into_value())?));
        }
        Ok(Operand::from(crate::alloc::guard(|| binary(op, &x.into_value(), &y.into_value()))?))
    }

    /// A left-associative chain of binary operations, evaluated left to right in a loop.
    fn eval_chain(&mut self, e: &Expr) -> Result<Operand> {
        // the right operands from the outermost in, each with the column of its operation
        let mut steps: Vec<(Option<usize>, BinOp, &Expr)> = Vec::new();
        let (mut node, mut col) = (e, None);
        loop {
            match node {
                Expr::At(c, inner) if matches!(**inner, Expr::Binary(op, ..) if !matches!(op, BinOp::AndAnd | BinOp::OrOr)) => {
                    col = Some(*c);
                    node = inner;
                }
                Expr::Binary(op, a, b) if !matches!(op, BinOp::AndAnd | BinOp::OrOr) => {
                    steps.push((col.take(), *op, b));
                    node = a;
                }
                _ => break,
            }
        }
        let mut acc = self.eval_operand(node)?;
        for (col, op, b) in steps.into_iter().rev() {
            let at = |err: Error| match col {
                Some(c) => err.at_col(c),
                None => err,
            };
            let y = self.eval_operand(b).map_err(at)?;
            acc = self.combine(op, acc, y).map_err(at)?;
        }
        Ok(acc)
    }

    /// `abs(x)`, `max(a, b)`, `mod(a, b)`, … on real scalars, computed directly instead of
    /// through the builtin's matrix code. `None` (nothing evaluated) when `name` is not such
    /// a builtin here: a variable, a user function or a function file of that name wins, as
    /// in [`Self::call_named`]. Once the arguments are evaluated, any that is not a real
    /// scalar, or a result outside the reals (`sqrt(-1)`), goes to the builtin itself.
    fn scalar_builtin(&mut self, name: &str, args: &[Expr]) -> Result<Option<Operand>> {
        let Some(f) = scalar_fn(name, args.len()) else { return Ok(None) };
        // arguments that may stand for several values (`c{:}`, `s.f`) take the general path
        if args.iter().any(|a| matches!(a.strip(), Expr::Colon | Expr::CellIndex(..) | Expr::Field(..) | Expr::DynField(..))) {
            return Ok(None);
        }
        let shadowed = self.get_var(name).is_some()
            || matches!(self.local_scopes.last(), Some(Some(scope)) if scope.contains_key(name))
            || self.functions.contains_key(name)
            || self.find_file(name).is_some();
        if shadowed {
            return Ok(None);
        }
        let p = self.eval_operand(&args[0])?;
        let q = match args.get(1) {
            Some(a) => Some(self.eval_operand(a)?),
            None => None,
        };
        let direct = match (&f, &p, &q) {
            (ScalarFn::One(f), Operand::Real(x, _), None) => f(*x),
            (ScalarFn::Two(f), Operand::Real(x, _), Some(Operand::Real(y, _))) => f(*x, *y),
            _ => None,
        };
        if let Some(r) = direct {
            return Ok(Some(Operand::Real(r, false)));
        }
        let vals: Vec<Value> = std::iter::once(p).chain(q).map(Operand::into_value).collect();
        let out = self.call_named(name, vals, 1)?;
        let v = out.into_iter().next().ok_or_else(|| Error::msg("Expression produced no value").hint("this function does not return anything"))?;
        Ok(Some(Operand::from(v)))
    }

    /// The truth of a condition (`if`, `while`, `until`, `&&`, `||`): non-empty and all
    /// non-zero.
    fn eval_cond(&mut self, e: &Expr) -> Result<bool> {
        Ok(match self.eval_operand(e)? {
            Operand::Real(x, _) => x != 0.0,
            Operand::Val(v) => v.is_true(),
        })
    }

    /// `name = x` for a real scalar: written into the variable's own storage when it
    /// already holds a scalar of the same kind, so no allocation is needed.
    fn store_scalar(&mut self, name: &str, x: f64, is_bool: bool) {
        match self.var_mut(name) {
            Some(Value::Num(m)) if !is_bool && m.rows == 1 && m.cols == 1 => m.data[0] = x,
            Some(Value::Bool(m)) if is_bool && m.rows == 1 && m.cols == 1 => m.data[0] = x,
            _ => self.set_var(name, Operand::Real(x, is_bool).into_value()),
        }
    }

    fn eval_multi(&mut self, e: &Expr, nargout: usize) -> Result<Vec<Value>> {
        Ok(vec![match e {
            Expr::At(col, inner) => return self.eval_multi(inner, nargout).map_err(|err| err.at_col(*col)),
            Expr::Num(v) => Value::scalar(*v),
            Expr::Imag(v) => crate::complex::complex_val(Matrix::scalar(0.0), Matrix::scalar(*v)),
            Expr::Str(s) => Value::Char(s.clone()),
            Expr::DStr(s) => Value::Str(s.clone()),
            Expr::Ident(n) => {
                if let Some(v) = self.get_var(n) {
                    v.clone()
                } else {
                    return self.call_named(n, vec![], nargout);
                }
            }
            Expr::Colon => return Err(Error::msg("`:` can only be used inside an index")),
            Expr::End => Value::scalar(
                *self.end_ctx.last().ok_or_else(|| Error::msg("`end` can only be used inside an index"))? as f64,
            ),
            Expr::Matrix(rows) => self.build_matrix(rows)?,
            Expr::Range(a, step, b) => {
                let a = self.eval_expr(a)?;
                let s = match step {
                    Some(s) => Some(self.eval_expr(s)?),
                    None => None,
                };
                let b = self.eval_expr(b)?;
                let class = range_class(&a, s.as_ref(), &b)?;
                let r = make_range(a.as_scalar()?, s.as_ref().map_or(Ok(1.0), Value::as_scalar)?, b.as_scalar()?)?;
                match class {
                    Some(c) => crate::numtype::typed(c, &r),
                    None => Value::Num(r),
                }
            }
            Expr::Binary(..) | Expr::Unary(..) => self.eval_operand(e)?.into_value(),
            Expr::Transpose(a) | Expr::DotTranspose(a) => match self.eval_expr(a)? {
                Value::Bool(m) => Value::Bool(m.transpose()),
                Value::Sym(m) => crate::symbolic::transpose(&m),
                Value::Strs(s) => crate::strings::transpose(&s),
                Value::Complex(z) => {
                    // `'` conjugates, `.'` does not
                    let im = z.im.transpose();
                    let im = if matches!(e, Expr::Transpose(_)) { im.map(|x| -x) } else { im };
                    crate::complex::complex_val(z.re.transpose(), im)
                }
                Value::Time(t) => t.with_secs(t.secs.transpose()),
                v if crate::calendar::of(&v).is_some() => crate::calendar::transpose(&v).expect("calendar duration"),
                v if crate::data::categorical::of(&v).is_some() => crate::data::categorical::transpose(&v).expect("categorical"),
                v @ (Value::Cell(_) | Value::Struct(_)) if v.dims().len() > 2 => {
                    return Err(Error::msg("Transpose is not defined for arrays with more than two dimensions").hint("use permute(A, [2 1 3]) to swap the first two dimensions"))
                }
                Value::Cell(c) => Value::Cell(Rc::new(c.transpose())),
                Value::Struct(s) => Value::Struct(Rc::new(s.transpose())),
                Value::Quantity(q) => Value::Quantity(Rc::new(crate::units::Quantity { value: q.value.transpose(), unit: q.unit.clone() })),
                // a char stays a char: 'abc'' is a 3×1 column of characters
                v @ (Value::Char(_) | Value::CharMat(_)) => crate::value::char_value(&v.to_matrix()?.transpose()),
                v if v.dims().len() > 2 => return Err(Error::msg("Transpose is not defined for arrays with more than two dimensions").hint("use permute(A, [2 1 3]) to swap the first two dimensions")),
                Value::Typed(t) => crate::numtype::restructure(&t, |m| Ok(m.transpose()))?,
                Value::Sparse(sp) => crate::sparse::value(sp.transpose()),
                Value::SparseComplex(z) => z.transpose(matches!(e, Expr::Transpose(_))),
                v => Value::Num(v.to_matrix()?.transpose()),
            },
            Expr::Call(callee, args) => {
                if let Expr::Ident(name) = callee.strip() {
                    // x(k) on a numeric variable: index it where it is, without copying x
                    if let Some(op) = self.index_var(name, args)? {
                        return Ok(vec![op.into_value()]);
                    }
                    if let Some(v) = self.get_var(name).cloned() {
                        if let Value::Func(f) = &v {
                            let a = self.eval_args(args)?;
                            return self.call_function(f, a, nargout);
                        }
                        if let Some(o) = crate::handles::object_of(&v) {
                            if o.0.callable() {
                                let a = self.eval_args(args)?;
                                if let Some(out) = o.0.call(self, a, nargout) {
                                    return out;
                                }
                            }
                            return Ok(vec![self.index_object(name, &o, args)?]);
                        }
                        return Ok(vec![self.index_value(&v, args)?]);
                    }
                    let a = self.eval_args(args)?;
                    if WANTS_INPUT_NAMES.contains(&name.as_str()) {
                        // names by position, unless a cs-list changed the number of arguments
                        let names = if a.len() == args.len() {
                            args.iter().map(|e| if let Expr::Ident(n) = e.strip() { Some(n.clone()) } else { None }).collect()
                        } else {
                            vec![None; a.len()]
                        };
                        self.input_names = names;
                        let out = self.call_named(name, a, nargout);
                        self.input_names.clear();
                        return out;
                    }
                    // a user function or a method (it may share a builtin's name) may ask
                    // inputname for these names
                    if !self.has_builtin(name) || a.iter().any(crate::classes::is_object) {
                        let names = arg_names(args, a.len());
                        let saved = self.pending_arg_names.replace((name.clone(), names));
                        let out = self.call_named(name, a, nargout);
                        self.pending_arg_names = saved;
                        return out;
                    }
                    return self.call_named(name, a, nargout);
                }
                if let Expr::Field(base, name) = callee.strip() {
                    // a builtin with a package name, matlab.lang.makeValidName(x), when the
                    // first part is not a variable
                    if dotted_root(callee).is_some_and(|root| self.dotted_roots.iter().any(|r| r == root) && self.get_var(root).is_none()) {
                        if let Some(full) = dotted_name(callee).filter(|full| self.has_builtin(full)) {
                            let a = self.eval_args(args)?;
                            return self.call_named(&full, a, nargout);
                        }
                    }
                    if self.is_package(base, "containers") && name == "Map" {
                        let a = self.eval_args(args)?;
                        return self.call_named("containers.Map", a, nargout);
                    }
                    // Name.method(args) of a class
                    if let Expr::Ident(class) = base.strip() {
                        if self.get_var(class).is_none() && !self.classes.is_empty() || self.get_var(class).is_none() && self.find_file(class).is_some() {
                            let a = self.eval_args(args)?;
                            if let Some(out) = self.class_member(class, name, Some(a), nargout)? {
                                return Ok(out);
                            }
                        }
                    }
                    let b = self.eval_expr(base)?;
                    if crate::classes::is_object(&b) {
                        if let Some(mut out) = self.object_get(&b, name)? {
                            if out.len() != 1 {
                                return Err(Error::msg(format!("`.{name}(…)` needs one object, not an array of {}", out.len())));
                            }
                            return Ok(vec![self.index_value(&out.swap_remove(0), args)?]);
                        }
                    }
                    if matches!(&b, Value::Struct(st) if st.class.is_some() && st.field_index(name).is_none()) {
                        let a = self.eval_args(args)?;
                        // obj.f(x) is f(obj, x): inputname may ask for both names
                        let names = method_arg_names(base, args, a.len() + 1);
                        let saved = self.pending_arg_names.replace((name.clone(), names));
                        let out = self.object_member(&b, name, a, nargout);
                        self.pending_arg_names = saved;
                        return out;
                    }
                    if let Value::Handle(h) = &b {
                        // h.prop(args) indexes a property; h.method(args) calls method(h, args)
                        if let Some(p) = self.colorbar_property(&b, name) {
                            return Ok(vec![self.index_value(&p?, args)?]);
                        }
                        if let Some(p) = crate::handles::property(&h.borrow(), name) {
                            return Ok(vec![self.index_value(&p, args)?]);
                        }
                        let mut a = vec![b.clone()];
                        a.extend(self.eval_args(args)?);
                        let names = method_arg_names(base, args, a.len());
                        let saved = self.pending_arg_names.replace((name.clone(), names));
                        let out = self.call_named(name, a, nargout);
                        self.pending_arg_names = saved;
                        return out;
                    }
                    let v = self.field_value(&b, name)?;
                    if let Value::Func(f) = &v {
                        let a = self.eval_args(args)?;
                        return self.call_function(f, a, nargout);
                    }
                    return Ok(vec![self.index_value(&v, args)?]);
                }
                let v = self.eval_expr(callee)?;
                if let Value::Func(f) = &v {
                    let a = self.eval_args(args)?;
                    return self.call_function(f, a, nargout);
                }
                self.index_value(&v, args)?
            }
            Expr::AnonFn(params, body) => {
                let mut captured = HashMap::new();
                collect_idents(body, &mut |n| {
                    if !params.iter().any(|p| p == n) {
                        if let Some(v) = self.get_var(n) {
                            captured.insert(n.to_string(), v.clone());
                        }
                    }
                });
                Value::Func(Rc::new(Function::Anon { params: params.clone(), body: body.clone(), captured: Rc::new(captured), tape: None }))
            }
            Expr::FuncHandle(n) => Value::Func(Rc::new(Function::Named(n.clone()))),
            Expr::Field(base, name) => {
                if self.is_package(base, "containers") && name == "Map" {
                    return self.call_named("containers.Map", vec![], nargout);
                }
                if let Expr::Ident(class) = base.strip() {
                    if self.get_var(class).is_none() && (self.classes.contains_key(class) || self.find_file(class).is_some()) {
                        if let Some(out) = self.class_member(class, name, None, nargout)? {
                            return Ok(out);
                        }
                    }
                }
                let v = self.eval_expr(base)?;
                if crate::classes::is_object(&v) {
                    if let Some(out) = self.object_get(&v, name)? {
                        return Ok(out);
                    }
                }
                if matches!(&v, Value::Struct(st) if st.class.is_some() && st.field_index(name).is_none()) {
                    return self.object_member(&v, name, vec![], nargout);
                }
                match &v {
                    Value::Sys(g) => crate::control::get_field(g, name)?,
                    // h.Color of a line handle h = plot(…): as get(h, "Color")
                    Value::Num(_) if self.handles_in(&v).is_some() => {
                        let hs = self.handles_in(&v).unwrap_or_default();
                        crate::plot_handles::get(self, &hs, Some(name))?
                    }
                    Value::Time(t) => crate::time::get_field(t, name)?,
                    Value::Handle(h) => {
                        // a colorbar handle reads its figure (plot_cbar.rs)
                        let p = match self.colorbar_property(&v, name) {
                            Some(p) => Some(p?),
                            None => crate::handles::property(&h.borrow(), name),
                        };
                        match p {
                            Some(p) => p,
                            // m.keys, p.parse without parentheses call the method
                            None => return self.call_named(name, vec![v.clone()], nargout),
                        }
                    }
                    _ => return field_values(&v, name),
                }
            }
            Expr::DynField(base, name) => {
                let v = self.eval_expr(base)?;
                let n = self.field_name(name)?;
                return field_values(&v, &n);
            }
            Expr::CellIndex(base, args) => {
                let v = self.eval_expr(base)?;
                // T{rows, cols}: the values of a table's cells, as an array
                if let Value::Table(t) = &v {
                    let Value::Table(part) = self.index_table(t, args)? else { unreachable!("a table") };
                    return Ok(vec![crate::data::builtins::table_contents(&part)?]);
                }
                let Value::Cell(c) = &v else {
                    return Err(Error::msg(format!("Brace indexing needs a cell array, got a {}", v.type_name()))
                        .hint("use parentheses to index a matrix: x(1)"));
                };
                let pos = self.positions(&c.dims(), args)?;
                return Ok(pos.data.iter().map(|&p| c.data[p as usize - 1].clone()).collect());
            }
            Expr::Cell(rows) => {
                let mut blocks = Vec::new();
                for row in rows {
                    let mut b = Vec::new();
                    for e in row {
                        for v in self.eval_spliced(e)? {
                            b.push((1, 1, vec![v]));
                        }
                    }
                    blocks.push(b);
                }
                let (r, c, data) = containers::cat2d(blocks)?;
                cell_val(CellArray::new(r, c, data))
            }
        }])
    }

    fn eval_args(&mut self, args: &[Expr]) -> Result<Vec<Value>> {
        let mut out = self.spare.args(args.len());
        for a in args {
            match a.strip() {
                Expr::Colon => out.push(Value::Str(":".into())),
                Expr::CellIndex(..) | Expr::Field(..) | Expr::DynField(..) => out.extend(self.eval_multi(a, 1)?),
                _ => out.push(self.eval_expr(a)?),
            }
        }
        Ok(out)
    }

    /// Evaluate an expression that may stand for several values (`c{:}`, `s.name` of a
    /// struct array) where a list is allowed: call arguments and brackets.
    fn eval_spliced(&mut self, e: &Expr) -> Result<Vec<Value>> {
        match e.strip() {
            Expr::CellIndex(..) | Expr::Field(..) | Expr::DynField(..) => self.eval_multi(e, 1),
            _ => Ok(vec![self.eval_expr(e)?]),
        }
    }

    /// Is `e` the bare name `pkg` with no variable of that name (`containers.Map`)?
    fn is_package(&self, e: &Expr, pkg: &str) -> bool {
        matches!(e.strip(), Expr::Ident(n) if n == pkg) && self.get_var(pkg).is_none()
    }

    /// `v.name` as one value (the first of a struct array's), for `v.name(args)`.
    fn field_value(&mut self, v: &Value, name: &str) -> Result<Value> {
        if let Value::Sys(g) = v {
            return crate::control::get_field(g, name);
        }
        let mut vals = field_values(v, name)?;
        if vals.is_empty() {
            return Err(Error::msg(format!("`.{name}` of an empty struct array has no value")));
        }
        Ok(vals.swap_remove(0))
    }

    /// `m(key)` on a containers.Map.
    /// `x(args)` of an object in variable `name`: arguments that use `x` itself become
    /// functions of it, so the object can keep them as a step (`L(L.price > 100, :)`).
    fn index_object(&mut self, name: &str, o: &crate::handles::ObjRef, args: &[Expr]) -> Result<Value> {
        let mut a = Vec::with_capacity(args.len());
        for e in args {
            let mut uses = false;
            collect_idents(e, &mut |n| uses |= n == name);
            if !uses {
                a.extend(self.eval_args(std::slice::from_ref(e))?);
                continue;
            }
            let mut captured = HashMap::new();
            collect_idents(e, &mut |n| {
                if n != name {
                    if let Some(v) = self.get_var(n) {
                        captured.insert(n.to_string(), v.clone());
                    }
                }
            });
            a.push(Value::Func(Rc::new(Function::Anon { params: vec![name.to_string()], body: Rc::new(e.clone()), captured: Rc::new(captured), tape: None })));
        }
        o.0.index(self, a).unwrap_or_else(|| Err(Error::msg(format!("A {} cannot be indexed", o.0.class()))))
    }

    fn index_handle(&mut self, h: &Rc<std::cell::RefCell<crate::handles::Handle>>, args: &[Expr]) -> Result<Value> {
        let keys = self.eval_args(args)?;
        // an object (T.c(2) on a categorical column, x(2) of a calendar duration)
        let obj = match &*h.borrow() {
            crate::handles::Handle::Object(o) => Some(o.clone()),
            _ => None,
        };
        if let Some(o) = obj {
            return o.0.index(self, keys).unwrap_or_else(|| Err(Error::msg(format!("A {} cannot be indexed", o.0.class()))));
        }
        let b = h.borrow();
        match (&*b, keys.as_slice()) {
            (crate::handles::Handle::Map(m), [k]) => m.get(k),
            (crate::handles::Handle::Map(_), _) => Err(Error::msg("index a containers.Map with one key: m(key)").hint("for several keys use values(m, {k1, k2})")),
            (other, _) => Err(Error::msg(format!("An {} cannot be indexed", other.class()))),
        }
    }

    /// The field name in `s.(expr)`.
    fn field_name(&mut self, e: &Expr) -> Result<String> {
        match self.eval_expr(e)? {
            Value::Str(s) | Value::Char(s) => Ok(s),
            v => Err(Error::msg(format!("A dynamic field name must be a string, got a {}", v.type_name()))),
        }
    }

    /// 1-based linear positions selected by `args` in a container of the given shape,
    /// shaped like the result of indexing.
    fn positions(&mut self, dims: &[usize], args: &[Expr]) -> Result<Matrix> {
        self.index_value(&Value::Num(containers::index_matrix_nd(dims)), args)?.to_matrix()
    }

    fn build_matrix(&mut self, rows: &[Vec<Expr>]) -> Result<Value> {
        let mut evaluated: Vec<Vec<Value>> = Vec::new();
        for row in rows {
            let mut vals = Vec::new();
            for e in row {
                vals.extend(self.eval_spliced(e)?);
            }
            evaluated.push(vals);
        }
        if evaluated.iter().flatten().any(|v| matches!(v, Value::Sym(_))) {
            return crate::symbolic::concat(&evaluated);
        }
        if let Some(r) = crate::data::categorical::concat(&evaluated) {
            return r;
        }
        if let Some(r) = crate::calendar::concat(&evaluated) {
            return r;
        }
        if evaluated.iter().flatten().any(|v| matches!(v, Value::Cell(_) | Value::Struct(_)) || crate::classes::is_user_handle(v)) {
            return containers::concat(evaluated);
        }
        if evaluated.iter().flatten().any(|v| matches!(v, Value::Sys(_))) {
            return crate::control::concat_values(&evaluated);
        }
        if let Some(r) = crate::data::combine::concat(&evaluated) {
            return r;
        }
        if let Some(r) = crate::units::concat(&evaluated) {
            return r;
        }
        if let Some(r) = crate::time::concat(&evaluated) {
            return r;
        }
        if let Some(r) = crate::strings::concat(rows, &evaluated) {
            return r;
        }
        if let Some(r) = crate::numtype::concat(&evaluated, concat_numeric) {
            return r;
        }
        if evaluated.iter().flatten().any(|v| matches!(v, Value::Complex(_) | Value::SparseComplex(_))) {
            // concatenate real and imaginary parts separately (sparse if a part was complex sparse)
            let split = |want_im: bool| -> Result<Vec<Vec<Value>>> {
                evaluated
                    .iter()
                    .map(|row| row.iter().map(|v| crate::complex::parts(v).map(|(r, i)| Value::Num(if want_im { i } else { r }))).collect())
                    .collect()
            };
            let re = concat_numeric(split(false)?)?.to_matrix()?;
            let im = concat_numeric(split(true)?)?.to_matrix()?;
            if evaluated.iter().flatten().any(|v| matches!(v, Value::SparseComplex(_))) && !re.is_nd() {
                return Ok(crate::sparse::complex::make(crate::sparse::SparseMatrix::from_dense(&re), crate::sparse::SparseMatrix::from_dense(&im)));
            }
            return Ok(crate::complex::complex_val(re, im));
        }
        concat_numeric(evaluated)
    }
}

/// `[a, b; c, d]` for numbers, logicals and strings.
fn concat_numeric(evaluated: Vec<Vec<Value>>) -> Result<Value> {
    let mut row_vals: Vec<Value> = Vec::new();
    {
        for vals in evaluated {
            if vals.iter().any(|v| matches!(v, Value::Char(_) | Value::CharMat(_))) {
                // characters, with numbers taken as character codes: ['a' 66] is 'aB'
                let mats: Vec<Matrix> = vals.iter().map(|v| v.to_matrix()).collect::<Result<Vec<_>>>()?.into_iter().filter(|m| !m.is_empty()).collect();
                row_vals.push(crate::value::char_value(&hcat(&mats)?));
                continue;
            }
            let all_bool = vals.iter().all(|v| matches!(v, Value::Bool(_)));
            let mats: Vec<Matrix> =
                vals.iter().map(|v| v.to_matrix()).collect::<Result<Vec<_>>>()?.into_iter().filter(|m| !m.is_empty()).collect();
            let m = hcat(&mats)?;
            row_vals.push(if all_bool && !vals.is_empty() { Value::Bool(m) } else { Value::Num(m) });
        }
        if row_vals.len() == 1 {
            return Ok(row_vals.pop().unwrap());
        }
        if row_vals.iter().any(|v| matches!(v, Value::Char(_) | Value::CharMat(_))) {
            // rows of a character matrix must have one length: ['ab'; 'cd']
            let mats: Vec<Matrix> = row_vals.iter().map(|v| v.to_matrix()).collect::<Result<Vec<_>>>()?.into_iter().filter(|m| !m.is_empty()).collect();
            if let Some(m) = mats.iter().find(|m| m.cols != mats[0].cols) {
                return Err(Error::msg(format!("vertical dimensions mismatch ({}×{} vs {}×{})", mats[0].rows, mats[0].cols, m.rows, m.cols))
                    .hint("rows of a character matrix need the same length: char('a', 'bcd') pads them, or use a cell array {'a'; 'bcd'}"));
            }
            return Ok(crate::value::char_value(&vcat(&mats)?));
        }
        let mats: Vec<Matrix> =
            row_vals.iter().map(|v| v.to_matrix()).collect::<Result<Vec<_>>>()?.into_iter().filter(|m| !m.is_empty()).collect();
        Ok(Value::Num(vcat(&mats)?))
    }
}

impl Interpreter {
    // ---------------- calls ----------------

    /// `inputname(k)` in the running user function: the variable name its caller gave as
    /// argument `k` (from 1); None when it was not a plain variable.
    pub(crate) fn caller_arg_name(&self, k: usize) -> Option<Option<String>> {
        let f = self.frames.last()?;
        f.func.as_ref()?;
        Some(f.arg_names.as_ref().and_then(|n| n.get(k.checked_sub(1)?).cloned().flatten()))
    }

    /// The variable name of argument `k` (from 0) of the running builtin, for those in
    /// `WANTS_INPUT_NAMES`; None when it was not a plain variable.
    pub fn input_name(&self, k: usize) -> Option<&str> {
        self.input_names.get(k).and_then(|n| n.as_deref())
    }

    pub fn call_named(&mut self, name: &str, args: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
        if !self.assumptions_active {
            return self.with_assumptions(|it| it.call_named(name, args, nargout));
        }
        if let Some(Some(scope)) = self.local_scopes.last() {
            if let Some(f) = scope.get(name).cloned() {
                let scope = scope.clone();
                let origin = self.origins.last().cloned();
                return self.call_user_in(&f, origin, Some(scope), args, nargout);
            }
        }
        // obj@Super(args) and method@Super(obj, args) inside a method
        if name.contains('@') {
            return self.call_super(name, args, nargout);
        }
        // a method of an object argument's class, then a class defined in the running code
        let args = if args.iter().any(crate::classes::is_object) {
            match self.call_method(name, args, nargout)? {
                Ok(out) => return Ok(out),
                Err(args) => args,
            }
        } else {
            args
        };
        if let Some(c) = self.classes.get(name).filter(|c| !c.from_file).cloned() {
            return self.construct(&c, args, nargout);
        }
        if let Some(f) = self.functions.get(name).cloned() {
            let origin = self.func_origins.get(name).cloned();
            return self.call_user_in(&f, origin, None, args, nargout);
        }
        if let Some(path) = self.find_file(name) {
            return self.call_file(&path, args, nargout);
        }
        let builtin = self.builtins.get(name).map(|b| (b.f.clone(), b.max_args));
        match &builtin {
            Some((_, Some(max))) => crate::arity::at_most(name, *max, args.len())?,
            Some((_, None)) => {}
            None => crate::arity::check(name, args.len())?,
        }
        let (args, had_char) = crate::strings::text_args(name, args);
        let args = match crate::sparse::complex::overload(self, name, args, nargout) {
            Ok(r) => return r.map_err(|e| if e.message.starts_with(name) { e } else { Error { message: format!("{name}: {}", e.message), ..e } }),
            Err(args) => args,
        };
        if let Some(r) = crate::symbolic::overload(self, name, &args, nargout) {
            return r.map_err(|e| if e.message.starts_with(name) { e } else { Error { message: format!("{name}: {}", e.message), ..e } });
        }
        if matches!(name, "horzcat" | "vertcat" | "cat") && args.iter().any(|v| crate::data::categorical::of(v).is_some() || crate::calendar::of(v).is_some()) {
            return crate::calendar::cat_call(name, &args).map(|v| vec![v]);
        }
        if let Some(r) = crate::calendar::overload(name, &args) {
            return r.map_err(|e| if e.message.starts_with(name) { e } else { Error { message: format!("{name}: {}", e.message), ..e } });
        }
        if let Some(r) = crate::data::categorical::overload(self, name, &args) {
            return r.map_err(|e| if e.message.starts_with(name) { e } else { Error { message: format!("{name}: {}", e.message), ..e } });
        }
        if let Some(r) = crate::time::overload(self, name, &args, nargout) {
            return r.map_err(|e| if e.message.starts_with(name) { e } else { Error { message: format!("{name}: {}", e.message), ..e } });
        }
        if let Some(r) = crate::units::overload(self, name, &args, nargout) {
            return r.map_err(|e| if e.message.starts_with(name) { e } else { Error { message: format!("{name}: {}", e.message), ..e } });
        }
        if let Some(r) = crate::control::overload(name, &args) {
            return r.map_err(|e| if e.message.starts_with(name) { e } else { Error { message: format!("{name}: {}", e.message), ..e } });
        }
        if let Some((f, _)) = builtin {
            let plots = self.plot_state.plots;
            let out = crate::alloc::guard(|| f(self, args, nargout)).map_err(|e| {
                // errors raised on purpose by the program keep their own message
                if matches!(name, "error" | "rethrow" | "assert" | "throw" | "throwAsCaller") {
                    // no caret under a deliberate `error(…)` call
                    return Error { col: e.col.or(Some(0)), ..e };
                }
                // argument validation reports in MATLAB's words, with the function name inputParser was given
                // and eval'd code reports its own errors
                if matches!(name, "parse" | "narginchk" | "nargoutchk" | "eval" | "evalin" | "validateattributes" | "builtin" | "nthargout") || name.starts_with("mustBe") {
                    return e;
                }
                if e.message.starts_with(name) { e } else { Error { message: format!("{name}: {}", e.message), ..e } }
            })?;
            // `f = plot(…)`: a command that plotted gives its figure's number
            if nargout > 0 && out.is_empty() && self.plot_state.plots != plots {
                return Ok(self.current_figure_number().map(|n| Value::scalar(n as f64)).into_iter().collect());
            }
            return Ok(crate::strings::char_result(name, out, had_char));
        }
        let mut err = Error::msg(format!("`{name}` is not defined"));
        if let Some(s) = self.suggest(name) {
            err = err.hint(format!("did you mean `{s}`?"));
        }
        Err(err)
    }

    /// The user function `name` would call (local, defined in the running code, or a
    /// function file), if any.
    pub(crate) fn find_user_function(&mut self, name: &str) -> Option<Rc<FuncDef>> {
        if let Some(Some(scope)) = self.local_scopes.last() {
            if let Some(f) = scope.get(name) {
                return Some(f.clone());
            }
        }
        if let Some(f) = self.functions.get(name) {
            return Some(f.clone());
        }
        let path = self.find_file(name)?;
        match &self.load_file(&path).ok()?.unit {
            crate::search_path::Unit::Function { main, .. } => Some(main.clone()),
            crate::search_path::Unit::Script(_) | crate::search_path::Unit::Class { .. } => None,
        }
    }

    /// `eval(code)`: run statements in the current workspace (printing as usual), or, when
    /// values are wanted, evaluate one expression.
    pub(crate) fn eval_text(&mut self, code: &str, nargout: usize) -> Result<Vec<Value>> {
        let stmts = parse(code).map_err(|e| e.with_source(code))?;
        let origin = Rc::new(Origin { text: code.into(), file: None, path: None });
        if nargout > 0 {
            return match stmts.as_slice() {
                [Stmt { kind: StmtKind::Expr(e), .. }] => self.with_origin(origin, |it| it.eval_multi(e, nargout)),
                _ => Err(Error::msg("eval with an output needs a single expression").hint("e.g. x = eval(\"2 + 3\"); put statements in eval without an output")),
            };
        }
        self.with_origin(origin, |it| it.exec_stmts(&stmts))?;
        Ok(vec![])
    }

    /// Call any function value (used by builtins such as `ode45`).
    pub fn call_function(&mut self, f: &Function, args: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
        if !self.assumptions_active {
            return self.with_assumptions(|it| it.call_function(f, args, nargout));
        }
        match f {
            Function::Named(n) => self.call_named(n, args, nargout),
            Function::Anon { params, body, captured, tape } => {
                if let Some(v) = tape.as_ref().and_then(|t| t.run(&args)) {
                    self.check_interrupt()?;
                    return Ok(vec![v]);
                }
                self.push_anon_frame(params, captured, args)?;
                let r = self.eval_multi(body, nargout);
                self.pop_frame();
                r.map_err(anon_error)
            }
        }
    }

    /// `f(args)` for an anonymous function wanting one value, as an operand: a body that
    /// computes a real scalar gives a plain number, with no value allocated for it.
    fn call_anon_operand(&mut self, f: &Function, args: Vec<Value>) -> Result<Operand> {
        let Function::Anon { params, body, captured, tape } = f else {
            let out = self.call_function(f, args, 1)?;
            return Ok(Operand::from(first_value(out)?));
        };
        if let Some(v) = tape.as_ref().and_then(|t| t.run(&args)) {
            self.check_interrupt()?;
            return Ok(Operand::from(v));
        }
        self.push_anon_frame(params, captured, args)?;
        let r = self.eval_operand(body);
        self.pop_frame();
        r.map_err(anon_error)
    }

    /// The workspace of an anonymous function call: its parameters, and its captured
    /// values read from the function itself.
    fn push_anon_frame(&mut self, params: &[String], captured: &Rc<HashMap<String, Value>>, args: Vec<Value>) -> Result<()> {
        let mut vars = self.spare.vars();
        if let Err(n) = self.spare.bind(&mut vars, params, args) {
            self.recycle(vars);
            return Err(Error::msg(format!("Too many arguments: expected {n}, got more"))
                .hint("end the parameter list with `varargin` to accept any number of arguments"));
        }
        let captured = (!captured.is_empty()).then(|| captured.clone());
        self.push_frame(Frame { vars, captured, ..Default::default() })
    }

    /// Leave the innermost function workspace, keeping its variable table for the next call.
    fn pop_frame(&mut self) -> Frame {
        let mut frame = self.frames.pop().expect("a function workspace");
        self.depth -= 1;
        self.recycle(std::mem::take(&mut frame.vars));
        frame
    }

    /// Keep a finished call's variable table (its memory) for the next function call.
    fn recycle(&mut self, vars: FxMap<String, Value>) {
        self.spare.keep_vars(vars);
    }

    fn push_frame(&mut self, frame: Frame) -> Result<()> {
        self.check_interrupt()?;
        self.depth += 1;
        if self.depth > 256 {
            self.depth -= 1;
            self.recycle(frame.vars);
            return Err(Error::msg("Maximum recursion depth (256) exceeded"));
        }
        self.frames.push(frame);
        Ok(())
    }

    /// Call a user function with its origin (for error lines) and its file's local functions.
    pub(crate) fn call_user_in(
        &mut self,
        f: &Rc<FuncDef>,
        origin: Option<Rc<Origin>>,
        locals: Option<LocalFunctions>,
        args: Vec<Value>,
        nargout: usize,
    ) -> Result<Vec<Value>> {
        self.local_scopes.push(locals);
        // a method runs as a member of its class; another function called from it does not
        let ctx = match self.next_ctx.take() {
            Some(c) => Some(c),
            None => self.method_ctx.as_ref().and_then(|c| c.for_call(f)),
        };
        let saved = std::mem::replace(&mut self.method_ctx, ctx);
        let r = match origin {
            Some(o) => self.with_origin(o, |it| it.call_user(f, args, nargout)),
            None => self.call_user(f, args, nargout),
        };
        self.method_ctx = saved;
        self.local_scopes.pop();
        r
    }

    fn call_user(&mut self, f: &Rc<FuncDef>, args: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
        // the variable table of an earlier call is reused; nargin and nargout become
        // values only if the function reads them
        let mut vars = self.spare.vars();
        let given = args.len();
        let preset = self.preset.take();
        if let Err(n) = self.spare.bind(&mut vars, &f.params, args) {
            self.recycle(vars);
            return Err(Error::msg(format!("{}: too many arguments (expected at most {n}, got {given})", f.name))
                .hint("end the parameter list with `varargin` to accept any number of arguments"));
        }
        if let Some((n, v)) = preset {
            vars.insert(n, v);
        }
        let arg_names = match self.pending_arg_names.take() {
            Some((n, names)) if f.uses_inputname && n == f.name => Some(names),
            other => {
                self.pending_arg_names = other;
                None
            }
        };
        self.push_frame(Frame { vars, func: Some(f.clone()), counts: Some([given, nargout]), arg_names, ..Default::default() })?;
        let r = self.exec_block(&f.body);
        let mut frame = self.frames.pop().unwrap();
        self.depth -= 1;
        let out = match r {
            Ok(_) => self.collect_outputs(f, &mut frame, nargout),
            Err(mut e) => {
                e.info.stack.push(f.name.clone());
                Err(e)
            }
        };
        self.recycle(std::mem::take(&mut frame.vars));
        // onCleanup objects of the finished call run before the caller goes on
        if crate::cleanup::pending() {
            crate::cleanup::run(self);
        }
        out
    }

    /// The values of a finished call's output variables, moved out of its workspace.
    fn collect_outputs(&mut self, f: &FuncDef, frame: &mut Frame, nargout: usize) -> Result<Vec<Value>> {
        let mut out: Vec<Value> = self.spare.args(f.outputs.len());
        let (fixed, var_out) = match f.outputs.split_last() {
            Some((last, rest)) if last == "varargout" => (rest, true),
            _ => (&f.outputs[..], false),
        };
        for (i, o) in fixed.iter().enumerate() {
            let v = match frame.links.contains_key(o.as_str()) {
                // an output named twice (`[a, a] = f`) was moved out already
                _ if fixed[..i].contains(o) => fixed[..i].iter().position(|p| p == o).map(|j| out[j].clone()),
                false => frame.vars.remove(o.as_str()).or_else(|| frame.implicit(o).cloned()),
                true => self.lookup(frame, o).cloned(),
            };
            match v {
                Some(v) => out.push(v),
                None if i < nargout.max(1) && !(i == 0 && nargout == 0) => {
                    return Err(Error::msg(format!("{}: output `{o}` was never assigned", f.name)))
                }
                None => return Ok(out),
            }
        }
        if var_out {
            let wanted = nargout.max(1);
            match self.lookup(frame, "varargout") {
                Some(Value::Cell(c)) => out.extend(c.data.iter().take(wanted.saturating_sub(out.len())).cloned()),
                Some(v) => {
                    return Err(Error::msg(format!("{}: varargout must be a cell array, got a {}", f.name, v.type_name()))
                        .hint("assign outputs with varargout{k} = value"))
                }
                None => {}
            }
            if nargout > out.len() {
                return Err(Error::msg(format!(
                    "{}: {} outputs were requested, but only {} were assigned (varargout has too few elements)",
                    f.name,
                    nargout,
                    out.len()
                )));
            }
        }
        Ok(out)
    }

    pub(crate) fn suggest(&self, name: &str) -> Option<String> {
        let mut best: Option<(usize, String)> = None;
        let cands = self
            .builtins
            .keys()
            .chain(self.functions.keys())
            .chain(self.frames.last().unwrap().vars.keys());
        for c in cands {
            let d = levenshtein(name, c);
            // ties: prefer the shorter, then alphabetically first, name (deterministic)
            if d <= 2 && d < name.len() && best.as_ref().is_none_or(|(bd, bn)| (d, c.len(), c) < (*bd, bn.len(), bn)) {
                best = Some((d, c.clone()));
            }
        }
        best.map(|b| b.1)
    }

    // ---------------- indexing ----------------

    fn resolve_index(&mut self, args: &[Expr], dims: &[usize]) -> Result<Vec<Idx>> {
        let n = args.len();
        let extents = if n == 0 { vec![] } else { crate::nd::folded(dims, n) };
        let mut out = Vec::new();
        for (k, a) in args.iter().enumerate() {
            let extent = extents[k];
            if matches!(a, Expr::Colon) {
                out.push(Idx::All);
                continue;
            }
            self.end_ctx.push(extent);
            let v = self.eval_expr(a);
            self.end_ctx.pop();
            out.push(value_to_idx(&v?)?);
        }
        Ok(out)
    }

    /// The subscripts of `x(i)` or `x(r, c)` into a `rows`×`cols` matrix: plain positions
    /// when every subscript is one whole number (no allocation), else the general [`Idx`]
    /// list. Each subscript is evaluated once, with `end` standing for its extent.
    fn eval_subscripts(&mut self, args: &[Expr], rows: usize, cols: usize) -> Result<Subs> {
        let n = args.len();
        if !(1..=2).contains(&n) || args.iter().any(|a| matches!(a, Expr::Colon)) {
            return Ok(Subs::General(self.resolve_index(args, &[rows, cols])?));
        }
        let extents = if n == 1 { [rows * cols, 0] } else { [rows, cols] };
        let mut ops = [None, None];
        for k in 0..n {
            self.end_ctx.push(extents[k]);
            let v = self.eval_operand(&args[k]);
            self.end_ctx.pop();
            ops[k] = Some(v?);
        }
        let whole = |o: &Option<Operand>| match o {
            Some(Operand::Real(x, false)) if *x >= 1.0 && x.fract() == 0.0 && x.is_finite() => Some(*x as usize - 1),
            _ => None,
        };
        match (whole(&ops[0]), n == 1 || whole(&ops[1]).is_some()) {
            (Some(a), true) => Ok(Subs::One([a, whole(&ops[1]).unwrap_or(0)], n)),
            _ => Ok(Subs::General(ops.into_iter().flatten().map(|o| value_to_idx(&o.into_value())).collect::<Result<_>>()?)),
        }
    }

    /// `x(i)` or `x(r, c)` read from a numeric variable where it is, without copying it.
    /// One element comes back as a plain number; None when `name` is not a numeric matrix.
    fn index_var(&mut self, name: &str, args: &[Expr]) -> Result<Option<Operand>> {
        let (rows, cols) = match self.get_var(name) {
            Some(Value::Num(m) | Value::Bool(m)) if !m.is_nd() => (m.rows, m.cols),
            _ => return Ok(None),
        };
        let subs = self.eval_subscripts(args, rows, cols)?;
        let Some(Value::Num(m) | Value::Bool(m)) = self.get_var(name) else {
            return Err(Error::msg(format!("`{name}` changed while its index was evaluated")));
        };
        let is_bool = matches!(self.get_var(name), Some(Value::Bool(_)));
        let idx = match subs {
            Subs::One([k, _], 1) if k < m.data.len() => return Ok(Some(Operand::Real(m.data[k], is_bool))),
            Subs::One([r, c], 2) if r < m.rows && c < m.cols => return Ok(Some(Operand::Real(m.get(r, c), is_bool))),
            Subs::One(s, n) => s[..n].iter().map(|&k| Idx::List(vec![k], vec![1, 1])).collect(),
            Subs::General(idx) => idx,
        };
        let out = gather(m, &idx)?;
        Ok(Some(Operand::from(if is_bool { Value::Bool(out) } else { Value::Num(out) })))
    }

    pub(crate) fn index_value(&mut self, v: &Value, args: &[Expr]) -> Result<Value> {
        if let Value::Table(t) = v {
            return self.index_table(t, args);
        }
        if let Value::Strs(s) = v {
            return self.index_strings(s, args);
        }
        if let Value::Time(t) = v {
            return self.index_time(t, args);
        }
        if let Value::Quantity(q) = v {
            return self.index_quantity(q, args);
        }
        if let Value::Sym(s) = v {
            if !s.args.is_empty() {
                // a symbolic function: f(2), y(0)
                let vals = args.iter().map(|e| self.eval_expr(e)).collect::<Result<Vec<_>>>()?;
                return crate::symbolic::call_symfun(s, &vals);
            }
            let idx = self.index_value(&Value::Num(crate::symbolic::index_matrix(s.rows, s.cols)), args)?;
            return Ok(crate::symbolic::pick(s, idx.as_matrix()?));
        }
        if let Value::Sparse(sp) = v {
            let idx = self.resolve_index(args, &[sp.rows, sp.cols])?;
            return crate::sparse::cmds::index(sp, &idx);
        }
        if let Value::SparseComplex(z) = v {
            let idx = self.resolve_index(args, &[z.rows(), z.cols()])?;
            return crate::sparse::complex::index(z, &idx);
        }
        if let Value::Typed(t) = v {
            return crate::numtype::restructure(t, |m| self.index_value(&Value::Num(m), args)?.to_matrix());
        }
        if let Value::Complex(z) = v {
            let re = self.index_value(&Value::Num(z.re.clone()), args)?.to_matrix()?;
            let im = self.index_value(&Value::Num(z.im.clone()), args)?.to_matrix()?;
            return Ok(crate::complex::complex_val(re, im));
        }
        if let Value::Cell(c) = v {
            let p = self.positions(&c.dims(), args)?;
            return Ok(cell_val(CellArray::nd(&p.dims(), p.data.iter().map(|&k| c.data[k as usize - 1].clone()).collect())));
        }
        if let Value::Struct(st) = v {
            let p = self.positions(&st.dims(), args)?;
            let elems = p.data.iter().map(|&k| st.elems[k as usize - 1].clone()).collect();
            let out = struct_val(StructArray { nd: Vec::new(), class: st.class.clone(), rows: p.rows, cols: p.cols, fields: st.fields.clone(), elems }.with_dims(&p.dims()));
            // one element of an array of handles is the handle itself
            return Ok(crate::classes::from_handle_form(out));
        }
        // h(1), h([1 1]) of one handle object: as an array of one
        if crate::classes::is_user_handle(v) {
            return self.index_value(&crate::classes::handle_form(v.clone()), args);
        }
        if let Value::Handle(h) = v {
            return self.index_handle(h, args);
        }
        if let Value::Str(s) = v {
            // a string scalar indexes like a 1×1 string array: "abc"(1) is "abc"
            return self.index_strings(&crate::strings::StrArray { rows: 1, cols: 1, data: vec![s.clone()] }, args);
        }
        let owned;
        let (m, is_str, is_bool): (&Matrix, bool, bool) = match v {
            Value::Char(_) | Value::CharMat(_) => {
                owned = v.to_matrix()?;
                (&owned, true, false)
            }
            Value::Str(_) => unreachable!(),
            // borrowed, not copied: x(k) in a loop must not copy x
            Value::Bool(m) => (m, false, true),
            Value::Num(m) => (m, false, false),
            Value::Func(_) | Value::Sym(_) | Value::Cell(_) | Value::Struct(_) | Value::Complex(_) | Value::Handle(_) | Value::Typed(_) | Value::Sparse(_) | Value::SparseComplex(_) | Value::Quantity(_) => unreachable!(),
            Value::Sys(g) => {
                let (p, m) = g.io();
                let idx = self.resolve_index(args, &[p, m])?;
                let list = |i: &Idx, n: usize| -> Result<Vec<usize>> {
                    let l = match i {
                        Idx::All => (0..n).collect(),
                        Idx::List(l, _) => l.clone(),
                    };
                    if let Some(bad) = l.iter().find(|&&k| k >= n) {
                        return Err(Error::msg(format!("Index {} out of bounds; the system has {p} outputs and {m} inputs", bad + 1)));
                    }
                    Ok(l)
                };
                return match idx.as_slice() {
                    [] => Ok(v.clone()),
                    [r, c] => crate::control::index_value(g, &list(r, p)?, &list(c, m)?),
                    [one] if p == 1 => crate::control::index_value(g, &[0], &list(one, m)?),
                    [one] if m == 1 => crate::control::index_value(g, &list(one, p)?, &[0]),
                    _ => Err(Error::msg("index a system as G(outputs, inputs)").hint("e.g. G(2, 1) is the channel from input 1 to output 2")),
                };
            }
            Value::Table(_) | Value::Strs(_) | Value::Time(_) => unreachable!(),
        };
        let idx = self.resolve_index(args, &m.dims())?;
        // 2-D values take the quick path; N-D ones the general one
        let out = if m.is_nd() { crate::nd::index(m, &idx)? } else { gather(m, &idx)? };
        Ok(if is_str {
            crate::value::char_value(&out)
        } else if is_bool {
            Value::Bool(out)
        } else {
            Value::Num(out)
        })
    }

    /// `T(rows, cols)`: rows by number or logical mask, columns by number, name or `:`.
    fn index_table(&mut self, t: &crate::data::Table, args: &[Expr]) -> Result<Value> {
        if args.is_empty() || args.len() > 2 {
            return Err(Error::msg("Index a table as T(rows, columns)").hint("e.g. T(1:5, :), T(T.age > 30, :) or T(:, \"name\")"));
        }
        // rows by time in a timetable: TT(timerange(t1, t2), :), TT(datetime(2024, 1, 1), :)
        let by_time = if t.row_times && !matches!(args[0], Expr::Colon) {
            self.end_ctx.push(t.nrows());
            let v = self.eval_expr(&args[0]);
            self.end_ctx.pop();
            let v = v?;
            match crate::data::rowtimes::rows_by_time(t, &v) {
                Some(rows) => Some(Idx::List(rows?, vec![])),
                None => Some(value_to_idx(&v)?),
            }
        } else {
            None
        };
        // rows by name: T("Oslo", :) on a table with row names
        let by_name = if by_time.is_some() {
            by_time
        } else if !t.row_names.is_empty() && !matches!(args[0], Expr::Colon) {
            self.end_ctx.push(t.nrows());
            let v = self.eval_expr(&args[0]);
            self.end_ctx.pop();
            Some(match v? {
                v @ (Value::Str(_) | Value::Char(_) | Value::Strs(_) | Value::Cell(_)) => {
                    let names: Vec<String> = match &v {
                        Value::Strs(a) => a.data.clone(),
                        Value::Cell(c) => c.data.iter().map(|x| x.as_str().map(str::to_string)).collect::<Result<_>>()?,
                        v => vec![v.as_str()?.to_string()],
                    };
                    let l = names
                        .iter()
                        .map(|n| t.row_names.iter().position(|r| r == n).ok_or_else(|| Error::msg(format!("the table has no row named \"{n}\"")).hint("T.Properties.RowNames lists them")))
                        .collect::<Result<Vec<_>>>()?;
                    Idx::List(l, vec![])
                }
                v => value_to_idx(&v)?,
            })
        } else {
            None
        };
        let picked = match by_name {
            Some(i) => Some(i),
            None => self.resolve_index(&args[..1], &[t.nrows(), 1])?.pop(),
        };
        let rows = match picked {
            Some(Idx::List(l, _)) => {
                if let Some(&r) = l.iter().find(|&&r| r >= t.nrows()) {
                    return Err(Error::msg(format!("Row {} out of bounds; the table has {} rows", r + 1, t.nrows())));
                }
                Some(l)
            }
            _ => None,
        };
        let cols = match args.get(1) {
            None | Some(Expr::Colon) => None,
            Some(e) => {
                // a timetable's variables are counted after its row times
                let (first, width) = (t.first_var(), t.width());
                self.end_ctx.push(width);
                let v = self.eval_expr(e);
                self.end_ctx.pop();
                let mut c = match v? {
                    Value::Str(s) | Value::Char(s) => t.col_list(&s)?,
                    Value::Strs(a) => a.data.iter().map(|n| t.col_index(n)).collect::<Result<Vec<_>>>()?,
                    // MATLAB's cell of names: T(:, {'a', 'b'})
                    Value::Cell(c) => c
                        .data
                        .iter()
                        .map(|v| match v {
                            Value::Str(n) | Value::Char(n) => t.col_index(n),
                            v => Err(Error::msg(format!("a cell of column names holds text, not a {}", v.type_name()))),
                        })
                        .collect::<Result<Vec<_>>>()?,
                    v => {
                        let m = v.to_matrix()?;
                        let mut idx = Vec::new();
                        for (k, &x) in m.data.iter().enumerate() {
                            if matches!(v, Value::Bool(_)) {
                                if x != 0.0 {
                                    idx.push(k + first);
                                }
                            } else if x < 1.0 || x.fract() != 0.0 || x as usize > width {
                                return Err(Error::msg(format!("Column {} is invalid; the {} has {width} variables", crate::value::fmt_num(x), t.kind())));
                            } else {
                                idx.push(x as usize - 1 + first);
                            }
                        }
                        idx
                    }
                };
                // the row times stay with every selection of variables
                if t.row_times {
                    c.retain(|&i| i != 0);
                    c.insert(0, 0);
                }
                Some(c)
            }
        };
        let mut out = match rows {
            Some(r) => t.take_rows(&r),
            None => t.clone(),
        };
        if let Some(c) = cols {
            out = out.select_cols(&c);
        }
        Ok(Value::Table(Rc::new(out)))
    }

    // ---------------- assignment ----------------

    /// The new value of `cur` after `cur<path> = rhs`; `cur` is None for a new variable.
    pub(crate) fn assign_path(&mut self, cur: Option<Value>, path: &[Access], rhs: Value) -> Result<Value> {
        let Some((first, rest)) = path.split_first() else { return Ok(rhs) };
        match first {
            Access::Field(f) => self.assign_field(cur, f, rest, rhs),
            Access::DynField(e) => {
                let f = self.field_name(e)?;
                self.assign_field(cur, &f, rest, rhs)
            }
            Access::Paren(args) if rest.is_empty() => self.assign_index(cur, args, rhs),
            Access::Paren(args) => {
                // s(k).name = v: update one element of a struct array
                let st = match cur {
                    None => StructArray::default(),
                    Some(Value::Num(m)) if m.is_empty() => StructArray::default(),
                    Some(Value::Struct(st)) => (*st).clone(),
                    Some(v) => {
                        return Err(Error::msg(format!("Cannot index into a {} and then assign into the result", v.type_name()))
                            .hint("only struct arrays allow s(k).name = value"))
                    }
                };
                let old = self.positions(&st.dims(), args).ok().and_then(|p| p.as_scalar()).map(|k| st.element(k as usize - 1));
                let blank = match (&old, st.class.clone()) {
                    (None, Some(c)) => self.default_element(&c, &st.fields).unwrap_or_else(|| st.blank()),
                    _ => st.blank(),
                };
                let new = self.assign_path(Some(struct_val(old.unwrap_or_else(|| StructArray { nd: Vec::new(), class: st.class.clone(), elems: vec![blank], rows: 1, cols: 1, fields: st.fields.clone() }))), rest, rhs)?;
                // a field the element gained (s(k).new = v) is added to every element
                let mut st = st;
                if let Value::Struct(n) = &new {
                    for f in &n.fields {
                        if st.field_index(f).is_none() {
                            st.fields.push(f.clone());
                            st.elems.iter_mut().for_each(|e| e.push(containers::empty()));
                        }
                    }
                }
                self.assign_index(Some(struct_val(st)), args, new)
            }
            Access::Brace(args) => {
                let c = match cur {
                    None => CellArray::default(),
                    Some(Value::Num(m)) if m.is_empty() => CellArray::default(),
                    Some(Value::Cell(c)) => (*c).clone(),
                    Some(v) => {
                        return Err(Error::msg(format!("Brace indexing needs a cell array, got a {}", v.type_name()))
                            .hint("use parentheses to assign into a matrix: x(1) = 5"))
                    }
                };
                let new = if rest.is_empty() {
                    rhs
                } else {
                    let old = self.positions(&c.dims(), args).ok().and_then(|p| p.as_scalar()).map(|k| c.data[k as usize - 1].clone());
                    self.assign_path(old, rest, rhs)?
                };
                self.assign_index(Some(cell_val(c)), args, cell_val(CellArray::row(vec![new])))
            }
        }
    }

    /// `cur.f<rest> = rhs` for structs and tables.
    fn assign_field(&mut self, cur: Option<Value>, f: &str, rest: &[Access], rhs: Value) -> Result<Value> {
        let (cur, rhs) = match cur {
            Some(obj) if crate::classes::is_object(&obj) => match self.object_set(obj, f, rest, rhs)? {
                Ok(v) => return Ok(v),
                Err(back) => (Some(back.0), back.1),
            },
            cur => (cur, rhs),
        };
        let mut st = match cur {
            None => StructArray::scalar(vec![]),
            Some(Value::Num(m)) if m.is_empty() => StructArray::scalar(vec![]),
            Some(Value::Struct(st)) if st.numel() == 1 && st.class.is_some() && st.field_index(f).is_none() => {
                return Err(Error::msg(format!("Unrecognized property `{f}` for class `{}`", st.class.as_deref().unwrap_or_default()))
                    .hint("declare it in a properties block of the classdef"))
            }
            Some(Value::Struct(st)) if st.numel() == 1 => (*st).clone(),
            Some(Value::Struct(st)) if st.numel() == 0 => StructArray { nd: Vec::new(), class: st.class.clone(), rows: 1, cols: 1, elems: vec![st.blank()], fields: st.fields.clone() },
            Some(Value::Struct(st)) => {
                return Err(Error::msg(format!("Cannot set `.{f}` on a {}×{} struct array all at once", st.rows, st.cols))
                    .hint(format!("set one element: s(k).{f} = value")))
            }
            Some(Value::Sys(g)) if rest.is_empty() => return crate::control::set_field(&g, f, &rhs),
            // h.Color = "r" on a line handle h = plot(…) (a number): as set(h, "Color", "r")
            Some(Value::Num(m)) if rest.is_empty() && self.handles_in(&Value::Num(m.clone())).is_some() => {
                let h = Value::Num(m);
                let hs = self.handles_in(&h).unwrap_or_default();
                crate::plot_handles::set(self, hs, &[Value::Str(f.to_string()), rhs])?;
                return Ok(h);
            }
            Some(Value::Handle(h)) if crate::plot_cbar::is_colorbar(&Value::Handle(h.clone())) => {
                // c.Ticks = v, c.Label.String = v: the colorbar of a figure (plot_cbar.rs)
                let c = Value::Handle(h);
                let new = match rest {
                    [] => rhs,
                    _ => {
                        let old = self.colorbar_property(&c, f).transpose()?;
                        self.assign_path(old, rest, rhs)?
                    }
                };
                self.set_colorbar_property(&c, f, &new).unwrap_or(Ok(()))?;
                return Ok(c);
            }
            Some(Value::Handle(h)) => {
                // h.Prop = v, or h.Prop.field = v on a property that holds a struct
                let new = if rest.is_empty() {
                    rhs
                } else {
                    let old = crate::handles::property(&h.borrow(), f);
                    self.assign_path(old, rest, rhs)?
                };
                crate::handles::set_property(&h, f, &new)?;
                return Ok(Value::Handle(h));
            }
            Some(Value::Time(t)) if rest.is_empty() => return crate::time::set_field(&t, f, &rhs),
            Some(Value::Table(t)) => {
                let col = match rest {
                    [] => rhs,
                    _ => {
                        let old = crate::data::builtins::get_column(&Value::Table(t.clone()), f).ok();
                        self.assign_path(old, rest, rhs)?
                    }
                };
                return Ok(Value::Table(Rc::new(crate::data::builtins::with_column((*t).clone(), f, col)?)));
            }
            Some(v) => {
                return Err(Error::msg(format!("Cannot set field `{f}` on a {}", v.type_name()))
                    .hint("only structs have fields; use a new variable name, or clear this one first"))
            }
        };
        let old = st.get(0, f).cloned();
        let new = self.assign_path(old, rest, rhs)?;
        st.set(0, f, new);
        Ok(struct_val(st))
    }

    /// Element assignment for cell and struct arrays, done on a matrix of positions: the
    /// numeric code does the growing, deleting and broadcasting, then elements follow.
    fn assign_elements(&mut self, old: (Vec<usize>, Vec<Value>), args: &[Expr], new: Option<(Vec<usize>, Vec<Value>)>, fill: Value) -> Result<(Vec<usize>, Vec<Value>)> {
        let (dims, old) = old;
        let placeholders = match &new {
            Some((nd, d)) => Matrix::nd(nd, (1..=d.len()).map(|i| -(i as f64)).collect()),
            None => Matrix::empty(), // deletion
        };
        let idx = self.assign_index(Some(Value::Num(containers::index_matrix_nd(&dims))), args, Value::Num(placeholders))?.to_matrix()?;
        crate::alloc::numel_of(&idx.dims(), std::mem::size_of::<Value>())?;
        let data = idx
            .data
            .iter()
            .map(|&k| {
                if k > 0.0 {
                    old[k as usize - 1].clone()
                } else if k < 0.0 {
                    new.as_ref().unwrap().1[(-k) as usize - 1].clone()
                } else {
                    fill.clone()
                }
            })
            .collect();
        Ok((idx.dims(), data))
    }

    /// `cur(args) = rhs`.
    pub(crate) fn assign_index(&mut self, cur: Option<Value>, args: &[Expr], rhs: Value) -> Result<Value> {
        // h(k) = obj with handle objects: arrays of handles, one handle each
        if crate::classes::is_user_handle(&rhs) || cur.as_ref().is_some_and(crate::classes::is_user_handle) {
            let cur = cur.map(crate::classes::handle_form);
            let out = self.assign_index(cur, args, crate::classes::handle_form(rhs))?;
            return Ok(crate::classes::from_handle_form(out));
        }
        let cur = match cur {
            Some(Value::Num(m)) if m.is_empty() && matches!(rhs, Value::Cell(_) | Value::Struct(_) | Value::Time(_)) => None,
            c => c,
        };
        if matches!(rhs, Value::Sym(_)) && !args.is_empty() && args.iter().all(|a| matches!(a.strip(), Expr::Ident(_))) {
            // f(x) = x^2 with a symbolic x defines a symbolic function
            let vals: Vec<Value> = args.iter().filter_map(|a| self.eval_expr(a).ok()).collect();
            if vals.len() == args.len() {
                if let Some(f) = crate::symbolic::symfun_def(vals, &rhs) {
                    return f;
                }
            }
        }
        match (&cur, &rhs) {
            (Some(Value::Strs(a)), _) => return self.assign_strings(Some(a), args, &rhs),
            (Some(Value::Time(t)), _) => return self.assign_time(Some(t), args, &rhs),
            (Some(Value::Quantity(q)), _) => return self.assign_quantity(Some(q), args, &rhs),
            (None, Value::Quantity(_)) => return self.assign_quantity(None, args, &rhs),
            (None, Value::Time(_)) => return self.assign_time(None, args, &rhs),
            (None, Value::Strs(_)) | (Some(Value::Str(_)), Value::Strs(_) | Value::Str(_)) => {
                // new variable, or a string growing into a string array: `s(2) = "b"`
                let old = match &cur {
                    Some(Value::Str(s)) => Some(crate::strings::StrArray { rows: 1, cols: 1, data: vec![s.clone()] }),
                    _ => None,
                };
                return self.assign_strings(old.as_ref(), args, &rhs);
            }
            _ => {}
        }
        if let Some(c) = cur.as_ref().and_then(crate::data::categorical::of) {
            // c(k) = "blue": a new categorical array (it is a value, not a handle)
            let keys = self.eval_args(args)?;
            return crate::data::categorical::assign(&c, &keys, &rhs);
        }
        if let Some(c) = cur.as_ref().and_then(crate::calendar::of) {
            let keys = self.eval_args(args)?;
            return crate::calendar::assign(&c, &keys, &rhs);
        }
        if let Some(d) = cur.as_ref().and_then(crate::dict::of) {
            // d(key) = v: a new dictionary (it is a value, not a handle)
            let keys = self.eval_args(args)?;
            return crate::dict::assign(&d, &keys, &rhs);
        }
        if let Some(Value::Handle(h)) = &cur {
            // m(key) = v changes the map itself (a handle), so every copy sees it
            let keys = self.eval_args(args)?;
            let mut b = h.borrow_mut();
            return match (&mut *b, keys.as_slice()) {
                (crate::handles::Handle::Map(m), [k]) => {
                    m.set(k, rhs)?;
                    drop(b);
                    Ok(Value::Handle(h.clone()))
                }
                (crate::handles::Handle::Map(_), _) => Err(Error::msg("assign into a containers.Map with one key: m(key) = value")),
                (other, _) => Err(Error::msg(format!("An {} cannot be indexed", other.class()))),
            };
        }
        let deleting = matches!(&rhs, Value::Num(m) if m.is_empty());
        match (&cur, &rhs) {
            (Some(Value::Cell(c)), _) | (None, Value::Cell(c)) => {
                let base = match &cur {
                    Some(Value::Cell(c)) => (c.dims(), c.data.clone()),
                    _ => (vec![0, 0], vec![]),
                };
                let new = match &rhs {
                    Value::Cell(n) => Some((n.dims(), n.data.clone())),
                    _ if deleting => None,
                    v => {
                        let _ = c;
                        return Err(Error::msg(format!("Cannot put a {} into a cell array with parentheses", v.type_name()))
                            .hint("use braces to set the contents: c{2} = value"));
                    }
                };
                let (d, data) = self.assign_elements(base, args, new, containers::empty())?;
                return Ok(cell_val(CellArray::nd(&d, data)));
            }
            (Some(Value::Struct(_)), _) | (None, Value::Struct(_)) => {
                let mut st = match &cur {
                    Some(Value::Struct(s)) => (**s).clone(),
                    _ => StructArray::default(),
                };
                let new = match &rhs {
                    Value::Struct(n) => {
                        // a struct with other fields goes only into an empty array with none
                        let same = n.fields.len() == st.fields.len() && n.fields.iter().all(|f| st.field_index(f).is_some());
                        if !same && (st.numel() > 0 || !st.fields.is_empty()) {
                            return Err(Error::msg("Subscripted assignment between structs with different fields")
                                .hint(format!("the array has the fields {}; the new element has {}", list_fields(&st.fields), list_fields(&n.fields))));
                        }
                        if st.numel() == 0 && st.fields.is_empty() {
                            st.class = n.class.clone();
                        } else if st.class != n.class {
                            let name = |c: &Option<Rc<str>>| c.as_deref().unwrap_or("struct").to_string();
                            return Err(Error::msg(format!("Cannot put a {} into an array of {}", name(&n.class), name(&st.class))));
                        }
                        for f in &n.fields {
                            if st.field_index(f).is_none() {
                                st.fields.push(f.clone());
                                for e in &mut st.elems {
                                    e.push(containers::empty());
                                }
                            }
                        }
                        let elems = (0..n.numel())
                            .map(|k| Value::Cell(Rc::new(CellArray::row(st.fields.iter().map(|f| n.get(k, f).cloned().unwrap_or_else(containers::empty)).collect()))))
                            .collect();
                        Some((n.dims(), elems))
                    }
                    _ if deleting => None,
                    v => {
                        return Err(Error::msg(format!("Cannot put a {} into a struct array", v.type_name()))
                            .hint("set a field instead: s(k).name = value"))
                    }
                };
                // elements travel as cells of field values
                let base: Vec<Value> = st.elems.iter().map(|e| Value::Cell(Rc::new(CellArray::row(e.clone())))).collect();
                // a new element of an object array is the object Name() makes
                let blank = match st.class.clone().filter(|_| !deleting) {
                    Some(c) => self.default_element(&c, &st.fields).unwrap_or_else(|| st.blank()),
                    None => st.blank(),
                };
                let blank = Value::Cell(Rc::new(CellArray::row(blank)));
                let (d, data) = self.assign_elements((st.dims(), base), args, new, blank)?;
                let elems = data.into_iter().map(|v| if let Value::Cell(c) = v { c.data.clone() } else { unreachable!() }).collect();
                return Ok(struct_val(StructArray { nd: Vec::new(), class: st.class, rows: 0, cols: 0, fields: st.fields, elems }.with_dims(&d)));
            }
            (Some(Value::Table(_)), _) => {
                return Err(Error::msg("Indexed assignment into a table is not supported").hint("set a whole column: T.name = values"))
            }
            (_, Value::Cell(_)) | (_, Value::Struct(_)) => {
                return Err(Error::msg(format!("Cannot put a {} into a {}", rhs.type_name(), cur.as_ref().map_or("matrix", |v| v.type_name())))
                    .hint("use a new variable for it"))
            }
            _ => {}
        }
        // complex sparse: the parts are assigned separately and stay sparse
        let sparse_cur = matches!(cur, Some(Value::Sparse(_) | Value::SparseComplex(_)));
        if (matches!(cur, Some(Value::SparseComplex(_))) || (sparse_cur && matches!(rhs, Value::Complex(_) | Value::SparseComplex(_)))) && !args.is_empty() && args.len() <= 2 {
            let c = cur.as_ref().expect("a sparse value");
            let (r, k) = c.size();
            let idx = self.resolve_index(args, &[r, k])?;
            return crate::sparse::complex::assign(c, &idx, &rhs);
        }
        if let Value::SparseComplex(z) = &rhs {
            return self.assign_index(cur, args, crate::sparse::complex::full(z));
        }
        if let Some(Value::SparseComplex(z)) = &cur {
            return self.assign_index(Some(crate::sparse::complex::full(z)), args, rhs);
        }
        if matches!(cur, Some(Value::Complex(_))) || matches!(rhs, Value::Complex(_)) {
            // real and imaginary parts are assigned separately
            let (cur_re, cur_im) = match &cur {
                Some(v) => {
                    let (r, i) = crate::complex::parts(v)?;
                    (Some(Value::Num(r)), Some(Value::Num(i)))
                }
                None => (None, None),
            };
            let (rhs_re, rhs_im) = crate::complex::parts(&rhs)?;
            let re = self.assign_index(cur_re, args, Value::Num(rhs_re))?.to_matrix()?;
            let im = self.assign_index(cur_im, args, Value::Num(rhs_im))?.to_matrix()?;
            return Ok(crate::complex::complex_val(re, im));
        }
        if let Some(Value::Sparse(sp)) = &cur {
            if !matches!(rhs, Value::Complex(_)) && !args.is_empty() && args.len() <= 2 {
                let idx = self.resolve_index(args, &[sp.rows, sp.cols])?;
                return crate::sparse::cmds::assign(sp, &idx, &rhs);
            }
        }
        if matches!(rhs, Value::Sparse(_)) {
            return self.assign_index(cur, args, crate::sparse::full_value(&rhs));
        }
        if matches!(cur, Some(Value::Typed(_))) || matches!(rhs, Value::Typed(_)) {
            // int64/uint64 values beyond 2^53: assign their positions, then read them back
            if let Some(class) = crate::numtype::exact_class(&cur.iter().chain([&rhs]).collect::<Vec<_>>()) {
                if crate::numtype::assign_class(&cur, &rhs) == Some(class) {
                    let mut pool = crate::numtype::Pool::new(class);
                    let old = cur.as_ref().map(|v| pool.add(v));
                    if let (Some(new), Some(old)) = (pool.add(&rhs), old.map_or(Some(None), |o| o.map(Some))) {
                        let out = self.assign_index(old, args, new)?;
                        return Ok(pool.finish(&out.to_matrix()?));
                    }
                }
            }
            // assign as doubles; the variable keeps its class
            let class = crate::numtype::assign_class(&cur, &rhs);
            let out = self.assign_index(crate::numtype::plain(cur), args, crate::numtype::plain(Some(rhs)).unwrap())?;
            return Ok(match class {
                Some(c) => crate::numtype::typed(c, &out.to_matrix()?),
                None => out,
            });
        }
        if matches!(cur, Some(Value::Sym(_))) || matches!(rhs, Value::Sym(_)) {
            // assign on index placeholders with the numeric code, then map them back
            let old = match &cur {
                Some(v) => Some(crate::symbolic::to_sym(v)?),
                None => None,
            };
            let new = crate::symbolic::to_sym(&rhs)?;
            let (r, c) = old.as_ref().map_or((0, 0), |m| (m.rows, m.cols));
            let placeholders = Matrix::new(new.rows, new.cols, (1..=new.numel()).map(|i| -(i as f64)).collect());
            let idx = self.assign_index(Some(Value::Num(crate::symbolic::index_matrix(r, c))), args, Value::Num(placeholders))?.to_matrix()?;
            return Ok(crate::symbolic::rebuild(old.as_ref(), &new, &idx));
        }
        // assigning into characters keeps characters: s(1) = 'X', s(2) = 66
        let was_str = matches!(cur, Some(Value::Char(_) | Value::CharMat(_))) || (cur.is_none() && matches!(rhs, Value::Char(_) | Value::CharMat(_)));
        let m = match &cur {
            Some(v) => v.to_matrix()?,
            None => Matrix::empty(),
        };
        let r = rhs.to_matrix()?;
        let idx = self.resolve_index(args, &m.dims())?;
        let m = crate::nd::assign(m, &idx, &r, deleting)?;
        Ok(if was_str {
            crate::value::char_value(&m)
        } else {
            Value::Num(m)
        })
    }
}

/// Does a `switch` value match a `case` value? A cell case matches any of its elements.
fn case_matches(v: &Value, c: &Value) -> bool {
    match (v, c) {
        (_, Value::Cell(cs)) => cs.data.iter().any(|x| case_matches(v, x)),
        (Value::Str(a) | Value::Char(a), Value::Str(b) | Value::Char(b)) => a == b,
        (Value::Str(_) | Value::Char(_), _) | (_, Value::Str(_) | Value::Char(_)) => false,
        // objects of a value class, such as enumeration members: equal when every property is
        (Value::Struct(a), Value::Struct(b)) if a.class.is_some() => a.class == b.class && containers::values_equal(v, c),
        (Value::Time(a), Value::Time(b)) => a.kind == b.kind && a.secs.is_scalar() && b.secs.is_scalar() && a.secs.data[0] == b.secs.data[0],
        _ => match (v.to_matrix(), c.to_matrix()) {
            (Ok(a), Ok(b)) => !b.is_empty() && a.is_scalar() && b.data.contains(&a.data[0]) && b.is_scalar(),
            _ => false,
        },
    }
}

/// The `err` value bound by `catch err`: a struct with `message`, `identifier` and `stack`.
/// A caught error as the value `catch err` gives: an MException object (a struct of class
/// MException, so code that reads `err.message` and `err.identifier` as fields works).
pub(crate) fn error_struct(e: &Error) -> Value {
    let mut st = StructArray::scalar(vec![
        ("identifier".into(), Value::Char(e.info.identifier.clone().unwrap_or_default())),
        ("message".into(), Value::Char(e.message.clone())),
        ("cause".into(), cell_val(CellArray::new(0, 1, vec![]))),
        ("stack".into(), cell_val(CellArray::column(e.info.stack.iter().map(|f| Value::Char(f.clone())).collect()))),
    ]);
    st.class = Some(Rc::from("MException"));
    struct_val(st)
}

/// `v.name`: one field value for a struct, one per element for a struct array.
fn field_values(v: &Value, name: &str) -> Result<Vec<Value>> {
    match v {
        Value::Struct(s) => {
            if s.field_index(name).is_none() {
                return Err(s.no_field(name));
            }
            Ok((0..s.numel()).map(|k| s.get(k, name).unwrap().clone()).collect())
        }
        _ => Ok(vec![crate::data::builtins::get_column(v, name)?]),
    }
}

/// The class of `a:s:b`: an integer (or single) class when an end point or the step has
/// one, as in MATLAB (`int8(1):int8(3)` is int8, `1:int8(3)` too); None for doubles.
fn range_class(a: &Value, s: Option<&Value>, b: &Value) -> Result<Option<crate::numtype::NumClass>> {
    let vals: Vec<&Value> = [Some(a), s, Some(b)].into_iter().flatten().collect();
    if !vals.iter().any(|v| matches!(v, Value::Typed(_))) {
        return Ok(None);
    }
    let ints: Vec<_> = vals.iter().filter_map(|v| crate::numtype::class_of(v)).filter(|c| c.is_int()).collect();
    if let Some(c) = ints.iter().find(|c| **c != ints[0]) {
        return Err(Error::msg(format!("Colon operands must all be the same integer class, or doubles ({} and {})", ints[0].name(), c.name())));
    }
    let class = crate::numtype::concat_class(&vals);
    if class.is_some_and(|c| c.is_int()) && vals.iter().any(|v| v.as_scalar().is_ok_and(|x| x.fract() != 0.0)) {
        return Err(Error::msg("An integer range needs whole numbers for its ends and step").hint("use double(a):s:double(b) for a fractional step"));
    }
    Ok(class)
}

pub fn make_range(a: f64, s: f64, b: f64) -> Result<Matrix> {
    let c = Colon::new(a, s, b);
    if c.len() > 100_000_000 {
        return Err(Error::msg("Range is too large").hint("a for loop over a range makes its values one at a time and has no limit"));
    }
    Ok(Matrix::row_vec((0..c.len()).map(|k| c.at(k)).collect()))
}

/// The values of `a:s:b`, made as MATLAB's colon does: from both ends, so the last one is
/// `b` itself when the step reaches it (`0:0.1:0.3` ends at exactly 0.3).
struct Colon {
    a: f64,
    s: f64,
    /// The last value.
    hi: f64,
    /// Number of steps (one less than the number of values); None for no values.
    m: Option<usize>,
}

impl Colon {
    fn new(a: f64, s: f64, b: f64) -> Colon {
        if s == 0.0 || (s > 0.0 && a > b) || (s < 0.0 && a < b) || a.is_nan() || s.is_nan() || b.is_nan() {
            return Colon { a, s, hi: a, m: None };
        }
        let m = ((b - a) / s + 1e-10).floor();
        let hi = a + m * s;
        // the end value counts as reached within the same tolerance as the count
        let hi = if (hi - b).abs() <= 1e-10 * s.abs() { b } else { hi };
        Colon { a, s, hi, m: Some(m as usize) }
    }
    fn len(&self) -> usize {
        self.m.map_or(0, |m| m.saturating_add(1))
    }
    fn at(&self, k: usize) -> f64 {
        let m = self.m.unwrap_or(0);
        if 2 * k < m {
            self.a + k as f64 * self.s
        } else if 2 * k == m {
            // the middle of an even number of steps: halfway between the ends
            if m == 0 { self.a } else { (self.a + self.hi) / 2.0 }
        } else {
            self.hi - (m - k) as f64 * self.s
        }
    }
}

pub fn hcat(ms: &[Matrix]) -> Result<Matrix> {
    if ms.is_empty() {
        return Ok(Matrix::empty());
    }
    if ms.iter().any(Matrix::is_nd) {
        return crate::nd::cat(1, ms);
    }
    let rows = ms[0].rows;
    if let Some(bad) = ms.iter().find(|m| m.rows != rows) {
        return Err(Error::msg(format!(
            "Horizontal concatenation: row counts differ ({} vs {})",
            rows, bad.rows
        )));
    }
    let mut data = Vec::new();
    let mut cols = 0;
    for m in ms {
        data.extend_from_slice(&m.data);
        cols += m.cols;
    }
    Ok(Matrix::new(rows, cols, data))
}

pub fn vcat(ms: &[Matrix]) -> Result<Matrix> {
    if ms.iter().any(Matrix::is_nd) {
        return crate::nd::cat(0, ms);
    }
    let t: Vec<Matrix> = ms.iter().map(|m| m.transpose()).collect();
    hcat(&t)
        .map_err(|_| Error::msg("Vertical concatenation: column counts differ").hint("each row of a matrix must have the same number of elements"))
        .map(|m| m.transpose())
}

pub fn binary(op: BinOp, a: &Value, b: &Value) -> Result<Value> {
    // two real numbers: the common case in loops, without copies or overload checks
    if let (Value::Num(x) | Value::Bool(x), Value::Num(y) | Value::Bool(y)) = (a, b) {
        if x.rows == 1 && x.cols == 1 && y.rows == 1 && y.cols == 1 {
            if let Some(v) = scalar_binary(op, x.data[0], y.data[0]) {
                return Ok(v);
            }
        }
    }
    if let Some(r) = crate::calendar::binary(op, a, b) {
        return r;
    }
    if let Some(r) = crate::pattern::binary(op, a, b) {
        return r;
    }
    if let Some(r) = crate::data::categorical::binary(op, a, b) {
        return r;
    }
    if let Some(r) = crate::time::binary(op, a, b) {
        return r;
    }
    if let Some(r) = crate::units::binary(op, a, b) {
        return r;
    }
    if let Some(r) = crate::strings::binary(op, a, b) {
        return r;
    }
    if let Some(r) = crate::control::binary(op, a, b) {
        return r;
    }
    if let Some(r) = crate::symbolic::binary(op, a, b) {
        return r;
    }
    // "a" + "b" joins strings ('a' + 'b' adds character codes, as in MATLAB)
    if let (BinOp::Add, Value::Str(x), Value::Str(y) | Value::Char(y)) | (BinOp::Add, Value::Char(x), Value::Str(y)) = (op, a, b) {
        return Ok(Value::Str(format!("{x}{y}")));
    }
    if let Some(r) = crate::numtype::binary(op, a, b) {
        return r;
    }
    if let Some(r) = crate::sparse::binary(op, a, b) {
        return r;
    }
    if matches!(a, Value::Complex(_)) || matches!(b, Value::Complex(_)) {
        return crate::complex::binary(op, a, b);
    }
    let x = a.to_matrix()?;
    let y = b.to_matrix()?;
    if matches!(op, BinOp::ElPow | BinOp::MatPow) && (op == BinOp::ElPow || (x.is_scalar() && y.is_scalar())) && crate::complex::real_pow_is_complex(&x, &y) {
        // (-8) ^ (1/3) is complex, as in MATLAB
        return crate::complex::binary(op, a, b);
    }
    let bool_op = |f: fn(f64, f64) -> bool, name: &str| -> Result<Value> {
        Ok(Value::Bool(x.zip(&y, name, |p, q| f(p, q) as u8 as f64)?))
    };
    Ok(match op {
        BinOp::Add => Value::Num(x.zip(&y, "+", |p, q| p + q)?),
        BinOp::Sub => Value::Num(x.zip(&y, "-", |p, q| p - q)?),
        BinOp::ElMul => Value::Num(x.zip(&y, ".*", |p, q| p * q)?),
        BinOp::ElDiv => Value::Num(x.zip(&y, "./", |p, q| p / q)?),
        BinOp::ElLDiv => Value::Num(x.zip(&y, ".\\", |p, q| q / p)?),
        BinOp::ElPow => Value::Num(crate::tape::el_pow(&x, &y)?),
        BinOp::MatMul => Value::Num(x.matmul(&y)?),
        BinOp::MatDiv => {
            if y.is_scalar() {
                Value::Num(x.map(|p| p / y.data[0]))
            } else {
                // A / B = (B' \ A')'
                Value::Num(y.transpose().solve(&x.transpose())?.transpose())
            }
        }
        BinOp::MatLDiv => {
            if x.is_scalar() {
                Value::Num(y.map(|q| q / x.data[0]))
            } else {
                Value::Num(x.solve(&y)?)
            }
        }
        BinOp::MatPow => {
            if x.is_scalar() && y.is_scalar() {
                Value::scalar(crate::tape::pow(x.data[0], y.data[0]))
            } else if let Some(p) = y.as_scalar().filter(|p| p.fract() == 0.0) {
                Value::Num(x.powi(p as i64)?)
            } else {
                return Err(Error::msg("`^` needs a square matrix and an integer exponent").hint("use `.^` for element-wise power"));
            }
        }
        BinOp::Eq => bool_op(|p, q| p == q, "==")?,
        BinOp::Ne => bool_op(|p, q| p != q, "~=")?,
        BinOp::Lt => bool_op(|p, q| p < q, "<")?,
        BinOp::Le => bool_op(|p, q| p <= q, "<=")?,
        BinOp::Gt => bool_op(|p, q| p > q, ">")?,
        BinOp::Ge => bool_op(|p, q| p >= q, ">=")?,
        BinOp::And => bool_op(|p, q| p != 0.0 && q != 0.0, "&")?,
        BinOp::Or => bool_op(|p, q| p != 0.0 || q != 0.0, "|")?,
        BinOp::AndAnd | BinOp::OrOr => unreachable!(),
    })
}

/// `-v`, `+v` and `~v`.
fn unary(op: UnOp, v: Value) -> Result<Value> {
    Ok(match op {
        UnOp::Plus => v,
        op if matches!(v, Value::Typed(_)) => match &v {
            Value::Typed(t) => crate::numtype::unary(op, t),
            _ => unreachable!(),
        },
        UnOp::Neg if matches!(v, Value::Sparse(_)) => match &v {
            Value::Sparse(sp) => crate::sparse::negate(sp),
            _ => unreachable!(),
        },
        UnOp::Neg if matches!(v, Value::SparseComplex(_)) => match &v {
            Value::SparseComplex(z) => crate::sparse::complex::negate(z),
            _ => unreachable!(),
        },
        UnOp::Not if matches!(v, Value::SparseComplex(_)) => binary(BinOp::Eq, &v, &Value::scalar(0.0))?,
        UnOp::Neg if crate::calendar::of(&v).is_some() => crate::calendar::negate(&v).expect("calendar duration"),
        UnOp::Neg if matches!(v, Value::Sys(_)) => binary(BinOp::MatMul, &Value::scalar(-1.0), &v)?,
        UnOp::Neg if matches!(v, Value::Sym(_)) => binary(BinOp::MatMul, &Value::scalar(-1.0), &v)?,
        UnOp::Neg if matches!(v, Value::Complex(_) | Value::Quantity(_)) => binary(BinOp::MatMul, &Value::scalar(-1.0), &v)?,
        UnOp::Not if matches!(v, Value::Complex(_)) => binary(BinOp::Eq, &v, &Value::scalar(0.0))?,
        UnOp::Neg if matches!(&v, Value::Time(t) if t.kind == crate::time::TimeKind::Duration) => binary(BinOp::ElMul, &Value::scalar(-1.0), &v)?,
        // a number is negated where it is, without a copy
        UnOp::Neg => match v {
            Value::Num(mut m) => {
                m.data.iter_mut().for_each(|x| *x = -*x);
                Value::Num(m)
            }
            v => Value::Num(v.to_matrix()?.map(|x| -x)),
        },
        UnOp::Not => Value::Bool(v.to_matrix()?.map(|x| (x == 0.0) as u8 as f64)),
    })
}

/// `p op q` for two real scalars, as [`binary`] computes it; None where the result is not
/// a real number (a negative base to a fractional power is complex).
fn scalar_binary(op: BinOp, p: f64, q: f64) -> Option<Value> {
    scalar_op(op, p, q).map(|(x, b)| Operand::Real(x, b).into_value())
}

/// [`scalar_binary`] as a plain number and whether it is logical.
/// Builtins that only compute: calling them twice changes nothing.
pub(crate) const PURE: &[&str] = &["mod", "rem", "abs", "floor", "ceil", "round", "fix", "min", "max", "numel", "length", "size", "sqrt", "sign"];

/// How many binary operations hang off the left of `e`, counted up to 32.
fn left_spine(mut e: &Expr) -> usize {
    let mut n = 0;
    while n < 32 {
        match e {
            Expr::At(_, inner) => e = inner,
            Expr::Binary(op, a, _) if !matches!(op, BinOp::AndAnd | BinOp::OrOr) => {
                n += 1;
                e = a;
            }
            _ => break,
        }
    }
    n
}

/// A builtin's arithmetic on real scalars, for [`Interpreter::scalar_builtin`]: `None`
/// where the result is not real, so the builtin itself decides.
enum ScalarFn {
    One(fn(f64) -> Option<f64>),
    Two(fn(f64, f64) -> Option<f64>),
}

/// The scalar form of builtin `name` called with `n` arguments, if it has one. Each must
/// give exactly what the builtin gives (see builtins.rs).
fn scalar_fn(name: &str, n: usize) -> Option<ScalarFn> {
    use ScalarFn::{One, Two};
    fn nonneg(x: f64) -> bool {
        x >= 0.0 || x.is_nan()
    }
    Some(match (name, n) {
        ("abs", 1) => One(|x| Some(x.abs())),
        ("sqrt", 1) => One(|x| nonneg(x).then(|| x.sqrt())),
        ("exp", 1) => One(|x| Some(x.exp())),
        ("log", 1) => One(|x| nonneg(x).then(|| x.ln())),
        ("log10", 1) => One(|x| nonneg(x).then(|| x.log10())),
        ("log2", 1) => One(|x| nonneg(x).then(|| x.log2())),
        ("sin", 1) => One(|x| Some(x.sin())),
        ("cos", 1) => One(|x| Some(x.cos())),
        ("tan", 1) => One(|x| Some(x.tan())),
        ("asin", 1) => One(|x| (x.abs() <= 1.0 || x.is_nan()).then(|| x.asin())),
        ("acos", 1) => One(|x| (x.abs() <= 1.0 || x.is_nan()).then(|| x.acos())),
        ("atan", 1) => One(|x| Some(x.atan())),
        ("sinh", 1) => One(|x| Some(x.sinh())),
        ("cosh", 1) => One(|x| Some(x.cosh())),
        ("tanh", 1) => One(|x| Some(x.tanh())),
        ("floor", 1) => One(|x| Some(x.floor())),
        ("ceil", 1) => One(|x| Some(x.ceil())),
        ("fix", 1) => One(|x| Some(x.trunc())),
        ("round", 1) => One(|x| Some(x.round())),
        ("sign", 1) => One(|x| Some(if x > 0.0 { 1.0 } else if x < 0.0 { -1.0 } else { 0.0 })),
        ("deg2rad", 1) => One(|x| Some(x.to_radians())),
        ("rad2deg", 1) => One(|x| Some(x.to_degrees())),
        ("max" | "min", 1) => One(Some),
        ("max", 2) => Two(|x, y| Some(if y > x || x.is_nan() { y } else { x })),
        ("min", 2) => Two(|x, y| Some(if y < x || x.is_nan() { y } else { x })),
        ("mod", 2) => Two(|x, y| Some(if y == 0.0 { x } else { x - (x / y).floor() * y })),
        ("rem", 2) => Two(|x, y| Some(if y == 0.0 { x } else { x - (x / y).trunc() * y })),
        ("atan2", 2) => Two(|y, x| Some(y.atan2(x))),
        ("hypot", 2) => Two(|x, y| Some(x.hypot(y))),
        _ => return None,
    })
}

fn scalar_op(op: BinOp, p: f64, q: f64) -> Option<(f64, bool)> {
    let num = |x: f64| (x, false);
    let bool = |b: bool| (b as u8 as f64, true);
    Some(match op {
        BinOp::Add => num(p + q),
        BinOp::Sub => num(p - q),
        BinOp::ElMul | BinOp::MatMul => num(p * q),
        BinOp::ElDiv | BinOp::MatDiv => num(p / q),
        BinOp::ElLDiv | BinOp::MatLDiv => num(q / p),
        BinOp::ElPow | BinOp::MatPow if p >= 0.0 || q.fract() == 0.0 || !q.is_finite() => num(crate::tape::pow(p, q)),
        BinOp::ElPow | BinOp::MatPow => return None,
        BinOp::Eq => bool(p == q),
        BinOp::Ne => bool(p != q),
        BinOp::Lt => bool(p < q),
        BinOp::Le => bool(p <= q),
        BinOp::Gt => bool(p > q),
        BinOp::Ge => bool(p >= q),
        BinOp::And => bool(p != 0.0 && q != 0.0),
        BinOp::Or => bool(p != 0.0 || q != 0.0),
        BinOp::AndAnd | BinOp::OrOr => return None,
    })
}

fn collect_idents(e: &Expr, f: &mut dyn FnMut(&str)) {
    match e {
        Expr::Ident(n) => f(n),
        Expr::Matrix(rows) => rows.iter().flatten().for_each(|x| collect_idents(x, f)),
        Expr::Range(a, s, b) => {
            collect_idents(a, f);
            if let Some(s) = s {
                collect_idents(s, f);
            }
            collect_idents(b, f);
        }
        Expr::Binary(_, a, b) => {
            collect_idents(a, f);
            collect_idents(b, f);
        }
        Expr::Unary(_, a) | Expr::Transpose(a) | Expr::DotTranspose(a) => collect_idents(a, f),
        Expr::Call(c, args) => {
            collect_idents(c, f);
            args.iter().for_each(|x| collect_idents(x, f));
        }
        Expr::AnonFn(_, body) => collect_idents(body, f),
        Expr::Field(base, _) | Expr::At(_, base) => collect_idents(base, f),
        Expr::DynField(a, b) => {
            collect_idents(a, f);
            collect_idents(b, f);
        }
        Expr::CellIndex(c, args) => {
            collect_idents(c, f);
            args.iter().for_each(|x| collect_idents(x, f));
        }
        Expr::Cell(rows) => rows.iter().flatten().for_each(|x| collect_idents(x, f)),
        _ => {}
    }
}

fn levenshtein(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut cur = vec![i; b.len() + 1];
        for j in 1..=b.len() {
            let cost = (a[i - 1] != b[j - 1]) as usize;
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost);
        }
        prev = cur;
    }
    prev[b.len()]
}

/// Bind call arguments to parameter names. A final `varargin` parameter collects the
/// remaining arguments as a 1×n cell array. Err(n) when there are more arguments than
/// the n fixed parameters allow.
/// The first of a call's values, as an expression's one value.
fn first_value(out: Vec<Value>) -> Result<Value> {
    out.into_iter().next().ok_or_else(no_value)
}

fn no_value() -> Error {
    Error::msg("Expression produced no value").hint("this function does not return anything")
}

/// An error inside an anonymous function's body: its columns belong to where the body
/// was written, so the caller's column applies instead.
fn anon_error(mut e: Error) -> Error {
    if e.line.is_none() {
        e.col = None;
    }
    e
}

/// Memory of finished function calls kept for the next ones, so a call to a small
/// function allocates little: emptied variable tables, variable names, argument lists.
#[derive(Default)]
struct Spares {
    vars: Vec<FxMap<String, Value>>,
    names: Vec<String>,
    args: Vec<Vec<Value>>,
}

impl Spares {
    fn vars(&mut self) -> FxMap<String, Value> {
        self.vars.pop().unwrap_or_default()
    }
    fn args(&mut self, n: usize) -> Vec<Value> {
        match self.args.pop() {
            Some(mut v) => {
                v.reserve(n);
                v
            }
            None => Vec::with_capacity(n),
        }
    }
    fn name(&mut self, s: &str) -> String {
        match self.names.pop() {
            Some(mut n) => {
                n.clear();
                n.push_str(s);
                n
            }
            None => s.to_string(),
        }
    }
    /// Keep a finished workspace's table and names; its values are dropped.
    fn keep_vars(&mut self, mut vars: FxMap<String, Value>) {
        if self.vars.len() >= 32 || vars.capacity() > 64 {
            return;
        }
        for (name, _) in vars.drain() {
            if self.names.len() < 256 && name.capacity() <= 32 {
                self.names.push(name);
            }
        }
        self.vars.push(vars);
    }
    fn keep_args(&mut self, mut args: Vec<Value>) {
        if self.args.len() < 32 && args.capacity() <= 16 {
            args.clear();
            self.args.push(args);
        }
    }

    /// Bind a call's arguments to the parameter names (`varargin` takes the rest).
    /// Err(n) when there are more arguments than the n parameters.
    fn bind(&mut self, vars: &mut FxMap<String, Value>, params: &[String], mut args: Vec<Value>) -> std::result::Result<(), usize> {
        let (fixed, var_in) = match params.split_last() {
            Some((last, rest)) if last == "varargin" => (rest, true),
            _ => (params, false),
        };
        if !var_in && args.len() > fixed.len() {
            return Err(fixed.len());
        }
        let rest = if args.len() > fixed.len() { args.split_off(fixed.len()) } else { Vec::new() };
        for (p, a) in fixed.iter().zip(args.drain(..)) {
            let name = self.name(p);
            vars.insert(name, a);
        }
        self.keep_args(args);
        if var_in {
            let n = rest.len();
            let c = crate::containers::CellArray::new(if n == 0 { 0 } else { 1 }, n, rest);
            vars.insert("varargin".to_string(), Value::Cell(Rc::new(c)));
        }
        Ok(())
    }
}


/// The elements of `m` at resolved indices (1-D or 2-D), shaped as MATLAB shapes them.
fn gather(m: &Matrix, idx: &[Idx]) -> Result<Matrix> {
    // N-D values or index arrays: the general N-D code
    if m.is_nd() || idx.len() > 2 || idx.iter().any(|i| matches!(i, Idx::List(_, s) if s.len() > 2)) {
        return crate::nd::index(m, idx);
    }
let out = match idx {
        [] => m.clone(),
        [one] => {
            let n = m.numel();
            let (list, ishape) = match one {
                Idx::All => ((0..n).collect::<Vec<_>>(), (n, 1)),
                Idx::List(l, s) => (l.clone(), (s[0], s.get(1).copied().unwrap_or(1))),
            };
            for &i in &list {
                if i >= n {
                    return Err(Error::msg(format!("Index {} out of bounds; value has {n} elements", i + 1)));
                }
            }
            let data: Vec<f64> = list.iter().map(|&i| m.data[i]).collect();
            let len = data.len();
            if matches!(one, Idx::All) {
                Matrix::col_vec(data)
            } else if m.rows == 1 && (ishape.0 == 1 || ishape.1 == 1) {
                Matrix::row_vec(data)
            } else if m.cols == 1 && (ishape.0 == 1 || ishape.1 == 1) {
                Matrix::col_vec(data)
            } else if ishape.0 * ishape.1 == len {
                Matrix::new(ishape.0, ishape.1, data)
            } else {
                Matrix::col_vec(data)
            }
        }
        [ri, ci] => {
            let rows: Vec<usize> = match ri {
                Idx::All => (0..m.rows).collect(),
                Idx::List(l, _) => l.clone(),
            };
            let cols: Vec<usize> = match ci {
                Idx::All => (0..m.cols).collect(),
                Idx::List(l, _) => l.clone(),
            };
            if let Some(&r) = rows.iter().find(|&&r| r >= m.rows) {
                return Err(Error::msg(format!("Row index {} out of bounds; value has {} rows", r + 1, m.rows)));
            }
            if let Some(&c) = cols.iter().find(|&&c| c >= m.cols) {
                return Err(Error::msg(format!("Column index {} out of bounds; value has {} columns", c + 1, m.cols)));
            }
            let mut out = Matrix::zeros(rows.len(), cols.len());
            for (j, &c) in cols.iter().enumerate() {
                for (i, &r) in rows.iter().enumerate() {
                    out.set(i, j, m.get(r, c));
                }
            }
            out
        }
        _ => return Err(Error::msg("Only 1-D and 2-D indexing is supported")),
    };
    Ok(out)
}

/// The expression that reads `name` followed by `path` (`s.a{2}(3)`).
fn path_expr(name: &str, path: &[Access]) -> Expr {
    path.iter().fold(Expr::Ident(name.to_string()), |e, a| match a {
        Access::Paren(args) => Expr::Call(Box::new(e), args.clone()),
        Access::Brace(args) => Expr::CellIndex(Box::new(e), args.clone()),
        Access::Field(f) => Expr::Field(Box::new(e), f.clone()),
        Access::DynField(x) => Expr::DynField(Box::new(e), Box::new(x.clone())),
    })
}

/// One index value as positions: a logical mask, or whole numbers from 1.
fn value_to_idx(v: &Value) -> Result<Idx> {
    Ok(match v {
        // integer and single indices count like doubles: v(int8(2))
        Value::Typed(t) => return value_to_idx(&Value::Num(t.m.clone())),
        // a mask stands for find(mask): a row for a row mask, else a column
        Value::Bool(m) => {
            let list: Vec<usize> = m.data.iter().enumerate().filter(|(_, &x)| x != 0.0).map(|(i, _)| i).collect();
            let shape = if m.rows == 1 && !m.is_nd() { vec![1, list.len()] } else { vec![list.len(), 1] };
            Idx::List(list, shape)
        }
        Value::Num(m) => {
            let mut idx = Vec::with_capacity(m.numel());
            for &x in &m.data {
                if x < 1.0 || x.fract() != 0.0 {
                    return Err(Error::msg(format!("Index {} is invalid", crate::value::fmt_num(x)))
                        .hint("indices start at 1 and must be whole numbers"));
                }
                idx.push(x as usize - 1);
            }
            Idx::List(idx, m.dims())
        }
        _ => return Err(Error::msg("Indices must be numbers or logical masks")),
    })
}

/// A value on its way through an expression. Real scalars stay plain numbers, so scalar
/// code (`s = s + k * k`) allocates nothing until a value is stored, and often not even
/// then (see [`Interpreter::store_scalar`]).
pub(crate) enum Operand {
    /// A real double scalar, or a logical one (`true`).
    Real(f64, bool),
    Val(Value),
}

impl From<Value> for Operand {
    /// A real scalar becomes a plain number; anything else stays a value.
    fn from(v: Value) -> Operand {
        match &v {
            Value::Num(m) if m.rows == 1 && m.cols == 1 => Operand::Real(m.data[0], false),
            Value::Bool(m) if m.rows == 1 && m.cols == 1 => Operand::Real(m.data[0], true),
            _ => Operand::Val(v),
        }
    }
}

impl Operand {
    fn into_value(self) -> Value {
        match self {
            Operand::Real(x, false) => Value::scalar(x),
            Operand::Real(x, true) => Value::Bool(Matrix::scalar(x)),
            Operand::Val(v) => v,
        }
    }
}

/// Subscripts from [`Interpreter::eval_subscripts`]: `One(positions, count)` for one or
/// two whole-number subscripts (0-based, not yet checked against the size), else the
/// general index list.
enum Subs {
    One([usize; 2], usize),
    General(Vec<Idx>),
}

/// `a, b, c` for an error message, or "none".
fn list_fields(f: &[String]) -> String {
    if f.is_empty() { "none".into() } else { f.join(", ") }
}

/// The names of the variables given as arguments, for `inputname` (`None` where an
/// argument is not a plain variable). All `None` when a cs-list changed the count.
fn arg_names(args: &[Expr], given: usize) -> Vec<Option<String>> {
    if given != args.len() {
        return vec![None; given];
    }
    args.iter().map(|e| if let Expr::Ident(n) = e.strip() { Some(n.clone()) } else { None }).collect()
}

/// [`arg_names`] for `obj.f(args)`, which is `f(obj, args)`: the object's name first.
fn method_arg_names(base: &Expr, args: &[Expr], given: usize) -> Vec<Option<String>> {
    let first = if let Expr::Ident(n) = base.strip() { Some(n.clone()) } else { None };
    std::iter::once(first).chain(arg_names(args, given.saturating_sub(1))).collect()
}

/// The first name of `a.b.c` written as plain names (None for anything else).
fn dotted_root(e: &Expr) -> Option<&str> {
    match e.strip() {
        Expr::Ident(n) => Some(n),
        Expr::Field(base, _) => dotted_root(base),
        _ => None,
    }
}

/// `a.b.c` written as plain names, as the dotted text "a.b.c" (None for anything else).
fn dotted_name(e: &Expr) -> Option<String> {
    match e.strip() {
        Expr::Ident(n) => Some(n.clone()),
        Expr::Field(base, name) => dotted_name(base).map(|b| format!("{b}.{name}")),
        _ => None,
    }
}
