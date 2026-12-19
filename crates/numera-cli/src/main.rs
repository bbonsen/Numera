//! The `numera` command-line tool.

use numera_core::notebook;
mod web;

use numera_core::Interpreter;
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
  numera sim <model.nmodel.json> [--csv <out.csv>] [--plot <out.svg>]
                                      Simulate a block-diagram model
  numera codegen <model.nmodel.json> [-o <dir>]
                                      Generate C code for a microcontroller
  numera web [--port <n>] [--ui <dir>]
                                      Open the notebook app in your browser
  numera mcp                          Serve the Model Context Protocol on stdio
  numera --help | --version
";

fn new_interp() -> Interpreter {
    let mut it = Interpreter::new();
    numera_sim::register(&mut it);
    it
}

fn save_figures(it: &mut Interpreter, counter: &mut usize) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for fig in it.take_figures() {
        *counter += 1;
        let p = PathBuf::from(format!("figure{counter}.svg"));
        match std::fs::write(&p, fig.to_svg()) {
            Ok(_) => paths.push(p),
            Err(e) => eprintln!("could not save figure: {e}"),
        }
    }
    paths
}

fn flag(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1).cloned())
}

fn main() -> ExitCode {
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
            Some(f) => std::fs::read_to_string(f).map_err(|e| format!("cannot read {f}: {e}")).and_then(|src| run_code(&src)),
            None => Err("usage: numera run <script.nm>".into()),
        },
        Some("notebook") => match (args.get(1).map(String::as_str), args.get(2)) {
            (Some("run"), Some(f)) => run_notebook(Path::new(f), flag(&args, "-o")),
            _ => Err("usage: numera notebook run <file.nmd> [-o <out.md>]".into()),
        },
        Some("sim") => match args.get(1) {
            Some(f) => run_sim(f, flag(&args, "--csv"), flag(&args, "--plot")),
            None => Err("usage: numera sim <model.nmodel.json>".into()),
        },
        Some("codegen") => match args.get(1) {
            Some(f) => run_codegen(f, flag(&args, "-o").unwrap_or_else(|| "generated".into())),
            None => Err("usage: numera codegen <model.nmodel.json> [-o <dir>]".into()),
        },
        Some("web") => {
            let port = flag(&args, "--port").and_then(|p| p.parse().ok()).unwrap_or(8737);
            let ui = flag(&args, "--ui").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../ui")));
            web::serve(port, ui)
        }
        Some("mcp") => {
            let stdin = std::io::stdin();
            numera_mcp::Server::new().serve(stdin.lock(), std::io::stdout()).map_err(|e| e.to_string())
        }
        Some(f) if f.ends_with(".nm") || f.ends_with(".m") => {
            std::fs::read_to_string(f).map_err(|e| format!("cannot read {f}: {e}")).and_then(|src| run_code(&src))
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
    let mut it = new_interp();
    let (out, err) = it.run(src);
    print!("{out}");
    let mut n = 0;
    for p in save_figures(&mut it, &mut n) {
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
    let mut figs = 0;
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
                for p in save_figures(&mut it, &mut figs) {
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

fn run_notebook(path: &Path, out: Option<String>) -> Result<(), String> {
    let src = std::fs::read_to_string(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("notebook");
    let out_path = out.map(PathBuf::from).unwrap_or_else(|| path.with_file_name(format!("{stem}.out.md")));
    let base = out_path.parent().map(Path::to_path_buf).unwrap_or_default();
    let fig_link = format!("{stem}_files");
    let mut it = new_interp();
    let report = notebook::run(&src, &mut it, &base.join(&fig_link), &fig_link).map_err(|e| e.to_string())?;
    std::fs::write(&out_path, &report.markdown).map_err(|e| e.to_string())?;
    match report.failed {
        None => {
            println!("Ran {} cells → {}", report.cells, out_path.display());
            Ok(())
        }
        Some(n) => Err(format!("Cell {n} of {} failed; partial result written to {}", report.cells, out_path.display())),
    }
}

fn run_sim(path: &str, csv: Option<String>, plot: Option<String>) -> Result<(), String> {
    let model = numera_sim::load_model(path)?;
    let r = numera_sim::simulate(&model)?;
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
        std::fs::write(&p, fig.to_svg()).map_err(|e| e.to_string())?;
        println!("Plot written to {p}");
    }
    Ok(())
}

fn run_codegen(path: &str, dir: String) -> Result<(), String> {
    let model = numera_sim::load_model(path)?;
    let code = numera_sim::generate_c(&model)?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    for (name, body) in &code.files {
        let p = Path::new(&dir).join(name);
        std::fs::write(&p, body).map_err(|e| e.to_string())?;
        println!("wrote {}", p.display());
    }
    let c_file = code.files.iter().find(|(n, _)| n.ends_with(".c") && n != "main.c").map(|(n, _)| n.as_str()).unwrap_or("model.c");
    println!("\nBuild and run on this computer:\n  cc -std=c99 -O2 -o {dir}/model_test {dir}/main.c {dir}/{c_file} -lm && {dir}/model_test");
    Ok(())
}
