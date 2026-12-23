//! Function files on a search path: `addpath("lib")`, then calling `area(2)` runs the
//! `function` in `lib/area.nm` (or `area.m`). A file without a leading `function` is a
//! script and runs in the caller's workspace.
//!
//! Lookup order for a name: variables, local functions of the current file, functions
//! defined in the running code, files (the current folder first, then the search path in
//! order), then builtins — so a file shadows a builtin of the same name, as in MATLAB.
//! The folders are listed once per run (and again after `addpath`, `rmpath` or `cd`);
//! parsed files are cached and re-read when they change.
//!
//! [`Interpreter::use_user_path`] sets up the path every Numera front end starts with:
//! the folders saved with `savepath` (or in the app's Settings), then the user library
//! folder ([`crate::locations::lib_dir`]), then the installed packages
//! ([`crate::packages`]).
//!
//! A function's help is its leading comment: the comment lines right after the
//! `function` line, or, if there are none, the comment block at the top of the file.

use crate::ast::{FuncDef, Stmt, StmtKind};
use crate::error::{Error, Result};
use crate::interp::Interpreter;
use crate::value::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::SystemTime;

/// The code a function or statement came from, so an error can show the right line.
#[derive(Debug)]
pub(crate) struct Origin {
    pub text: Rc<str>,
    /// File name for display, or None for the code being run.
    pub file: Option<String>,
    /// The file's full path, for `mfilename` (None for code typed or given as text).
    pub path: Option<Rc<Path>>,
}

pub(crate) enum Unit {
    /// A function file: its first function, and every function in it (for local calls).
    Function { main: Rc<FuncDef>, locals: crate::interp::LocalFunctions },
    Script(Rc<Vec<Stmt>>),
    /// A classdef file: the class, and the functions after it.
    Class { def: Rc<crate::ast::ClassDef>, locals: HashMap<String, Rc<FuncDef>> },
}

pub(crate) struct Loaded {
    pub unit: Unit,
    pub origin: Rc<Origin>,
    modified: Option<SystemTime>,
}

/// File extensions tried, in order.
const EXTENSIONS: &[&str] = &["nm", "m"];

impl Interpreter {
    /// The file that defines `name`, if any: current folder first, then the search path.
    pub(crate) fn find_file(&mut self, name: &str) -> Option<PathBuf> {
        let fresh = self.path_index.is_none();
        let found = self.indexed_file(name);
        // a file made in the current folder since the listing was read (a script that
        // writes a function file and calls it): read the folders again
        let named = !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_');
        if found.is_none() && !fresh && named && (EXTENSIONS.iter().any(|x| Path::new(&format!("{name}.{x}")).is_file()) || Path::new(&format!("@{name}")).is_dir()) {
            self.path_index = None;
            return self.indexed_file(name);
        }
        found
    }

    /// [`Interpreter::find_file`] in the folder listing (read when there is none).
    fn indexed_file(&mut self, name: &str) -> Option<PathBuf> {
        if self.path_index.is_none() {
            let mut index = HashMap::new();
            for dir in std::iter::once(PathBuf::from(".")).chain(self.search_path.iter().cloned()) {
                let Ok(entries) = std::fs::read_dir(&dir) else { continue };
                let mut found: Vec<(String, usize, PathBuf)> = Vec::new();
                for e in entries.flatten() {
                    let p = e.path();
                    // a class folder @Name holds Name.m (the classdef) and its methods' files
                    if let Some(class) = p.file_name().and_then(|s| s.to_str()).and_then(|s| s.strip_prefix('@')) {
                        for (rank, ext) in EXTENSIONS.iter().enumerate() {
                            let f = p.join(format!("{class}.{ext}"));
                            if f.is_file() {
                                found.push((class.to_string(), rank, f));
                                break;
                            }
                        }
                        continue;
                    }
                    let (Some(stem), Some(ext)) = (p.file_stem().and_then(|s| s.to_str()), p.extension().and_then(|s| s.to_str())) else { continue };
                    if let Some(rank) = EXTENSIONS.iter().position(|x| *x == ext) {
                        if p.is_file() {
                            found.push((stem.to_string(), rank, p));
                        }
                    }
                }
                // within a folder .nm wins over .m; earlier folders win over later ones
                found.sort_by_key(|f| f.1);
                for (stem, _, p) in found {
                    index.entry(stem).or_insert(p);
                }
            }
            self.path_index = Some(index);
        }
        self.path_index.as_ref().and_then(|i| i.get(name).cloned())
    }

