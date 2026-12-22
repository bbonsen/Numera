//! # numera-mcp
//!
//! A [Model Context Protocol](https://modelcontextprotocol.io) server over stdio
//! (newline-delimited JSON-RPC 2.0). One interpreter session lives for the whole
//! connection, so variables persist between `eval` calls.

use numera_core::{Interpreter, Value};
use serde_json::{json, Value as Json};
use std::cell::RefCell;
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};

pub const PROTOCOL_VERSION: &str = "2025-06-18";

/// Seconds an `eval` may run before it is stopped, unless the call gives its own `timeout`.
pub const DEFAULT_TIMEOUT: f64 = 60.0;
/// The longest `timeout` an `eval` may ask for.
pub const MAX_TIMEOUT: f64 = 3600.0;
/// The most characters a tool returns (output, a variable); longer text is cut with a note.
pub const MAX_TEXT: usize = 200_000;

/// `text` cut to [`MAX_TEXT`] characters, with a note on how to get the rest.
fn clip(mut text: String, how: &str) -> String {
    if text.len() > MAX_TEXT {
        let mut end = MAX_TEXT;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        let total = text.len();
        text.truncate(end);
        text.push_str(&format!("\n… cut: {total} characters in all. {how}"));
    }
    text
}

/// The `timeout` of a call (seconds), its default and largest value as for `eval`.
fn limit_arg(args: &Json) -> f64 {
    args.get("timeout").and_then(Json::as_f64).filter(|t| *t > 0.0).unwrap_or(DEFAULT_TIMEOUT).min(MAX_TIMEOUT)
}

pub struct Server {
    interp: Interpreter,
    figure_dir: PathBuf,
    figure_count: usize,
    /// While [`Server::serve`] runs: the way to its writer, for output sent while an
    /// `eval` is still running.
    live: Option<Sender<Outgoing>>,
    /// The `progressToken` of the tool call being answered, if the client gave one.
    progress_token: Option<Json>,
}

/// What the writer of [`Server::serve`] writes: a message, or output of a running `eval`
/// for the call with this progress token.
enum Outgoing {
    Message(String),
    Output(Json, String),
}

/// Output of a running `eval` is gathered for this long before it is sent, so a loop that
/// prints many short lines sends a few notifications, not one per line.
const OUTPUT_DELAY: std::time::Duration = std::time::Duration::from_millis(100);
/// Gathered output is sent at once when it reaches this many bytes.
const OUTPUT_CHUNK: usize = 64 * 1024;

/// Write the messages of [`Server::serve`] in order. Output of a running `eval` goes out
/// as `notifications/progress` with the text as its `message`, gathered for
/// [`OUTPUT_DELAY`]; its `progress` is the number of bytes sent so far.
fn write_messages(rx: Receiver<Outgoing>, output: &mut impl Write) -> std::io::Result<()> {
    let mut pending: Option<(Json, String)> = None;
    let mut sent: usize = 0;
    let mut flush = |pending: &mut Option<(Json, String)>, output: &mut dyn Write| -> std::io::Result<()> {
        if let Some((token, text)) = pending.take() {
            sent += text.len();
            let note = json!({ "jsonrpc": "2.0", "method": "notifications/progress", "params": { "progressToken": token, "progress": sent, "message": text } });
            writeln!(output, "{note}")?;
            output.flush()?;
        }
        Ok(())
    };
    loop {
        let next = if pending.is_some() { rx.recv_timeout(OUTPUT_DELAY) } else { rx.recv().map_err(|_| RecvTimeoutError::Disconnected) };
        match next {
            Ok(Outgoing::Output(token, text)) => {
                if pending.as_ref().is_some_and(|(t, _)| *t != token) {
                    flush(&mut pending, output)?;
                }
                let full = {
                    let p = pending.get_or_insert_with(|| (token, String::new()));
                    p.1.push_str(&text);
                    p.1.len() >= OUTPUT_CHUNK
                };
                if full {
                    flush(&mut pending, output)?;
                }
            }
            Ok(Outgoing::Message(line)) => {
                flush(&mut pending, output)?;
                writeln!(output, "{line}")?;
                output.flush()?;
            }
            Err(RecvTimeoutError::Timeout) => flush(&mut pending, output)?,
            Err(RecvTimeoutError::Disconnected) => return flush(&mut pending, output),
        }
    }
}

