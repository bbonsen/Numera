//! The `numera` command-line tool.

use numera_core::notebook;
mod update;
mod web;

use numera_core::Interpreter;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const USAGE: &str = "\
Numera — math, notebooks, simulation and firmware generation

Usage:
  numera                              Start the interactive console
  numera run <script.nm>              Run a script
  numera -e <code>                    Evaluate code and print the result
  numera notebook run <file.nmd> [-o <out.md>]
                                      Execute a notebook; writes <file>.out.md
  numera notebook export <file.nmd> -o <out.pdf|out.odt|out.html|out.tex|out.zip> [--no-code] [--template article|report|two-column] [--citations bibtex|biblatex|text]
                                      Execute a notebook and export it as a document
  numera sim <model.nsim> [--csv <out.csv>] [--plot <out.svg>]
                                      Simulate a block-diagram model (also: numera <model.nsim>)
  numera codegen <model.nsim> [-o <dir>]
  numera codegen <model.nsim> --fixed <subsystem> [--word 16] [-o <dir>]   fixed-point C of a subsystem
                                      Generate C code for a microcontroller
  numera replay <model.nsim> <run.nrec> [-o <dir>] [--tolerance <x>]
                                      A recorded run through the model's C (as on its board),
                                      every step compared with the simulator
  numera hil <model.nsim> --dut <subsystem> [-o <dir>] [--lockstep] [--link serial|can]
             [--can-ids <to>,<from>] [--scale <signal>=<step>]...
                                      Test bench: the subsystem as firmware for the model's board,
                                      the rest as a real-time program on this computer, linked
                                      over the serial port or CAN; --lockstep: the bench follows
                                      the board's steps
  numera fmu <model.nsim> [-o <out.fmu>] [--fmi 2|3] [--me] [--no-binary]
                                      Export the model as an FMU (Co-Simulation; --me adds
                                      Model Exchange) with its C sources and a binary for
                                      this computer
  numera modelica <model.mo> [-o <out.nsim>]
                                      Read a Modelica model built from Standard Library
                                      components as a block model
  numera tune <model.nsim> [--port <port>] [--set <block.parameter=value>]...
              [--watch <seconds>] [--csv <out.csv>]
                                      Show and change the parameters of the program that runs
                                      on the model's board, and record its signals
  numera web [--port <n>] [--ui <dir>]
                                      Open the notebook app in your browser
  numera mcp                          Serve the Model Context Protocol on stdio
  numera functions                    Print the built-in functions and their help as JSON
  numera update [--check] [--yes]     Install the newest release (checksum-verified)
  numera --help | --version
";

/// Print as the program prints, not when it ends (scripts and the console; notebooks
/// collect each cell's output).
fn print_as_it_runs(it: &mut Interpreter) {
    it.set_output_sink(|s| {
        use std::io::Write;
        let mut out = std::io::stdout().lock();
        let _ = out.write_all(s.as_bytes());
        let _ = out.flush();
    });
}

fn new_interp() -> Interpreter {
    let mut it = Interpreter::new();
    numera_sim::register(&mut it);
    numera_data::register(&mut it);
    // the saved folders, ~/Numera/lib and the installed packages
    it.use_user_path();
    it
}

/// Write the new and changed figures as `figure<n>.svg`.
fn save_figures(it: &mut Interpreter) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for fig in it.take_figures() {
        let p = PathBuf::from(format!("figure{}.svg", fig.number));
        match std::fs::write(&p, fig.to_svg_export()) {
            Ok(_) => paths.push(p),
            Err(e) => eprintln!("could not save figure: {e}"),
        }
    }
    paths
}

/// The built-in functions with their help text, as the app's help window lists them (for the
/// web version of the help, scripts/help-site.mjs). Function files on the path are left out.
fn print_functions() -> Result<(), String> {
    let mut k = numera_kernel::Kernel::new();
    let list = k.handle("functions", &serde_json::json!({}))?;
    let builtins: Vec<_> = list.as_array().into_iter().flatten().filter(|f| f.get("user").is_none()).collect();
    println!("{}", serde_json::to_string(&builtins).map_err(|e| e.to_string())?);
    Ok(())
}

fn flag(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1).cloned())
}