    /// Forget the folder listing, so the next lookup sees new files and folders.
    pub(crate) fn refresh_path(&mut self) {
        self.path_index = None;
    }

    /// Parse a function or script file, reusing the cached parse while the file is unchanged.
    pub(crate) fn load_file(&mut self, path: &Path) -> Result<Rc<Loaded>> {
        let modified = std::fs::metadata(path).and_then(|m| m.modified()).ok();
        if let Some(l) = self.file_cache.get(path) {
            if l.modified == modified && modified.is_some() {
                return Ok(l.clone());
            }
        }
        let shown = path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned());
        let text: Rc<str> = std::fs::read_to_string(path).map_err(|e| Error::msg(format!("cannot read `{}`: {e}", path.display())))?.into();
        let origin = Rc::new(Origin { text: text.clone(), file: Some(shown.clone()), path: Some(Rc::from(std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf()).as_path())) });
        let stmts = crate::parser::parse_file(&text).map_err(|mut e| {
            e.info.file = Some(shown.clone());
            e.with_source(&text)
        })?;
        let unit = match stmts.first().map(|s| &s.kind) {
            Some(StmtKind::Function(main)) => {
                let mut locals = HashMap::new();
                for s in &stmts {
                    match &s.kind {
                        StmtKind::Function(f) => {
                            locals.insert(f.name.clone(), f.clone());
                        }
                        _ => {
                            let mut e = Error::msg("a function file can only contain functions")
                                .hint("move the other statements into a function, or into a separate script")
                                .at_line(s.line);
                            e.info.file = Some(shown);
                            return Err(e.with_source(&text));
                        }
                    }
                }
                Unit::Function { main: main.clone(), locals: Rc::new(locals) }
            }
            Some(StmtKind::Classdef(def)) => {
                let mut locals = HashMap::new();
                for s in &stmts[1..] {
                    match &s.kind {
                        StmtKind::Function(f) => {
                            locals.insert(f.name.clone(), f.clone());
                        }
                        _ => {
                            let mut e = Error::msg("after the classdef, a class file can only contain functions").at_line(s.line);
                            e.info.file = Some(shown);
                            return Err(e.with_source(&text));
                        }
                    }
                }
                Unit::Class { def: def.clone(), locals }
            }
            _ => Unit::Script(Rc::new(stmts)),
        };
        let loaded = Rc::new(Loaded { unit, origin, modified });
        self.file_cache.insert(path.to_path_buf(), loaded.clone());
        Ok(loaded)
    }

    /// Run the function or script in file `path`.
    pub(crate) fn call_file(&mut self, path: &Path, args: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
        let loaded = self.load_file(path)?;
        match &loaded.unit {
            Unit::Function { main, locals } => self.call_user_in(main, Some(loaded.origin.clone()), Some(locals.clone()), args, nargout),
            Unit::Class { .. } => {
                let info = self.class_from_file(path)?.ok_or_else(|| Error::msg(format!("`{}` is not a class file", path.display())))?;
                self.construct(&info, args, nargout)
            }
            Unit::Script(stmts) => {
                if !args.is_empty() {
                    return Err(Error::msg(format!("`{}` is a script, so it takes no arguments", path.display()))
                        .hint("start the file with `function out = name(args)` to make it a function"));
                }
                let stmts = stmts.clone();
                self.with_origin(loaded.origin.clone(), |it| it.exec_stmts(&stmts))?;
                Ok(vec![])
            }
        }
    }
}