impl Default for Server {
    fn default() -> Self {
        Self::new()
    }
}

fn value_to_json(v: &Value) -> Json {
    match v {
        Value::Str(s) | Value::Char(s) => json!(s),
        Value::Strs(a) => json!((0..a.rows).map(|r| (0..a.cols).map(|c| a.get(r, c)).collect::<Vec<_>>()).collect::<Vec<_>>()),
        Value::Time(t) => {
            let texts = numera_core::time::texts(t);
            if t.secs.is_scalar() { json!(texts[0]) } else { json!((0..t.secs.rows).map(|r| (0..t.secs.cols).map(|c| texts[c * t.secs.rows + r].clone()).collect::<Vec<_>>()).collect::<Vec<_>>()) }
        }
        Value::Func(f) => json!(f.describe()),
        // the numbers in their unit, and the unit
        Value::Quantity(q) => json!({ "value": value_to_json(&Value::Num(q.value.clone())), "unit": q.unit.text() }),
        Value::CharMat(m) => json!(numera_core::value::char_rows(m)),
        Value::Handle(h) => json!(numera_core::handles::describe(&h.borrow())),
        Value::Sys(s) => json!(s.display("").trim_end()),
        Value::Table(t) => json!(t.display("").trim_end()),
        Value::Struct(_) | Value::Cell(_) => json!(v.display("").trim_start_matches(" =").trim()),
        Value::Complex(z) => {
            let c = |k: usize| json!({ "re": z.re.data[k], "im": z.im.data[k] });
            if z.numel() == 1 {
                c(0)
            } else {
                json!({ "rows": z.re.rows, "cols": z.re.cols, "data": (0..z.re.rows).map(|r| (0..z.re.cols).map(|col| c(col * z.re.rows + r)).collect::<Vec<_>>()).collect::<Vec<_>>() })
            }
        }
        Value::Sym(m) if m.is_scalar() => json!(m.data[0].to_string()),
        Value::Sym(m) => json!((0..m.rows).map(|r| (0..m.cols).map(|c| m.get(r, c).to_string()).collect::<Vec<_>>()).collect::<Vec<_>>()),
        // sparse: the size and the non-zeros as 1-based (row, col, value) triplets
        Value::Sparse(sp) => json!({ "sparse": true, "rows": sp.rows, "cols": sp.cols, "nnz": sp.nnz(),
            "entries": sp.triplets().iter().take(10_000).map(|&(r, c, x)| json!([r + 1, c + 1, x])).collect::<Vec<_>>() }),
        // complex sparse: (row, col, re, im)
        Value::SparseComplex(z) => json!({ "sparse": true, "complex": true, "rows": z.rows(), "cols": z.cols(), "nnz": z.nnz(),
            "entries": z.triplets().iter().take(10_000).map(|&(r, c, a, b)| json!([r + 1, c + 1, a, b])).collect::<Vec<_>>() }),
        Value::Typed(t) => {
            let mut j = value_to_json(&Value::Num(t.m.clone()));
            if let Some(o) = j.as_object_mut() {
                o.insert("class".into(), json!(t.class.name()));
            }
            j
        }
        Value::Num(m) | Value::Bool(m) if m.is_nd() => {
            let num = |x: f64| if x.is_finite() { json!(x) } else { json!(numera_core::value::fmt_num(x)) };
            // N-D arrays: the shape and the elements in column-major order
            json!({ "dims": m.dims(), "data": m.data.iter().map(|&x| num(x)).collect::<Vec<_>>() })
        }
        Value::Num(m) | Value::Bool(m) => {
            let num = |x: f64| if x.is_finite() { json!(x) } else { json!(numera_core::value::fmt_num(x)) };
            if m.is_scalar() {
                num(m.data[0])
            } else {
                json!({
                    "rows": m.rows,
                    "cols": m.cols,
                    "data": (0..m.rows).map(|r| (0..m.cols).map(|c| num(m.get(r, c))).collect::<Vec<_>>()).collect::<Vec<_>>()
                })
            }
        }
    }
}