fn main() -> ExitCode {
    // PNG/PDF figure export for saveas and print, in every mode (REPL, run, MCP server)
    numera_doc::image::register();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let r = match args.first().map(String::as_str) {
        None => repl(),
        Some("-h" | "--help" | "help") => {
            print!("{USAGE}");
            Ok(())
        }
        Some("-V" | "--version") => {
            println!("numera {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        Some("-e") => match args.get(1) {
            Some(code) => run_code(code),
            None => Err("-e needs code to evaluate".into()),
        },
        Some("run") => match args.get(1) {
            Some(f) => std::fs::read_to_string(f).map_err(|e| format!("cannot read {f}: {e}")).and_then(|src| run_file(&src, f)),
            None => Err("usage: numera run <script.nm>".into()),
        },
        Some("notebook") => match (args.get(1).map(String::as_str), args.get(2)) {
            (Some("run"), Some(f)) => run_notebook(Path::new(f), flag(&args, "-o")),
            (Some("export"), Some(f)) => export_notebook(Path::new(f), flag(&args, "-o"), !args.iter().any(|a| a == "--no-code"), flag(&args, "--template"), citations_flag(&args)),
            _ => Err("usage: numera notebook run <file.nmd> [-o <out.md>]\n       numera notebook export <file.nmd> -o <out.pdf|out.odt|out.html|out.tex|out.zip> [--no-code] [--template article|report|two-column] [--citations bibtex|biblatex|text]".into()),
        },
        Some("sim") => match args.get(1) {
            Some(f) => run_sim(f, flag(&args, "--csv"), flag(&args, "--plot")),
            None => Err("usage: numera sim <model.nsim>".into()),
        },
        Some("codegen") => match args.get(1) {
            Some(f) if flag(&args, "--fixed").is_some() => run_fixed(f, &args),
            Some(f) => run_codegen(f, flag(&args, "-o").unwrap_or_else(|| "generated".into())),
            None => Err("usage: numera codegen <model.nsim> [-o <dir>]".into()),
        },
        Some("replay") => match (args.get(1).filter(|f| !f.starts_with('-')), args.get(2).filter(|f| !f.starts_with('-'))) {
            (Some(f), Some(rec)) => run_replay(f, rec, &args),
            _ => Err("usage: numera replay <model.nsim> <run.nrec> [-o <dir>] [--tolerance <x>]".into()),
        },
        Some("hil") => match (args.get(1).filter(|f| !f.starts_with("-")), flag(&args, "--dut")) {
            (Some(f), Some(dut)) => run_hil(f, &dut, &args),
            _ => Err("usage: numera hil <model.nsim> --dut <subsystem> [-o <dir>] [--lockstep] [--link serial|can] [--can-ids <to>,<from>] [--scale <signal>=<step>]...".into()),
        },
        Some("fmu") => match args.get(1).filter(|f| !f.starts_with("--")) {
            Some(f) => run_fmu(f, &args),
            None => Err("usage: numera fmu <model.nsim> [-o <out.fmu>] [--fmi 2|3] [--me] [--no-binary]".into()),
        },
        Some("modelica") => match args.get(1).filter(|f| !f.starts_with("-")) {
            Some(f) => numera_sim::physical::modelica::import_file(Path::new(f), None)
                .map_err(|e| format!("{f}: {e}"))
                .and_then(|json| {
                    let out = flag(&args, "-o").unwrap_or_else(|| Path::new(f).with_extension("nsim").to_string_lossy().into_owned());
                    numera_sim::library::write_document(&out, &json).map(|_| println!("wrote {out}"))
                }),
            None => Err("usage: numera modelica <model.mo> [-o <out.nsim>]".into()),
        },
        Some("tune") => match args.get(1).filter(|f| !f.starts_with("--")) {
            Some(f) => run_tune(f, &args),
            None => Err("usage: numera tune <model.nsim> [--port <port>] [--set <block.parameter=value>]... [--watch <seconds>] [--csv <out.csv>]".into()),
        },
        Some("web") => {
            let port = flag(&args, "--port").and_then(|p| p.parse().ok()).unwrap_or(8737);
            // the page is built into the program; `--ui <dir>` serves a folder instead (to work on it)
            let ui = flag(&args, "--ui").map(PathBuf::from);
            // absolute, so it still resolves after opening a file changes the working folder
            let ui = ui.map(|u| std::fs::canonicalize(&u).unwrap_or(u));
            web::serve(port, ui)
        }
        Some("functions") => print_functions(),
        Some("update") => update::run(&args[1..]),
        Some("mcp") => {
            let stdin = std::io::stdin();
            numera_mcp::Server::new().serve(stdin.lock(), std::io::stdout()).map_err(|e| e.to_string())
        }
        Some(f) if f.ends_with(".nsim") || f.ends_with(".nmodel.json") => run_sim(f, flag(&args, "--csv"), flag(&args, "--plot")),
        Some(f) if f.ends_with(".nm") || f.ends_with(".m") => {
            std::fs::read_to_string(f).map_err(|e| format!("cannot read {f}: {e}")).and_then(|src| run_file(&src, f))
        }
        Some(other) => Err(format!("unknown command `{other}`\n\n{USAGE}")),
    };
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

fn run_code(src: &str) -> Result<(), String> {
    run_in(new_interp(), src)
}

/// Run the text of the script file `path` (so `mfilename` names it).
fn run_file(src: &str, path: &str) -> Result<(), String> {
    let mut it = new_interp();
    it.set_script_path(Path::new(path));
    run_in(it, src)
}

fn run_in(mut it: Interpreter, src: &str) -> Result<(), String> {
    print_as_it_runs(&mut it);
    let (out, err) = it.run(src);
    print!("{out}");
    for p in save_figures(&mut it) {
        println!("[figure saved to {}]", p.display());
    }
    match err {
        Some(e) => Err(e.to_string()),
        None => Ok(()),
    }
}

fn repl() -> Result<(), String> {
    use rustyline::error::ReadlineError;
    let mut rl = rustyline::DefaultEditor::new().map_err(|e| e.to_string())?;
    println!("Numera {} — type help() for functions, exit to quit.", env!("CARGO_PKG_VERSION"));
    let mut it = new_interp();
    print_as_it_runs(&mut it);
    it.interactive = true;
    ctrl_c::stop_runs_of(&it);
    let mut buf = String::new();
    loop {
        let prompt = if buf.is_empty() { ">> " } else { ".. " };
        match rl.readline(prompt) {
            Ok(line) => {
                if buf.is_empty() && matches!(line.trim(), "exit" | "quit") {
                    break;
                }
                buf.push_str(&line);
                buf.push('\n');
                // Keep reading while a block (if/for/function...) is still open.
                if let Err(e) = numera_core::parser::parse(&buf) {
                    if e.message.starts_with("Missing `end`") || e.message.starts_with("Missing `]`") {
                        continue;
                    }
                }
                let _ = rl.add_history_entry(buf.trim_end());
                let (out, err) = it.run(&buf);
                buf.clear();
                print!("{out}");
                if let Some(e) = err {
                    eprintln!("{e}");
                }
                for p in save_figures(&mut it) {
                    println!("[figure saved to {}]", p.display());
                }
            }
            Err(ReadlineError::Interrupted) => {
                buf.clear();
            }
            Err(ReadlineError::Eof) => break,
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(())
}

/// Ctrl+C at the prompt: while a line runs it stops that line ("Interrupted", the workspace
/// stays); a second Ctrl+C before the run notices ends the program, for a builtin that does
/// not look at the flag. While the prompt waits for input, rustyline reads Ctrl+C itself.
/// No crate for this: the C library's `signal` (Unix) or the console's handler (Windows).
mod ctrl_c {
    use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};

    static FLAG: AtomicPtr<AtomicBool> = AtomicPtr::new(std::ptr::null_mut());

    /// Set the flag of the running code; true if it was set already (a second Ctrl+C).
    fn raise() -> bool {
        let p = FLAG.load(Ordering::SeqCst);
        // SAFETY: the pointer comes from an Arc that `stop_runs_of` leaks, so it lives forever
        !p.is_null() && unsafe { &*p }.swap(true, Ordering::SeqCst)
    }

    pub fn stop_runs_of(it: &numera_core::Interpreter) {
        let flag = std::sync::Arc::into_raw(it.interrupt_flag()) as *mut AtomicBool;
        FLAG.store(flag, Ordering::SeqCst);
        install();
    }

    #[cfg(unix)]
    fn install() {
        extern "C" {
            fn signal(sig: i32, handler: extern "C" fn(i32)) -> usize;
            fn _exit(code: i32) -> !;
        }
        extern "C" fn on_sigint(_: i32) {
            if raise() {
                // SAFETY: _exit is async-signal-safe
                unsafe { _exit(130) }
            }
        }
        const SIGINT: i32 = 2;
        // SAFETY: the handler only touches atomics and calls _exit
        unsafe { signal(SIGINT, on_sigint) };
    }

    #[cfg(windows)]
    fn install() {
        #[link(name = "kernel32")]
        extern "system" {
            fn SetConsoleCtrlHandler(handler: extern "system" fn(u32) -> i32, add: i32) -> i32;
        }
        extern "system" fn on_ctrl(kind: u32) -> i32 {
            // CTRL_C_EVENT; anything else (closing the window) ends the program as usual
            if kind != 0 || raise() {
                return 0;
            }
            1
        }
        // SAFETY: the handler only touches atomics
        unsafe { SetConsoleCtrlHandler(on_ctrl, 1) };
    }

    #[cfg(not(any(unix, windows)))]
    fn install() {}
}

/// Absolute form of a path, so it survives a change of the current folder.
fn absolute(p: &Path) -> PathBuf {
    std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf())
}

/// Run `f` with the current folder set to `dir`, so a notebook's relative paths (data files,
/// models) resolve next to the notebook, as they do in the app.
fn in_folder<T>(dir: &Path, f: impl FnOnce() -> T) -> T {
    let prev = std::env::current_dir().ok();
    let moved = !dir.as_os_str().is_empty() && std::env::set_current_dir(dir).is_ok();
    let r = f();
    if let (true, Some(p)) = (moved, prev) {
        let _ = std::env::set_current_dir(p);
    }
    r
}

fn run_notebook(path: &Path, out: Option<String>) -> Result<(), String> {
    let path = &absolute(path);
    let src = std::fs::read_to_string(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("notebook");
    let out_path = absolute(&out.map(PathBuf::from).unwrap_or_else(|| path.with_file_name(format!("{stem}.out.md"))));
    let base = out_path.parent().map(Path::to_path_buf).unwrap_or_default();
    let fig_link = format!("{stem}_files");
    let mut it = new_interp();
    let dir = path.parent().unwrap_or(Path::new(""));
    let report = in_folder(dir, || notebook::run(&src, &mut it, &base.join(&fig_link), &fig_link)).map_err(|e| e.to_string())?;
    std::fs::write(&out_path, &report.markdown).map_err(|e| e.to_string())?;
    match report.failed {
        None => {
            println!("Ran {} cells → {}", report.cells, out_path.display());
            Ok(())
        }
        Some(n) => Err(format!("Cell {n} of {} failed; partial result written to {}", report.cells, out_path.display())),
    }
}

/// `--citations bibtex|biblatex|text` (`--no-bibtex` is `text`).
fn citations_flag(args: &[String]) -> Result<numera_doc::latex::Citations, String> {
    if args.iter().any(|a| a == "--no-bibtex") {
        return Ok(numera_doc::latex::Citations::Text);
    }
    match flag(args, "--citations") {
        Some(c) => numera_doc::latex::Citations::parse(&c).ok_or_else(|| format!("unknown --citations `{c}`: use bibtex, biblatex or text")),
        None => Ok(Default::default()),
    }
}

fn export_notebook(path: &Path, out: Option<String>, include_code: bool, template: Option<String>, citations: Result<numera_doc::latex::Citations, String>) -> Result<(), String> {
    let citations = citations?;
    let template = match template {
        Some(t) => Some(numera_doc::Template::parse(&t).ok_or_else(|| format!("unknown template `{t}`: use article, report or two-column"))?),
        None => None,
    };
    let path = &absolute(path);
    let out = out.map(PathBuf::from).map(|p| absolute(&p)).ok_or("say where to write the export with -o, e.g. -o paper.pdf (.pdf, .odt, .html, .tex or .zip)")?;
    let format = out.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    if !matches!(format.as_str(), "pdf" | "odt" | "html" | "tex" | "zip") {
        return Err(format!(
            "cannot export as `.{format}`: the output file must end in .pdf, .odt, .html, .tex (LaTeX, figures beside it) or .zip (LaTeX and figures) (use `numera notebook run` for Markdown)"
        ));
    }
    let src = std::fs::read_to_string(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    if format == "html" {
        return export_html(path, &out, &src, numera_doc::ExportOptions { include_code, template, citations });
    }
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("notebook").to_string();
    // Run in the notebook's folder, so relative paths in it work, with figures in a scratch folder.
    let tmp = std::env::temp_dir().join(format!("numera_export_{}", std::process::id()));
    std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    let mut it = new_interp();
    let dir = path.parent().unwrap_or(Path::new(""));
    let report = in_folder(dir, || notebook::run(&src, &mut it, &tmp.join("figs"), "figs")).map_err(|e| e.to_string())?;
    if let Some(n) = report.failed {
        eprintln!("warning: cell {n} of {} failed; its error is in the export", report.cells);
    }
    // figures are in the scratch folder; images the notebook links to itself are next to it
    let here = path.parent().map(Path::to_path_buf).unwrap_or_default();
    let mut doc = numera_doc::Document::from_markdown_in(&stem, &report.markdown, &[&tmp, &here]);
    if let Some(t) = doc.first_heading() {
        doc.title = t;
    }
    for p in &doc.meta.problems {
        eprintln!("warning: front matter: {p}");
    }
    let mut doc = doc.with_options(numera_doc::ExportOptions { include_code, template, citations });
    doc.load_bibliography(&[&here])?;
    let out_stem = out.file_stem().and_then(|s| s.to_str()).map(numera_doc::latex::file_stem).unwrap_or_else(|| "notebook".into());
    let latex = numera_doc::latex::LatexOptions { citations };
    let bytes = match format.as_str() {
        "pdf" => numera_doc::pdf::to_pdf(&doc)?,
        "odt" => numera_doc::odt::to_odt(&doc)?,
        "zip" => numera_doc::latex::to_latex_zip_with(&doc, &out_stem, latex)?,
        _ => {
            // .tex: the figures go next to it, named after it
            let mut files = numera_doc::latex::to_latex_with(&doc, &out_stem, latex)?;
            let folder = out.parent().map(Path::to_path_buf).unwrap_or_default();
            for (name, data) in files.drain(1..) {
                std::fs::write(folder.join(&name), data).map_err(|e| format!("cannot write {name}: {e}"))?;
            }
            files.remove(0).1
        }
    };
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::write(&out, bytes).map_err(|e| format!("cannot write {}: {e}", out.display()))?;
    println!("Exported {} cells → {}", report.cells, out.display());
    Ok(())
}

/// A notebook as one HTML page, as the app exports it: each code cell runs in the kernel, and
/// its figures are embedded as SVG (an animation plays).
fn export_html(path: &Path, out: &Path, src: &str, opts: numera_doc::ExportOptions) -> Result<(), String> {
    use numera_core::notebook::Cell;
    let cells = numera_core::notebook::parse_cells(src);
    let dir = path.parent().unwrap_or(Path::new(""));
    let mut title = path.file_stem().and_then(|s| s.to_str()).unwrap_or("notebook").to_string();
    let (html, n) = in_folder(dir, || -> Result<(String, usize), String> {
        let mut k = numera_kernel::Kernel::new();
        let mut done = Vec::new();
        let mut failed = None;
        for (i, c) in cells.iter().enumerate() {
            match c {
                Cell::Markdown(s) => {
                    if done.is_empty() {
                        if let Some(h) = s.lines().find_map(|l| l.strip_prefix("# ")) {
                            title = h.trim().to_string();
                        }
                    }
                    done.push(serde_json::json!({ "kind": "markdown", "source": s }));
                }
                Cell::Code(s) => {
                    let r = k.handle("eval", &serde_json::json!({ "code": s }))?;
                    let error = r["error"]["message"].as_str().map(str::to_string);
                    if error.is_some() && failed.is_none() {
                        failed = Some(i + 1);
                    }
                    done.push(serde_json::json!({ "kind": "code", "source": s, "output": r["output"], "error": error, "figures": r["figures"] }));
                }
            }
        }
        if let Some(n) = failed {
            eprintln!("warning: cell {n} of {} failed; its error is in the export", cells.len());
        }
        let bytes = numera_kernel::export_document_with(&title, &done, "html", opts)?;
        Ok((String::from_utf8(bytes).map_err(|e| e.to_string())?, done.len()))
    })?;
    std::fs::write(out, html).map_err(|e| format!("cannot write {}: {e}", out.display()))?;
    println!("Exported {n} cells → {}", out.display());
    Ok(())
}

/// Warn about keys of a model file that Numera does not know (a misspelling, say).
fn warn_unknown_keys(path: &str) {
    let text = if path.trim_start().starts_with('{') { Some(path.to_string()) } else { std::fs::read_to_string(path).ok() };
    if let Some(json) = text.and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok()) {
        for w in numera_sim::unknown_keys(&json) {
            eprintln!("warning: {w}");
        }
    }
}

fn run_sim(path: &str, csv: Option<String>, plot: Option<String>) -> Result<(), String> {
    warn_unknown_keys(path);
    let model = numera_sim::load_model(path)?;
    let r = numera_sim::simulate(&model)?;
    for line in numera_sim::save_logged(&model, &r, None)? {
        println!("{line}");
    }
    if model.solver.is_fixed_step() {
        println!("Simulated `{}`: {} steps of {} s ({:?})", model.name, r.t.len() - 1, model.dt, model.solver);
    } else {
        println!(
            "Simulated `{}` with {:?}: {} steps ({} rejected), {} events, {} output points",
            model.name,
            model.solver,
            r.stats.steps,
            r.stats.rejected,
            r.events.len(),
            r.t.len()
        );
    }
    for (k, v) in &r.signals {
        let (mn, mx) = v.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), &x| (a.min(x), b.max(x)));
        println!("  {k:<16} final = {:<12.6} min = {:<12.6} max = {:.6}", v.last().unwrap_or(&f64::NAN), mn, mx);
    }
    if let Some(p) = csv {
        std::fs::write(&p, r.to_csv()).map_err(|e| e.to_string())?;
        println!("CSV written to {p}");
    }
    if let Some(p) = plot {
        let fig = numera_sim::result_figure(&model.name, &r);
        std::fs::write(&p, fig.to_svg_export()).map_err(|e| e.to_string())?;
        println!("Plot written to {p}");
    }
    Ok(())
}

fn run_fmu(path: &str, args: &[String]) -> Result<(), String> {
    use numera_sim::fmu::{ExportOptions, Version};
    warn_unknown_keys(path);
    let model = numera_sim::load_model(path)?;
    let version = match flag(args, "--fmi").as_deref() {
        None | Some("2") | Some("2.0") => Version::V2,
        Some("3") | Some("3.0") => Version::V3,
        Some(v) => return Err(format!("--fmi is 2 or 3, not {v}")),
    };
    let opts = ExportOptions { version, model_exchange: args.iter().any(|a| a == "--me"), binary: !args.iter().any(|a| a == "--no-binary") };
    let e = numera_sim::fmu::export(&model, &opts)?;
    let out = flag(args, "-o").unwrap_or_else(|| format!("{}.fmu", e.model_identifier));
    std::fs::write(&out, &e.bytes).map_err(|err| format!("cannot write {out}: {err}"))?;
    println!("wrote {out}");
    for n in &e.notes {
        println!("note: {n}");
    }
    Ok(())
}

fn run_codegen(path: &str, dir: String) -> Result<(), String> {
    warn_unknown_keys(path);
    let model = numera_sim::load_model(path)?;
    let code = numera_sim::generate(&model)?;
    for p in code.write_to(Path::new(&dir))? {
        println!("wrote {}", p.display());
    }
    if code.files.iter().any(|(n, _)| n.ends_with(".service")) {
        println!("\nBuild and run on the Raspberry Pi (see {dir}/README.md):\n  cmake -S {dir} -B {dir}/build && cmake --build {dir}/build\n  sudo {dir}/build/{}", numera_sim::codegen::c_name(&model));
        return Ok(());
    }
    if code.files.iter().any(|(n, _)| n == "sdkconfig.defaults") {
        println!("\nBuild and flash the board with ESP-IDF 5.2 or later (see {dir}/README.md):\n  idf.py -C {dir} build && idf.py -C {dir} -p PORT flash");
        return Ok(());
    }
    if model.target.as_ref().is_some_and(|t| t.board == "desktop") {
        let name = numera_sim::codegen::c_name(&model);
        println!("\nBuild and run the program (see {dir}/README.md):\n  make -C {dir} && {dir}/{name}\nor with CMake (also on Windows):\n  cmake -S {dir} -B {dir}/build && cmake --build {dir}/build && {dir}/build/{name}");
        return Ok(());
    }
    if model.target.is_some() {
        println!("\nBuild and flash the board (see {dir}/README.md):\n  cmake -S {dir} -B {dir}/build && cmake --build {dir}/build --target flash");
        return Ok(());
    }
    let c_file = code.files.iter().find(|(n, _)| n.ends_with(".c") && n != "main.c").map(|(n, _)| n.as_str()).unwrap_or("model.c");
    println!("\nBuild and run on this computer:\n  cc -std=c99 -O2 -o {dir}/model_test {dir}/main.c {dir}/{c_file} -lm && {dir}/model_test");
    Ok(())
}

/// A test bench: the device under test for the board, the rest for this computer.
fn run_hil(path: &str, dut: &str, args: &[String]) -> Result<(), String> {
    use numera_sim::firmware::hil::{generate_rig, split_with, HilOptions, Link};
    let dir = flag(args, "-o").unwrap_or_else(|| "bench".into());
    let number = |s: &str| -> Result<u32, String> {
        let s = s.trim();
        let n = match s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
            Some(h) => u32::from_str_radix(h, 16),
            None => s.parse(),
        };
        n.map_err(|_| format!("`{s}` is not a CAN message number"))
    };
    let mut options = HilOptions { lockstep: args.iter().any(|a| a == "--lockstep"), ..HilOptions::default() };
    let scales: Vec<(String, f64)> = args
        .windows(2)
        .filter(|w| w[0] == "--scale")
        .map(|w| {
            let (n, v) = w[1].split_once('=').ok_or_else(|| format!("--scale takes NAME=STEP, not `{}`", w[1]))?;
            Ok((n.to_string(), v.parse::<f64>().map_err(|_| format!("`{v}` is not a number"))?))
        })
        .collect::<Result<_, String>>()?;
    match flag(args, "--link").as_deref() {
        None | Some("serial") if scales.is_empty() && flag(args, "--can-ids").is_none() => {}
        None | Some("serial") => return Err("--scale and --can-ids are for --link can".into()),
        Some("can") => {
            let mut link = Link::can();
            if let Link::Can { to_board, from_board, scales: s } = &mut link {
                if let Some(ids) = flag(args, "--can-ids") {
                    let (a, b) = ids.split_once(',').ok_or("--can-ids takes TO,FROM, such as 0x600,0x680")?;
                    (*to_board, *from_board) = (number(a)?, number(b)?);
                }
                *s = scales;
            }
            options.link = link;
        }
        Some(other) => return Err(format!("--link is serial or can, not `{other}`")),
    }
    warn_unknown_keys(path);
    let model = numera_sim::load_model(path)?;
    let rig = split_with(&model, dut, &options)?;
    let code = generate_rig(&rig)?;
    for p in code.write_to(Path::new(&dir))? {
        println!("wrote {}", p.display());
    }
    for n in &rig.notes {
        println!("note: {n}");
    }
    let bench = numera_sim::codegen::c_name(&rig.bench);
    let lock = if options.lockstep { " --lockstep" } else { "" };
    let port = if options.link == Link::Serial { "--serial DEVICE" } else { "--can can0" };
    println!(
        "\nFlash the board from {dir}/board, then build and run the bench (see {dir}/README.md):\n  make -C {dir}/bench && {dir}/bench/{bench}{lock} {port} --log run.csv\nand compare with:\n  numera sim {dir}/expected.nsim --csv expected.csv"
    );
    Ok(())
}