/// A function file found on the search path, for the help window and the app's lists.
#[derive(Clone, Debug, PartialEq)]
pub struct UserFunction {
    pub name: String,
    pub path: PathBuf,
    /// Help in the built-in style: `sig — first line`, then indented lines.
    pub help: String,
    /// The package the file belongs to, if any.
    pub package: Option<String>,
    /// True for a script file (no leading `function`).
    pub script: bool,
    /// True if the file is in the current folder rather than on the search path.
    pub in_current_folder: bool,
}

fn is_comment(l: &str) -> bool {
    let t = l.trim_start();
    t.starts_with('%') || t.starts_with('#')
}

fn strip_comment(l: &str) -> String {
    let t = l.trim_start().trim_start_matches(['%', '#']);
    t.strip_prefix(' ').unwrap_or(t).trim_end().to_string()
}

/// True if `line` is the `function` line that defines `name` (any function if None).
fn defines(line: &str, name: Option<&str>) -> bool {
    let Some(rest) = line.trim_start().strip_prefix("function") else { return false };
    if !rest.starts_with([' ', '\t', '[']) {
        return false;
    }
    let Some(name) = name else { return true };
    let head = rest.split(['(', '%', '#', ';']).next().unwrap_or("");
    let head = head.rsplit('=').next().unwrap_or(head);
    head.trim() == name
}

/// The comment block starting at line `from` (after any blank lines), without the
/// comment marks; None if there is none.
fn comment_block(lines: &[&str], from: usize) -> Option<String> {
    let mut i = from;
    while i < lines.len() && lines[i].trim().is_empty() {
        i += 1;
    }
    let mut out = Vec::new();
    while i < lines.len() && is_comment(lines[i]) {
        let t = lines[i].trim();
        // block-comment fences and section marks carry no text
        if !matches!(t, "%{" | "%}" | "#{" | "#}") {
            out.push(strip_comment(lines[i]));
        }
        i += 1;
    }
    let text = out.join("\n").trim_matches('\n').to_string();
    (!text.trim().is_empty()).then_some(text)
}

/// The help text of function `name` in source `text` (None: a script's): the comment
/// right after its `function` line, else, for the first function or a script, the
/// comment block at the top of the file (Octave puts help there).
pub(crate) fn help_from_text(text: &str, name: Option<&str>) -> Option<String> {
    let lines: Vec<&str> = text.lines().collect();
    let def = name.and_then(|n| lines.iter().position(|l| defines(l, Some(n))));
    if let Some(d) = def {
        if let Some(h) = comment_block(&lines, d + 1) {
            return Some(h);
        }
    }
    let first_code = lines.iter().position(|l| !l.trim().is_empty() && !is_comment(l));
    if def.is_some() && def != first_code {
        return None;
    }
    if first_code == Some(0) {
        return None;
    }
    let h = comment_block(&lines, 0)?;
    // a licence header is not help
    if h.to_ascii_lowercase().starts_with("copyright") {
        return None;
    }
    Some(h)
}

/// `[a, b] = name(x, y)` for a function definition.
pub(crate) fn signature(f: &FuncDef) -> String {
    let outs = match f.outputs.as_slice() {
        [] => String::new(),
        [o] => format!("{o} = "),
        os => format!("[{}] = ", os.join(", ")),
    };
    format!("{outs}{}({})", f.name, f.params.join(", "))
}

/// Built-in style help (`sig — first line`, then the rest indented) from a signature
/// and a comment.
fn format_help(sig: &str, comment: Option<&str>, fallback: &str) -> String {
    let Some(c) = comment else { return format!("{sig} — {fallback}") };
    let mut lines = c.lines();
    let first = lines.next().unwrap_or("").trim();
    // MATLAB's H1 line often repeats the name in capitals: `AREA  Area of a circle`
    let mut s = format!("{sig} — {first}");
    let rest: Vec<&str> = lines.collect();
    let indent = rest.iter().filter(|l| !l.trim().is_empty()).map(|l| l.len() - l.trim_start().len()).min().unwrap_or(0);
    for l in rest {
        s.push('\n');
        if !l.trim().is_empty() {
            s.push_str("  ");
            s.push_str(&l[indent..]);
        }
    }
    s
}