fn text_result(text: String, is_error: bool) -> Json {
    json!({ "content": [{ "type": "text", "text": text }], "isError": is_error })
}

impl Server {
    pub fn new() -> Self {
        let mut interp = Interpreter::new();
        numera_sim::register(&mut interp);
        numera_data::register(&mut interp);
        // the saved folders, ~/Numera/lib and the installed packages
        interp.use_user_path();
        Server { interp, figure_dir: std::env::temp_dir().join("numera-figures"), figure_count: 0, live: None, progress_token: None }
    }

    pub fn tools() -> Json {
        json!([
            {
                "name": "eval",
                "description": "Run Numera code (MATLAB/Octave-like matrix language) in a persistent session. Variables persist between calls. End a statement with `;` to hide its output. Plots (plot, scatter, bar, stairs) are saved as SVG files whose paths are returned. Call help() to list functions. A call stops with an error after `timeout` seconds (default 60, at most 3600); the variables assigned before the stop are kept. Function files (name.nm) in the user library folder (userpath), on the search path (path, addpath) and in installed packages (pkg list) are callable by name; help name shows a function's help. When the call has a progressToken, printed output is also sent while the code runs, as notifications/progress messages.",
                "inputSchema": { "type": "object", "properties": {
                    "code": { "type": "string", "description": "Numera source code" },
                    "timeout": { "type": "number", "description": "Seconds the code may run before it is stopped (default 60, at most 3600)" }
                }, "required": ["code"] }
            },
            {
                "name": "get_variable",
                "description": "Get a workspace variable as JSON (scalars as numbers, matrices as {rows, cols, data}).",
                "inputSchema": { "type": "object", "properties": { "name": { "type": "string" } }, "required": ["name"] }
            },
            {
                "name": "list_variables",
                "description": "List workspace variables with their sizes and types.",
                "inputSchema": { "type": "object", "properties": {} }
            },
            {
                "name": "simulate",
                "description": "Simulate a block-diagram model. `model` is the model JSON (object or string) or a path to a .nsim file. Returns recorded signals; `max_points` (default 200) limits the returned samples. Stops with an error after `timeout` seconds (default 60, at most 3600).",
                "inputSchema": { "type": "object", "properties": {
                    "model": { "description": "Model JSON object, JSON string, or file path" },
                    "max_points": { "type": "integer" },
                    "timeout": { "type": "number", "description": "Seconds the simulation may run (default 60, at most 3600)" }
                }, "required": ["model"] }
            },
            {
                "name": "codegen",
                "description": "Generate allocation-free C99 code (model.h, model.c and a host test main.c) from a block-diagram model. If the model has a `target` board, e.g. {\"board\": \"nucleo_f446re\"} (or stm32f4discovery, raspberry_pi_4), generate a complete firmware project with drivers for its hardware blocks.",
                "inputSchema": { "type": "object", "properties": {
                    "model": { "description": "Model JSON object, JSON string, or file path" },
                    "timeout": { "type": "number", "description": "Seconds code generation may take (default 60, at most 3600)" }
                }, "required": ["model"] }
            }
        ])
    }