/// Fixed-point C of a subsystem, with a test that replays the simulation.
fn run_fixed(path: &str, args: &[String]) -> Result<(), String> {
    use numera_sim::firmware::fixed::{generate_fixed, FixedOptions};
    let model = numera_sim::load_model(path)?;
    let sub = flag(args, "--fixed").unwrap_or_default();
    // the subsystem's own fixed-point setting, if it has one
    let mut options = model
        .blocks
        .iter()
        .find_map(|b| match &b.kind {
            numera_sim::model::BlockKind::Subsystem { fixed_point: Some(fx), .. } if b.id == sub => Some(FixedOptions::of(fx, false)),
            _ => None,
        })
        .unwrap_or_default();
    if let Some(w) = flag(args, "--word") {
        options.word = w.parse().map_err(|_| format!("`{w}`: --word takes the bits of a word, 8 to 32"))?;
    }
    let code = generate_fixed(&model, &sub, &options)?;
    let dir = flag(args, "-o").unwrap_or_else(|| "generated".into());
    std::fs::create_dir_all(&dir).map_err(|e| format!("cannot make {dir}: {e}"))?;
    for (f, body) in &code.files {
        let p = Path::new(&dir).join(f);
        std::fs::write(&p, body).map_err(|e| format!("cannot write {}: {e}", p.display()))?;
        println!("wrote {}", p.display());
    }
    for s in &code.signals {
        println!("  {:<24} {:<8} logged {} .. {}", s.name, s.format.q(), s.range.0, s.range.1);
    }
    let p = &code.prefix;
    println!("\nCompare with the simulation on this computer:\n  cc -std=c99 -O2 -o {dir}/{p}_test {dir}/{p}.c {dir}/{p}_test.c -lm && {dir}/{p}_test");
    Ok(())
}

