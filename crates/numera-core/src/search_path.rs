//! Function files on a search path: `addpath("lib")`, then calling `area(2)` runs the
//! `function` in `lib/area.nm` (or `area.m`). A file without a leading `function` is a
//! script and runs in the caller's workspace.
//!
//! Lookup order for a name: variables, local functions of the current file, functions
//! defined in the running code, files (the current folder first, then the search path in
//! order), then builtins — so a file shadows a builtin of the same name, as in MATLAB.
//! The folders are listed once per run (and again after `addpath`, `rmpath` or `cd`);
//! parsed files are cached and re-read when they change.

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
}

pub(crate) enum Unit {
    /// A function file: its first function, and every function in it (for local calls).
    Function { main: Rc<FuncDef>, locals: crate::interp::LocalFunctions },
    Script(Rc<Vec<Stmt>>),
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
        if self.path_index.is_none() {
            let mut index = HashMap::new();
            for dir in std::iter::once(PathBuf::from(".")).chain(self.search_path.iter().cloned()) {
                let Ok(entries) = std::fs::read_dir(&dir) else { continue };
                let mut found: Vec<(String, usize, PathBuf)> = Vec::new();
                for e in entries.flatten() {
                    let p = e.path();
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
        let origin = Rc::new(Origin { text: text.clone(), file: Some(shown.clone()) });
        let stmts = crate::parser::parse_with_positions(&text).map_err(|mut e| {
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

fn path_list(it: &Interpreter) -> String {
    let mut s = String::from("  . (current folder)\n");
    for p in &it.search_path {
        s.push_str(&format!("  {}\n", p.display()));
    }
    s
}

pub fn register(it: &mut Interpreter) {
    it.register(
        "addpath",
        "addpath(\"folder\") — look for function files (name.nm or name.m) in that folder too.\n  Folders added last are searched first; addpath(\"folder\", \"-end\") adds at the end.",
        |it, a, _| {
            let at_end = matches!(a.last(), Some(Value::Str(s)) if s == "-end" || s == "-END");
            let mut dirs = Vec::new();
            for v in &a {
                let s = v.as_str()?;
                if s.eq_ignore_ascii_case("-end") || s.eq_ignore_ascii_case("-begin") {
                    continue;
                }
                // several folders may come in one string, separated like PATH
                for d in std::env::split_paths(s) {
                    if !d.is_dir() {
                        return Err(Error::msg(format!("`{}` is not a folder", d.display())).hint(format!("relative folders start at the current folder, {}", std::env::current_dir().map(|p| p.display().to_string()).unwrap_or_default())));
                    }
                    let d = std::fs::canonicalize(&d).unwrap_or(d);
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
    it.register("rmpath", "rmpath(\"folder\") — stop looking for function files in that folder", |it, a, _| {
        it.refresh_path();
        for v in &a {
            let d = PathBuf::from(v.as_str()?);
            let d = std::fs::canonicalize(&d).unwrap_or(d);
            it.search_path.retain(|p| *p != d);
        }
        Ok(vec![])
    });
    it.register("path", "path — list the folders searched for function files; p = path returns them as text", |it, _, nargout| {
        if nargout == 0 {
            let s = path_list(it);
            it.print(&s);
            return Ok(vec![]);
        }
        let joined = std::env::join_paths(&it.search_path).map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        Ok(vec![Value::Str(joined)])
    });
    it.register("which", "which(\"name\") — where a name comes from: variable, function, builtin or file", |it, a, nargout| {
        let n = a.first().ok_or_else(|| Error::msg("missing argument 1"))?.as_str()?.to_string();
        let r = if it.get_var(&n).is_some() {
            format!("{n} is a variable")
        } else if it.has_function(&n) {
            format!("{n} is a function defined in the running code")
        } else if let Some(p) = it.find_file(&n) {
            let p = std::fs::canonicalize(&p).unwrap_or(p).display().to_string();
            if it.builtin_help(&n).is_some() { format!("{p} (shadows the built-in {n})") } else { p }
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