    fn model_arg(args: &Json) -> Result<numera_sim::Model, String> {
        match args.get("model") {
            Some(Json::String(s)) => numera_sim::load_model(s),
            Some(obj @ Json::Object(_)) => serde_json::from_value(obj.clone()).map_err(|e| format!("invalid model: {e}")),
            _ => Err("missing `model`".into()),
        }
    }

    /// Run `code`, stopping it after `limit` seconds: a watchdog thread sets the
    /// interpreter's interrupt flag unless the run ends first.
    fn run_with_limit(&mut self, code: &str, limit: f64) -> (String, Option<numera_core::Error>) {
        let flag = self.interp.interrupt_flag();
        let (done, wait) = std::sync::mpsc::channel::<()>();
        let watchdog = std::thread::spawn(move || {
            if let Err(std::sync::mpsc::RecvTimeoutError::Timeout) = wait.recv_timeout(std::time::Duration::from_secs_f64(limit)) {
                flag.store(true, std::sync::atomic::Ordering::Relaxed);
            }
        });
        // with a progress token, printed text also goes to the client as it is printed
        let streamed = match (&self.live, &self.progress_token) {
            (Some(tx), Some(token)) => {
                let (tx, token) = (tx.clone(), token.clone());
                let all = Rc::new(RefCell::new(String::new()));
                let keep = all.clone();
                self.interp.set_output_sink(move |s| {
                    keep.borrow_mut().push_str(s);
                    let _ = tx.send(Outgoing::Output(token.clone(), s.to_string()));
                });
                Some(all)
            }
            _ => None,
        };
        let (mut out, err) = self.interp.run(code);
        if let Some(all) = streamed {
            self.interp.clear_output_sink();
            out.insert_str(0, &all.borrow());
        }
        let _ = done.send(());
        let _ = watchdog.join();
        let err = err.map(|mut e| {
            if numera_core::interrupt::is_interrupt(&e) {
                e.message = format!("Stopped after the time limit of {limit} s");
                e.hint = Some("the variables assigned before the stop are kept; give eval a larger `timeout` (at most 3600 s), or make the code faster".into());
            }
            e
        });
        (out, err)
    }