/// Live tuning of the program on a board.
fn run_replay(path: &str, recording: &str, args: &[String]) -> Result<(), String> {
    warn_unknown_keys(path);
    let model = numera_sim::load_model(path)?;
    let dir = flag(args, "-o").unwrap_or_else(|| "replay".into());
    let tolerance = match flag(args, "--tolerance") {
        Some(t) => Some(t.parse::<f64>().ok().filter(|t| *t >= 0.0).ok_or(format!("--tolerance `{t}` is not a number of 0 or more"))?),
        None => None,
    };
    let report = numera_sim::firmware::replay::check(&model, recording, Path::new(&dir), tolerance)?;
    print!("{}", report.text());
    println!("(the C, its inputs and outputs are in {dir})");
    if report.passed() { Ok(()) } else { Err("the C differs from the simulator".into()) }
}

fn run_tune(path: &str, args: &[String]) -> Result<(), String> {
    use numera_kernel::tuning::{Session, Status};
    use std::time::Duration;
    let info = numera_sim::firmware::tuning::TuningInfo::new(&numera_sim::load_model(path)?)?;
    // read the command line before anything changes on the board
    let mut changes = Vec::new();
    for text in args.windows(2).filter(|w| w[0] == "--set").map(|w| &w[1]) {
        let (name, value) = text.split_once('=').ok_or(format!("`{text}`: write --set block.parameter=value"))?;
        let k = info.parameters.iter().position(|p| p.name() == name.trim()).ok_or_else(|| {
            let names: Vec<String> = info.parameters.iter().map(|p| p.name()).collect();
            format!("there is no parameter `{}`; the model has: {}", name.trim(), names.join(", "))
        })?;
        changes.push((k, value.trim().parse::<f64>().ok().filter(|v| v.is_finite()).ok_or(format!("`{value}` is not a number"))?));
    }
    let csv = flag(args, "--csv");
    let seconds = match flag(args, "--watch") {
        Some(s) => Some(s.parse::<f64>().ok().filter(|s| *s > 0.0 && *s <= 1e6).ok_or("--watch needs a number of seconds")?),
        None => csv.as_ref().map(|_| 10.0),
    };
    let port = match flag(args, "--port") {
        Some(p) => p,
        None => match numera_kernel::serial::ports().as_slice() {
            [one] => one.clone(),
            [] => return Err("no serial port found: connect the board, or name its port with --port".into()),
            many => return Err(format!("choose the board's port with --port: {}", many.join(", "))),
        },
    };
    let session = Session::open(info.clone(), &port)?;
    // returns when `done` holds
    let wait = |done: &dyn Fn(&numera_kernel::tuning::State) -> bool| -> Result<(), String> {
        loop {
            {
                let s = session.state();
                match s.status {
                    Status::Ended => return Err(s.error.clone().unwrap_or_else(|| "the connection ended".into())),
                    Status::Lost => return Err("the board does not answer any more".into()),
                    _ if done(&s) => return Ok(()),
                    _ => {}
                }
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    wait(&|s| s.status == Status::Connected && s.complete())?;
    for (k, value) in changes {
        session.write(k, value)?;
        wait(&|s| !s.pending(k))?;
        if let Some(e) = session.state().failed.get(&k) {
            return Err(format!("{}: {e}", info.parameters[k].name()));
        }
    }
    println!("{:<32} {:>14} {:>14}", "parameter", "on the board", "in the model");
    for (p, value) in info.parameters.iter().zip(&session.state().values) {
        let value = value.map_or("?".into(), |v| info.shortest(v).to_string());
        println!("{:<32} {value:>14} {:>14}", p.name(), p.value.to_string());
    }
    let Some(seconds) = seconds else { return Ok(()) };
    let names: Vec<&str> = session.state().watched.iter().map(|k| info.signals[*k].name.as_str()).collect();
    if names.is_empty() {
        return Err("the model has no scope or output to watch".into());
    }
    let mut out: Box<dyn std::io::Write> = match &csv {
        Some(f) => Box::new(std::io::BufWriter::new(std::fs::File::create(f).map_err(|e| format!("cannot write {f}: {e}"))?)),
        None => Box::new(std::io::stdout()),
    };
    let failed = |e: std::io::Error| e.to_string();
    writeln!(out, "t,{}", names.join(",")).map_err(failed)?;
    wait(&|s| !s.t.is_empty())?;
    let start = session.state().t[0];
    let (mut last, restarts) = (f64::NEG_INFINITY, session.state().restarts);
    while last - start < seconds {
        wait(&|s| s.restarts != restarts || s.t.back().is_some_and(|t| *t > last))?;
        let s = session.state();
        if s.restarts != restarts {
            return Err("the board restarted".into());
        }
        if let Some((code, step)) = s.fault {
            return Err(numera_sim::firmware::fault_text(code, step as f64 * info.dt));
        }
        for (t, row) in s.t.iter().zip(&s.data).filter(|(t, _)| **t > last && **t - start <= seconds) {
            let row: Vec<String> = row.iter().map(|x| x.to_string()).collect();
            writeln!(out, "{},{}", (t * 1e9).round() / 1e9, row.join(",")).map_err(failed)?;
        }
        last = s.t.back().copied().unwrap_or(last);
    }
    out.flush().map_err(failed)?;
    if let Some(f) = csv {
        println!("\n{seconds} s of {} signals written to {f}", names.len());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    /// `notebook export -o x.html` runs the cells and writes one page; an animation's frames
    /// are in it, to play.
    #[test]
    fn notebook_exports_to_html() {
        let dir = std::env::temp_dir().join(format!("numera-cli-html-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let nb = dir.join("anim.nmd");
        std::fs::write(&nb, "# Frames\n\nA short animation.\n\n```numera\nfor k = 1:3\n  plot(1:3, (1:3) * k); F(k) = getframe;\nend\nmovie(F, 0, 3)\ny = 2 + 3\n```\n").unwrap();
        let out = dir.join("anim.html");
        super::export_notebook(&nb, Some(out.display().to_string()), true, None, Ok(numera_doc::latex::Citations::Bibtex)).unwrap();
        let html = std::fs::read_to_string(&out).unwrap();
        assert!(html.contains("<title>Frames</title>"), "{}", &html[..400.min(html.len())]);
        assert!(html.contains("y = 5") && html.contains("A short animation."));
        assert!(html.contains("<animate"), "the animation plays");
        std::fs::remove_dir_all(&dir).ok();
    }
}