impl Interpreter {
    /// The folders searched for function files after the current folder, in order.
    pub fn search_path(&self) -> &[PathBuf] {
        &self.search_path
    }

    /// Replace the search path (the current folder is always searched first).
    pub fn set_search_path(&mut self, folders: Vec<PathBuf>) {
        self.search_path = folders;
        self.refresh_path();
    }

    /// Set up the path every session starts with: the saved folders (`savepath`, the
    /// app's Settings), the user library folder, then the installed packages that load
    /// automatically (with what they depend on).
    pub fn use_user_path(&mut self) {
        let mut path: Vec<PathBuf> = crate::locations::saved_path();
        let lib = crate::locations::lib_dir();
        if !path.contains(&lib) {
            path.push(lib);
        }
        let all = crate::packages::installed();
        for p in all.iter().filter(|p| p.autoload) {
            // a package whose dependencies are missing still loads; calls into them fail
            let chain = crate::packages::with_dependencies(&p.name, &all).unwrap_or_else(|_| vec![p.clone()]);
            for q in chain {
                if !path.contains(&q.dir) {
                    path.push(q.dir);
                }
            }
        }
        self.set_search_path(path);
    }

    /// The folders that `savepath` keeps: the path without the library folder and packages.
    pub fn user_folders(&self) -> Vec<PathBuf> {
        let lib = crate::locations::lib_dir();
        let pkgs = crate::locations::packages_dir();
        self.search_path.iter().filter(|p| **p != lib && !p.starts_with(&pkgs)).cloned().collect()
    }

    /// Help for a user function `name` (defined in the running code, or a file on the
    /// path), in the built-in style, with where it comes from on the last line.
    pub fn user_help(&mut self, name: &str) -> Option<String> {
        if let Some(f) = self.functions.get(name).cloned() {
            let text = self.func_origins.get(name).map(|o| o.text.clone());
            let comment = text.and_then(|t: Rc<str>| help_from_text(&t, Some(name)));
            return Some(format!("{}\n  (defined in the running code)", format_help(&signature(&f), comment.as_deref(), "a function defined in the running code")));
        }
        let path = self.find_file(name)?;
        let f = self.describe_file(name, &path)?;
        let mut s = f.help;
        s.push_str(&format!("\n  ({})", f.path.display()));
        Some(s)
    }

    fn describe_file(&mut self, name: &str, path: &Path) -> Option<UserFunction> {
        let packages = crate::packages::installed();
        let package = packages.iter().find(|p| path.parent() == Some(p.dir.as_path())).map(|p| p.name.clone());
        let relative = path.parent().is_some_and(|d| d == Path::new("."));
        let path = if relative { canonical(path).unwrap_or_else(|_| path.to_path_buf()) } else { path.to_path_buf() };
        // a file in the current folder that is also on the path (cd into the library) counts as on the path
        let in_current_folder = relative && !path.parent().is_some_and(|d| self.search_path.iter().any(|p| p == d));
        let (help, script) = match self.load_file(&path) {
            Ok(l) => match &l.unit {
                Unit::Function { main, .. } => {
                    let c = help_from_text(&l.origin.text, Some(&main.name));
                    (format_help(&signature(main), c.as_deref(), "a function file with no help comment"), false)
                }
                Unit::Script(_) => {
                    let c = help_from_text(&l.origin.text, None);
                    (format_help(name, c.as_deref(), "a script file with no help comment"), true)
                }
                Unit::Class { .. } => {
                    let c = help_from_text(&l.origin.text, None);
                    (format_help(name, c.as_deref(), "a class file with no help comment"), false)
                }
            },
            Err(e) => (format!("{name} — cannot be read: {}", e.message), false),
        };
        Some(UserFunction { name: name.to_string(), path, help, package, script, in_current_folder })
    }