    fn call_tool(&mut self, name: &str, args: &Json) -> Json {
        match name {
            "eval" => {
                let code = args.get("code").and_then(Json::as_str).unwrap_or("");
                let limit = limit_arg(args);
                let (mut out, err) = self.run_with_limit(code, limit);
                for fig in self.interp.take_figures() {
                    self.figure_count += 1;
                    let _ = std::fs::create_dir_all(&self.figure_dir);
                    let p = self.figure_dir.join(format!("figure{}.svg", self.figure_count));
                    match std::fs::write(&p, fig.to_svg_export()) {
                        Ok(_) => out.push_str(&format!("[figure saved: {}]\n", p.display())),
                        Err(e) => out.push_str(&format!("[figure could not be saved: {e}]\n")),
                    }
                }
                let how = "End statements with `;` and show a part of a large value, e.g. disp(x(1:10)).";
                match err {
                    None => text_result(if out.is_empty() { "(no output)".into() } else { clip(out, how) }, false),
                    Some(e) => text_result(format!("{}{e}", clip(out, how)), true),
                }
            }
            "get_variable" => {
                let n = args.get("name").and_then(Json::as_str).unwrap_or("");
                match self.interp.get_var(n) {
                    Some(v) => {
                        let text = value_to_json(v).to_string();
                        if text.len() > MAX_TEXT {
                            let (r, c) = v.size();
                            text_result(format!("`{n}` ({r}×{c} {}) is too large to return whole ({} characters); get a part with eval, e.g. {n}(1:100), or a summary such as size({n}), mean({n})", v.type_name(), text.len()), true)
                        } else {
                            text_result(text, false)
                        }
                    }
                    None => text_result(format!("no variable named `{n}`"), true),
                }
            }
            "list_variables" => {
                let vars: Vec<Json> = self
                    .interp
                    .variables()
                    .iter()
                    .map(|(n, v)| {
                        let (r, c) = v.size();
                        json!({ "name": n, "size": [r, c], "type": v.type_name() })
                    })
                    .collect();
                text_result(Json::Array(vars).to_string(), false)
            }
            "simulate" => {
                let max = args.get("max_points").and_then(Json::as_u64).unwrap_or(200).max(2) as usize;
                let limit = limit_arg(args);
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs_f64(limit);
                let mut in_time = |_: &numera_sim::SimResult| std::time::Instant::now() < deadline;
                let run = Self::model_arg(args).and_then(|m| numera_sim::simulate_observed(&m, &mut in_time)).map_err(|e| {
                    if e == numera_sim::STOPPED { format!("Stopped after the time limit of {limit} s: give simulate a larger `timeout` (at most 3600 s), a shorter t_end or a larger dt") } else { e }
                });
                match run {
                    Ok(r) => {
                        let stride = r.t.len().div_ceil(max).max(1);
                        let pick = |v: &Vec<f64>| v.iter().step_by(stride).copied().collect::<Vec<_>>();
                        let signals: serde_json::Map<String, Json> = r.signals.iter().map(|(k, v)| (k.clone(), json!(pick(v)))).collect();
                        let finals: serde_json::Map<String, Json> = r.signals.iter().map(|(k, v)| (k.clone(), json!(v.last()))).collect();
                        let text = json!({ "t": pick(&r.t), "signals": signals, "final": finals, "samples_total": r.t.len() }).to_string();
                        text_result(clip(text, "Ask for fewer `max_points`."), false)
                    }
                    Err(e) => text_result(e, true),
                }
            }
            "codegen" => match Self::model_arg(args).and_then(|m| {
                // on a thread of its own, so a model that makes it run too long cannot hang the server
                let limit = limit_arg(args);
                let (tx, rx) = std::sync::mpsc::channel();
                std::thread::spawn(move || {
                    let _ = tx.send(std::panic::catch_unwind(|| numera_sim::generate(&m)).unwrap_or_else(|_| Err("internal error in code generation (please report this)".into())));
                });
                rx.recv_timeout(std::time::Duration::from_secs_f64(limit)).unwrap_or_else(|_| Err(format!("code generation took longer than {limit} s and was abandoned")))
            }) {
                Ok(code) => {
                    let mut s = String::new();
                    for (n, body) in code.files {
                        s.push_str(&format!("=== {n} ===\n{body}\n"));
                    }
                    text_result(s, false)
                }
                Err(e) => text_result(e, true),
            },
            other => text_result(format!("unknown tool `{other}`"), true),
        }
    }

    /// Handle one JSON-RPC message; returns the response, or `None` for notifications.
    pub fn handle(&mut self, msg: &Json) -> Option<Json> {
        let id = msg.get("id").cloned();
        let method = msg.get("method").and_then(Json::as_str).unwrap_or("");
        let id = id?; // notifications get no response
        let result = match method {
            "initialize" => Ok(json!({
                "protocolVersion": PROTOCOL_VERSION,
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "numera", "version": env!("CARGO_PKG_VERSION") },
                "instructions": "Numera is a MATLAB/Octave-like numerical environment. Use `eval` to compute (matrices, linear algebra, ode45, statistics, plots); variables persist. Use `simulate` and `codegen` for block-diagram models."
            })),
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({ "tools": Self::tools() })),
            "tools/call" => {
                let params = msg.get("params").cloned().unwrap_or(Json::Null);
                let name = params.get("name").and_then(Json::as_str).unwrap_or("");
                let args = params.get("arguments").cloned().unwrap_or(json!({}));
                self.progress_token = params.get("_meta").and_then(|m| m.get("progressToken")).filter(|t| t.is_string() || t.is_number()).cloned();
                // a bug in one tool call answers with an error instead of ending the server (review AP-2)
                Ok(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.call_tool(name, &args)))
                    .unwrap_or_else(|p| {
                        let why = p.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| p.downcast_ref::<String>().cloned()).unwrap_or_default();
                        text_result(format!("internal error in Numera while running `{name}` (please report this): {why}. The session goes on."), true)
                    }))
            }
            _ => Err(json!({ "code": -32601, "message": format!("method not found: {method}") })),
        };
        self.progress_token = None;
        Some(match result {
            Ok(r) => json!({ "jsonrpc": "2.0", "id": id, "result": r }),
            Err(e) => json!({ "jsonrpc": "2.0", "id": id, "error": e }),
        })
    }

    /// Serve until the input closes. A writer thread writes the replies, and the output of
    /// an `eval` whose call has a `progressToken` while it runs (`notifications/progress`).
    pub fn serve(&mut self, input: impl BufRead, mut output: impl Write + Send) -> std::io::Result<()> {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::scope(|scope| {
            let writer = scope.spawn(move || write_messages(rx, &mut output));
            self.live = Some(tx.clone());
            let read = (|| {
                for line in input.lines() {
                    let line = line?;
                    if line.trim().is_empty() {
                        continue;
                    }
                    let resp = match serde_json::from_str::<Json>(&line) {
                        Ok(msg) => self.handle(&msg),
                        Err(e) => Some(json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32700, "message": format!("parse error: {e}") } })),
                    };
                    // the writer has stopped (its output is closed): stop reading
                    if let Some(r) = resp {
                        if tx.send(Outgoing::Message(r.to_string())).is_err() {
                            break;
                        }
                    }
                }
                Ok(())
            })();
            self.live = None;
            drop(tx);
            let written = writer.join().unwrap_or_else(|_| Err(std::io::Error::other("the writer stopped")));
            read.and(written)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_round_trip() {
        let input = [
            json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":PROTOCOL_VERSION,"capabilities":{},"clientInfo":{"name":"t","version":"0"}}}),
            json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
            json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
            json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"eval","arguments":{"code":"A = [2 1; 1 3]; x = A \\ [3; 5]"}}}),
            json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"get_variable","arguments":{"name":"x"}}}),
        ]
        .iter()
        .map(|m| m.to_string())
        .collect::<Vec<_>>()
        .join("\n");
        let mut out = Vec::new();
        Server::new().serve(input.as_bytes(), &mut out).unwrap();
        let lines: Vec<Json> = String::from_utf8(out).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        assert_eq!(lines.len(), 4, "notification must not get a reply");
        assert_eq!(lines[0]["result"]["serverInfo"]["name"], "numera");
        assert_eq!(lines[1]["result"]["tools"].as_array().unwrap().len(), 5);
        assert!(lines[2]["result"]["content"][0]["text"].as_str().unwrap().contains("x ="));
        let x: Json = serde_json::from_str(lines[3]["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
        assert!((x["data"][0][0].as_f64().unwrap() - 0.8).abs() < 1e-12);
    }

    /// Review AP-2: a panic, a long simulation or a large value do not end or block the session.
    #[test]
    fn robust_against_panics_long_runs_and_large_values() {
        let mut server = Server::new();
        let call = |s: &mut Server, name: &str, args: Json| {
            let msg = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":name,"arguments":args}});
            s.handle(&msg).expect("a reply")["result"].clone()
        };
        // interp3([]) panicked in 0.5.0; whether or not it still does, the session goes on
        let _ = call(&mut server, "eval", json!({ "code": "interp3([])" }));
        assert!(call(&mut server, "eval", json!({ "code": "y = 1 + 1" }))["content"][0]["text"].as_str().unwrap().contains('2'));
        let model = json!({ "name": "slow", "t_end": 4e4, "dt": 1e-3, "solver": "euler", "blocks": [
            { "id": "c", "type": "constant", "value": 1 }, { "id": "i", "type": "integrator" } ], "connections": [["c", "i"]] });
        // 4e7 steps: under the simulator's 5e7-step limit, far longer than the time limit
        let start = std::time::Instant::now();
        let r = call(&mut server, "simulate", json!({ "model": model, "timeout": 0.3 }));
        assert!(start.elapsed() < std::time::Duration::from_secs(10));
        assert_eq!(r["isError"], true);
        assert!(r["content"][0]["text"].as_str().unwrap().contains("time limit"), "{r}");
        let _ = call(&mut server, "eval", json!({ "code": "big = rand(600);" }));
        let r = call(&mut server, "get_variable", json!({ "name": "big" }));
        assert_eq!(r["isError"], true);
        assert!(r["content"][0]["text"].as_str().unwrap().contains("too large"), "{r}");
        let r = call(&mut server, "eval", json!({ "code": "disp(rand(600))" }));
        let text = r["content"][0]["text"].as_str().unwrap();
        assert!(text.len() < MAX_TEXT + 500 && text.contains("cut:"));
    }

    /// GP-3: with a progress token, eval's output reaches the client while the code runs,
    /// as progress notifications before the reply; the reply still has all of it.
    #[test]
    fn eval_output_is_sent_while_the_code_runs() {
        let call = |id: u64, code: &str, token: Option<Json>| {
            let mut params = json!({ "name": "eval", "arguments": { "code": code } });
            if let Some(t) = token {
                params["_meta"] = json!({ "progressToken": t });
            }
            json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": params }).to_string()
        };
        let input = [
            call(1, "disp(1); pause(0.4); disp(2); for k = 1:3, fprintf('%d\\n', 10 + k); end", Some(json!("run-1"))),
            call(2, "disp(3)", None),
        ]
        .join("\n");
        let mut out = Vec::new();
        Server::new().serve(input.as_bytes(), &mut out).unwrap();
        let lines: Vec<Json> = String::from_utf8(out).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        let notes: Vec<&Json> = lines.iter().filter(|l| l["method"] == "notifications/progress").collect();
        // "1" went out before the pause; the rest came after it
        assert!(notes.len() >= 2, "{lines:?}");
        assert!(notes.iter().all(|n| n["params"]["progressToken"] == "run-1"));
        assert_eq!(notes[0]["params"]["message"], "1\n");
        let text: String = notes.iter().map(|n| n["params"]["message"].as_str().unwrap()).collect();
        assert_eq!(text, "1\n2\n11\n12\n13\n");
        let progress: Vec<u64> = notes.iter().map(|n| n["params"]["progress"].as_u64().unwrap()).collect();
        assert!(progress.windows(2).all(|w| w[0] < w[1]), "{progress:?}");
        // every notification comes before the reply to its call, which has all the output
        let reply = lines.iter().position(|l| l["id"] == 1).unwrap();
        assert!(lines.iter().take(reply).filter(|l| l["method"] == "notifications/progress").count() == notes.len());
        assert_eq!(lines[reply]["result"]["content"][0]["text"], "1\n2\n11\n12\n13\n");
        // without a token nothing extra is sent
        let last = lines.last().unwrap();
        assert_eq!(last["id"], 2);
        assert_eq!(last["result"]["content"][0]["text"], "3\n");
    }

    #[test]
    fn eval_stops_at_its_time_limit_and_keeps_variables() {
        let mut server = Server::new();
        let start = std::time::Instant::now();
        let r = server.call_tool("eval", &json!({ "code": "a = 3; while true, end", "timeout": 0.2 }));
        assert!(start.elapsed() < std::time::Duration::from_secs(5));
        assert_eq!(r["isError"], true);
        assert!(r["content"][0]["text"].as_str().unwrap().contains("time limit"), "{r}");
        let r = server.call_tool("eval", &json!({ "code": "b = a * 2" }));
        assert_eq!(r["isError"], false);
        assert!(r["content"][0]["text"].as_str().unwrap().contains('6'));
    }
}