    /// Every function and script file the next call could find, by name.
    pub fn user_functions(&mut self) -> Vec<UserFunction> {
        self.refresh_path();
        self.find_file("");
        let mut entries: Vec<(String, PathBuf)> = self.path_index.as_ref().map(|i| i.iter().map(|(k, v)| (k.clone(), v.clone())).collect()).unwrap_or_default();
        entries.sort();
        entries.into_iter().filter_map(|(n, p)| self.describe_file(&n, &p)).collect()
    }
}

fn path_list(it: &Interpreter) -> String {
    let lib = crate::locations::lib_dir();
    let packages = crate::packages::installed();
    let mut s = String::from("  . (current folder)\n");
    for p in &it.search_path {
        let note = if *p == lib {
            "  (your library folder)".to_string()
        } else if let Some(k) = packages.iter().find(|k| k.dir == *p) {
            format!("  (package {})", k.name)
        } else if !p.is_dir() {
            "  (missing)".to_string()
        } else {
            String::new()
        };
        s.push_str(&format!("  {}{note}\n", p.display()));
    }
    s
}

/// `dir` and every folder under it, except hidden, `private`, `+namespace` and `@class` folders.
fn genpath(dir: &Path, out: &mut Vec<PathBuf>) {
    out.push(dir.to_path_buf());
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut subs: Vec<PathBuf> = entries
        .flatten()
        .filter(|e| e.path().is_dir())
        .filter(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            !(n.starts_with(['.', '+', '@']) || n == "private" || n == "__MACOSX")
        })
        .map(|e| e.path())
        .collect();
    subs.sort();
    for d in subs {
        genpath(&d, out);
    }
}

fn joined(paths: &[PathBuf]) -> String {
    std::env::join_paths(paths).map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

fn str_args(a: &[Value]) -> Result<Vec<String>> {
    a.iter().map(|v| v.as_str().map(str::to_string)).collect()
}

fn pkg(it: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    use crate::containers::StructArray;
    let args = str_args(&a)?;
    let Some((cmd, rest)) = args.split_first() else {
        return Err(Error::msg("pkg needs a command").hint("pkg install <folder or zip>, pkg list, pkg load <name>, pkg unload <name>, pkg uninstall <name>, pkg describe <name>, pkg prefix"));
    };
    let need = |what: &str| -> Result<()> {
        if rest.is_empty() {
            Err(Error::msg(format!("pkg {cmd} needs {what}")))
        } else {
            Ok(())
        }
    };
    let names = |it: &Interpreter| -> Vec<String> { crate::packages::installed().into_iter().filter(|p| it.search_path.contains(&p.dir)).map(|p| p.name).collect() };
    match cmd.as_str() {
        "install" => {
            need("a folder or .zip file")?;
            let mut out = String::new();
            for src in rest.iter().filter(|s| !s.starts_with('-')) {
                let (p, missing) = crate::packages::install(Path::new(src))?;
                out.push_str(&format!("installed {}{} in {}\n", p.name, if p.version.is_empty() { String::new() } else { format!(" {}", p.version) }, p.dir.display()));
                if !missing.is_empty() {
                    out.push_str(&format!("  warning: it needs {} — install {} too\n", missing.join(", "), if missing.len() == 1 { "that" } else { "those" }));
                }
                // reinstalling: forget the old files
                it.file_cache.retain(|k, _| !k.starts_with(&p.dir));
                // load it now; missing dependencies leave it loaded on its own
                let all = crate::packages::installed();
                let chain = crate::packages::with_dependencies(&p.name, &all).unwrap_or_else(|_| vec![p.clone()]);
                for q in chain {
                    if !it.search_path.contains(&q.dir) {
                        it.search_path.push(q.dir);
                    }
                }
                it.refresh_path();
            }
            if nargout == 0 {
                it.print(&out);
            }
            Ok(vec![])
        }
        "uninstall" | "remove" => {
            need("a package name")?;
            for n in rest {
                if let Some(p) = crate::packages::find(n) {
                    it.search_path.retain(|d| *d != p.dir);
                }
                let dir = crate::packages::uninstall(n)?;
                it.file_cache.retain(|k, _| !k.starts_with(&dir));
                it.print(&format!("removed {n} ({})\n", dir.display()));
            }
            it.refresh_path();
            Ok(vec![])
        }
        "load" => {
            need("a package name")?;
            let all = crate::packages::installed();
            if rest.iter().any(|n| n == "all") {
                for p in &all {
                    if !it.search_path.contains(&p.dir) {
                        it.search_path.push(p.dir.clone());
                    }
                }
            }
            for n in rest.iter().filter(|n| *n != "all") {
                for p in crate::packages::with_dependencies(n, &all)? {
                    if !it.search_path.contains(&p.dir) {
                        it.search_path.push(p.dir);
                    }
                }
            }
            it.refresh_path();
            Ok(vec![])
        }
        "unload" => {
            need("a package name")?;
            let all = crate::packages::installed();
            for n in rest {
                if n == "all" {
                    it.search_path.retain(|d| !all.iter().any(|p| p.dir == *d));
                    continue;
                }
                let p = all.iter().find(|p| p.name == *n).ok_or_else(|| Error::msg(format!("there is no installed package called `{n}`")))?;
                it.search_path.retain(|d| *d != p.dir);
            }
            it.refresh_path();
            Ok(vec![])
        }
        "list" => {
            let all = crate::packages::installed();
            let loaded = names(it);
            if nargout > 0 {
                let fields = ["name", "version", "description", "depends", "loaded", "dir"].map(String::from).to_vec();
                let elems = all
                    .iter()
                    .map(|p| {
                        vec![
                            Value::Str(p.name.clone()),
                            Value::Str(p.version.clone()),
                            Value::Str(p.description.clone()),
                            Value::Cell(std::rc::Rc::new(crate::containers::CellArray::row(p.depends.iter().map(|d| Value::Str(d.clone())).collect()))),
                            Value::Bool(crate::Matrix::scalar(loaded.contains(&p.name) as u8 as f64)),
                            Value::Str(p.dir.display().to_string()),
                        ]
                    })
                    .collect::<Vec<_>>();
                return Ok(vec![Value::Struct(std::rc::Rc::new(StructArray { nd: Vec::new(), class: None, rows: 1, cols: elems.len(), fields, elems }))]);
            }
            if all.is_empty() {
                it.print(&format!("No packages installed. Install one with `pkg install <folder or zip>`; they go in {}\n", crate::locations::packages_dir().display()));
                return Ok(vec![]);
            }
            let w = all.iter().map(|p| p.name.chars().count()).max().unwrap_or(4).max(7);
            let mut s = format!("{:<w$}  {:<9}  {:<6}  folder\n", "Package", "Version", "Loaded");
            for p in &all {
                let l = if loaded.contains(&p.name) { "yes" } else { "no" };
                s.push_str(&format!("{:<w$}  {:<9}  {:<6}  {}\n", p.name, p.version, l, p.dir.display()));
            }
            it.print(&s);
            Ok(vec![])
        }
        "describe" => {
            need("a package name")?;
            let mut s = String::new();
            for n in rest {
                let p = crate::packages::find(n).ok_or_else(|| Error::msg(format!("there is no installed package called `{n}`")).hint("`pkg list` shows the installed packages"))?;
                s.push_str(&format!("{}{}\n", p.name, if p.version.is_empty() { String::new() } else { format!(" {}", p.version) }));
                if !p.description.is_empty() {
                    s.push_str(&format!("  {}\n", p.description));
                }
                if !p.depends.is_empty() {
                    s.push_str(&format!("  needs: {}\n", p.depends.join(", ")));
                }
                s.push_str(&format!("  folder: {}\n", p.dir.display()));
                let mut fns: Vec<String> = std::fs::read_dir(&p.dir)
                    .map(|r| r.flatten().filter_map(|e| {
                        let path = e.path();
                        let ext = path.extension()?.to_str()?;
                        (ext == "nm" || ext == "m").then(|| path.file_stem()?.to_str().map(String::from))?
                    }).collect())
                    .unwrap_or_default();
                fns.sort();
                fns.dedup();
                s.push_str(&format!("  functions: {}\n", fns.join(", ")));
            }
            it.print(&s);
            Ok(vec![])
        }
        "prefix" => {
            let d = crate::locations::packages_dir().display().to_string();
            if nargout == 0 {
                it.print(&format!("{d}\n"));
                return Ok(vec![]);
            }
            Ok(vec![Value::Str(d)])
        }
        other => Err(Error::msg(format!("pkg has no command `{other}`")).hint("pkg install, pkg uninstall, pkg list, pkg load, pkg unload, pkg describe, pkg prefix")),
    }
}

pub fn register(it: &mut Interpreter) {
    it.register(
        "addpath",
        "addpath(\"folder\") — look for function files (name.nm or name.m) in that folder too.\n  Folders added last are searched first; addpath(\"folder\", \"-end\") adds at the end.\n  addpath(genpath(\"folder\")) adds a folder with all its subfolders. savepath keeps the path for later sessions.",
        |it, a, _| {
            let at_end = matches!(a.last(), Some(Value::Str(s)) if s == "-end" || s == "-END");
            let mut dirs = Vec::new();
            for v in &a {
                let s = v.as_str()?;
                if s.eq_ignore_ascii_case("-end") || s.eq_ignore_ascii_case("-begin") {
                    continue;
                }
                // several folders may come in one string, separated like PATH
                // (an empty entry, as at the end of a genpath list, is skipped)
                for d in std::env::split_paths(s).filter(|d| !d.as_os_str().is_empty()) {
                    if !d.is_dir() {
                        return Err(Error::msg(format!("`{}` is not a folder", d.display())).hint(format!("relative folders start at the current folder, {}", std::env::current_dir().map(|p| p.display().to_string()).unwrap_or_default())));
                    }
                    let d = canonical(&d).unwrap_or(d);
                    dirs.push(d);
                }
            }
            it.refresh_path();
            it.search_path.retain(|p| !dirs.contains(p));
            if at_end {
                it.search_path.extend(dirs);
            } else {
                for d in dirs.into_iter().rev() {
                    it.search_path.insert(0, d);
                }
            }
            Ok(vec![])
        },
    );
    it.register("rmpath", "rmpath(\"folder\") — stop looking for function files in that folder (several may be given, or one genpath string)", |it, a, _| {
        it.refresh_path();
        for v in &a {
            for d in std::env::split_paths(v.as_str()?).filter(|d| !d.as_os_str().is_empty()) {
                let d = canonical(&d).unwrap_or(d);
                it.search_path.retain(|p| *p != d);
            }
        }
        Ok(vec![])
    });
    it.register("path", "path — list the folders searched for function files; p = path returns them as text\n  The current folder is searched first, then these in order: your folders, your library folder (userpath), then loaded packages.", |it, _, nargout| {
        if nargout == 0 {
            let s = path_list(it);
            it.print(&s);
            return Ok(vec![]);
        }
        Ok(vec![Value::Str(joined(&it.search_path))])
    });
    it.register("genpath", "genpath(\"folder\") — the folder and all its subfolders, as one path text for addpath\n  Each folder ends with pathsep, as in MATLAB. Hidden folders, private folders and +namespace / @class folders are left out.", |_, a, _| {
        let d = a.first().ok_or_else(|| Error::msg("missing argument 1"))?.as_str()?;
        let d = PathBuf::from(d);
        if !d.is_dir() {
            return Ok(vec![Value::Char(String::new())]);
        }
        let mut out = Vec::new();
        genpath(&canonical(&d).unwrap_or(d), &mut out);
        let mut s = joined(&out);
        s.push(if cfg!(windows) { ';' } else { ':' });
        Ok(vec![Value::Char(s)])
    });
    it.register("userpath", "userpath — your library folder: function files there can be called by name from anywhere\n  It is ~/Numera/lib (or $NUMERA_HOME/lib) and is always on the path.", |it, _, nargout| {
        let d = crate::locations::lib_dir().display().to_string();
        if nargout == 0 {
            it.print(&format!("{d}\n"));
            return Ok(vec![]);
        }
        Ok(vec![Value::Str(d)])
    });
    it.register("savepath", "savepath — keep the folders added with addpath for later sessions (in ~/Numera/pathdef.txt)\n  savepath(\"file\") writes them to that file instead. The library folder and packages are always added.", |it, a, nargout| {
        let folders = it.user_folders();
        let r = match a.first() {
            Some(v) => {
                let f = PathBuf::from(v.as_str()?);
                std::fs::write(&f, folders.iter().map(|p| format!("{}\n", p.display())).collect::<String>()).map(|_| f)
            }
            None => crate::locations::save_path(&folders),
        };
        match r {
            Ok(_) if nargout > 0 => Ok(vec![Value::scalar(0.0)]),
            Ok(_) => Ok(vec![]),
            Err(_) if nargout > 0 => Ok(vec![Value::scalar(1.0)]),
            Err(e) => Err(Error::msg(format!("cannot save the path: {e}"))),
        }
    });
    it.register("pkg", "pkg install <folder or zip> — install a package (a folder of function files) into ~/Numera/packages\n  pkg list — the installed packages; s = pkg(\"list\") gives them as a struct array\n  pkg load name / pkg unload name — put a package on the path or take it off (installed packages load at start)\n  pkg describe name — its description, dependencies and functions\n  pkg uninstall name — remove it; pkg prefix — the packages folder\n  A package may have a DESCRIPTION file with Name:, Version:, Description:, Depends: and Autoload: lines.", pkg);
    it.register("which", "which(\"name\") — where a name comes from: variable, function, builtin or file", |it, a, nargout| {
        let n = a.first().ok_or_else(|| Error::msg("missing argument 1"))?.as_str()?.to_string();
        let r = if it.get_var(&n).is_some() {
            format!("{n} is a variable")
        } else if it.has_function(&n) {
            format!("{n} is a function defined in the running code")
        } else if let Some(p) = it.find_file(&n) {
            let p = canonical(&p).unwrap_or(p);
            let mut s = p.display().to_string();
            if let Some(k) = crate::packages::installed().into_iter().find(|k| p.parent() == Some(k.dir.as_path())) {
                s.push_str(&format!(" (package {})", k.name));
            }
            if it.builtin_help(&n).is_some() {
                s.push_str(&format!(" (shadows the built-in {n})"));
            }
            s
        } else if it.builtin_help(&n).is_some() {
            format!("{n} is a built-in function")
        } else {
            format!("'{n}' not found")
        };
        if nargout == 0 {
            it.print(&format!("{r}\n"));
            return Ok(vec![]);
        }
        Ok(vec![Value::Str(r)])
    });
}

/// `std::fs::canonicalize` without the `\\?\` prefix it gives on Windows (`\\?\C:\…`), so
/// paths are shown as one would type them. UNC paths (`\\?\UNC\…`) keep it.
fn canonical(p: impl AsRef<Path>) -> std::io::Result<PathBuf> {
    let c = std::fs::canonicalize(p)?;
    Ok(match c.to_str().and_then(|s| s.strip_prefix(r"\\?\")) {
        Some(rest) if !rest.starts_with("UNC") => PathBuf::from(rest),
        _ => c,
    })
}
