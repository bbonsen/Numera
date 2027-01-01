//! # numera-kernel
//!
//! One JSON command API over a Numera session. The desktop app (Tauri) and the
//! browser mode (`numera web`) both call [`Kernel::handle`], so they behave the same.

pub mod ai;
pub mod connections;
pub mod http;
pub mod live;
pub mod live_links;
pub mod mqtt;
pub mod payload;
pub mod tls;
pub mod figures;
pub mod serial;
pub mod recovery;
pub mod trust;
pub mod tuning;

use numera_core::notebook::{is_script_path, values, parse_cells, parse_script, serialize_cells, serialize_script, Cell};
use numera_core::value::{fmt_num, Value};
use numera_core::Interpreter;
use numera_sim::firmware::tuning::TuningInfo;
use numera_sim::library as lib;
use pulldown_cmark::{html, Event, Options, Parser};
use serde_json::{json, Value as Json};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

pub struct Kernel {
    interp: Interpreter,
    /// Simulations running in the background for live scopes, by job id.
    sim_jobs: std::collections::HashMap<u64, Arc<SimJob>>,
    next_job: u64,
    /// The connection to a board, with its id and the model's parameters as last seen.
    tuning: Option<(u64, tuning::Session, TuningInfo)>,
    /// Recent figures by id, with the limits and views they were drawn with (`.1`) and as
    /// currently zoomed or turned (`.2`), so the app can zoom, pan, rotate and read values
    /// (`figure_view`, `figure_pick`).
    figures: std::collections::VecDeque<(u64, numera_core::plot::interact::ViewState, numera_core::plot::Figure)>,
    /// Requests of the chat panel to model servers on this computer.
    ai: ai::Proxy,
    next_figure: u64,
    /// The simulations whose thread has not ended, for the app to stop before it quits or
    /// updates ([`Runs`]).
    runs: Runs,
    /// Output of the `eval` that is running, for `eval_progress`.
    live: LiveHandle,
}

/// Text printed by the `eval` that is running, so far. The front ends keep a copy of the
/// handle and answer `eval_progress` with [`eval_progress`] on their own threads, while
/// the kernel's thread runs the code (like `interrupt`).
#[derive(Default)]
pub struct LiveOutput {
    text: String,
    /// How much of `text` an `eval_progress` has given already.
    sent: usize,
    running: bool,
    /// The running code waits for clicks in a figure (`ginput`, `gtext`): what the app shows.
    click: Option<Json>,
    /// Numbers the requests for clicks, so an answer goes to the one it was for.
    click_seq: u64,
    /// The app's answer to request `click_seq`: the clicks, in data units.
    clicks: Option<(u64, Vec<numera_core::plot_clicks::Click>)>,
    /// The figure `drawnow` showed last and the app has not had yet (only the newest is kept;
    /// it is drawn when the app asks, on its thread, so a fast loop is not held up).
    figure: Option<numera_core::plot::Figure>,
}

pub type LiveHandle = Arc<Mutex<LiveOutput>>;

/// `eval_progress`: the text the running `eval` printed since the last call, and whether
/// it is still running. The reply of `eval` itself still has all of its output.
pub fn eval_progress(live: &LiveHandle) -> Json {
    let mut l = live.lock().unwrap_or_else(|e| e.into_inner());
    let new = l.text.get(l.sent..).unwrap_or("").to_string();
    l.sent = l.text.len();
    let figure = l.figure.take();
    let reply = json!({ "output": new, "running": l.running, "click": l.click.clone().unwrap_or(Json::Null) });
    drop(l);
    with_live_figure(reply, figure)
}

/// Whether code is running (an `eval` the kernel's thread is busy with), read from another
/// thread without taking its output as `eval_progress` does.
pub fn eval_running(live: &LiveHandle) -> bool {
    live.lock().unwrap_or_else(|e| e.into_inner()).running
}

/// The `figure` of an `eval_progress` reply: the figure `drawnow` showed, drawn now, or null.
fn with_live_figure(mut reply: Json, figure: Option<numera_core::plot::Figure>) -> Json {
    reply["figure"] = match figure {
        Some(f) => json!({ "number": f.number, "svg": figures::screen_svg(&f) }),
        None => Json::Null,
    };
    reply
}

/// `figure_click`: the app's answer to a request for clicks (`click` of `eval_progress`):
/// `{ seq, points: [{ x, y, path, button }] }` in data units, fewer points than asked when
/// the user pressed Enter. Answered on the front end's own thread, like `eval_progress`,
/// while the kernel's thread waits in `ginput`. Stopping goes through `interrupt`.
pub fn figure_click(live: &LiveHandle, args: &Json) -> Result<Json, String> {
    let seq = args.get("seq").and_then(Json::as_u64).ok_or("missing seq")?;
    let points = args.get("points").and_then(Json::as_array).ok_or("missing points")?;
    let mut clicks = Vec::with_capacity(points.len());
    for p in points {
        let num = |k: &str| p.get(k).and_then(Json::as_f64).ok_or(format!("a point needs a number {k}"));
        clicks.push(numera_core::plot_clicks::Click {
            x: num("x")?,
            y: num("y")?,
            button: p.get("button").and_then(Json::as_u64).unwrap_or(1).min(u32::MAX as u64) as u32,
            path: p.get("path").and_then(Json::as_str).unwrap_or("").to_string(),
        });
    }
    let mut l = live.lock().unwrap_or_else(|e| e.into_inner());
    if l.click.is_none() || l.click_seq != seq {
        return Err("the code is no longer waiting for these clicks".into());
    }
    l.click = None;
    l.clicks = Some((seq, clicks));
    Ok(json!({}))
}

/// The click source of an `eval` run from the app: show the figure (through
/// `eval_progress`) and wait for `figure_click`, or for Stop.
fn wait_for_clicks(live: &LiveHandle, stop: &AtomicBool, ask: &numera_core::plot_clicks::ClickAsk) -> Result<Vec<numera_core::plot_clicks::Click>, String> {
    let seq = {
        let mut l = live.lock().unwrap_or_else(|e| e.into_inner());
        l.click_seq += 1;
        l.clicks = None;
        // the figure's number tells a front end with plot windows which window asks
        l.click = Some(json!({ "seq": l.click_seq, "number": ask.figure.number, "svg": figures::screen_svg(&ask.figure), "n": ask.count, "prompt": ask.prompt }));
        l.click_seq
    };
    loop {
        if stop.load(Ordering::Relaxed) {
            live.lock().unwrap_or_else(|e| e.into_inner()).click = None;
            // the interpreter turns this into "Interrupted"
            return Ok(vec![]);
        }
        {
            let mut l = live.lock().unwrap_or_else(|e| e.into_inner());
            if let Some((s, c)) = l.clicks.take() {
                if s == seq {
                    return Ok(c);
                }
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
}

/// A simulation running on its own thread; `simulate_model_poll` reads its progress.
/// The simulations whose thread has not ended yet. A clone shares the list, so the app can ask
/// and stop them while the kernel's thread is busy with other code.
#[derive(Clone, Default)]
pub struct Runs(Arc<Mutex<std::collections::HashMap<u64, Arc<SimJob>>>>);

impl Runs {
    fn started(&self, id: u64, job: Arc<SimJob>) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).insert(id, job);
    }

    /// Takes the job off the list when dropped, at the very end of its thread.
    fn guard(&self, id: u64) -> impl Drop {
        struct Ended(Runs, u64);
        impl Drop for Ended {
            fn drop(&mut self) {
                self.0 .0.lock().unwrap_or_else(|e| e.into_inner()).remove(&self.1);
            }
        }
        Ended(self.clone(), id)
    }

    /// How many simulations are running, and how many of them are real-time runs with live
    /// connections or a recording.
    pub fn count(&self) -> (usize, usize) {
        let list = self.0.lock().unwrap_or_else(|e| e.into_inner());
        (list.len(), list.values().filter(|j| j.realtime.is_some()).count())
    }

    /// Asks every running simulation to stop, as its Stop button does.
    pub fn stop_all(&self) {
        for job in self.0.lock().unwrap_or_else(|e| e.into_inner()).values() {
            job.stop.store(true, Ordering::Relaxed);
        }
    }

    /// Stops them all and waits until their threads have ended (safe values sent, connections
    /// closed, recordings written), for at most `timeout`. True when none is left.
    pub fn stop_and_wait(&self, timeout: std::time::Duration) -> bool {
        let start = std::time::Instant::now();
        loop {
            self.stop_all();
            if self.count().0 == 0 {
                return true;
            }
            if start.elapsed() >= timeout {
                return false;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
}

struct SimJob {
    model: numera_sim::Model,
    state: Mutex<SimJobState>,
    stop: AtomicBool,
    /// Paced to the clock ([`numera_sim::realtime`]).
    realtime: Option<numera_sim::RealTime>,
    /// A changed model for a real-time run, to take between two steps.
    update: Mutex<Option<numera_sim::Model>>,
    /// The dashboard's control values waiting for the next step (`live_set`).
    controls: live::Controls,
    /// The ids of the model's controls.
    control_ids: Vec<String>,
    /// How each live point is doing.
    live_status: live::Status,
    /// A replay of a recording ([`numera_sim::record`]): the model time it ends at.
    replay_end: Option<f64>,
    /// A replay to compare with the recorded run: the recording, to replay its own model too.
    compare: Option<String>,
}

#[derive(Default)]
struct SimJobState {
    /// The results so far, refreshed a few times per second.
    snapshot: Option<numera_sim::SimResult>,
    /// The final result or error.
    done: Option<Result<numera_sim::SimResult, String>>,
    /// How a real-time run keeps up with the clock.
    rt: Option<numera_sim::RtStats>,
    /// With `compare`: the replay of the recorded model.
    recorded: Option<Result<numera_sim::SimResult, String>>,
}

/// The `realtime` argument of `simulate_model_start`: a speed, `true`, or
/// `{ speed, until_stopped }`.
fn realtime_arg(args: &Json) -> Result<Option<numera_sim::RealTime>, String> {
    let mut rt = numera_sim::RealTime { keep: 60.0, ..Default::default() };
    match args.get("realtime") {
        None | Some(Json::Null) | Some(Json::Bool(false)) => return Ok(None),
        Some(Json::Bool(true)) => {}
        Some(Json::Number(n)) => rt.speed = n.as_f64().unwrap_or(1.0),
        Some(Json::Object(o)) => {
            rt.speed = o.get("speed").and_then(Json::as_f64).unwrap_or(1.0);
            if o.get("until_stopped").and_then(Json::as_bool).unwrap_or(false) {
                rt.duration = Some(f64::INFINITY);
            }
        }
        Some(_) => return Err("`realtime` must be a speed, true, or { speed, until_stopped }".into()),
    }
    if !(rt.speed > 0.0 && rt.speed <= 1000.0) {
        return Err("the speed of a real-time run must be above 0 and at most 1000".into());
    }
    Ok(Some(rt))
}

/// Ask the system to run this thread on time, for a real-time run.
fn urgent_thread() {
    #[cfg(target_os = "macos")]
    // SAFETY: changes the scheduling class of the calling thread only.
    unsafe {
        libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_USER_INTERACTIVE, 0);
    }
}

fn rt_json(s: &numera_sim::RtStats, speed: f64) -> Json {
    json!({
        "speed": speed,
        "steps": s.steps,
        "overruns": s.overruns,
        "max_late": s.max_late,
        "load": s.load,
        "max_load": s.max_load,
        "wall": s.wall,
        "updates": s.updates,
        "note": s.note,
        "live_points": s.live_points,
        "live_received": s.live_received,
        "live_overwritten": s.live_overwritten,
        "live_rejected": s.live_rejected,
        "live_timeouts": s.live_timeouts,
        "live_sent": s.live_sent,
        "recording": s.recording.as_ref().map(|r| json!({ "path": r.path, "events": r.events, "updates": r.updates, "bytes": r.bytes, "note": r.note })),
    })
}

/// How many figures stay interactive.
const KEEP_FIGURES: usize = 200;

fn limits(args: &Json, key: &str) -> Result<Option<(f64, f64)>, String> {
    match args.get(key) {
        None | Some(Json::Null) => Ok(None),
        Some(v) => {
            let a = v.as_array().filter(|a| a.len() == 2).ok_or(format!("{key} must be [lo, hi] or null"))?;
            let (lo, hi) = (a[0].as_f64().ok_or(format!("{key}: not a number"))?, a[1].as_f64().ok_or(format!("{key}: not a number"))?);
            if !(lo.is_finite() && hi.is_finite() && lo < hi) {
                return Err(format!("{key} must be increasing finite numbers"));
            }
            Ok(Some((lo, hi)))
        }
    }
}

impl Default for Kernel {
    fn default() -> Self {
        Self::new()
    }
}

fn new_interp() -> Interpreter {
    let mut it = Interpreter::new();
    numera_sim::register(&mut it);
    numera_data::register(&mut it);
    numera_doc::image::register();
    // the saved folders, ~/Numera/lib and the installed packages
    it.use_user_path();
    it
}

fn user_function_json(f: &numera_core::search_path::UserFunction) -> Json {
    json!({
        "name": f.name,
        "help": f.help,
        "user": true,
        "file": f.path.display().to_string(),
        "package": f.package,
        "script": f.script,
        "current_folder": f.in_current_folder,
    })
}

fn str_arg<'a>(args: &'a Json, key: &str) -> Result<&'a str, String> {
    args.get(key).and_then(Json::as_str).ok_or_else(|| format!("missing `{key}`"))
}

fn dims_text(d: &[usize]) -> String {
    d.iter().map(usize::to_string).collect::<Vec<_>>().join("×")
}

/// Short human-readable preview of a value for the variables panel.
pub fn preview(v: &Value) -> String {
    match v {
        Value::Str(s) | Value::Char(s) => {
            let s: String = s.chars().take(40).collect();
            format!("\"{s}\"")
        }
        Value::CharMat(m) => format!("{}×{} char", m.rows, m.cols),
        Value::Handle(h) => numera_core::handles::describe(&h.borrow()),
        Value::Strs(a) => {
            let s = a.data.iter().take(4).map(|s| format!("\"{s}\"")).collect::<Vec<_>>().join(" ");
            if a.data.len() > 4 { format!("{s} …") } else { s }
        }
        Value::Time(t) => {
            let texts = numera_core::time::texts(t);
            let s = texts.iter().take(3).cloned().collect::<Vec<_>>().join(", ");
            if texts.len() > 3 { format!("{}×{} {}: {s}, …", t.secs.rows, t.secs.cols, t.kind.name()) } else { s }
        }
        Value::Func(f) => f.describe(),
        Value::Sys(s) => s.display("").lines().next().unwrap_or_default().to_string(),
        Value::Table(t) => format!("{}×{} {}: {}", t.nrows(), t.width(), t.kind(), t.names.join(", ")),
        Value::Struct(s) if s.numel() == 1 => format!("struct: {}", s.fields.join(", ")),
        Value::Struct(s) => format!("{}×{} struct array: {}", s.rows, s.cols, s.fields.join(", ")),
        Value::Cell(c) => format!("{}×{} cell", c.rows, c.cols),
        Value::Complex(z) if z.numel() == 1 => numera_core::complex::fmt_complex(z.re.data[0], z.im.data[0]),
        Value::Complex(z) => format!("{}×{} complex", z.re.rows, z.re.cols),
        Value::Sym(m) if m.is_scalar() => {
            let s = m.data[0].to_string();
            if s.chars().count() > 60 { format!("{}…", s.chars().take(60).collect::<String>()) } else { s }
        }
        Value::Sym(m) => format!("{}×{} sym", m.rows, m.cols),
        Value::Sparse(sp) => format!("{}×{} sparse ({} non-zeros)", sp.rows, sp.cols, sp.nnz()),
        Value::SparseComplex(z) => format!("{}×{} complex sparse ({} non-zeros)", z.rows(), z.cols(), z.nnz()),
        Value::Quantity(q) => numera_core::units::summary(q),
        Value::Typed(t) if t.m.is_scalar() => format!("{} {}", t.class.name(), t.format_at(0)),
        Value::Typed(t) => format!("{} {}", dims_text(&t.m.dims()), t.class.name()),
        Value::Num(m) | Value::Bool(m) if m.is_nd() => format!("{} {}", dims_text(&m.dims()), v.type_name()),
        Value::Num(m) | Value::Bool(m) => {
            if m.is_empty() {
                "[]".into()
            } else if m.is_scalar() {
                fmt_num(m.data[0])
            } else if m.numel() <= 6 {
                let rows: Vec<String> =
                    (0..m.rows).map(|r| (0..m.cols).map(|c| fmt_num(m.get(r, c))).collect::<Vec<_>>().join(" ")).collect();
                format!("[{}]", rows.join("; "))
            } else {
                let (mn, mx) = m.data.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), &x| (a.min(x), b.max(x)));
                format!("min {} · max {}", fmt_num(mn), fmt_num(mx))
            }
        }
    }
}

/// Markdown → HTML. Math is emitted as `<span class="math math-inline|math-display">`
/// for KaTeX to typeset. Raw HTML in the source is shown as text, never executed.
pub fn render_markdown(md: &str) -> String {
    render_markdown_refs(md, None)
}

/// [`render_markdown`] with figure and equation labels numbered and `@fig:…`/`@eq:…` turned
/// into links, by the notebook's numbering (`numera_doc::xref`).
pub fn render_markdown_refs(md: &str, refs: Option<&numera_doc::xref::Refs>) -> String {
    // front matter at the top of a text cell: shown as the title block it becomes in exports
    if let (Some(meta), rest) = numera_doc::front::split(md) {
        let mut head = numera_doc::html::title_block(&meta, None, &mut Default::default());
        if head.is_empty() {
            head = "<header class=\"title-block\"></header>\n".into();
        }
        let notes: Vec<String> = [
            meta.template.map(|t| format!("template: {}", t.name())),
            meta.bibliography.as_ref().map(|b| format!("bibliography: {b}")),
            meta.citation_style.as_ref().map(|c| format!("citation style: {c}")),
        ]
        .into_iter()
        .flatten()
        .chain(meta.problems.iter().cloned())
        .collect();
        if !notes.is_empty() {
            head = head.replacen("</header>", &format!("<p class=\"front-notes\">{}</p>\n</header>", esc(&notes.join(" · "))), 1);
        }
        return head + &render_markdown_refs(rest, refs);
    }
    let opts = Options::ENABLE_MATH | Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_FOOTNOTES | Options::ENABLE_TASKLISTS;
    let events = Parser::new_ext(md, opts).map(|e| match e {
        Event::Html(t) | Event::InlineHtml(t) => Event::Text(t),
        // only http(s), mailto and relative links (review SE-2): a notebook may come from anywhere
        Event::Start(pulldown_cmark::Tag::Link { link_type, dest_url, title, id }) => {
            let dest_url = numera_doc::safe_url(&dest_url).map_or_else(|| "".into(), |u| u.to_string().into());
            Event::Start(pulldown_cmark::Tag::Link { link_type, dest_url, title, id })
        }
        Event::Start(pulldown_cmark::Tag::Image { link_type, dest_url, title, id }) => {
            // pasted pictures too: an image cannot run script
            let picture = dest_url.trim_start().to_ascii_lowercase().starts_with("data:image/");
            let dest_url = if picture { dest_url } else { numera_doc::safe_url(&dest_url).map_or_else(|| "".into(), |u| u.to_string().into()) };
            Event::Start(pulldown_cmark::Tag::Image { link_type, dest_url, title, id })
        }
        e => e,
    });
    let mut out = String::new();
    match refs {
        Some(r) => html::push_html(&mut out, xref_events(events.collect(), r).into_iter()),
        None => html::push_html(&mut out, events),
    }
    out
}

/// Labelled images become numbered figures with a caption, labelled display math gets its
/// number, a `Table: …` paragraph becomes the numbered caption above its table, and references
/// become links (`numera_doc::xref`). The tables take the numbers in `refs.tables` in order
/// (the text is one part, see [`numera_doc::xref::Refs::for_part`]).
fn xref_events<'a>(events: Vec<Event<'a>>, refs: &numera_doc::xref::Refs) -> Vec<Event<'a>> {
    use numera_doc::xref;
    use pulldown_cmark::{CowStr, Tag, TagEnd};
    // adjacent text as one event, so a reference or label is never split
    let mut merged: Vec<Event> = Vec::with_capacity(events.len());
    for e in events {
        if let (Event::Text(t), Some(Event::Text(prev))) = (&e, merged.last_mut()) {
            *prev = CowStr::from(format!("{prev}{t}"));
            continue;
        }
        merged.push(e);
    }
    // a label at the start of the text after position `i`: the id and the text left after it
    let label_after = |ev: &[Event], i: usize| -> Option<(String, String)> {
        let Some(Event::Text(t)) = ev.get(i) else { return None };
        let lead = t.len() - t.trim_start().len();
        let (id, len) = xref::label_at(&t[lead..])?;
        Some((id.to_string(), t[lead + len..].to_string()))
    };
    // table captions: the HTML to put before each captioned table, and the paragraphs to skip
    let mut numbers = refs.tables.iter();
    let mut before_table = std::collections::HashMap::new();
    let mut after_table = std::collections::HashSet::new();
    let mut skip = std::collections::HashMap::new();
    for c in xref::table_captions(&merged) {
        let given = numbers.next();
        let id = given.and_then(|t| t.id.clone()).or(c.id.clone().filter(|id| id.starts_with("tbl:")));
        let number = given.map(|t| t.number).or_else(|| id.as_deref().and_then(|id| refs.get(id)).map(|t| t.number));
        let mut inner: Vec<Event> = merged[*c.para.start() + 1..*c.para.end()].to_vec();
        if let Some(Event::Text(t)) = inner.first_mut() {
            *t = CowStr::from(xref::strip_caption_prefix(t).to_string());
        }
        if let Some(Event::Text(t)) = inner.last_mut() {
            if let Some((_, at)) = xref::trailing_label(t) {
                *t = CowStr::from(t[..at].trim_end().to_string());
            }
        }
        let mut text = String::new();
        html::push_html(&mut text, xref_events(inner, &numera_doc::xref::Refs { tables: Vec::new(), ..refs.clone() }).into_iter());
        let label = number.map_or("Table".to_string(), |n| format!("Table {n}"));
        let sep = if text.trim().is_empty() { "" } else { ": " };
        let id_attr = id.map(|id| format!(" id=\"{}\"", esc(&id))).unwrap_or_default();
        before_table.insert(
            *c.table.start(),
            format!("<div class=\"table-figure\"{id_attr}><p class=\"table-caption\"><span class=\"caption-label\">{label}</span>{sep}{}</p>\n", text.trim()),
        );
        after_table.insert(*c.table.end());
        skip.insert(*c.para.start(), *c.para.end());
    }
    let mut out = Vec::with_capacity(merged.len());
    let mut in_code = false;
    let mut i = 0;
    while i < merged.len() {
        if let Some(end) = skip.get(&i) {
            i = end + 1;
            continue;
        }
        if let Some(h) = before_table.remove(&i) {
            out.push(Event::Html(CowStr::from(h)));
        }
        if after_table.contains(&i) {
            out.push(merged[i].clone());
            out.push(Event::Html(CowStr::from("</div>\n")));
            i += 1;
            continue;
        }
        match &merged[i] {
            Event::Start(Tag::CodeBlock(_)) => in_code = true,
            Event::End(TagEnd::CodeBlock) => in_code = false,
            Event::Start(Tag::Image { .. }) => {
                let end = (i..merged.len()).find(|&k| matches!(merged[k], Event::End(TagEnd::Image))).unwrap_or(merged.len() - 1);
                if let Some((id, rest)) = label_after(&merged, end + 1) {
                    let mut img = String::new();
                    html::push_html(&mut img, merged[i..=end].iter().cloned());
                    let mut cap = String::new();
                    html::push_html(&mut cap, merged[i + 1..end].iter().cloned());
                    let caption = match refs.get(&id) {
                        Some(t) if cap.is_empty() => t.text(),
                        Some(t) => format!("{}: {cap}", t.text()),
                        None => cap,
                    };
                    out.push(Event::Html(CowStr::from(format!(
                        "<span class=\"figure\" id=\"{}\">{img}<span class=\"caption\">{caption}</span></span>",
                        esc(&id)
                    ))));
                    if !rest.is_empty() {
                        out.push(Event::Text(CowStr::from(rest)));
                    }
                    i = end + 2;
                    continue;
                }
            }
            Event::DisplayMath(m) => {
                if let Some((id, rest)) = label_after(&merged, i + 1) {
                    let number = refs.get(&id).map(|t| t.short()).unwrap_or_default();
                    out.push(Event::Html(CowStr::from(format!(
                        "<span class=\"equation\" id=\"{}\"><span class=\"math math-display\">{}</span><span class=\"eq-number\">{number}</span></span>",
                        esc(&id),
                        esc(m)
                    ))));
                    if !rest.is_empty() {
                        out.push(Event::Text(CowStr::from(rest)));
                    }
                    i += 2;
                    continue;
                }
            }
            Event::Text(t) if !in_code => {
                if let Some(pieces) = xref::split_refs(t, refs) {
                    for p in pieces {
                        out.push(match &p {
                            xref::Piece::Text(t) => Event::Text(CowStr::from(t.clone())),
                            xref::Piece::Ref { id, target: Some(_), .. } => {
                                Event::Html(CowStr::from(format!("<a class=\"xref\" href=\"#{}\">{}</a>", esc(id), esc(&p.shown()))))
                            }
                            xref::Piece::Ref { id, .. } => Event::Html(CowStr::from(format!(
                                "<span class=\"md-missing\" title=\"no figure, table or equation has the label {}\">{}</span>",
                                esc(id),
                                esc(&p.shown())
                            ))),
                        });
                    }
                    i += 1;
                    continue;
                }
            }
            _ => {}
        }
        out.push(merged[i].clone());
        i += 1;
    }
    out
}

/// A notebook's figure and equation numbers as the app gets them from `cross_refs`: the
/// labels (id → kind and number), the captions of code cells (by cell index), and problems.
fn refs_json(refs: &numera_doc::xref::Refs) -> Json {
    let targets: serde_json::Map<String, Json> =
        refs.targets.iter().map(|(id, t)| (id.clone(), json!({ "kind": t.kind.name(), "number": t.number }))).collect();
    let code: Vec<Json> = refs
        .code
        .iter()
        .map(|c| {
            let caption = render_markdown_refs(&c.caption, Some(refs));
            let caption = caption.trim().trim_start_matches("<p>").trim_end_matches("</p>").to_string();
            let target = numera_doc::xref::Target { kind: c.kind, number: c.number };
            json!({ "cell": c.part, "kind": c.kind.name(), "number": c.number, "id": c.id, "label": target.text(), "tag": target.short(), "caption": caption })
        })
        .collect();
    let tables: Vec<Json> = refs.tables.iter().map(|t| json!({ "cell": t.part, "number": t.number, "id": t.id })).collect();
    json!({ "targets": targets, "code": code, "tables": tables, "problems": refs.problems })
}

/// The labels the app sends back with `render_markdown` (`targets` of [`refs_json`]).
fn refs_from_json(v: &Json) -> numera_doc::xref::Refs {
    use numera_doc::xref::{Kind, Refs, Target};
    let mut r = Refs::default();
    for (id, t) in v.as_object().into_iter().flatten() {
        let kind = match t["kind"].as_str() {
            Some("equation") => Kind::Equation,
            Some("table") => Kind::Table,
            _ => Kind::Figure,
        };
        if let Some(n) = t["number"].as_u64() {
            r.targets.insert(id.clone(), Target { kind, number: n as usize });
        }
    }
    r
}

/// The figure and equation labels of a notebook given as cells (`kind`, `source`).
fn scan_cells(cells: &[Json]) -> numera_doc::xref::Refs {
    use numera_doc::xref::Part;
    let mut sources: Vec<(bool, &str)> =
        cells.iter().map(|c| (c.get("kind").and_then(Json::as_str) == Some("markdown"), c.get("source").and_then(Json::as_str).unwrap_or(""))).collect();
    if let Some((true, first)) = sources.first_mut() {
        *first = numera_doc::front::split(first).1;
    }
    let parts: Vec<Part> = sources.iter().map(|&(md, s)| if md { Part::Markdown(s) } else { Part::Code(s) }).collect();
    numera_doc::xref::Refs::scan(&parts)
}

/// [`render_markdown`] with `{{name}}` replaced by the typeset value of `name` in the
/// workspace. A name that cannot be shown becomes a hint (`<span class="md-missing">`, with the
/// reason as its title) and is listed in the second result.
pub fn render_markdown_values(md: &str, it: &Interpreter) -> (String, Vec<values::Problem>) {
    render_markdown_with(md, None, |name| values::lookup(it, name))
}

/// [`render_markdown_values`] with any way of finding the LaTeX of a name.
fn render_markdown_with(
    md: &str,
    refs: Option<&numera_doc::xref::Refs>,
    latex_of: impl FnMut(&str) -> Result<String, String>,
) -> (String, Vec<values::Problem>) {
    let (text, problems) = values::substitute_with(md, values::Mode::App, latex_of);
    let html = render_markdown_refs(&text, refs);
    if !html.contains(values::HINT_OPEN) {
        return (html, problems);
    }
    let mut out = String::with_capacity(html.len());
    let mut rest = html.as_str();
    while let Some(a) = rest.find(values::HINT_OPEN) {
        out.push_str(&rest[..a]);
        let after = &rest[a + values::HINT_OPEN.len_utf8()..];
        let Some(b) = after.find(values::HINT_CLOSE) else { break };
        let name = &after[..b]; // a plain identifier (checked when substituting)
        let why = problems.iter().find(|p| p.name == name).map(|p| p.message.as_str()).unwrap_or("not defined");
        out.push_str(&format!("<span class=\"md-missing\" title=\"{}\">{{{{{name}}}}}</span>", esc(why)));
        rest = &after[b + values::HINT_CLOSE.len_utf8()..];
    }
    out.push_str(rest);
    (out, problems)
}

/// The `render_markdown` command with `values: true`. `pinned` holds the LaTeX a text cell
/// got at its place in the notebook (name → LaTeX, as returned in `values` before): those names
/// keep that value, the others are read from the workspace now.
fn render_text_cell(text: &str, pinned: Option<&serde_json::Map<String, Json>>, refs: Option<&numera_doc::xref::Refs>, it: &Interpreter) -> Json {
    let mut used = serde_json::Map::new();
    let mut latex_of = |name: &str| -> Result<String, String> {
        let tex = match pinned.and_then(|p| p.get(name)).and_then(Json::as_str) {
            Some(t) => t.to_string(),
            None => values::lookup(it, name)?,
        };
        used.insert(name.to_string(), json!(tex));
        Ok(tex)
    };
    let (html, problems) = render_markdown_with(text, refs, &mut latex_of);
    // the text with the values in it, as exports write it
    let (baked, _) = values::substitute_with(text, values::Mode::Export, &mut latex_of);
    let problems: Vec<Json> = problems.iter().map(|p| json!({ "name": p.name, "message": p.message })).collect();
    json!({ "html": html, "text": baked, "problems": problems, "values": used })
}

/// KaTeX (ui/vendor/katex, the copy the app uses) as a `<style>` with its fonts as data URLs
/// and a `<script>`, for exported web pages.
#[cfg(katex_vendored)]
fn katex_inline() -> String {
    macro_rules! fonts {
        ($($name:literal),*) => { [$(($name, include_bytes!(concat!("../../../ui/vendor/katex/fonts/", $name, ".woff2")) as &[u8])),*] };
    }
    const FONTS: [(&str, &[u8]); 20] = fonts!(
        "KaTeX_AMS-Regular", "KaTeX_Caligraphic-Bold", "KaTeX_Caligraphic-Regular", "KaTeX_Fraktur-Bold", "KaTeX_Fraktur-Regular",
        "KaTeX_Main-Bold", "KaTeX_Main-BoldItalic", "KaTeX_Main-Italic", "KaTeX_Main-Regular", "KaTeX_Math-BoldItalic",
        "KaTeX_Math-Italic", "KaTeX_SansSerif-Bold", "KaTeX_SansSerif-Italic", "KaTeX_SansSerif-Regular", "KaTeX_Script-Regular",
        "KaTeX_Size1-Regular", "KaTeX_Size2-Regular", "KaTeX_Size3-Regular", "KaTeX_Size4-Regular", "KaTeX_Typewriter-Regular"
    );
    let mut css = include_str!("../../../ui/vendor/katex/katex.min.css").to_string();
    for (name, bytes) in FONTS {
        // the woff2 file, inline; the woff and ttf fallbacks are left out (every current browser reads woff2)
        let all = format!("url(fonts/{name}.woff2) format(\"woff2\"),url(fonts/{name}.woff) format(\"woff\"),url(fonts/{name}.ttf) format(\"truetype\")");
        css = css.replace(&all, &format!("url(data:font/woff2;base64,{}) format(\"woff2\")", figures::base64(bytes)));
    }
    let js = include_str!("../../../ui/vendor/katex/katex.min.js").replace("</script", "<\\/script");
    format!("<style>{css}</style>\n<script>{js}</script>\n")
}

/// A build without `npm run vendor` (a fresh clone): KaTeX from a CDN, at the version the app
/// is made with. Release builds run `npm run vendor` and embed it instead.
#[cfg(not(katex_vendored))]
fn katex_inline() -> String {
    "<link rel=\"stylesheet\" href=\"https://cdn.jsdelivr.net/npm/katex@0.16.47/dist/katex.min.css\">\n<script defer src=\"https://cdn.jsdelivr.net/npm/katex@0.16.47/dist/katex.min.js\"></script>\n".into()
}

/// The absolute form of a model document path; a block of a single-file library keeps its `#block`.
fn document_path(path: &str) -> String {
    match path.rsplit_once('#') {
        Some((file, block)) if lib::is_block_path(path) => format!("{}#{block}", absolute(file)),
        _ => absolute(path),
    }
}

fn absolute(path: &str) -> String {
    std::fs::canonicalize(path).map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|_| path.to_string())
}

/// Like MATLAB's current folder: relative paths in a notebook resolve from its own folder.
fn enter_folder_of(path: &str) {
    if let Some(dir) = std::path::Path::new(path).parent().filter(|d| !d.as_os_str().is_empty()) {
        let _ = std::env::set_current_dir(dir);
    }
}

/// List a folder and make it the current folder (relative paths in code resolve from it).
/// `path` may be relative to the current folder; omitted = the current folder.
fn list_dir(path: Option<&str>, show_hidden: bool) -> Result<Json, String> {
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    let target = match path {
        Some(p) if !p.is_empty() => {
            let p = std::path::Path::new(p);
            if p.is_absolute() { p.to_path_buf() } else { cwd.join(p) }
        }
        _ => cwd,
    };
    let dir = std::fs::canonicalize(&target).map_err(|e| format!("cannot open folder {}: {e}", target.display()))?;
    let read = std::fs::read_dir(&dir).map_err(|e| format!("cannot read folder {}: {e}", dir.display()))?;
    let mut entries: Vec<(bool, String, u64)> = Vec::new();
    for e in read.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if !show_hidden && name.starts_with('.') {
            continue;
        }
        // follow symlinks so a linked folder is shown as a folder
        let meta = std::fs::metadata(e.path()).or_else(|_| e.metadata());
        let Ok(meta) = meta else { continue };
        entries.push((meta.is_dir(), name, meta.len()));
    }
    entries.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.to_lowercase().cmp(&b.1.to_lowercase())));
    let truncated = entries.len() > 2000;
    entries.truncate(2000);
    std::env::set_current_dir(&dir).map_err(|e| format!("cannot enter folder {}: {e}", dir.display()))?;
    Ok(json!({
        "path": dir.to_string_lossy(),
        "parent": dir.parent().map(|p| p.to_string_lossy().into_owned()),
        "truncated": truncated,
        "entries": entries.iter().map(|(is_dir, name, size)| json!({
            "name": name,
            "kind": if *is_dir { "dir" } else { "file" },
            "size": if *is_dir { Json::Null } else { json!(size) },
        })).collect::<Vec<_>>(),
    }))
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn cells_from_json(v: &Json) -> Result<Vec<Cell>, String> {
    let arr = v.as_array().ok_or("`cells` must be an array")?;
    arr.iter()
        .map(|c| {
            let src = c.get("source").and_then(Json::as_str).unwrap_or("").to_string();
            match c.get("kind").and_then(Json::as_str) {
                Some("code") => Ok(Cell::Code(src)),
                Some("markdown") => Ok(Cell::Markdown(src)),
                k => Err(format!("unknown cell kind {k:?}")),
            }
        })
        .collect()
}

fn cells_to_json(cells: &[Cell]) -> Json {
    Json::Array(
        cells
            .iter()
            .map(|c| match c {
                Cell::Code(s) => json!({ "kind": "code", "source": s }),
                Cell::Markdown(s) => json!({ "kind": "markdown", "source": s }),
            })
            .collect(),
    )
}

/// A notebook exported as `pdf`, `odt` or `html`, from the app's cells.
/// C source and header files (`.c`, `.h`), such as the code generator writes: the editor
/// opens and saves them as plain text.
pub fn is_c_path(path: &str) -> bool {
    let ext = Path::new(path).extension().and_then(|e| e.to_str()).unwrap_or("");
    ext.eq_ignore_ascii_case("c") || ext.eq_ignore_ascii_case("h")
}

pub fn export_document(title: &str, cells: &[Json], format: &str, include_code: bool) -> Result<Vec<u8>, String> {
    export_document_with(title, cells, format, numera_doc::ExportOptions { include_code, ..Default::default() })
}

/// [`export_document`] with all export options (the template too). A bibliography named in
/// the front matter is read relative to the current folder, which is the notebook's.
pub fn export_document_with(title: &str, cells: &[Json], format: &str, opts: numera_doc::ExportOptions) -> Result<Vec<u8>, String> {
    let include_code = opts.include_code;
    let latex = numera_doc::latex::LatexOptions { citations: opts.citations };
    let text = |c: &Json, k: &str| c.get(k).and_then(Json::as_str).unwrap_or("").to_string();
    let cells: Vec<numera_doc::ExportCell> = cells
        .iter()
        .map(|c| numera_doc::ExportCell {
            markdown: c.get("kind").and_then(Json::as_str) == Some("markdown"),
            source: text(c, "source"),
            output: text(c, "output"),
            error: c.get("error").and_then(Json::as_str).map(str::to_string),
            figures: c.get("figures").and_then(Json::as_array).into_iter().flatten().filter_map(|f| f.as_str().map(str::to_string)).collect(),
        })
        .collect();
    let mut doc = numera_doc::Document::from_cells(title, &cells).with_options(opts);
    if matches!(format, "pdf" | "odt" | "zip" | "tex") {
        doc.load_bibliography(&[])?;
    }
    match format {
        "pdf" => numera_doc::pdf::to_pdf(&doc),
        "odt" => numera_doc::odt::to_odt(&doc),
        // LaTeX: the .tex file and its figures in a zip
        "zip" => numera_doc::latex::to_latex_zip_with(&doc, &numera_doc::latex::file_stem(title), latex),
        "html" | "htm" => {
            let mut raw: Vec<Json> = cells
                .iter()
                .map(|c| {
                    json!({ "kind": if c.markdown { "markdown" } else { "code" }, "source": c.source, "output": c.output, "error": c.error, "figures": c.figures })
                })
                .collect();
            if !include_code {
                raw.iter_mut().filter(|c| c["kind"] == "code").for_each(|c| c["source"] = json!(""));
            }
            Ok(export_html_with(title, &raw)?.into_bytes())
        }
        "tex" => Err("a .tex export is several files: export as .zip, or with `numera notebook export -o paper.tex`".into()),
        other => Err(format!("cannot export as `{other}`: choose .pdf, .odt, .html or .zip (LaTeX)")),
    }
}

/// The keys a notebook cites (abstract and text cells), in order: an author-year style needs
/// them all before the first citation is written (for 2020a, 2020b).
fn cited_keys(meta: &numera_doc::Meta, cells: &[Json], bib: &numera_doc::Bibliography) -> Vec<String> {
    let texts = meta.abstract_text.iter().map(String::as_str).chain(
        cells.iter().filter(|c| c.get("kind").and_then(Json::as_str) == Some("markdown")).filter_map(|c| c.get("source").and_then(Json::as_str)),
    );
    let mut keys = Vec::new();
    for t in texts {
        for part in numera_doc::bib::split_citations(t, &|k| bib.has(k)) {
            if let numera_doc::bib::Part::Cite(cites) = part {
                keys.extend(cites.into_iter().map(|c| c.key));
            }
        }
    }
    keys
}

/// A standalone HTML document of a notebook, including outputs and figures.
pub fn export_html(title: &str, cells: &[Json]) -> String {
    export_html_with(title, cells).unwrap_or_else(|e| format!("<!DOCTYPE html>\n<p>{}</p>", esc(&e)))
}

/// [`export_html`], failing when the bibliography the front matter names cannot be read.
/// Front matter becomes the title block; citations become numbered links to a reference list.
pub fn export_html_with(title: &str, cells: &[Json]) -> Result<String, String> {
    let mut body = String::new();
    let mut numbering = numera_doc::bib::Numbering::default();
    let mut bib = None;
    let refs = scan_cells(cells);
    // the language of the page: the front matter's `lang:`, else English
    let mut lang = "en".to_string();
    for (k, c) in cells.iter().enumerate() {
        let mut src = c.get("source").and_then(Json::as_str).unwrap_or("");
        match c.get("kind").and_then(Json::as_str) {
            Some("markdown") => {
                if k == 0 {
                    if let (Some(meta), rest) = numera_doc::front::split(src) {
                        lang = meta.lang.clone().unwrap_or(lang);
                        bib = numera_doc::load_bibliography(&meta, &[])?;
                        if let Some(b) = &bib {
                            numbering = numera_doc::bib::Numbering::new(b, &cited_keys(&meta, cells, b));
                        }
                        body.push_str(&numera_doc::html::title_block(&meta, bib.as_ref(), &mut numbering));
                        src = rest;
                    }
                }
                let mut html = render_markdown_refs(src, Some(&refs.for_part(k)));
                if let Some(b) = &bib {
                    html = numera_doc::html::cite(&html, b, &mut numbering);
                }
                body.push_str(&format!("<section class=\"md\">{html}</section>\n"));
            }
            Some("code") => {
                let code = numera_doc::xref::strip_options(src);
                if !code.trim().is_empty() {
                    body.push_str(&format!("<pre class=\"code\"><code>{}</code></pre>\n", esc(&code)));
                }
                let mut caption = refs.code_of(k).into_iter().next();
                if let Some(o) = c.get("output").and_then(Json::as_str).filter(|o| !o.trim().is_empty()) {
                    // a `tbl:` caption goes above the text output
                    match caption.take_if(|c| c.kind == numera_doc::xref::Kind::Table) {
                        Some(c) => {
                            let id = c.id.as_ref().map(|id| format!(" id=\"{}\"", esc(id))).unwrap_or_default();
                            let text = render_markdown_refs(&c.caption, Some(&refs));
                            let text = text.trim().trim_start_matches("<p>").trim_end_matches("</p>");
                            let sep = if text.is_empty() { "" } else { ": " };
                            body.push_str(&format!(
                                "<div class=\"table-figure\"{id}><p class=\"table-caption\"><span class=\"caption-label\">Table {}</span>{sep}{text}</p>{}</div>\n",
                                c.number,
                                numera_doc::html::output_html(o.trim_end(), "out").trim_end()
                            ));
                        }
                        // printed tables become tables
                        None => body.push_str(&numera_doc::html::output_html(o.trim_end(), "out")),
                    }
                }
                if let Some(e) = c.get("error").and_then(Json::as_str).filter(|e| !e.is_empty()) {
                    body.push_str(&format!("<pre class=\"out err\">{}</pre>\n", esc(e)));
                }
                for f in c.get("figures").and_then(Json::as_array).into_iter().flatten() {
                    // figures come from Numera's own SVG renderer (text is escaped there)
                    if let Some(svg) = f.as_str().filter(|s| s.starts_with("<svg")) {
                        // a name for screen readers: the plot's title, else its caption
                        let plain = caption.as_ref().map(|c| c.caption.replace(['$', '*', '_', '`'], "")).unwrap_or_default();
                        let svg = &numera_doc::html::named_svg(svg, &plain);
                        match caption.take() {
                            Some(c) => {
                                let target = numera_doc::xref::Target { kind: c.kind, number: c.number };
                                let id = c.id.as_ref().map(|id| format!(" id=\"{}\"", esc(id))).unwrap_or_default();
                                if c.kind == numera_doc::xref::Kind::Equation {
                                    body.push_str(&format!("<figure class=\"equation\"{id}>{svg}<span class=\"eq-number\">{}</span></figure>\n", target.short()));
                                } else {
                                    let text = render_markdown_refs(&c.caption, Some(&refs));
                                    let text = text.trim().trim_start_matches("<p>").trim_end_matches("</p>");
                                    let sep = if text.is_empty() { "" } else { ": " };
                                    body.push_str(&format!("<figure{id}>{svg}<figcaption>{}{sep}{text}</figcaption></figure>\n", target.text()));
                                }
                            }
                            None => body.push_str(&format!("<figure>{svg}</figure>\n")),
                        }
                    }
                }
            }
            _ => {}
        }
    }
    if let Some(b) = &bib {
        body.push_str(&numera_doc::html::references(b, &numbering));
    }
    Ok(format!(
        r#"<!DOCTYPE html>
<html lang="{lang}"><head><meta charset="utf-8"><title>{title}</title>
<meta name="viewport" content="width=device-width, initial-scale=1">
{katex}<style>
body {{ font: 17px/1.6 Georgia, "Times New Roman", serif; max-width: 46rem; margin: 3rem auto; padding: 0 1.25rem; color: #1f2328; }}
h1, h2, h3 {{ font-family: system-ui, sans-serif; line-height: 1.25; }}
pre {{ font: 13.5px/1.5 ui-monospace, Menlo, Consolas, monospace; padding: .75rem 1rem; border-radius: 6px; overflow-x: auto; }}
pre.code {{ background: #f6f8fa; border: 1px solid #e5e7eb; }}
pre.out {{ background: #fff; border-left: 3px solid #93c5fd; margin-top: -.5rem; }}
pre.err {{ border-left-color: #f87171; color: #b91c1c; }}
figure {{ margin: 1rem 0; text-align: center; }} figure svg {{ max-width: 100%; height: auto; }}
figcaption, .figure .caption {{ display: block; font-size: .92rem; margin-top: .3rem; }} .table-figure {{ margin: 1rem 0; }} .table-caption {{ text-align: center; font-size: .92rem; margin: 0 0 .3rem; }} .table-figure table {{ margin: 0 auto; }} .figure {{ display: block; text-align: center; margin: 1rem 0; }} .figure img {{ max-width: 100%; }}
.equation {{ display: flex; align-items: center; }} .equation > :first-child {{ flex: 1; }} .eq-number {{ margin-left: 1rem; }} a.xref {{ color: inherit; }}
table {{ border-collapse: collapse; }} td, th {{ border: 1px solid #d1d5db; padding: .3rem .6rem; }}
.out-table {{ overflow-x: auto; margin: -.5rem 0 1rem; padding-left: 1rem; border-left: 3px solid #93c5fd; font-size: .9rem; }} .out-table .num {{ text-align: right; }}
.title-block {{ text-align: center; margin-bottom: 2rem; }} .title-block .subtitle {{ font-size: 1.2rem; margin: -.5rem 0 .5rem; }}
.title-block .abstract {{ text-align: left; font-size: .92rem; margin: 1rem 2rem 0; }} .references .reference {{ padding-left: 2em; text-indent: -2em; }}
</style></head><body>
{body}
<script>
document.addEventListener("DOMContentLoaded", () => {{
  document.querySelectorAll(".math").forEach(el => {{
    try {{ katex.render(el.textContent, el, {{ displayMode: el.classList.contains("math-display"), throwOnError: false }}); }} catch (e) {{}}
  }});
}});
</script>
</body></html>
"#,
        title = esc(title),
        lang = esc(&lang),
        // the app's own KaTeX inside the page (review SE-5): no outside server, works offline
        katex = if body.contains("class=\"math") { katex_inline() } else { String::new() },
    ))
}

// ---------------------------------------------------------------- block diagrams

/// A finished simulation for the editor: data, statistics and one plot per scope (the
/// outports share one).
fn result_json(c: &numera_sim::Compiled, r: &numera_sim::SimResult) -> Json {
    let figures: Vec<String> = numera_sim::scope_figures(c, r, None, 0).iter().map(figures::screen_svg).collect();
    json!({
        "t": r.t,
        "signals": r.signals,
        "groups": r.groups,
        "events": r.events,
        "charts": charts_json(r),
        "stats": { "steps": r.stats.steps, "rejected": r.stats.rejected, "rhs_evals": r.stats.rhs_evals, "jacobians": r.stats.jacobians, "dense_rejected": r.stats.dense_rejected },
        "figures": figures,
        "figure_ids": figure_ids(c, r),
        "values": sink_values(c, r),
    })
}

/// The block each of `scope_figures`' figures shows, in the same order ("outports" for the one
/// of all outports): the dashboard's scope widgets find their scope by it.
fn figure_ids(c: &numera_sim::Compiled, r: &numera_sim::SimResult) -> Vec<String> {
    use numera_sim::BlockKind as K;
    let mut ids = Vec::new();
    let mut outs = false;
    for (id, _) in &r.groups {
        match c.model.blocks.iter().find(|b| &b.id == id).map(|b| &b.kind) {
            Some(K::Display { .. } | K::Led { .. } | K::ToWorkspace { .. } | K::ToFile { .. }) => {}
            Some(K::Outport) => outs = true,
            _ => ids.push(id.clone()),
        }
    }
    if outs {
        ids.push("outports".to_string());
    }
    ids
}

/// The last value of each recorded signal a poll asks for by name (`signals`): `[v]` for a
/// scalar, every element for a vector recorded as `name[1]`, `name[2]`, ….
fn signal_values(args: &Json, r: &numera_sim::SimResult) -> Json {
    let mut out = serde_json::Map::new();
    for name in args.get("signals").and_then(Json::as_array).into_iter().flatten().filter_map(Json::as_str) {
        let last = |n: &str| r.signals.get(n).and_then(|s| s.last().copied());
        let v: Vec<f64> = match last(name) {
            Some(v) => vec![v],
            None => (1..).map_while(|k| last(&format!("{name}[{k}]"))).collect(),
        };
        if !v.is_empty() {
            out.insert(name.to_string(), json!(v));
        }
    }
    Json::Object(out)
}

/// The latest value of every display and LED block (one number per element), by block id
/// (`sub__d` inside subsystems): the editor draws them on the blocks.
fn sink_values(c: &numera_sim::Compiled, r: &numera_sim::SimResult) -> Json {
    let mut out = serde_json::Map::new();
    for (id, names) in &r.groups {
        let shown = c.model.blocks.iter().any(|b| &b.id == id && matches!(b.kind, numera_sim::BlockKind::Display { .. } | numera_sim::BlockKind::Led { .. }));
        if shown {
            let v: Vec<f64> = names.iter().filter_map(|n| r.signals.get(n).and_then(|s| s.last().copied())).collect();
            out.insert(id.clone(), json!(v));
        }
    }
    Json::Object(out)
}

/// The active states of each chart over time: `{ id: { states, t, active } }`, `active`
/// holding indices in `states`, one entry per change.
fn charts_json(r: &numera_sim::SimResult) -> Json {
    r.charts.iter().map(|(id, tr)| (id.clone(), json!({ "states": tr.states, "t": tr.t, "active": tr.active }))).collect::<serde_json::Map<_, _>>().into()
}

/// Points per trace in the live plots of a running simulation.
const LIVE_POINTS: usize = 1500;

/// The model of a command, with its parameter expressions evaluated in the workspace.
fn model_arg(args: &Json, it: &mut Interpreter) -> Result<numera_sim::Model, String> {
    let m = raw_model(args)?;
    // relative data files are relative to the model file, when it has one
    let base = args.get("path").and_then(Json::as_str).filter(|p| !p.is_empty()).and_then(|p| Path::new(p).parent());
    numera_sim::prepare_model(m, Some(it), base)
}

/// The model of a command as written (parameters may be expressions).
fn raw_model(args: &Json) -> Result<&Json, String> {
    let m = args.get("model").ok_or("missing `model`")?;
    check_shape(m)?;
    Ok(m)
}

fn check_shape(m: &Json) -> Result<(), String> {
    if m.get("blocks").and_then(Json::as_array).is_none() || m.get("name").and_then(Json::as_str).is_none() {
        return Err("invalid model: it needs a `name` and a `blocks` list".into());
    }
    Ok(())
}

/// Commands of the graphical block editor (`.nsim` files).
fn model_command(cmd: &str, args: &Json, it: &mut Interpreter) -> Result<Json, String> {
    match cmd {
        // a Modelica model or an FMU, opened as a new (unsaved) block diagram: see `import_model`
        "open_model" if is_import_path(str_arg(args, "path")?) => import_model(args),
        "import_model" => import_model(args),
        "open_model" => {
            let path = str_arg(args, "path")?;
            // kept as written: parameters may be expressions of workspace variables
            let mut model = lib::read_document(path).map_err(|e| format!("cannot open {path}: {e}"))?;
            check_shape(&model)?;
            numera_sim::check_format_version(&model)?;
            let path = document_path(path);
            if !lib::is_block_path(&path) {
                enter_folder_of(&path);
            }
            // library blocks: refresh their copies; a missing library leaves the copy in use
            let mut warnings = if lib::uses_libraries(&model) { lib::link(&mut model, &lib::Libraries::for_model(Path::new(&path).parent())) } else { Vec::new() };
            // after linking, so that the copies checked are the libraries' blocks
            warnings.extend(numera_sim::unknown_keys(&model));
            // a block of a locked library opens read-only
            let locked = lib::is_block_path(&path) && lib::is_locked(&path);
            Ok(json!({ "path": path, "model": model, "warnings": warnings, "trust": trust::status(&path), "locked": locked }))
        }
        "save_model" => {
            let path = str_arg(args, "path")?;
            let model = raw_model(args)?;
            lib::write_document(path, model).map_err(|e| format!("cannot save {path}: {e}"))?;
            let path = document_path(path);
            if !lib::is_block_path(&path) {
                enter_folder_of(&path);
            }
            Ok(json!({ "path": path }))
        }
        "link_model" => {
            let mut model = raw_model(args)?.clone();
            let base = args.get("path").and_then(Json::as_str).filter(|p| !p.is_empty()).and_then(|p| Path::new(p).parent());
            let warnings = lib::link(&mut model, &lib::Libraries::for_model(base));
            Ok(json!({ "model": model, "warnings": warnings }))
        }
        "list_libraries" => {
            let base = args.get("path").and_then(Json::as_str).filter(|p| !p.is_empty()).and_then(|p| Path::new(p).parent());
            let mut out = lib::Libraries::for_model(base).to_json();
            out["user_folder"] = json!(lib::user_folder().map(|f| f.to_string_lossy().into_owned()));
            Ok(out)
        }
        "library_settings" => {
            let s = lib::load_settings();
            Ok(json!({
                "user_folder": s.user_folder.as_ref().map(|f| f.to_string_lossy()),
                "default_user_folder": lib::default_user_folder().map(|f| f.to_string_lossy().into_owned()),
                "folders": s.folders.iter().map(|f| f.to_string_lossy()).collect::<Vec<_>>(),
            }))
        }
        "library_settings_set" => {
            let text = |v: &Json| v.as_str().map(str::trim).filter(|s| !s.is_empty()).map(std::path::PathBuf::from);
            let s = lib::Settings {
                user_folder: args.get("user_folder").and_then(text),
                folders: args.get("folders").and_then(Json::as_array).into_iter().flatten().filter_map(text).collect(),
            };
            lib::save_settings(&s)?;
            Ok(json!({ "ok": true }))
        }
        "save_library_block" => {
            let library = str_arg(args, "library")?;
            let def = args.get("block").ok_or("missing `block`")?;
            let user = lib::user_folder().ok_or("cannot find the user library folder: set one in Settings ▸ Block libraries")?;
            let base = args.get("path").and_then(Json::as_str).filter(|p| !p.is_empty()).and_then(|p| Path::new(p).parent());
            let libs = lib::Libraries::for_model(base);
            let path = lib::save_block(library, def, &libs, &user)?;
            Ok(json!({ "path": path }))
        }
        // the physical components for the editor's palette, symbols and properties
        "physical_components" => Ok(numera_sim::physical::catalog()),
        "boards" => Ok(numera_sim::firmware::boards()
            .into_iter()
            .map(|b| {
                let pins: Vec<Json> = b.pins.into_iter().map(|(n, can, label)| json!({ "name": n, "can": can, "label": label })).collect();
                json!({ "id": b.id, "name": b.name, "chip": b.chip, "can_pins": b.can_pins, "serial_pins": b.serial_pins, "i2c_pins": b.i2c_pins, "spi_pins": b.spi_pins, "single": b.single, "pins": pins })
            })
            .collect()),
        "check_model" => {
            // runs nothing from the model (it may be a file from anywhere), unless `evaluate`
            // asks for its init code and parameter expressions (the app does for trusted files)
            let (model, guessed) = if args.get("evaluate").and_then(Json::as_bool).unwrap_or(false) {
                (model_arg(args, it)?, Vec::new())
            } else {
                let base = args.get("path").and_then(Json::as_str).filter(|p| !p.is_empty()).and_then(|p| Path::new(p).parent());
                numera_sim::prepare_model_structure(raw_model(args)?, base)?
            };
            let c = match numera_sim::Compiled::new(&model) {
                Ok(c) => c,
                // parameters taken as 1 may not fit together: report what is known
                Err(_) if !guessed.is_empty() => return Ok(json!({ "blocks": model.blocks.len(), "estimated": guessed, "buses": [], "bus_elements": [] })),
                Err(e) => return Err(e),
            };
            // what stands in the way of firmware does not stop a simulation
            let (target, target_error) = match numera_sim::firmware::check(&model) {
                Ok(t) => (t, None),
                Err(e) => (None, Some(e)),
            };
            let mut bus_elements: Vec<String> = Vec::new();
            for b in c.bus.iter().flatten() {
                numera_sim::engine::bus_paths(b, "", &mut bus_elements);
            }
            bus_elements.sort();
            bus_elements.dedup();
            Ok(json!({
                "target": target,
                "target_error": target_error,
                "blocks": c.model.blocks.len(),
                "states": c.n_states,
                "discrete_states": c.n_dstates,
                "zero_crossings": c.zcs.len(),
                // wires that carry a bus, by source: "id" or "id:port" (inside subsystems "sub__id")
                "buses": (0..c.model.blocks.len())
                    .flat_map(|i| c.outs[i].iter().enumerate().filter(|(_, &s)| c.bus[s].is_some()).map(move |(p, _)| (i, p)))
                    .map(|(i, p)| if c.outs[i].len() > 1 { format!("{}:{}", c.model.blocks[i].id, p + 1) } else { c.model.blocks[i].id.clone() })
                    .collect::<Vec<_>>(),
                // the type of each bus wire (in the order of "buses"): its bus type, if any,
                // and whether it is nonvirtual
                "bus_kinds": (0..c.model.blocks.len())
                    .flat_map(|i| c.outs[i].iter().filter_map(|&s| c.bus[s].as_ref()))
                    .map(|b| json!({ "type": b.type_name, "nonvirtual": b.nonvirtual }))
                    .collect::<Vec<_>>(),
                // every element of every bus (nested ones as "a.b"), for bus selectors
                "bus_elements": bus_elements,
                // parameters not evaluated (taken as 1): the counts above are estimates
                "estimated": guessed,
                // the unit of each output port, by block (flattened ids), for blocks that have one
                "units": numera_sim::units::of_model(&model)?,
            }))
        }
        // an FMU block's ports and parameters, for the editor (relative files: from the model's folder)
        "fmu_info" => {
            let file = args.get("file").and_then(Json::as_str).filter(|f| !f.trim().is_empty()).ok_or("no FMU file given")?;
            let base = args.get("path").and_then(Json::as_str).filter(|p| !p.is_empty()).and_then(|p| Path::new(p).parent());
            let path = match base {
                Some(b) if Path::new(file).is_relative() => b.join(file),
                _ => Path::new(file).to_path_buf(),
            };
            let f = numera_sim::fmu::get(&path)?;
            let names = |ix: &[usize]| ix.iter().map(|&i| f.desc.vars[i].name.clone()).collect::<Vec<_>>();
            let params: Vec<Json> = f
                .desc
                .vars
                .iter()
                .filter(|v| v.causality == numera_sim::fmu::desc::Causality::Parameter && v.kind != numera_sim::fmu::desc::Kind::Other)
                .map(|v| json!({ "name": v.name, "start": v.start, "description": v.description, "type": kind_name(v.kind) }))
                .collect();
            let kinds = |ix: &[usize]| ix.iter().map(|&i| kind_name(f.desc.vars[i].kind)).collect::<Vec<_>>();
            Ok(json!({
                "model_name": f.desc.model_name,
                "fmi": if f.desc.version == numera_sim::fmu::Version::V2 { "2.0" } else { "3.0" },
                "inputs": names(&f.inputs),
                "outputs": names(&f.outputs),
                "input_types": kinds(&f.inputs),
                "output_types": kinds(&f.outputs),
                "events": f.desc.n_event_indicators,
                "params": params,
                "cs": f.has(false),
                "me": f.has(true),
                "se": f.has_se(),
                // input clocks whose interval the block may set (a parameter by their name)
                "settable_clocks": f.desc.vars.iter().filter(|v| v.causality == numera_sim::fmu::desc::Causality::Input && v.clock.as_ref().is_some_and(|c| matches!(c.variability.as_str(), "fixed" | "tunable"))).map(|v| json!({ "name": v.name, "interval": v.clock.as_ref().and_then(|c| c.interval) })).collect::<Vec<_>>(),
                "step_size": f.desc.step_size,
            }))
        }
        "simulate_model" => {
            let model = model_arg(args, it)?;
            let c = numera_sim::Compiled::new(&model)?;
            let r = numera_sim::simulate(&model)?;
            let saved = numera_sim::save_logged(&model, &r, Some(it))?;
            let mut out = result_json(&c, &r);
            out["saved"] = json!(saved);
            Ok(out)
        }
        "codegen_model" => {
            let code = numera_sim::generate(&model_arg(args, it)?)?;
            if let Some(dir) = args.get("dir").and_then(Json::as_str).filter(|d| !d.is_empty()) {
                code.write_to(std::path::Path::new(dir))?;
            }
            Ok(json!({ "files": code.files.iter().map(|(n, c)| json!({ "name": n, "content": c })).collect::<Vec<_>>() }))
        }
        "linearize_model" => linearize_model(args, it),
        // the mesh picture of a pde2d block (its inputs and outputs marked) and its sizes, for its icon
        "pde2d_picture" => numera_sim::pde2d_picture(raw_model(args)?, args.get("block").ok_or("missing `block`")?, it),
        // the formats of the subsystems that run in fixed point, from a simulation
        "fixed_formats" => {
            use numera_sim::firmware::fixed::{plan_fixed, FixedOptions};
            let model = model_arg(args, it)?;
            let mut out = Vec::new();
            for b in &model.blocks {
                if let numera_sim::model::BlockKind::Subsystem { fixed_point: Some(fx), .. } = &b.kind {
                    let tuning = model.target.as_ref().is_some_and(|t| t.tuning);
                    let p = plan_fixed(&model, &b.id, &FixedOptions::of(fx, tuning)).map_err(|e| format!("{}: {e}", b.id))?;
                    let signals: Vec<Json> = p
                        .signals
                        .iter()
                        .map(|s| {
                            // a bus: each element in its own format
                            let elements: Vec<Json> =
                                s.elements.iter().map(|(n, r, f)| json!({ "name": n, "q": f.q(), "word": f.word, "frac": f.frac, "range": [r.0, r.1] })).collect();
                            json!({ "name": s.name, "q": s.format.q(), "word": s.format.word, "frac": s.format.frac, "width": s.width, "range": [s.range.0, s.range.1], "elements": elements })
                        })
                        .collect();
                    out.push(json!({ "subsystem": b.id, "word": p.word, "signals": signals }));
                }
            }
            Ok(json!({ "subsystems": out }))
        }
        _ => unreachable!(),
    }
}

/// Linearize the editor's model at its linearization points; the system goes into the
/// workspace (default name `linsys`, its operating point `linsys_op`).
/// The operating point a `linearize_model` command asks for.
fn lin_op(args: &Json, c: &numera_sim::Compiled) -> Result<numera_sim::linearize::OpPoint, String> {
    use numera_sim::linearize as lz;
    let t = args.get("t").and_then(Json::as_f64).unwrap_or(0.0);
    Ok(match args.get("op").and_then(Json::as_str).unwrap_or("initial") {
        "trim" | "steady" => {
            let op = lz::trim(c, &lz::TrimSpec { t, ..Default::default() })?;
            if op.residual.is_nan() || op.residual > 1e-6 {
                return Err(format!("no steady state found (the equations are left at {:.3e}); try the initial state or a time", op.residual));
            }
            op
        }
        "snapshot" | "time" => lz::snapshot(&c.model, t)?,
        _ => lz::initial_op(c),
    })
}

fn lin_options(args: &Json) -> numera_sim::linearize::LinOptions {
    use numera_sim::linearize as lz;
    lz::LinOptions {
        ts: args.get("ts").and_then(Json::as_f64),
        method: if args.get("method").and_then(Json::as_str) == Some("tustin") { lz::Method::Tustin } else { lz::Method::Zoh },
        reduce: args.get("reduce").and_then(Json::as_bool).unwrap_or(true),
    }
}

/// Gain and phase margins of a SISO system (null where infinite), and its poles.
fn lin_summary(sys: &numera_core::control::lti::Lti) -> (Json, Json) {
    let finite = |v: f64| if v.is_finite() { json!(v) } else { Json::Null };
    let margins = if sys.is_siso() {
        numera_core::control::analysis::margins(sys).ok().map(|m| json!({ "gm_db": finite(20.0 * m.gm.log10()), "pm": finite(m.pm), "wcg": finite(m.wcg), "wcp": finite(m.wcp) }))
    } else {
        None
    };
    let poles = if sys.is_lft() { Json::Null } else { sys.poles().map(|p| json!(p.into_iter().map(|(re, im)| [re, im]).collect::<Vec<_>>())).unwrap_or(Json::Null) };
    (json!(margins), poles)
}

/// `linearize_model` with a `sweep`: `{"params": {"Kp": "[1 2 4]", …}}` (values: expressions
/// in the workspace; one model per point of the grid, the first parameter fastest) or
/// `"charts"` (one model per combination of active chart states a simulation visits). The
/// systems go into the workspace as a cell array; one Bode diagram shows them all.
fn linearize_sweep(args: &Json, it: &mut Interpreter, sweep: &Json) -> Result<Json, String> {
    use numera_sim::linearize as lz;
    let name = args.get("name").and_then(Json::as_str).filter(|n| !n.is_empty()).unwrap_or("linsys").to_string();
    let opts = lin_options(args);
    let mut results: Vec<(String, Json, lz::Linearization)> = Vec::new();
    let kind;
    let mut names: Vec<String> = Vec::new();
    if sweep.as_str() == Some("charts") {
        kind = "charts";
        let model = model_arg(args, it)?;
        let c = numera_sim::Compiled::new(&model)?;
        for cfg in lz::chart_configs(&model)? {
            let op = lz::snapshot(&model, cfg.at)?;
            let r = lz::linearize(&c, &c.model.linearization, &op, &opts).map_err(|e| format!("in {}: {e}", cfg.active.join(", ")))?;
            let label = cfg.active.iter().map(|a| a.rsplit('/').next().unwrap_or(a).to_string()).collect::<Vec<_>>().join(" · ");
            results.push((label, json!({ "active": cfg.active, "entered": cfg.entered, "t": cfg.at }), r));
        }
    } else {
        kind = "params";
        let params = sweep.get("params").and_then(Json::as_object).filter(|p| !p.is_empty()).ok_or("a sweep needs `params` (names and values) or \"charts\"")?;
        let raw = raw_model(args)?.clone();
        // the values: after the model's init code, which may define what they use
        numera_sim::prepare_model(&raw, Some(&mut *it), None).ok();
        let mut grid_in: Vec<(String, Vec<f64>)> = Vec::new();
        for (n, v) in params {
            let vals: Vec<f64> = match v {
                Json::String(src) => {
                    let val = numera_sim::eval_expr(it, src).map_err(|e| format!("values of {n}: {e}"))?;
                    match numera_sim::value_json(&val, false).map_err(|e| format!("values of {n}: {e}"))? {
                        Json::Array(a) => a.iter().filter_map(Json::as_f64).collect(),
                        x => x.as_f64().into_iter().collect(),
                    }
                }
                Json::Array(a) => a.iter().filter_map(Json::as_f64).collect(),
                x => x.as_f64().into_iter().collect(),
            };
            if vals.is_empty() {
                return Err(format!("values of {n}: give one or more numbers, e.g. [1 2 4] or linspace(1, 4, 5)"));
            }
            names.push(n.clone());
            grid_in.push((n.clone(), vals));
        }
        let grid = lz::param_grid(&grid_in);
        if grid.len() > 100 {
            return Err(format!("the grid has {} points; at most 100 are linearized here (use linearize in code for more)", grid.len()));
        }
        let base = args.get("path").and_then(Json::as_str).filter(|p| !p.is_empty()).and_then(|p| Path::new(p).parent()).map(Path::to_path_buf);
        for point in grid {
            let label = point.iter().map(|(n, v)| format!("{n} = {v}")).collect::<Vec<_>>().join(", ");
            let at = |e: String| format!("at {label}: {e}");
            let m = numera_sim::prepare_model_setting(&raw, it, base.as_deref(), &point).map_err(at)?;
            let c = numera_sim::Compiled::new(&m).map_err(at)?;
            let op = lin_op(args, &c).map_err(at)?;
            let r = lz::linearize(&c, &c.model.linearization, &op, &opts).map_err(at)?;
            results.push((label, json!({ "values": point.iter().map(|p| p.1).collect::<Vec<_>>() }), r));
        }
    }
    let first = &results.first().ok_or("nothing to linearize")?.2;
    let systems: Vec<numera_core::value::Value> = results.iter().map(|(_, _, r)| numera_core::value::Value::Sys(std::rc::Rc::new(r.sys.clone()))).collect();
    use numera_core::containers::{cell_val, CellArray};
    it.set_var(&name, cell_val(CellArray::column(systems)));
    let labelled: Vec<(String, &numera_core::control::lti::Lti)> = results.iter().map(|(l, _, r)| (l.clone(), &r.sys)).collect();
    let figure = figures::screen_svg(&lz::bode_overlay(&labelled, &first.inputs, &first.outputs));
    let points: Vec<Json> = results
        .iter()
        .map(|(label, extra, r)| {
            let (margins, poles) = lin_summary(&r.sys);
            let mut p = json!({ "label": label, "margins": margins, "poles": poles, "states": r.states.len(), "notes": r.notes });
            for (k, v) in extra.as_object().unwrap() {
                p[k] = v.clone();
            }
            p
        })
        .collect();
    Ok(json!({
        "name": name,
        "sweep": { "kind": kind, "names": names, "points": points },
        "ts": first.sys.ts,
        "inputs": first.inputs,
        "outputs": first.outputs,
        "figure": figure,
    }))
}

fn linearize_model(args: &Json, it: &mut Interpreter) -> Result<Json, String> {
    use numera_sim::linearize as lz;
    if let Some(sweep) = args.get("sweep").filter(|s| !s.is_null()) {
        return linearize_sweep(args, it, sweep);
    }
    let model = model_arg(args, it)?;
    let c = numera_sim::Compiled::new(&model)?;
    let op = lin_op(args, &c)?;
    let opts = lin_options(args);
    let r = lz::linearize(&c, &c.model.linearization, &op, &opts)?;
    let name = args.get("name").and_then(Json::as_str).filter(|n| !n.is_empty()).unwrap_or("linsys");
    it.set_var(name, numera_core::value::Value::Sys(std::rc::Rc::new(r.sys.clone())));
    it.set_var(&format!("{name}_op"), lz::op_value(&op));
    let rows = |m: &numera_core::matrix::Matrix| (0..m.rows).map(|i| (0..m.cols).map(|j| m.get(i, j)).collect::<Vec<f64>>()).collect::<Vec<_>>();
    let (matrices, poles) = if r.sys.is_lft() {
        (Json::Null, Json::Null)
    } else {
        let (a, b, cm, d) = r.sys.ss_data().map_err(|e| e.message)?;
        let poles: Vec<[f64; 2]> = r.sys.poles().map_err(|e| e.message)?.into_iter().map(|(re, im)| [re, im]).collect();
        (json!({ "a": rows(&a), "b": rows(&b), "c": rows(&cm), "d": rows(&d) }), json!(poles))
    };
    let margins = if r.sys.is_siso() {
        numera_core::control::analysis::margins(&r.sys)
            .ok()
            .map(|m| json!({ "gm_db": 20.0 * m.gm.log10(), "pm": m.pm, "wcg": m.wcg, "wcp": m.wcp }))
    } else {
        None
    };
    let figure = figures::screen_svg(&lz::bode_figure(&r.sys, &r.inputs, &r.outputs));
    let finite = |v: f64| if v.is_finite() { json!(v) } else { Json::Null };
    Ok(json!({
        "name": name,
        "ts": r.sys.ts,
        "states": r.states,
        "inputs": r.inputs,
        "outputs": r.outputs,
        "notes": r.notes,
        "matrices": matrices,
        "poles": poles,
        "delays": r.sys.internal_delays(),
        "margins": margins.map(|m| json!({ "gm_db": finite(m["gm_db"].as_f64().unwrap_or(f64::NAN)), "pm": finite(m["pm"].as_f64().unwrap_or(f64::NAN)), "wcg": finite(m["wcg"].as_f64().unwrap_or(f64::NAN)), "wcp": finite(m["wcp"].as_f64().unwrap_or(f64::NAN)) })),
        "figure": figure,
        "op": { "t": op.t, "residual": finite(op.residual) },
    }))
}

impl Kernel {
    pub fn new() -> Self {
        // real-time runs from the language use the stored connections (help "Live data")
        live::install_factory();
        Kernel { interp: new_interp(), sim_jobs: Default::default(), next_job: 0, tuning: None, figures: Default::default(), next_figure: 1, ai: Default::default(), runs: Default::default(), live: Default::default() }
    }

    /// Export cells with `{{name}}` in their text replaced by the values in the workspace.
    fn with_values(&self, mut cells: Vec<Json>) -> Vec<Json> {
        // plots go into files light: drawn again when the kernel still has them (as zoomed)
        for c in cells.iter_mut() {
            let ids: Vec<Option<u64>> = c.get("figure_ids").and_then(Json::as_array).map(|a| a.iter().map(Json::as_u64).collect()).unwrap_or_default();
            if let Some(figs) = c.get_mut("figures").and_then(Json::as_array_mut) {
                for (i, svg) in figs.iter_mut().enumerate() {
                    let kept = ids.get(i).copied().flatten().and_then(|id| self.figures.iter().find(|f| f.0 == id));
                    let light = match kept {
                        Some((_, _, f)) => f.to_svg_export(),
                        None => figures::light_svg(svg.as_str().unwrap_or("")),
                    };
                    *svg = json!(light);
                }
            }
        }
        for c in cells.iter_mut().filter(|c| c.get("kind").and_then(Json::as_str) == Some("markdown")) {
            if let Some(src) = c.get("source").and_then(Json::as_str).filter(|s| values::has_values(s)) {
                let (text, _) = values::substitute(src, &self.interp, values::Mode::Export);
                c["source"] = json!(text);
            }
        }
        cells
    }

    /// The search path for the Settings dialog: the saved folders, the library folder,
    /// the installed packages and the whole path as the session uses it now.
    pub fn path_settings(&self) -> Json {
        use numera_core::locations;
        let path = self.interp.search_path();
        let packages: Vec<Json> = numera_core::packages::installed()
            .into_iter()
            .map(|p| json!({ "name": p.name, "version": p.version, "description": p.description, "depends": p.depends, "loaded": path.contains(&p.dir), "dir": p.dir.display().to_string() }))
            .collect();
        let shown = |v: &[std::path::PathBuf]| v.iter().map(|p| p.display().to_string()).collect::<Vec<_>>();
        json!({
            "home": locations::home().display().to_string(),
            "library": locations::lib_dir().display().to_string(),
            "packages_dir": locations::packages_dir().display().to_string(),
            "pathdef": locations::pathdef_file().display().to_string(),
            "folders": shown(&locations::saved_path()),
            "path": shown(path),
            "packages": packages,
        })
    }

    /// The flag that stops the code this kernel runs. The front ends keep a copy and set it
    /// for an `interrupt` request without waiting for the kernel's thread, which is busy
    /// running that code; the run then ends with the error "Interrupted".
    pub fn interrupt_handle(&self) -> Arc<std::sync::atomic::AtomicBool> {
        self.interp.interrupt_flag()
    }

    /// The simulations still running, readable and stoppable from another thread while this
    /// one is busy (the app stops them before it quits or installs an update).
    pub fn runs(&self) -> Runs {
        self.runs.clone()
    }

    /// The output of the running `eval` as it is printed, for [`eval_progress`].
    pub fn live_output(&self) -> LiveHandle {
        self.live.clone()
    }

    pub fn variables(&self) -> Json {
        Json::Array(
            self.interp
                .variables()
                .iter()
                .map(|(n, v)| {
                    let (r, c) = v.size();
                    json!({ "name": n, "size": format!("{r}×{c}"), "type": v.type_name(), "preview": preview(v) })
                })
                .collect(),
        )
    }

    /// Run one command. `cmd` names the operation; `args` is a JSON object.
    pub fn handle(&mut self, cmd: &str, args: &Json) -> Result<Json, String> {
        match cmd {
            // normally answered by the front end on its own thread (see `interrupt_handle`)
            "interrupt" => {
                self.interp.interrupt_flag().store(true, Ordering::Relaxed);
                Ok(json!({}))
            }
            // normally answered by the front end on its own thread (see `live_output`)
            "eval_progress" => Ok(eval_progress(&self.live)),
            "eval" => {
                let code = str_arg(args, "code")?;
                self.interp.interactive = args.get("console").and_then(Json::as_bool).unwrap_or(false);
                // printed text is readable with eval_progress while the code runs
                {
                    let mut l = self.live.lock().unwrap_or_else(|e| e.into_inner());
                    // request numbers go on rising, so a late answer never fits a new request
                    *l = LiveOutput { running: true, click_seq: l.click_seq, ..Default::default() };
                }
                let live = self.live.clone();
                self.interp.set_output_sink(move |s| live.lock().unwrap_or_else(|e| e.into_inner()).text.push_str(s));
                // a front end that shows figures while the code runs answers ginput and gtext
                if args.get("clicks").and_then(Json::as_bool).unwrap_or(false) {
                    let (live, stop) = (self.live.clone(), self.interp.interrupt_flag());
                    self.interp.set_click_source(move |ask| wait_for_clicks(&live, &stop, ask));
                    // and drawnow shows the figure as the code goes on
                    let live = self.live.clone();
                    self.interp.set_figure_sink(move |f| live.lock().unwrap_or_else(|e| e.into_inner()).figure = Some(f.clone()));
                }
                let (rest, err) = self.interp.run(code);
                self.interp.clear_output_sink();
                self.interp.clear_click_source();
                self.interp.clear_figure_sink();
                let output = {
                    let mut l = self.live.lock().unwrap_or_else(|e| e.into_inner());
                    l.running = false;
                    l.sent = 0;
                    l.click = None;
                    l.figure = None;
                    std::mem::take(&mut l.text) + &rest
                };
                let figs = self.interp.take_figures();
                let figures: Vec<String> = figs.iter().map(figures::screen_svg).collect();
                // typeset formulas stay in the text; plots may open in their own window
                let info: Vec<Json> = figs
                    .iter()
                    .map(|f| json!({ "plot": f.math.is_none(), "number": f.number, "title": f.title.as_deref().map(numera_core::tex::plain_text).unwrap_or_default(), "name": f.name.as_deref().unwrap_or("") }))
                    .collect();
                let mut ids = Vec::new();
                for f in figs {
                    let id = self.next_figure;
                    self.next_figure += 1;
                    ids.push(id);
                    self.figures.push_back((id, f.view_state(), f));
                    if self.figures.len() > KEEP_FIGURES {
                        self.figures.pop_front();
                    }
                }
                Ok(json!({
                    "output": output,
                    // interrupted: the stop was asked for during this run, also when a builtin (the simulator,
                    // simfit) passed the stop on as an error of its own
                    "error": err.map(|e| json!({ "message": e.to_string(), "line": e.line, "interrupted": numera_core::interrupt::is_interrupt(&e) || self.interp.interrupted() })),
                    "figures": figures,
                    "figure_ids": ids,
                    "figure_info": info,
                    "variables": self.variables(),
                }))
            }
            "figure_svg" => {
                // a figure as currently zoomed, for its own window
                let id = args.get("id").and_then(Json::as_u64).ok_or("missing the figure id")?;
                let (_, _, cur) = self.figures.iter().find(|f| f.0 == id).ok_or("this figure is no longer available; run the code again")?;
                // a plot window asks in its own theme, so it need not wait for the main window
                let theme = args.get("theme").and_then(Json::as_str).and_then(numera_core::plot::Theme::parse);
                Ok(json!({ "svg": figures::screen_svg_in(cur, theme) }))
            }
            "set_theme" => {
                // the app's light or dark theme: plots on screen follow it, files stay light
                let theme = str_arg(args, "theme")?;
                numera_core::plot::set_display_theme(numera_core::plot::Theme::parse(theme).ok_or(format!("unknown theme \"{theme}\" (light or dark)"))?);
                Ok(json!({ "theme": theme }))
            }
            "figure_view" => {
                // zoom/pan: new limits for one panel (null restores the drawn ones)
                let id = args.get("id").and_then(Json::as_u64).ok_or("missing the figure id")?;
                let path = args.get("path").and_then(Json::as_str).unwrap_or("");
                let (xlim, ylim) = (limits(args, "xlim")?, limits(args, "ylim")?);
                let (_, orig, cur) = self.figures.iter_mut().find(|f| f.0 == id).ok_or("this figure is no longer interactive; run the cell again")?;
                if args.get("reset").and_then(Json::as_bool).unwrap_or(false) {
                    cur.restore_view(orig);
                } else if let Some(v) = args.get("view").filter(|v| !v.is_null()) {
                    // 3-D: [azimuth, elevation] in degrees
                    let a = v.as_array().filter(|a| a.len() == 2).and_then(|a| Some((a[0].as_f64()?, a[1].as_f64()?))).ok_or("view must be [az, el]")?;
                    if !cur.set_rotation(path, a.0, a.1) {
                        return Err(format!("figure {id} has no 3-D plot at \"{path}\""));
                    }
                } else if !cur.set_view(orig, path, xlim, ylim) {
                    return Err(format!("figure {id} has no zoomable axes at \"{path}\""));
                }
                Ok(json!({ "svg": figures::screen_svg(cur) }))
            }
            "figure_pick" => {
                // hover readout: the data point nearest to (x, y)
                let id = args.get("id").and_then(Json::as_u64).ok_or("missing the figure id")?;
                let path = args.get("path").and_then(Json::as_str).unwrap_or("");
                let num = |k: &str| args.get(k).and_then(Json::as_f64).ok_or(format!("missing {k}"));
                let (_, _, cur) = self.figures.iter().find(|f| f.0 == id).ok_or("this figure is no longer interactive; run the cell again")?;
                let p = cur.pick(path, num("x")?, num("y")?, num("xspan")?, num("yspan")?, 0.08);
                Ok(match p {
                    Some(p) => json!({ "x": p.x, "y": p.y, "label": p.label, "series": p.series, "color": p.color, "at_y": p.at_y, "xname": p.xname, "yname": p.yname }),
                    None => Json::Null,
                })
            }
            "figure_props" | "figure_edit" | "figure_image" | "figure_save" | "figure_data" => {
                // the plot tools: edit dialog, save, copy, export the data
                let id = args.get("id").and_then(Json::as_u64).ok_or("missing the figure id")?;
                let (_, orig, cur) = self.figures.iter_mut().find(|f| f.0 == id).ok_or("this figure is no longer available; run the code again")?;
                let scale = args.get("scale").and_then(Json::as_f64).unwrap_or(2.0).clamp(0.25, 8.0);
                if matches!(cmd, "figure_props" | "figure_edit") && !cur.frames.is_empty() {
                    // its frames are drawn, not the figure the dialog would change
                    return Err("an animation (movie) cannot be edited here: change its frames' plots and run the code again".into());
                }
                match cmd {
                    "figure_props" => Ok(figures::props(cur)),
                    "figure_edit" => {
                        // limits set in the dialog are what the zoom's reset goes back to
                        if figures::edit(cur, args)? {
                            *orig = cur.view_state();
                        }
                        Ok(json!({ "svg": figures::screen_svg(cur) }))
                    }
                    "figure_image" => {
                        let (bytes, mime) = figures::image(cur, args.get("format").and_then(Json::as_str).unwrap_or("png"), scale)?;
                        Ok(json!({ "mime": mime, "base64": figures::base64(&bytes) }))
                    }
                    "figure_save" => Ok(json!({ "path": figures::save(cur, str_arg(args, "path")?, scale)? })),
                    _ => {
                        let csv = figures::data_csv(cur)?;
                        match args.get("path").and_then(Json::as_str) {
                            Some(path) => {
                                std::fs::write(path, &csv).map_err(|e| format!("cannot write {path}: {e}"))?;
                                Ok(json!({ "path": path }))
                            }
                            None => Ok(json!({ "csv": csv })),
                        }
                    }
                }
            }
            "connections" => connections::list(),
            "connection_add" => connections::add(args),
            "connection_set" => connections::set(args),
            "connection_remove" => connections::remove(args),
            "connection_test" => connections::test(args),
            "ai_settings" => Ok(ai::get_settings(args)),
            "ai_settings_set" => ai::set_settings(args),
            "ai_request" => self.ai.start(args),
            "ai_poll" => self.ai.poll(args),
            "ai_cancel" => Ok(self.ai.cancel(args)),
            "variables" => Ok(self.variables()),
            "reset" => {
                self.interp = new_interp();
                Ok(json!({ "variables": [] }))
            }
            "functions" => {
                let names = self.interp.builtin_names();
                let mut list: Vec<Json> = names.iter().map(|n| json!({ "name": n, "help": self.interp.builtin_help(n).unwrap_or("") })).collect();
                // function files on the path (they shadow built-ins of the same name)
                for f in self.interp.user_functions() {
                    list.retain(|j| j["name"] != f.name.as_str());
                    list.push(user_function_json(&f));
                }
                Ok(Json::Array(list))
            }
            "user_functions" => Ok(Json::Array(self.interp.user_functions().iter().map(user_function_json).collect())),
            "path_settings" => Ok(self.path_settings()),
            "path_settings_set" => {
                let folders: Vec<std::path::PathBuf> = args
                    .get("folders")
                    .and_then(Json::as_array)
                    .ok_or("missing `folders`")?
                    .iter()
                    .filter_map(Json::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(std::path::PathBuf::from)
                    .collect();
                numera_core::locations::save_path(&folders).map_err(|e| format!("cannot save the search path: {e}"))?;
                self.interp.use_user_path();
                Ok(self.path_settings())
            }
            "library_folder" => {
                // made on first use, so the Files tab can open it
                let d = numera_core::locations::lib_dir();
                std::fs::create_dir_all(&d).map_err(|e| format!("cannot create {}: {e}", d.display()))?;
                Ok(json!({ "path": d.display().to_string() }))
            }
            "render_markdown" => {
                let text = str_arg(args, "text")?;
                // `refs`: the labels from `cross_refs`, to number figures and equations
                let mut refs = args.get("refs").filter(|r| r.is_object()).map(refs_from_json);
                // `tables`: the numbers of this cell's captioned tables, in order (`cross_refs`)
                if let Some(t) = args.get("tables").and_then(Json::as_array) {
                    let r = refs.get_or_insert_with(Default::default);
                    r.tables = t
                        .iter()
                        .filter_map(Json::as_u64)
                        .map(|n| numera_doc::xref::TableCaption { part: 0, number: n as usize, id: None })
                        .collect();
                }
                if !args.get("values").and_then(Json::as_bool).unwrap_or(false) {
                    return Ok(json!({ "html": render_markdown_refs(text, refs.as_ref()) }));
                }
                Ok(render_text_cell(text, args.get("pinned").and_then(Json::as_object), refs.as_ref(), &self.interp))
            }
            "cross_refs" => {
                let cells = args.get("cells").and_then(Json::as_array).ok_or("`cells` must be an array")?;
                Ok(refs_json(&scan_cells(cells)))
            }
            // files from elsewhere run nothing until trusted (trust.rs)
            "file_trust" => Ok(trust::status(str_arg(args, "path")?)),
            "trust_file" => trust::trust(str_arg(args, "path")?),
            // copies of unsaved work (recovery.rs)
            "recovery_save" => recovery::save(args),
            "recovery_list" => Ok(recovery::list()),
            "recovery_drop" => recovery::drop(args),
            "list_dir" => list_dir(args.get("path").and_then(Json::as_str), args.get("show_hidden").and_then(Json::as_bool).unwrap_or(false)),
            "open_notebook" => {
                let path = str_arg(args, "path")?;
                let text = std::fs::read_to_string(path).map_err(|e| format!("cannot open {path}: {e}"))?;
                let path = absolute(path);
                enter_folder_of(&path);
                let trust = trust::status(&path);
                if is_c_path(&path) {
                    // C source (e.g. from Generate C): the whole text in one cell, kept as it is
                    return Ok(json!({ "path": path, "cells": [{ "kind": "code", "source": text }], "format": "c", "trust": trust }));
                }
                let script = is_script_path(&path);
                let cells = if script { parse_script(&text) } else { parse_cells(&text) };
                Ok(json!({ "path": path, "cells": cells_to_json(&cells), "format": if script { "script" } else { "notebook" }, "trust": trust }))
            }
            "save_notebook" => {
                let path = str_arg(args, "path")?;
                let cells = cells_from_json(args.get("cells").unwrap_or(&Json::Null))?;
                let text = if is_c_path(path) {
                    cells.iter().map(|c| match c { Cell::Code(s) | Cell::Markdown(s) => s.as_str() }).collect::<Vec<_>>().join("\n")
                } else if is_script_path(path) {
                    serialize_script(&cells)
                } else {
                    serialize_cells(&cells)
                };
                std::fs::write(path, text).map_err(|e| format!("cannot save {path}: {e}"))?;
                let path = absolute(path);
                enter_folder_of(&path);
                Ok(json!({ "path": path }))
            }
            "export_html" => {
                let path = str_arg(args, "path")?;
                let title = args.get("title").and_then(Json::as_str).unwrap_or("Numera notebook");
                let cells = self.with_values(args.get("cells").and_then(Json::as_array).cloned().unwrap_or_default());
                std::fs::write(path, export_html_with(title, &cells)?).map_err(|e| format!("cannot write {path}: {e}"))?;
                Ok(json!({ "path": path }))
            }
            "export_document" => {
                let path = str_arg(args, "path")?;
                let title = args.get("title").and_then(Json::as_str).unwrap_or("Numera notebook");
                let cells = self.with_values(args.get("cells").and_then(Json::as_array).cloned().unwrap_or_default());
                let include_code = args.get("include_code").and_then(Json::as_bool).unwrap_or(true);
                // "auto" (or none) keeps the notebook's own choice from its front matter
                let template = match args.get("template").and_then(Json::as_str).filter(|t| !t.is_empty() && *t != "auto") {
                    Some(t) => Some(numera_doc::Template::parse(t).ok_or_else(|| format!("unknown template `{t}`: use article, report or two-column"))?),
                    None => None,
                };
                // LaTeX citations: "bibtex" (the default), "biblatex" or "text"
                let citations = match args.get("citations").and_then(Json::as_str).filter(|c| !c.is_empty()) {
                    Some(c) => numera_doc::latex::Citations::parse(c).ok_or_else(|| format!("unknown citations `{c}`: use bibtex, biblatex or text"))?,
                    None => Default::default(),
                };
                let ext = Path::new(path).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
                let format = args.get("format").and_then(Json::as_str).map(str::to_ascii_lowercase).unwrap_or(ext);
                let bytes = export_document_with(title, &cells, &format, numera_doc::ExportOptions { include_code, template, citations })?;
                std::fs::write(path, bytes).map_err(|e| format!("cannot write {path}: {e}"))?;
                Ok(json!({ "path": path, "format": format }))
            }
            "open_model" | "save_model" | "check_model" | "simulate_model" | "codegen_model" | "fixed_formats" | "boards" | "physical_components" | "linearize_model" | "link_model" | "list_libraries" | "library_settings"
            | "library_settings_set" | "save_library_block" | "fmu_info" | "import_model" | "pde2d_picture" => {
                model_command(cmd, args, &mut self.interp)
            }
            // live scopes: start a simulation in the background, then poll it
            "simulate_model_start" => {
                let model = model_arg(args, &mut self.interp)?;
                numera_sim::Compiled::new(&model)?; // report model errors right away
                let realtime = realtime_arg(args)?;
                let fixed_step = || -> Result<(), String> {
                    match model.solver.is_fixed_step() {
                        true => Ok(()),
                        false => Err("real-time runs need a fixed-step solver (euler, rk4 or ros2): change the solver in the model's properties".into()),
                    }
                };
                if realtime.is_some() {
                    fixed_step()?;
                }
                // record a real-time run to a file, or replay a recording (as fast as possible)
                let record_path = args.get("record").and_then(Json::as_str).filter(|p| !p.is_empty());
                let replay_path = args.get("replay").and_then(Json::as_str).filter(|p| !p.is_empty());
                if record_path.is_some() && realtime.is_none() {
                    return Err("only real-time runs are recorded".into());
                }
                if replay_path.is_some() && realtime.is_some() {
                    return Err("a replay runs as fast as possible: leave out `realtime`".into());
                }
                let recorder = record_path.map(numera_sim::record::Recorder::to_file).transpose()?;
                let (replay, replay_end) = match replay_path {
                    Some(p) => {
                        fixed_step()?;
                        let info = numera_sim::record::info(p)?;
                        let end = info["duration"].as_f64().unwrap_or(0.0);
                        (Some(numera_sim::record::Recording::open(p)?), Some(end))
                    }
                    None => (None, None),
                };
                self.next_job += 1;
                let id = self.next_job;
                // live data: only in a real-time run, and only as the grant and trust allow
                let grant = live::Grant::from_args(args);
                let trusted = args.get("path").and_then(Json::as_str).filter(|p| !p.is_empty()).is_none_or(|p| trust::status(p)["trusted"] == true);
                let control_ids = numera_sim::live::plan(&model)?.into_iter().filter(|p| numera_sim::live::is_control(&p.kind)).map(|p| p.block).collect();
                let job = Arc::new(SimJob {
                    model,
                    state: Mutex::default(),
                    stop: AtomicBool::new(false),
                    realtime,
                    update: Mutex::default(),
                    controls: live::Controls::default(),
                    control_ids,
                    live_status: live::Status::default(),
                    replay_end,
                    compare: replay_path.filter(|_| args.get("compare").and_then(Json::as_bool).unwrap_or(false)).map(String::from),
                });
                let io = job.realtime.is_some().then(|| live::KernelLive::new(grant, trusted, job.controls.clone(), job.live_status.clone()).with_wires(live::Wires::from_args(args)));
                self.sim_jobs.insert(id, job.clone());
                let runs = self.runs.clone();
                runs.started(id, job.clone());
                std::thread::Builder::new()
                    .name("numera-sim".into())
                    .spawn(move || {
                        // declared first, so dropped last: the run counts as ended only once its
                        // connections have sent their safe values and closed (they close when
                        // `io` is dropped) and the recording is written
                        let _ended = runs.guard(id);
                        let (mut io, mut recorder) = (io, recorder);
                        if let Some(rec) = replay {
                            let mut last: Option<std::time::Instant> = None;
                            let mut control = |r: &numera_sim::SimResult, _: &numera_sim::RtStats| {
                                if last.is_none_or(|l| l.elapsed() >= std::time::Duration::from_millis(100)) {
                                    last = Some(std::time::Instant::now());
                                    if let Ok(mut st) = job.state.lock() {
                                        st.snapshot = Some(r.clone());
                                    }
                                }
                                match job.stop.load(Ordering::Relaxed) {
                                    true => numera_sim::realtime::Control::Stop,
                                    false => numera_sim::realtime::Control::Go,
                                }
                            };
                            let keep = numera_sim::RealTime { keep: 60.0, ..Default::default() };
                            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| numera_sim::record::replay(&job.model, rec, &keep, &mut control)))
                                .unwrap_or_else(|_| Err("internal error in the simulator (please report this)".into()));
                            // the recorded model on the same recording, to compare with
                            let recorded = job.compare.as_deref().filter(|_| r.is_ok()).map(|p| {
                                let all = numera_sim::RealTime { keep: f64::INFINITY, ..Default::default() };
                                numera_sim::record::Recording::open(p).and_then(|rec| {
                                    numera_sim::record::replay_recorded(rec, &all, &mut |_, _| numera_sim::realtime::Control::Go)
                                        .unwrap_or_else(|| Err("the recording holds no model (it was made before Numera kept it), so there is nothing to compare with".into()))
                                        .map(|(r, _)| r)
                                })
                            });
                            if let Ok(mut st) = job.state.lock() {
                                st.recorded = recorded;
                                st.done = Some(r.map(|(r, s)| {
                                    st.rt = Some(s);
                                    r
                                }));
                                st.snapshot = None;
                            }
                            return;
                        }
                        if let Some(opts) = &job.realtime {
                            urgent_thread();
                            let mut last: Option<std::time::Instant> = None;
                            let mut control = |r: &numera_sim::SimResult, s: &numera_sim::RtStats| {
                                if last.is_none_or(|l| l.elapsed() >= std::time::Duration::from_millis(100)) {
                                    last = Some(std::time::Instant::now());
                                    if let Ok(mut st) = job.state.lock() {
                                        st.snapshot = Some(r.clone());
                                        st.rt = Some(s.clone());
                                    }
                                }
                                if job.stop.load(Ordering::Relaxed) {
                                    return numera_sim::realtime::Control::Stop;
                                }
                                match job.update.try_lock().ok().and_then(|mut u| u.take()) {
                                    Some(m) => numera_sim::realtime::Control::Update(Box::new(m)),
                                    None => numera_sim::realtime::Control::Go,
                                }
                            };
                            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                numera_sim::realtime::simulate_realtime_with(&job.model, opts, &mut control, io.as_mut().map(|io| io as &mut dyn numera_sim::live::LiveIo), recorder.as_mut())
                            }))
                                .unwrap_or_else(|_| Err("internal error in the simulator (please report this)".into()));
                            if let Ok(mut st) = job.state.lock() {
                                st.done = Some(r.map(|(r, s)| {
                                    st.rt = Some(s);
                                    r
                                }));
                                st.snapshot = None;
                            }
                            return;
                        }
                        let mut last = std::time::Instant::now();
                        let mut observe = |r: &numera_sim::SimResult| {
                            if last.elapsed() >= std::time::Duration::from_millis(100) {
                                last = std::time::Instant::now();
                                if let Ok(mut st) = job.state.lock() {
                                    st.snapshot = Some(r.clone());
                                }
                            }
                            !job.stop.load(Ordering::Relaxed)
                        };
                        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| numera_sim::simulate_observed(&job.model, &mut observe)))
                            .unwrap_or_else(|_| Err("internal error in the simulator (please report this)".into()));
                        if let Ok(mut st) = job.state.lock() {
                            st.done = Some(r);
                            st.snapshot = None;
                        }
                    })
                    .map_err(|e| format!("cannot start the simulation: {e}"))?;
                Ok(json!({ "job": id }))
            }
            "live_set" => {
                let id = args.get("job").and_then(Json::as_u64).ok_or("missing `job`")?;
                let job = self.sim_jobs.get(&id).cloned().ok_or("no such simulation")?;
                let block = str_arg(args, "block")?;
                let value = args.get("value").and_then(|v| v.as_f64().or_else(|| v.as_bool().map(|b| b as u8 as f64))).ok_or("`value` must be a number or true/false")?;
                if job.realtime.is_none() {
                    return Err("controls are set while a model runs in real time".into());
                }
                if !job.control_ids.iter().any(|c| c == block) {
                    return Err(format!("the model has no knob, slider, toggle or push button `{block}`"));
                }
                job.controls.lock().map_err(|e| e.to_string())?.insert(block.to_string(), value);
                Ok(json!({}))
            }
            // what a recording holds, without replaying it
            "recording_info" => numera_sim::record::info(str_arg(args, "path")?),
            "live_plan" => {
                let model = model_arg(args, &mut self.interp)?;
                live::plan(&model, args.get("path").and_then(Json::as_str), &live::Wires::from_args(args))
            }
            "simulate_model_poll" => {
                let id = args.get("job").and_then(Json::as_u64).ok_or("missing `job`")?;
                let job = self.sim_jobs.get(&id).cloned().ok_or("no such simulation")?;
                let c = numera_sim::Compiled::new(&job.model)?;
                let (snapshot, done, rt, recorded) = {
                    let mut st = job.state.lock().map_err(|e| e.to_string())?;
                    (st.snapshot.clone(), st.done.take(), st.rt.clone(), st.recorded.take())
                };
                let speed = job.realtime.as_ref().map(|o| o.speed);
                let replayed = job.replay_end.and(rt.as_ref()).map(|s| json!({ "events": s.replay_events, "updates": s.replay_updates, "note": s.note }));
                let rt = rt.zip(speed).map(|(s, speed)| {
                    let mut j = rt_json(&s, speed);
                    j["live"] = json!(job.live_status.lock().map(|l| l.clone()).unwrap_or_default());
                    j
                });
                if let Some(r) = done {
                    self.sim_jobs.remove(&id);
                    let r = r?;
                    let saved = numera_sim::save_logged(&job.model, &r, Some(&mut self.interp))?;
                    let mut out = result_json(&c, &r);
                    out["saved"] = json!(saved);
                    out["done"] = json!(true);
                    out["realtime"] = json!(rt);
                    if let Some(r) = replayed {
                        out["replay"] = r;
                    }
                    // a replay compared with the recorded run: its signals and the largest difference of each
                    if let Some(rec) = recorded {
                        out["compare"] = match rec {
                            Ok(o) => {
                                let d = numera_sim::record::difference(&r, &o);
                                json!({ "t": o.t, "signals": o.signals, "difference": r.signals.keys().zip(d).map(|(k, v)| (k.clone(), json!(v))).collect::<serde_json::Map<_, _>>() })
                            }
                            Err(e) => json!({ "error": e }),
                        };
                    }
                    return Ok(out);
                }
                // a real-time run until stopped has no end
                let t_end = match &job.realtime {
                    Some(o) => o.duration.unwrap_or(job.model.t_end),
                    None => job.replay_end.unwrap_or(job.model.t_end),
                };
                let Some(r) = snapshot else { return Ok(json!({ "done": false, "time": 0.0, "t_end": t_end, "figures": [], "realtime": rt })) };
                let time = r.t.last().copied().unwrap_or(0.0);
                // real time: the last seconds, as on an oscilloscope
                let window = args.get("window").and_then(Json::as_f64).filter(|w| *w > 0.0).unwrap_or(10.0);
                let xlim = if speed.is_some() && t_end > window { ((time - window).max(0.0), time.max(window)) } else { (0.0, t_end) };
                let figures: Vec<String> = numera_sim::scope_figures(&c, &r, Some(xlim), LIVE_POINTS).iter().map(figures::screen_svg).collect();
                Ok(json!({ "done": false, "time": time, "t_end": if t_end.is_finite() { json!(t_end) } else { Json::Null }, "points": r.t.len(), "figures": figures, "figure_ids": figure_ids(&c, &r), "values": sink_values(&c, &r), "signal_values": signal_values(args, &r), "charts": charts_json(&r), "realtime": rt }))
            }
            // a real-time run takes the parameters of the edited model between two steps
            "simulate_model_update" => {
                let id = args.get("job").and_then(Json::as_u64).ok_or("missing `job`")?;
                let job = self.sim_jobs.get(&id).cloned().ok_or("no such simulation")?;
                if job.realtime.is_none() {
                    return Err("only real-time runs take changes while running".into());
                }
                let model = model_arg(args, &mut self.interp)?;
                *job.update.lock().map_err(|e| e.to_string())? = Some(model);
                Ok(json!({}))
            }
            "simulate_model_stop" => {
                let id = args.get("job").and_then(Json::as_u64).ok_or("missing `job`")?;
                if let Some(job) = self.sim_jobs.get(&id) {
                    job.stop.store(true, Ordering::Relaxed);
                }
                Ok(json!({}))
            }
            "serial_ports" => Ok(json!(serial::ports())),
            // live tuning of the program on a board
            "tune_start" => {
                let info = TuningInfo::new(&model_arg(args, &mut self.interp)?)?;
                let port = args.get("port").and_then(Json::as_str).filter(|p| !p.is_empty()).ok_or("choose the serial port of the board")?;
                self.tuning = None; // there is one connection at a time, and it may be this port
                let session = tuning::Session::open(info.clone(), port)?;
                self.next_job += 1;
                let out = json!({
                    "job": self.next_job,
                    "parameters": info.parameters.iter().map(|p| json!({ "name": p.name(), "block": p.block, "key": p.key, "element": p.element })).collect::<Vec<_>>(),
                    "signals": info.signals.iter().map(|s| &s.name).collect::<Vec<_>>(),
                    "watched": session.state().watched,
                    "most": numera_sim::firmware::tuning::MAX_WATCHED,
                    "capture_signals": numera_sim::firmware::tuning::CAPTURE_SIGNALS,
                    "capture_values": info.capture_values,
                });
                self.tuning = Some((self.next_job, session, info));
                Ok(out)
            }
            "tune_poll" => {
                let (_, session, model) = self.tuning(args)?;
                let window = args.get("window").and_then(Json::as_f64).filter(|w| *w > 0.0).unwrap_or(10.0);
                let mut out = tuning_json(session, model);
                out["figures"] = tuning_figures(session, window).iter().map(figures::screen_svg).collect();
                out["capture_figures"] = capture_figures(session).iter().map(figures::screen_svg).collect();
                Ok(out)
            }
            // the model was edited: pass changed parameters on to the board
            "tune_sync" => {
                let id = self.tuning(args)?.0;
                let new = TuningInfo::new(&model_arg(args, &mut self.interp)?)?;
                let Some((_, session, old)) = self.tuning.as_mut().filter(|t| t.0 == id) else { return Err(NOT_CONNECTED.into()) };
                if new.version != old.version {
                    return Ok(json!({ "matches": false, "sent": 0 }));
                }
                let mut sent = 0;
                for (k, (a, b)) in old.parameters.iter().zip(&new.parameters).enumerate() {
                    let there = {
                        let s = session.state();
                        s.values[k] == Some(new.stored(b.value)) && !s.pending(k)
                    };
                    if a.value != b.value && !there {
                        session.write(k, b.value)?;
                        sent += 1;
                    }
                }
                *old = new;
                Ok(json!({ "matches": true, "sent": sent }))
            }
            // give the board all values of the model
            "tune_send" => {
                let (_, session, model) = self.tuning(args)?;
                for (k, p) in model.parameters.iter().enumerate() {
                    let there = session.state().values[k] == Some(model.stored(p.value));
                    if !there {
                        session.write(k, p.value)?;
                    }
                }
                Ok(json!({}))
            }
            "tune_watch" => {
                let list = args.get("signals").and_then(Json::as_array).ok_or("missing `signals`")?;
                let signals: Option<Vec<usize>> = list.iter().map(|s| s.as_u64().map(|s| s as usize)).collect();
                self.tuning(args)?.1.watch(&signals.ok_or("`signals` must be numbers")?)?;
                Ok(json!({}))
            }
            // a scope on the board: `signals`, `depth` samples (0: end the capture), `pre` of
            // them before the trigger, one every `every` steps; `edge` none, rising, falling or
            // either; `trigger` (a signal) and `level`
            "tune_capture" => {
                let session = &self.tuning(args)?.1;
                let depth = args.get("depth").and_then(Json::as_u64).unwrap_or(0) as usize;
                if depth == 0 {
                    session.capture(None)?;
                    return Ok(json!({}));
                }
                let list = args.get("signals").and_then(Json::as_array).ok_or("missing `signals`")?;
                let signals: Option<Vec<usize>> = list.iter().map(|s| s.as_u64().map(|s| s as usize)).collect();
                let edge = match args.get("edge").and_then(Json::as_str).unwrap_or("none") {
                    "none" => tuning::Edge::None,
                    "rising" => tuning::Edge::Rising,
                    "falling" => tuning::Edge::Falling,
                    "either" => tuning::Edge::Either,
                    other => return Err(format!("`edge` is none, rising, falling or either, not `{other}`")),
                };
                session.capture(Some(tuning::CaptureSettings {
                    signals: signals.ok_or("`signals` must be numbers")?,
                    depth,
                    pre: args.get("pre").and_then(Json::as_u64).unwrap_or(0) as usize,
                    every: args.get("every").and_then(Json::as_u64).unwrap_or(1) as u32,
                    edge,
                    trigger: args.get("trigger").and_then(Json::as_u64).unwrap_or(0) as usize,
                    level: args.get("level").and_then(Json::as_f64).unwrap_or(0.0),
                }))?;
                Ok(json!({}))
            }
            "tune_stop" => {
                if self.tuning(args).is_ok() {
                    self.tuning = None;
                }
                Ok(json!({}))
            }
            other => Err(format!("unknown command `{other}`")),
        }
    }

    /// The open connection for live tuning, with its id.
    pub fn tuning_session(&self) -> Option<(u64, &tuning::Session)> {
        self.tuning.as_ref().map(|t| (t.0, &t.1))
    }

    /// The connection that a command is about.
    fn tuning(&self, args: &Json) -> Result<&(u64, tuning::Session, TuningInfo), String> {
        let id = args.get("job").and_then(Json::as_u64).ok_or("missing `job`")?;
        self.tuning.as_ref().filter(|t| t.0 == id).ok_or(NOT_CONNECTED.into())
    }
}

const NOT_CONNECTED: &str = "live tuning is not connected any more";

/// The state of a connection for the editor. `model` has the model's values.
fn tuning_json(session: &tuning::Session, model: &TuningInfo) -> Json {
    let s = session.state();
    let parameters: Vec<Json> = model
        .parameters
        .iter()
        .enumerate()
        .map(|(k, p)| {
            json!({
                "model": p.value,
                "board": s.values[k].map(|v| model.shortest(v)),
                "same": s.values[k] == Some(model.stored(p.value)),
                "pending": s.pending(k),
                "error": s.failed.get(&k),
            })
        })
        .collect();
    let status = match s.status {
        tuning::Status::Connecting => "connecting",
        tuning::Status::Connected => "connected",
        tuning::Status::Lost => "lost",
        tuning::Status::Ended => "ended",
    };
    let fault = s.fault.map(|(code, step)| numera_sim::firmware::fault_text(code, step as f64 * model.dt));
    let capture = s.capture.as_ref().map(|c| {
        let status = match c.status {
            tuning::CaptureStatus::Arming => "arming",
            tuning::CaptureStatus::Armed => "armed",
            tuning::CaptureStatus::Triggered => "triggered",
            tuning::CaptureStatus::Fetching => "fetching",
            tuning::CaptureStatus::Done => "done",
            tuning::CaptureStatus::Refused => "refused",
        };
        json!({ "status": status, "received": c.received(), "depth": c.settings.depth, "trigger_time": c.trigger_time })
    });
    json!({ "status": status, "error": s.error, "restarts": s.restarts, "fault": fault, "period": s.period, "time": s.t.back(), "parameters": parameters, "capture": capture })
}

/// The capture as far as it arrived: its signals against the time from the trigger.
pub fn capture_figures(session: &tuning::Session) -> Vec<numera_core::plot::Figure> {
    use numera_core::plot::{Figure, PlotKind, Series};
    let info = session.info();
    let s = session.state();
    let Some(c) = s.capture.as_ref().filter(|c| c.received() > 0) else { return Vec::new() };
    let rows: Vec<usize> = (0..c.samples.len()).filter(|k| c.samples[*k].is_some()).collect();
    let x: Vec<f64> = rows.iter().map(|k| c.time(*k, info.dt)).collect();
    let title = match c.trigger_time {
        Some(t) => format!("capture: {} samples, trigger at {} s on the board", c.samples.len(), numera_core::strings::short_num(t)),
        None => format!("capture: {} samples", c.samples.len()),
    };
    vec![Figure {
        title: Some(title),
        xlabel: Some("time from the trigger [s]".into()),
        grid: true,
        xlim: Some((c.time(0, info.dt), c.time(c.samples.len() - 1, info.dt))),
        series: c
            .settings
            .signals
            .iter()
            .enumerate()
            .map(|(j, k)| Series {
                x: x.clone(),
                y: rows.iter().map(|r| c.samples[*r].as_ref().map_or(f64::NAN, |v| v[j] as f64)).collect(),
                label: Some(info.signals[*k].name.clone()),
                kind: PlotKind::Line,
            })
            .collect(),
        ..Default::default()
    }]
}

/// The watched signals of the last `window` seconds: a plot for every scope and for all
/// outputs, and one for every other block.
pub fn tuning_figures(session: &tuning::Session, window: f64) -> Vec<numera_core::plot::Figure> {
    use numera_core::plot::{Figure, PlotKind, Series};
    let info = session.info();
    let s = session.state();
    let Some(&end) = s.t.back() else { return Vec::new() };
    let first = s.t.partition_point(|t| *t < end - window);
    let points = s.t.len() - first;
    let stride = points.div_ceil(LIVE_POINTS).max(1);
    // the last point always counts
    let rows: Vec<usize> = (first..s.t.len()).filter(|k| (s.t.len() - 1 - k).is_multiple_of(stride)).collect();
    let x: Vec<f64> = rows.iter().map(|k| s.t[*k]).collect();
    let mut left = s.watched.clone();
    let mut groups: Vec<(String, Vec<usize>)> = Vec::new();
    for (name, signals) in &info.views {
        let shown: Vec<usize> = signals.iter().copied().filter(|k| s.watched.contains(k)).collect();
        if !shown.is_empty() {
            left.retain(|k| !shown.contains(k));
            groups.push((name.clone(), shown));
        }
    }
    let views = groups.len();
    for k in left {
        let name = info.signals[k].name.split(['[', ':']).next().unwrap_or_default().to_string();
        match groups.iter_mut().skip(views).find(|g| g.0 == name) {
            Some(g) => g.1.push(k),
            None => groups.push((name, vec![k])),
        }
    }
    groups
        .into_iter()
        .map(|(title, signals)| Figure {
            title: Some(title),
            xlabel: Some("time on the board [s]".into()),
            grid: true,
            xlim: Some(((end - window).max(0.0), end.max(window))),
            series: signals
                .iter()
                .filter_map(|k| s.watched.iter().position(|w| w == k).map(|column| (k, column)))
                .map(|(k, column)| Series {
                    x: x.clone(),
                    y: rows.iter().map(|r| s.data[*r][column] as f64).collect(),
                    label: Some(info.signals[*k].name.clone()),
                    kind: PlotKind::Line,
                })
                .collect(),
            ..Default::default()
        })
        .collect()
}

/// The FMI type of a variable, for the editor.
fn kind_name(k: numera_sim::fmu::desc::Kind) -> &'static str {
    use numera_sim::fmu::desc::Kind;
    match k {
        Kind::Real => "Real",
        Kind::Integer => "Integer",
        Kind::Boolean => "Boolean",
        Kind::Other => "other",
    }
}

/// Files that open in the model editor as a new block diagram, not as a model file.
fn is_import_path(path: &str) -> bool {
    let p = path.to_ascii_lowercase();
    p.ends_with(".mo") || p.ends_with(".fmu")
}

/// `import_model {path, model?}`: a Modelica file (`.mo`, its last model that is not partial,
/// or the one named by `model`) or an FMU (`.fmu`: the FMU block with a constant on each input
/// and a scope on each output) as a new block diagram. Nothing is written: the result is
/// `{model, path: null, imported: true, source, suggested_path, models, trust, warnings}`, to be
/// shown unsaved; `suggested_path` is the `.nsim` beside the source (to offer on Save).
fn import_model(args: &Json) -> Result<Json, String> {
    let path = str_arg(args, "path")?;
    let src = Path::new(path);
    let lower = path.to_ascii_lowercase();
    let (model, models) = if lower.ends_with(".mo") {
        let text = std::fs::read_to_string(src).map_err(|e| format!("cannot open {path}: {e}"))?;
        let name = args.get("model").and_then(Json::as_str).filter(|m| !m.is_empty());
        let models = numera_sim::physical::modelica::models(&text).map_err(|e| format!("{path}: {e}"))?;
        (numera_sim::physical::modelica::import_file(src, name).map_err(|e| format!("{path}: {e}"))?, models)
    } else if lower.ends_with(".fmu") {
        (numera_sim::fmu::host_model(src)?, Vec::new())
    } else {
        return Err(format!("{path}: only Modelica (.mo) and FMU (.fmu) files are imported as block diagrams"));
    };
    let suggested = src.with_extension("nsim");
    let source = document_path(path);
    Ok(json!({
        "model": model,
        "path": Json::Null,
        "imported": true,
        "source": source,
        "suggested_path": suggested.to_string_lossy(),
        "models": models,
        "trust": trust::status(&source),
        "warnings": numera_sim::unknown_keys(&model),
        "locked": false,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tests that change the process's current folder must not run at the same time.
    static CWD_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn user_functions_reach_the_help_window_and_settings() {
        let _g = CWD_LOCK.lock().unwrap_or_else(|e| e.into_inner()); // lists the current folder
        let dir = std::env::temp_dir().join(format!("numera_kernel_fns_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("kfn_twice.nm"), "function y = kfn_twice(x)\n% Double it.\n  y = 2 * x;\nend\n").unwrap();
        let mut k = Kernel::new();
        let d = dir.display().to_string().replace('\\', "/");
        k.handle("eval", &json!({ "code": format!("addpath(\"{d}\")") })).unwrap();
        let fns = k.handle("functions", &json!({})).unwrap();
        let f = fns.as_array().unwrap().iter().find(|f| f["name"] == "kfn_twice").expect("listed with the built-ins");
        assert_eq!(f["user"], true);
        assert!(f["help"].as_str().unwrap().starts_with("y = kfn_twice(x) — Double it."));
        assert!(fns.as_array().unwrap().iter().any(|f| f["name"] == "sin" && f.get("user").is_none()));
        let mine = k.handle("user_functions", &json!({})).unwrap();
        assert!(mine.as_array().unwrap().iter().any(|f| f["name"] == "kfn_twice" && f["file"].as_str().unwrap().ends_with("kfn_twice.nm")));
        let p = k.handle("path_settings", &json!({})).unwrap();
        assert!(p["library"].as_str().unwrap().ends_with("lib"));
        assert!(p["path"].as_array().unwrap().iter().any(|x| x.as_str().unwrap().ends_with(&format!("numera_kernel_fns_{}", std::process::id()))));
        assert!(p["packages"].is_array() && p["folders"].is_array());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn figure_edit_marker_sizes_and_limits() {
        let mut k = Kernel::new();
        let r = k.handle("eval", &json!({ "code": "subplot(1, 2, 1); plot(1:4, 1:4, \"o\"); xlim([0 5]); subplot(1, 2, 2); [X, Y] = meshgrid(-2:0.5:2); surf(X, Y, X.^2 + Y.^2)" })).unwrap();
        let id = r["figure_ids"][0].as_u64().unwrap();
        let p = k.handle("figure_props", &json!({ "id": id })).unwrap();
        let (a, b) = (&p["panels"][0], &p["panels"][1]);
        assert_eq!((&a["xlim"], &a["ylim"], &a["is3d"], &b["is3d"]), (&json!([0.0, 5.0]), &Json::Null, &json!(false), &json!(true)));
        assert_eq!(a["series"][0]["msize"], 6.0);
        // per panel: marker size and y limits on the first, z limits on the second, x back to automatic
        let e = k
            .handle(
                "figure_edit",
                &json!({ "id": id, "panels": [
                    { "path": a["path"], "xlim": null, "ylim": [-1, 9], "series": [{ "msize": 12 }] },
                    { "path": b["path"], "zlim": [0, 2] }] }),
            )
            .unwrap();
        assert!(e["svg"].as_str().unwrap().contains(r#"r="7""#), "markers twice as large");
        let p = k.handle("figure_props", &json!({ "id": id })).unwrap();
        assert_eq!((&p["panels"][0]["xlim"], &p["panels"][0]["ylim"], &p["panels"][1]["zlim"]), (&Json::Null, &json!([-1.0, 9.0]), &json!([0.0, 2.0])));
        assert_eq!(p["panels"][0]["series"][0]["msize"], 12.0);
        // the zoom's reset goes back to the limits set in the dialog
        k.handle("figure_view", &json!({ "id": id, "path": a["path"], "xlim": [2, 3], "ylim": [2, 3] })).unwrap();
        k.handle("figure_view", &json!({ "id": id, "reset": true })).unwrap();
        let p = k.handle("figure_props", &json!({ "id": id })).unwrap();
        assert_eq!(p["panels"][0]["ylim"], json!([-1.0, 9.0]));
        for bad in [json!({ "path": a["path"], "ylim": [3, 1] }), json!({ "path": a["path"], "series": [{ "msize": 0 }] })] {
            assert!(k.handle("figure_edit", &json!({ "id": id, "panels": [bad] })).is_err());
        }
    }

    #[test]
    fn figure_tools_edit_save_copy_and_export() {
        let mut k = Kernel::new();
        let r = k.handle("eval", &json!({ "code": "x = 0:2; plot(x, x.^2, x, 2*x); legend(\"sq\", \"lin\"); title(\"T\")" })).unwrap();
        let id = r["figure_ids"][0].as_u64().unwrap();
        let p = k.handle("figure_props", &json!({ "id": id })).unwrap();
        assert_eq!(p["panels"][0]["title"], "T");
        assert_eq!(p["panels"][0]["series"][1]["label"], "lin");
        assert!(p["panels"][0]["series"][0]["color"].as_str().unwrap().starts_with('#'));
        let e = k
            .handle(
                "figure_edit",
                &json!({ "id": id, "panels": [{ "path": "", "title": "New title", "xlabel": "time [s]", "grid": true,
                         "series": [{ "color": "#ff0000", "dash": "dashed", "marker": "o", "width": 3 }] }] }),
            )
            .unwrap();
        let svg = e["svg"].as_str().unwrap();
        assert!(svg.contains("New title") && svg.contains("time [s]") && svg.contains("#ff0000"));
        let p = k.handle("figure_props", &json!({ "id": id })).unwrap();
        assert_eq!((&p["panels"][0]["series"][0]["dash"], &p["panels"][0]["series"][0]["marker"]), (&json!("dashed"), &json!("o")));
        assert!(k.handle("figure_edit", &json!({ "id": id, "panels": [{ "path": "", "series": [{ "color": "nope" }] }] })).is_err());
        // the data: both lines share x
        let d = k.handle("figure_data", &json!({ "id": id })).unwrap();
        assert_eq!(d["csv"], "x,sq,lin\n0,0,0\n1,1,2\n2,4,4\n");
        // copy: PNG bytes
        let img = k.handle("figure_image", &json!({ "id": id, "format": "png", "scale": 1 })).unwrap();
        assert_eq!(img["mime"], "image/png");
        assert!(img["base64"].as_str().unwrap().starts_with("iVBORw0KGgo"));
        // save as SVG
        let dir = std::env::temp_dir().join(format!("numera-figsave-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("f.svg");
        k.handle("figure_save", &json!({ "id": id, "path": path.to_str().unwrap() })).unwrap();
        assert!(std::fs::read_to_string(&path).unwrap().contains("New title"));
        assert!(k.handle("figure_save", &json!({ "id": id, "path": dir.join("f.gif").to_str().unwrap() })).is_err());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn figure_tools_show_labels_as_typed_and_export_both_y_axes() {
        let mut k = Kernel::new();
        // names from a table are drawn as typed: the mark that says so stays inside
        let r = k.handle("eval", &json!({ "code": "T = table(\"t_s\", [0; 1], \"run_2\", [3; 4]); plot(T, \"t_s\", \"run_2\")" })).unwrap();
        let id = r["figure_ids"][0].as_u64().unwrap();
        let p = k.handle("figure_props", &json!({ "id": id })).unwrap();
        assert!(!p.to_string().contains('\u{e000}'), "{p}");
        assert_eq!((&p["panels"][0]["xlabel"], &p["panels"][0]["ylabel"]), (&json!("t_s"), &json!("run_2")));
        assert!(!k.handle("figure_data", &json!({ "id": id })).unwrap()["csv"].as_str().unwrap().contains('\u{e000}'));
        // the dialog sends every label back: left alone, they still have no subscripts
        let e = k.handle("figure_edit", &json!({ "id": id, "panels": [{ "path": "", "xlabel": "t_s", "ylabel": "run_2" }] })).unwrap();
        let svg = e["svg"].as_str().unwrap();
        assert!(svg.contains(">t_s<") && svg.contains(">run_2<"), "{svg}");
        // yyaxis: the data has the left side's lines, then the right side's, whichever is active
        for active in ["", "yyaxis left;"] {
            let code = format!("x = 0:1; yyaxis left; plot(x, x); yyaxis right; plot(x, 10 * x); {active} legend('v_C', 'i_L')");
            let r = k.handle("eval", &json!({ "code": code })).unwrap();
            let id = r["figure_ids"][0].as_u64().unwrap();
            assert_eq!(k.handle("figure_data", &json!({ "id": id })).unwrap()["csv"], "x,v_C,i_L\n0,0,0\n1,1,10\n");
        }
    }

    #[test]
    fn plots_follow_the_display_theme_and_files_stay_light() {
        let mut k = Kernel::new();
        // (the display theme is global: this test asks for themes explicitly, so tests
        // running at the same time are not affected)
        assert!(k.handle("set_theme", &json!({ "theme": "light" })).is_ok());
        assert!(k.handle("set_theme", &json!({ "theme": "sepia" })).is_err());
        let r = k.handle("eval", &json!({ "code": "plot(1:3, \"title\", \"T\"); show(\"x^2\")" })).unwrap();
        let id = r["figure_ids"][0].as_u64().unwrap();
        let dark = k.handle("figure_svg", &json!({ "id": id, "theme": "dark" })).unwrap()["svg"].as_str().unwrap().to_string();
        assert!(dark.contains("<svg data-plot-theme=\"dark\"") && dark.contains("\"#e5e7eb\""));
        let light = k.handle("figure_svg", &json!({ "id": id, "theme": "light" })).unwrap()["svg"].as_str().unwrap().to_string();
        assert!(light.contains("data-plot-theme=\"light\"") && light.contains("\"#ffffff\""));
        // a formula follows the text colour and is not marked
        assert!(!r["figures"][1].as_str().unwrap().contains("data-plot-theme"));
        // export: a kept figure is drawn again light, a figure no longer kept is turned light
        let cells = k.with_values(vec![json!({ "kind": "code", "figures": [dark.clone(), dark], "figure_ids": [id, 999_999] })]);
        let (a, b) = (cells[0]["figures"][0].as_str().unwrap(), cells[0]["figures"][1].as_str().unwrap());
        assert!(!a.contains("data-plot-theme") && a.contains("\"#ffffff\""));
        assert!(b.contains("data-plot-theme=\"light\"") && b.contains("\"#ffffff\""));
        // a figure that chose its theme keeps it, unmarked
        let t = k.handle("eval", &json!({ "code": "plot(1:3); theme(\"dark\")" })).unwrap();
        assert!(!t["figures"][0].as_str().unwrap().contains("data-plot-theme"));
    }

    #[test]
    fn light_svg_maps_dark_colours_back_once() {
        let s = r##"<svg data-plot-theme="dark"><rect fill="#111827"/><text fill="#e5e7eb">a</text><line stroke="#374151"/><path stroke="#dc2626"/></svg>"##;
        assert_eq!(
            figures::light_svg(s),
            r##"<svg data-plot-theme="light"><rect fill="#ffffff"/><text fill="#111827">a</text><line stroke="#e5e7eb"/><path stroke="#dc2626"/></svg>"##
        );
        // a light plot is left alone
        let l = r##"<svg data-plot-theme="light"><rect fill="#111827"/></svg>"##;
        assert_eq!(figures::light_svg(l), l);
    }

    #[test]
    fn figures_zoom_pan_and_pick() {
        let mut k = Kernel::new();
        let r = k.handle("eval", &json!({ "code": "x = 0:0.5:10; plot(x, x.^2, \"legend\", \"sq\"); s = tf(\"s\"); bode(1/(s+1))" })).unwrap();
        let ids: Vec<u64> = r["figure_ids"].as_array().unwrap().iter().map(|v| v.as_u64().unwrap()).collect();
        assert_eq!(ids.len(), 2);
        assert_eq!(r["figure_info"][0]["plot"], true);
        let m = k.handle("eval", &json!({ "code": "show(\"x^2\"); plot(1:3, \"title\", \"T\")" })).unwrap();
        assert_eq!((&m["figure_info"][0]["plot"], &m["figure_info"][1]["plot"]), (&json!(false), &json!(true)));
        assert_eq!(m["figure_info"][1]["title"], "T");
        let one = k.handle("figure_svg", &json!({ "id": ids[0] })).unwrap();
        assert_eq!(one["svg"], r["figures"][0]);
        assert!(k.handle("figure_svg", &json!({ "id": 999 })).is_err());
        // zoom the line plot
        let v = k.handle("figure_view", &json!({ "id": ids[0], "path": "", "xlim": [2, 4], "ylim": [0, 20] })).unwrap();
        assert!(v["svg"].as_str().unwrap().contains("data-axes=\"2 4 0 20 0 0 0\""));
        // hover near (3, 9): the sample on the curve
        let p = k.handle("figure_pick", &json!({ "id": ids[0], "path": "", "x": 3.02, "y": 9.1, "xspan": 2, "yspan": 20 })).unwrap();
        assert_eq!((p["x"].as_f64(), p["y"].as_f64(), p["label"].as_str()), (Some(3.0), Some(9.0), Some("sq")));
        // Bode: zooming the phase panel zooms the magnitude's x too
        let v = k.handle("figure_view", &json!({ "id": ids[1], "path": "1", "xlim": [0.1, 1], "ylim": null })).unwrap();
        assert_eq!(v["svg"].as_str().unwrap().matches("data-axes=\"-1 0 ").count(), 2);
        let v = k.handle("figure_view", &json!({ "id": ids[1], "reset": true })).unwrap();
        assert_eq!(v["svg"].as_str().unwrap().matches("data-axes=\"-1 0 ").count(), 0);
        assert!(k.handle("figure_view", &json!({ "id": 999, "path": "" })).unwrap_err().contains("run the cell again"));
        // a surface turns
        let r = k.handle("eval", &json!({ "code": "[X, Y] = meshgrid(-1:0.5:1); surf(X, Y, X.*Y)" })).unwrap();
        let sid = r["figure_ids"][0].as_u64().unwrap();
        let v = k.handle("figure_view", &json!({ "id": sid, "path": "", "view": [10, 60] })).unwrap();
        assert!(v["svg"].as_str().unwrap().contains("data-view=\"10 60\""));
        assert!(k.handle("figure_view", &json!({ "id": ids[0], "path": "", "view": [10, 60] })).is_err());
        assert!(k.handle("figure_view", &json!({ "id": ids[0], "xlim": [3, 1] })).is_err());
    }

    #[test]
    fn console_lines_change_the_shown_figure() {
        let mut k = Kernel::new();
        let mut line = |code: &str, console: bool| k.handle("eval", &json!({ "code": code, "console": console })).unwrap();
        let first = line("plot(1:3)", true);
        let r = line("ylabel(\"hi\");", true);
        assert!(r["error"].is_null() && r["figures"][0].as_str().unwrap().contains(">hi<"));
        assert_eq!(r["figure_info"][0]["number"], first["figure_info"][0]["number"]);
        assert_ne!(r["figure_ids"][0], first["figure_ids"][0]);
        // a cell keeps to itself, also while hold is on
        line("hold on", true);
        assert_eq!(line("plot(3:5)", true)["figure_info"][0]["number"], 1);
        assert_eq!(line("plot(3:5)", false)["figure_info"][0]["number"], 2);
        // figure(n) draws into figure n, also from later lines, under its name
        let r = line("figure(7, 'Name', 'Range'); plot(1:3)", false);
        assert_eq!((r["figure_info"][0]["number"].as_u64(), r["figure_info"][0]["name"].as_str()), (Some(7), Some("Range")));
        let r = line("xlabel('d')", false);
        assert_eq!((r["figures"].as_array().unwrap().len(), r["figure_info"][0]["number"].as_u64()), (1, Some(7)));
        assert!(line("figure(8)", false)["figures"].as_array().unwrap().is_empty());
    }

    #[test]
    fn text_cells_show_values_as_math() {
        let mut k = Kernel::new();
        let md = |k: &mut Kernel, text: &str| k.handle("render_markdown", &json!({ "text": text, "values": true })).unwrap();
        let r = md(&mut k, "Gain {{K}}.");
        assert!(r["html"].as_str().unwrap().contains("<span class=\"md-missing\" title=\"K is not defined"), "{r}");
        assert_eq!(r["problems"][0]["name"], "K");
        k.handle("eval", &json!({ "code": "syms x; f = diff(sin(x)*x^2, x); K = 0.25; A = [1 2; 3 4];" })).unwrap();
        let r = md(&mut k, "Gain {{K}}, $$ f'(x) = {{f}} $$ and `{{K}}`, {{A}}");
        let html = r["html"].as_str().unwrap();
        assert!(html.contains("<span class=\"math math-inline\">0.25</span>"), "{html}");
        assert!(html.contains("math-display") && html.contains("\\cos") && html.contains("<code>{{K}}</code>"), "{html}");
        assert!(html.contains("bmatrix") && r["problems"].as_array().unwrap().is_empty());
        assert!(r["text"].as_str().unwrap().starts_with("Gain $0.25$, $$ f'(x) = "), "{r}");
        // a text cell keeps the values it got at its place when `K` is reassigned later
        assert_eq!(r["values"]["K"], "0.25");
        k.handle("eval", &json!({ "code": "K = [1 2];" })).unwrap();
        let pinned = json!({ "text": "Gain {{K}}", "values": true, "pinned": r["values"] });
        let again = k.handle("render_markdown", &pinned).unwrap();
        assert_eq!(again["text"], "Gain $0.25$");
        assert!(md(&mut k, "Gain {{K}}")["text"].as_str().unwrap().contains("bmatrix"));
        k.handle("eval", &json!({ "code": "K = 0.25;" })).unwrap();
        // without `values` the text stays as written
        assert!(k.handle("render_markdown", &json!({ "text": "{{K}}" })).unwrap()["html"].as_str().unwrap().contains("{{K}}"));
        // exports bake the values in
        let p = std::env::temp_dir().join(format!("numera_values_{}.html", std::process::id()));
        let cells = json!([{ "kind": "markdown", "source": "K is {{K}}; {{nope}}" }]);
        k.handle("export_html", &json!({ "path": p.to_str().unwrap(), "cells": cells })).unwrap();
        let html = std::fs::read_to_string(&p).unwrap();
        assert!(html.contains("K is <span class=\"math math-inline\">0.25</span>; {{nope}}"), "{html}");
        // review SE-5: KaTeX inside the page, nothing from a CDN (in builds that have it vendored)
        #[cfg(katex_vendored)]
        assert!(!html.contains("cdn.jsdelivr") && !html.contains("url(fonts/") && html.contains("data:font/woff2;base64,") && html.contains("katex"));
        assert!(!export_html_with("t", &[json!({ "kind": "markdown", "source": "no math" })]).unwrap().contains("@font-face"), "no KaTeX without math");
        let p2 = p.with_extension("pdf");
        k.handle("export_document", &json!({ "path": p2.to_str().unwrap(), "cells": cells })).unwrap();
        let _ = (std::fs::remove_file(p), std::fs::remove_file(p2));
    }

    #[test]
    fn figure_and_equation_references() {
        let mut k = Kernel::new();
        let svg = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"10\"></svg>";
        let cells = json!([
            { "kind": "markdown", "source": "See @fig:step, [@eq:e] and [-@eq:e], not @fig:none or `@fig:step`.\n\n$$E = mc^2$$ {#eq:e}\n\n![A *photo*](p.png){#fig:photo}" },
            { "kind": "code", "source": "%| label: fig:step\n%| caption: Step of $G$\nplot(1)", "output": "", "figures": [svg] },
        ]);
        let refs = k.handle("cross_refs", &json!({ "cells": cells })).unwrap();
        assert_eq!(refs["targets"]["eq:e"], json!({ "kind": "equation", "number": 1 }));
        assert_eq!(refs["targets"]["fig:photo"]["number"], 1);
        assert_eq!(refs["targets"]["fig:step"]["number"], 2);
        let code = &refs["code"][0];
        assert_eq!((code["cell"].as_u64(), code["label"].as_str()), (Some(1), Some("Figure 2")));
        assert!(code["caption"].as_str().unwrap().starts_with("Step of <span class=\"math math-inline\">G</span>"), "{code}");
        let text = cells[0]["source"].as_str().unwrap();
        let html = k.handle("render_markdown", &json!({ "text": text, "values": true, "refs": refs["targets"] })).unwrap()["html"].as_str().unwrap().to_string();
        assert!(html.contains(r##"See <a class="xref" href="#fig:step">Figure 2</a>, <a class="xref" href="#eq:e">Equation (1)</a> and <a class="xref" href="#eq:e">(1)</a>"##), "{html}");
        assert!(html.contains(r#"<span class="md-missing" title="no figure, table or equation has the label fig:none">@fig:none??</span>"#), "{html}");
        assert!(html.contains("<code>@fig:step</code>"), "{html}");
        assert!(html.contains(r#"<span class="equation" id="eq:e"><span class="math math-display">E = mc^2</span><span class="eq-number">(1)</span></span>"#), "{html}");
        assert!(html.contains(r#"<span class="figure" id="fig:photo"><img src="p.png" alt="A photo" /><span class="caption">Figure 1: A <em>photo</em></span></span>"#), "{html}");
        let page = export_html_with("x", cells.as_array().unwrap()).unwrap();
        assert!(page.contains("<figure id=\"fig:step\"><svg") && page.contains("<figcaption>Figure 2: Step of <span class=\"math math-inline\">G</span></figcaption>"), "{page}");
        assert!(page.contains("<code>plot(1)</code>") && !page.contains("%|"), "{page}");
        // without labels the old output stays
        assert_eq!(render_markdown_refs("x @fig:a", Some(&Default::default())), "<p>x <span class=\"md-missing\" title=\"no figure, table or equation has the label fig:a\">@fig:a??</span></p>\n");
    }

    /// Table captions: `Table: …` next to a Markdown table, `%| label: tbl:` on a code cell.
    #[test]
    fn table_captions_in_the_app_and_html() {
        let mut k = Kernel::new();
        let cells = json!([
            { "kind": "code", "source": "%| label: tbl:t\n%| caption: Printed\nt = table('K', [2; 3])", "output": "t =\n  K\n" },
            { "kind": "markdown", "source": "As @tbl:g and @tbl:t show.\n\nTable: Gains *K* {#tbl:g}\n\n| K |\n|---|\n| 2 |\n\n| a |\n|---|\n| 1 |\n\nTable: Plain" },
        ]);
        let refs = k.handle("cross_refs", &json!({ "cells": cells })).unwrap();
        assert_eq!(refs["targets"]["tbl:t"], json!({ "kind": "table", "number": 1 }));
        assert_eq!(refs["targets"]["tbl:g"]["number"], 2);
        assert_eq!(refs["tables"], json!([{ "cell": 1, "number": 2, "id": "tbl:g" }, { "cell": 1, "number": 3, "id": null }]));
        assert_eq!(refs["code"][0]["label"], "Table 1");
        // the app sends this cell's numbers with the labels
        let text = cells[1]["source"].as_str().unwrap();
        let html = k.handle("render_markdown", &json!({ "text": text, "refs": refs["targets"], "tables": [2, 3] })).unwrap()["html"].as_str().unwrap().to_string();
        assert!(html.contains(r##"As <a class="xref" href="#tbl:g">Table 2</a> and <a class="xref" href="#tbl:t">Table 1</a> show."##), "{html}");
        assert!(html.contains("<div class=\"table-figure\" id=\"tbl:g\"><p class=\"table-caption\"><span class=\"caption-label\">Table 2</span>: Gains <em>K</em></p>\n<table>"), "{html}");
        let second = html.find("<span class=\"caption-label\">Table 3</span>: Plain</p>\n<table>").expect("caption after a table goes above it");
        assert!(html[second..].contains("</table>\n</div>") && !html.contains("Table: "), "{html}");
        let page = export_html_with("x", cells.as_array().unwrap()).unwrap();
        assert!(page.contains("<div class=\"table-figure\" id=\"tbl:t\"><p class=\"table-caption\"><span class=\"caption-label\">Table 1</span>: Printed</p><pre class=\"out\">t ="), "{page}");
        assert!(page.contains("<span class=\"caption-label\">Table 3</span>: Plain"), "{page}");
    }

    #[test]
    fn export_with_front_matter_template_and_bibliography() {
        let dir = std::env::temp_dir().join(format!("numera_bib_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let bib = dir.join("refs.bib");
        std::fs::write(&bib, "@book{ogata, author = {Ogata, Katsuhiko}, title = {Modern Control Engineering}, publisher = {Prentice Hall}, year = 2010}\n").unwrap();
        let front = format!("---\ntitle: Notes on $\\zeta$\nauthor: Ann Lee\nbibliography: {}\ntemplate: two-column\n---\nAs in [@ogata, p. 3], K is {{{{K:.2f}}}}.", bib.display());
        let cells = json!([{ "kind": "markdown", "source": front }, { "kind": "code", "source": "K = 2", "output": "K = 2\n" }]);
        let cells = cells.as_array().unwrap();
        let html = export_html_with("N", cells).unwrap();
        assert!(html.contains("<h1 class=\"title\">Notes on <span class=\"math math-inline\">\\zeta</span></h1>"), "{html}");
        assert!(html.contains("As in <a class=\"cite\" href=\"#ref-ogata\">[1, p. 3]</a>"), "{html}");
        assert!(html.contains("[1] K. Ogata, <em>Modern Control Engineering</em>. Prentice Hall, 2010."), "{html}");
        assert!(!html.contains("bibliography:"));
        // an author-year style
        let apa = json!([{ "kind": "markdown", "source": cells[0]["source"].as_str().unwrap().replace("template:", "citation-style: apa\ntemplate:") }]);
        let html = export_html_with("N", apa.as_array().unwrap()).unwrap();
        assert!(html.contains("As in <a class=\"cite\" href=\"#ref-ogata\">(Ogata, 2010, p. 3)</a>"), "{html}");
        assert!(html.contains("class=\"reference\">Ogata, K. (2010). <em>Modern Control Engineering</em>. Prentice Hall.</p>"), "{html}");
        let pdf = export_document_with("N", cells, "pdf", numera_doc::ExportOptions { include_code: true, ..Default::default() }).unwrap();
        assert!(pdf.starts_with(b"%PDF-"));
        let odt = export_document_with("N", cells, "odt", numera_doc::ExportOptions { include_code: true, template: Some(numera_doc::Template::Report), ..Default::default() }).unwrap();
        assert!(odt.starts_with(b"PK"));
        // the kernel command takes the template by name and substitutes {{K:.2f}}
        let mut k = Kernel::new();
        k.handle("eval", &json!({ "code": "K = 2;" })).unwrap();
        let p = dir.join("n.html");
        k.handle("export_document", &json!({ "path": p.to_str().unwrap(), "cells": cells, "template": "report" })).unwrap();
        assert!(std::fs::read_to_string(&p).unwrap().contains("K is <span class=\"math math-inline\">2.00</span>"));
        assert!(k.handle("export_document", &json!({ "path": p.to_str().unwrap(), "cells": cells, "template": "poster" })).unwrap_err().contains("unknown template"));
        // LaTeX: the .bib file goes in the zip for BibTeX and biblatex, not for text citations
        let has_bib = |c: numera_doc::latex::Citations| {
            let zip = export_document_with("N", cells, "zip", numera_doc::ExportOptions { citations: c, ..Default::default() }).unwrap();
            zip.windows(5).any(|w| w == b"N.bib")
        };
        assert!(has_bib(numera_doc::latex::Citations::Bibtex) && has_bib(numera_doc::latex::Citations::Biblatex));
        assert!(!has_bib(numera_doc::latex::Citations::Text));
        let z = dir.join("n.zip");
        k.handle("export_document", &json!({ "path": z.to_str().unwrap(), "cells": cells, "citations": "text" })).unwrap();
        assert!(!std::fs::read(&z).unwrap().windows(5).any(|w| w == b"N.bib"));
        assert!(k.handle("export_document", &json!({ "path": z.to_str().unwrap(), "cells": cells, "citations": "cite" })).unwrap_err().contains("unknown citations"));
        // the app shows front matter as a title block
        let shown = render_markdown("---\ntitle: T\ntemplate: report\n---\nBody");
        assert!(shown.starts_with("<header class=\"title-block\">\n<h1 class=\"title\">T</h1>") && shown.contains("template: report") && shown.contains("<p>Body</p>"), "{shown}");
        // a missing bibliography is reported
        let bad = json!([{ "kind": "markdown", "source": "---\nbibliography: /no/such.bib\n---\nx" }]);
        assert!(export_document("N", bad.as_array().unwrap(), "pdf", true).unwrap_err().contains("such.bib"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn export_document_writes_pdf_odt_and_html() {
        let cells = json!([
            { "kind": "markdown", "source": "# Report\n\nWith $x^2$." },
            { "kind": "code", "source": "y = 2", "output": "y = 2\n", "error": null, "figures": [] }
        ]);
        let cells = cells.as_array().unwrap();
        assert!(export_document("R", cells, "pdf", true).unwrap().starts_with(b"%PDF-"));
        assert!(export_document("R", cells, "odt", true).unwrap().starts_with(b"PK"));
        let html = String::from_utf8(export_document("R", cells, "html", false).unwrap()).unwrap();
        assert!(html.contains("y = 2") && !html.contains("class=\"code\""));
        assert!(export_document("R", cells, "docx", true).unwrap_err().contains(".pdf, .odt, .html or .zip (LaTeX)"));
        let zip = export_document("R: a test", cells, "zip", true).unwrap();
        assert!(zip.starts_with(b"PK"));
        assert!(zip.windows(8).any(|w| w == b"R-a-test"), "the .tex is named after the title");
        let p = std::env::temp_dir().join(format!("numera_export_{}.odt", std::process::id()));
        let mut k = Kernel::new();
        let r = k.handle("export_document", &json!({ "path": p.to_str().unwrap(), "cells": cells })).unwrap();
        assert_eq!(r["format"], "odt");
        let _ = std::fs::remove_file(p);
    }

    #[test]
    fn pde2d_picture_is_a_kernel_command() {
        // the block editor asks for a pde2d block's mesh picture through the kernel's own dispatch
        let mut k = Kernel::new();
        let init = "plate_model = createpde(); geometryFromEdges(plate_model, decsg([3 4 0 1 1 0 0 0 1 1]')); generateMesh(plate_model, \"Hmax\", 0.25, \"GeometricOrder\", \"linear\"); specifyCoefficients(plate_model, \"m\", 0, \"d\", 1, \"c\", 1, \"a\", 0, \"f\", 0);";
        let block = json!({ "id": "plate", "type": "pde2d", "pde": "plate_model", "value_inputs": [[4]], "output_points": [[0.5, 0.5]] });
        let r = k.handle("pde2d_picture", &json!({ "model": { "name": "m", "init": init, "blocks": [block] }, "block": block })).unwrap();
        assert!(r["svg"].as_str().is_some_and(|s| s.starts_with("<svg")), "{r}");
        assert_eq!((r["inputs"].as_u64(), r["outputs"].as_u64()), (Some(1), Some(1)), "{r}");
    }

    #[test]
    fn an_interrupt_passed_on_by_a_builtin_is_still_marked_interrupted() {
        // the simulator ends a stopped run with an error of its own, which `simulate` passes on
        let mut k = Kernel::new();
        let model = r#"{"name": "long", "dt": 0.001, "t_end": 40000, "solver": "euler", "blocks": [{"id": "c", "type": "constant", "value": 1}, {"id": "i", "type": "integrator"}, {"id": "s", "type": "scope"}], "connections": [["c", "i"], ["i", "s"]]}"#;
        let flag = k.interrupt_handle();
        let stopper = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(300));
            flag.store(true, Ordering::Relaxed);
        });
        let code = format!("m = '{model}'; [t, y] = simulate(m);");
        let r = k.handle("eval", &json!({ "code": code })).unwrap();
        stopper.join().unwrap();
        assert!(!r["error"].is_null(), "{r}");
        assert_eq!(r["error"]["interrupted"], true, "{r}");
        // a later error is not
        let r = k.handle("eval", &json!({ "code": "error('no')" })).unwrap();
        assert_eq!(r["error"]["interrupted"], false, "{r}");
    }

    #[test]
    fn interrupt_stops_an_eval_and_keeps_the_workspace() {
        let mut k = Kernel::new();
        k.handle("eval", &json!({ "code": "a = 1;" })).unwrap();
        let flag = k.interrupt_handle();
        let stopper = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(100));
            flag.store(true, Ordering::Relaxed);
        });
        let r = k.handle("eval", &json!({ "code": "b = 2; while true, end" })).unwrap();
        stopper.join().unwrap();
        assert_eq!(r["error"]["interrupted"], true, "{r}");
        assert!(r["error"]["message"].as_str().unwrap().contains("Interrupted"));
        let names: Vec<&str> = r["variables"].as_array().unwrap().iter().map(|v| v["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["a", "b"]);
        // the kernel goes on
        let r = k.handle("eval", &json!({ "code": "c = a + b" })).unwrap();
        assert_eq!(r["output"], "c = 3\n");
    }

    #[test]
    fn eval_returns_output_figures_and_variables() {
        let mut k = Kernel::new();
        let r = k.handle("eval", &json!({ "code": "x = [1 2 3]; y = sum(x)\nplot(x, x)" })).unwrap();
        assert_eq!(r["output"], "y = 6\n");
        assert!(r["error"].is_null());
        assert_eq!(r["figures"].as_array().unwrap().len(), 1);
        let vars = r["variables"].as_array().unwrap();
        assert_eq!(vars[0]["name"], "x");
        assert_eq!(vars[0]["preview"], "[1 2 3]");
        let r = k.handle("eval", &json!({ "code": "z = x * x" })).unwrap();
        assert!(r["error"]["message"].as_str().unwrap().contains(".*"));
    }

    #[test]
    fn markdown_math_and_no_raw_html() {
        let h = render_markdown("Euler: $e^{i\\pi}+1=0$\n\n$$\\int_0^1 x\\,dx$$\n\n<script>alert(1)</script>");
        assert!(h.contains("math math-inline"));
        assert!(h.contains("math math-display"));
        assert!(!h.contains("<script>"));
    }

    #[test]
    fn list_dir_sorts_folders_first_and_enters_folder() {
        let _g = CWD_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let base = std::env::temp_dir().join(format!("numera_ls_{}", std::process::id()));
        std::fs::create_dir_all(base.join("zeta_dir")).unwrap();
        std::fs::write(base.join("Alpha.nm"), "x = 1").unwrap();
        std::fs::write(base.join(".hidden"), "").unwrap();
        let mut k = Kernel::new();
        let r = k.handle("list_dir", &json!({ "path": base.to_str().unwrap() })).unwrap();
        let names: Vec<&str> = r["entries"].as_array().unwrap().iter().map(|e| e["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["zeta_dir", "Alpha.nm"]);
        assert_eq!(r["entries"][0]["kind"], "dir");
        // relative navigation from the new current folder
        let r = k.handle("list_dir", &json!({ "path": "zeta_dir" })).unwrap();
        assert!(r["path"].as_str().unwrap().ends_with("zeta_dir"));
        let r = k.handle("list_dir", &json!({ "path": ".." })).unwrap();
        assert!(r["path"].as_str().unwrap().ends_with(&format!("numera_ls_{}", std::process::id())));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_block_of_a_locked_library_opens_read_only() {
        let _g = CWD_LOCK.lock().unwrap_or_else(|e| e.into_inner()); // opening enters the folder
        let dir = std::env::temp_dir().join(format!("numera_kernel_locked_{}", std::process::id()));
        let lib = dir.join("blocks").join("team");
        std::fs::create_dir_all(&lib).unwrap();
        std::fs::write(lib.join("library.json"), r#"{ "name": "Team", "locked": true }"#).unwrap();
        let block = r#"{ "name": "amp", "mask": { "version": 2, "params": [{ "name": "g", "default": 2 }] },
            "blocks": [{ "id": "u", "type": "inport" }, { "id": "k", "type": "gain", "k": "g" }, { "id": "y", "type": "outport" }],
            "connections": [["u", "k"], ["k", "y"]] }"#;
        std::fs::write(lib.join("amp.nblock"), block).unwrap();
        let path = lib.join("amp.nblock").to_string_lossy().into_owned();
        let mut k = Kernel::new();
        let r = k.handle("open_model", &json!({ "path": path })).unwrap();
        assert_eq!(r["locked"], true);
        assert_eq!(r["warnings"], json!([]), "a block file's mask and init are known keys");
        let e = k.handle("save_model", &json!({ "path": path, "model": r["model"] })).unwrap_err();
        assert!(e.contains("locked"), "{e}");
        // a model next to the library: its instance made with version 1 hears of version 2
        let model = json!({ "name": "m", "t_end": 1, "dt": 0.1,
            "blocks": [{ "id": "c", "type": "constant", "value": 1 },
                       { "id": "a", "type": "library_block", "library": "team", "block": "amp", "version": 1, "params": { "g": 3, "h": 1 } },
                       { "id": "y", "type": "outport" }],
            "connections": [["c", "a"], ["a", "y"]] });
        let mp = dir.join("m.nsim");
        std::fs::write(&mp, model.to_string()).unwrap();
        let r = k.handle("open_model", &json!({ "path": mp.to_string_lossy() })).unwrap();
        assert_eq!(r["locked"], false);
        let w: Vec<String> = serde_json::from_value(r["warnings"].clone()).unwrap();
        assert!(w.iter().any(|x| x.contains("team/amp is now version 2")), "{w:?}");
        assert!(w.iter().any(|x| x.contains("has no parameter \"h\"")), "{w:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn modelica_and_fmu_files_open_as_new_diagrams() {
        let mut k = Kernel::new();
        // a Modelica model: imported, not written, with the .nsim to save it as
        let mo = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/modelica_motor.mo");
        let r = k.handle("open_model", &json!({ "path": mo })).unwrap();
        assert_eq!(r["imported"], true);
        assert_eq!(r["path"], Json::Null);
        assert!(r["suggested_path"].as_str().unwrap().ends_with("modelica_motor.nsim"));
        assert!(!Path::new(r["suggested_path"].as_str().unwrap()).exists());
        assert_eq!(r["warnings"], json!([]));
        let s = k.handle("simulate_model", &json!({ "model": r["model"] })).unwrap();
        assert!(s["t"].as_array().is_some_and(|t| !t.is_empty()));
        // an FMU: a host model with its ports wired to constants and scopes
        let dir = std::env::temp_dir().join(format!("numera_kernel_fmu_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let lag = numera_sim::parse_model(r#"{"name":"lag","dt":0.01,"t_end":2,"solver":"rk4",
            "blocks":[{"id":"u","type":"inport","value":1},{"id":"G","type":"transfer_fn","num":[1],"den":[0.5,1]},{"id":"y","type":"outport"}],
            "connections":[["u","G"],["G","y"]]}"#).unwrap();
        let ex = numera_sim::fmu::export(&lag, &numera_sim::fmu::ExportOptions { binary: false, ..Default::default() }).unwrap();
        let fmu = dir.join("lag.fmu");
        std::fs::write(&fmu, ex.bytes).unwrap();
        let r = k.handle("import_model", &json!({ "path": fmu.to_string_lossy() })).unwrap();
        let m = &r["model"];
        assert_eq!(m["blocks"][0]["type"], "fmu");
        assert_eq!(m["connections"], json!([["u", "fmu"], ["fmu", "y"]]));
        assert_eq!(m["dt"], 0.01);
        let e = k.handle("import_model", &json!({ "path": "notes.txt" })).unwrap_err();
        assert!(e.contains(".mo") && e.contains(".fmu"), "{e}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn library_blocks_open_simulate_and_save() {
        let _g = CWD_LOCK.lock().unwrap_or_else(|e| e.into_inner()); // opening enters the folder
        let mut k = Kernel::new();
        let ex = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/library_demo.nsim");
        let r = k.handle("open_model", &json!({ "path": ex })).unwrap();
        assert_eq!(r["warnings"], json!([]));
        let model = r["model"].clone();
        let path = r["path"].as_str().unwrap().to_string();
        let libs = k.handle("list_libraries", &json!({ "path": path })).unwrap();
        let mech = libs["libraries"].as_array().unwrap().iter().find(|l| l["id"] == "mechatronics").unwrap();
        assert_eq!(mech["blocks"].as_array().unwrap().len(), 2);
        let s = k.handle("simulate_model", &json!({ "model": model, "path": path })).unwrap();
        assert!(s["signals"]["y"].as_array().is_some());
        // the copy keeps the model working without its library
        let mut lost = model.clone();
        lost["blocks"][1]["library"] = json!("gone");
        let r = k.handle("link_model", &json!({ "model": lost })).unwrap();
        assert!(r["warnings"][0].as_str().unwrap().contains("using the copy"));
        k.handle("check_model", &json!({ "model": r["model"] })).unwrap();
        // a block file opens as a model; save one into a new library
        let block = mech["blocks"][0]["path"].as_str().unwrap();
        let b = k.handle("open_model", &json!({ "path": block })).unwrap();
        assert_eq!(b["model"]["mask"]["title"], "Mass-spring-damper");
        let dir = std::env::temp_dir().join(format!("numera_kernel_lib_{}", std::process::id()));
        let nlib = dir.join("kit.nlib");
        std::fs::create_dir_all(&dir).unwrap();
        let target = format!("{}#spring", nlib.display());
        k.handle("save_model", &json!({ "path": target, "model": b["model"] })).unwrap();
        let again = k.handle("open_model", &json!({ "path": target })).unwrap();
        assert_eq!(again["model"]["name"], "spring");
        assert!(again["path"].as_str().unwrap().ends_with("kit.nlib#spring"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Review SE-2: only http(s), mailto and relative links survive in rendered text.
    #[test]
    fn markdown_links_are_sanitised() {
        let html = render_markdown("[a](javascript:alert(1)) [b](JavaScript:x) [c](https://example.org/x) [d](mailto:a@b.c) [e](data.csv) [f](#fig:x) [g](file:///etc/passwd) [h](vbscript:x) ![p](data:image/png;base64,AAAA) ![q](javascript:x)");
        assert!(!html.to_lowercase().contains("javascript:") && !html.contains("file:") && !html.contains("vbscript:"), "{html}");
        for ok in ["href=\"https://example.org/x\"", "href=\"mailto:a@b.c\"", "href=\"data.csv\"", "href=\"#fig:x\"", "src=\"data:image/png;base64,AAAA\""] {
            assert!(html.contains(ok), "{ok} missing in {html}");
        }
        assert!(numera_doc::safe_url("a:b/c").is_none() && numera_doc::safe_url("dir/a:b").is_some());
    }

    /// Review SE-1: opening (checking) a model runs nothing from it.
    #[test]
    fn check_model_runs_nothing_from_the_model() {
        let mut k = Kernel::new();
        let out = std::env::temp_dir().join(format!("numera_se1_{}.csv", std::process::id()));
        let _ = std::fs::remove_file(&out);
        let init = format!("K = 2; t = table('a', [1; 2]); writetable(t, '{}');", out.display());
        let model = json!({
            "name": "m", "init": init, "t_end": 1, "dt": 0.01,
            "blocks": [
                { "id": "u", "type": "step", "time": 0, "after": "-(1e1 / 5) + 3" },
                { "id": "g", "type": "gain", "k": "K" },
                { "id": "p", "type": "transfer_fn", "num": [1], "den": "[1 3 2]" },
                { "id": "f", "type": "gain", "k": "writetable(table(1), 'x.csv')" },
            ],
            "connections": [["u", "g"], ["g", "p"], ["p", "f"]],
        });
        let info = k.handle("check_model", &json!({ "model": model })).unwrap();
        assert!(!out.exists(), "init code ran on check_model");
        assert!(!std::path::Path::new("x.csv").exists(), "a parameter expression ran on check_model");
        assert_eq!(info["states"], 2, "plain numbers are still evaluated: {info}");
        let est: Vec<&str> = info["estimated"].as_array().unwrap().iter().filter_map(Json::as_str).collect();
        assert_eq!(est, ["init", "g: k", "f: k"]);
        assert!(k.interp.get_var("K").is_none(), "nothing reaches the workspace");
        // asked to evaluate (a trusted file), init runs
        let mut trusted = model.clone();
        trusted["blocks"].as_array_mut().unwrap().pop(); // without the block that writes x.csv
        trusted["connections"].as_array_mut().unwrap().pop();
        k.handle("check_model", &json!({ "model": trusted, "evaluate": true })).unwrap();
        assert!(out.exists());
        let _ = std::fs::remove_file(&out);
    }

    #[test]
    fn fixed_formats_come_from_a_simulation() {
        let mut k = Kernel::new();
        let ex = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/pico_fixed.nsim");
        let model = k.handle("open_model", &json!({ "path": ex })).unwrap()["model"].clone();
        let r = k.handle("fixed_formats", &json!({ "model": model })).unwrap();
        let sub = &r["subsystems"][0];
        assert_eq!(sub["subsystem"], "control");
        assert_eq!(sub["word"], 16);
        let error = sub["signals"].as_array().unwrap().iter().find(|s| s["name"] == "error").unwrap();
        assert!(error["q"].as_str().unwrap().starts_with('Q') && error["range"][0].as_f64().unwrap() < 0.0, "{error}");
        // a block without fixed-point code is named
        let mut bad = model.clone();
        bad["blocks"][2]["blocks"][2] = json!({ "id": "curve", "type": "integrator" });
        let e = k.handle("fixed_formats", &json!({ "model": bad })).unwrap_err();
        assert!(e.contains("control") && e.contains("`integrator`"), "{e}");
    }

    #[test]
    fn model_commands_open_simulate_codegen_save() {
        let _g = CWD_LOCK.lock().unwrap_or_else(|e| e.into_inner()); // saving enters the folder
        let mut k = Kernel::new();
        let ex = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/digital_control.nsim");
        let r = k.handle("open_model", &json!({ "path": ex })).unwrap();
        let model = r["model"].clone();
        assert_eq!(model["blocks"][1]["type"], "subsystem");
        assert_eq!(model["blocks"][0]["pos"][1].as_f64(), Some(120.0));
        let s = k.handle("simulate_model", &json!({ "model": model })).unwrap();
        assert_eq!(s["figures"].as_array().unwrap().len(), 2); // scope `speed` + outports
        assert!(s["signals"]["speed"].as_array().unwrap().len() > 1000);
        let c = k.handle("codegen_model", &json!({ "model": model })).unwrap();
        assert!(c["files"][1]["content"].as_str().unwrap().contains("digital_control_step"));
        let info = k.handle("check_model", &json!({ "model": model })).unwrap();
        assert_eq!(info["discrete_states"], 1);
        let p = std::env::temp_dir().join(format!("numera_kernel_{}.nsim", std::process::id()));
        let p = p.to_str().unwrap();
        k.handle("save_model", &json!({ "path": p, "model": model })).unwrap();
        let mut again = k.handle("open_model", &json!({ "path": p })).unwrap();
        // saved with the version of the file format
        assert_eq!(again["model"]["format_version"], numera_sim::FORMAT_VERSION);
        again["model"].as_object_mut().unwrap().remove("format_version");
        assert_eq!(again["model"], model);
        let _ = std::fs::remove_file(p);
        let mut bad = model.clone();
        bad["connections"] = json!([]);
        assert!(k.handle("simulate_model", &json!({ "model": bad })).unwrap_err().contains("not connected"));
    }

    #[test]
    fn linearize_model_gives_bode_margins_and_a_workspace_system() {
        let _g = CWD_LOCK.lock().unwrap_or_else(|e| e.into_inner()); // opening enters the folder
        let mut k = Kernel::new();
        let ex = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/motor_speed.nsim");
        let model = k.handle("open_model", &json!({ "path": ex })).unwrap()["model"].clone();
        let r = k.handle("linearize_model", &json!({ "model": model, "op": "trim", "name": "L" })).unwrap();
        // loop transfer at the motor output: PI 0.08 + 0.6/s times 25/(0.1 s + 1)
        assert_eq!(r["inputs"], json!(["motor"]));
        assert_eq!(r["states"].as_array().unwrap().len(), 2);
        let pm = r["margins"]["pm"].as_f64().unwrap();
        assert!((pm - 96.2).abs() < 0.5, "{pm}");
        assert!(r["figure"].as_str().unwrap().starts_with("<svg"));
        let v = k.handle("eval", &json!({ "code": "p = sort(real(pole(L)))'; disp(p)" })).unwrap();
        assert!(v.to_string().contains("-10"), "{v}");
        let mut none = model.clone();
        none.as_object_mut().unwrap().remove("linearization");
        assert!(k.handle("linearize_model", &json!({ "model": none })).unwrap_err().contains("linearization point"));
    }

    #[test]
    fn linearize_model_sweeps_parameters_and_chart_states() {
        let _g = CWD_LOCK.lock().unwrap_or_else(|e| e.into_inner()); // opening enters the folder
        let mut k = Kernel::new();
        let ex = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/motor_speed.nsim");
        let mut model = k.handle("open_model", &json!({ "path": ex })).unwrap()["model"].clone();
        for b in model["blocks"].as_array_mut().unwrap() {
            if b["id"] == "controller" {
                b["kp"] = json!("Kp");
            }
        }
        model["init"] = json!("Kp = 0.08; gains = [0.02 0.08];");
        let sweep = json!({ "params": { "Kp": "gains", "dummy": [1, 2] } });
        let r = k.handle("linearize_model", &json!({ "model": model, "op": "trim", "name": "Ls", "sweep": sweep })).unwrap();
        let pts = r["sweep"]["points"].as_array().unwrap();
        assert_eq!(pts.len(), 4);
        assert_eq!(pts[1]["label"], json!("Kp = 0.08, dummy = 1"));
        assert_eq!(pts[1]["values"], json!([0.08, 1.0]));
        assert_eq!(r["sweep"]["names"], json!(["Kp", "dummy"]));
        // the margins of the plain linearization at the same Kp
        let pm = pts[1]["margins"]["pm"].as_f64().unwrap();
        assert!((pm - 96.2).abs() < 0.5, "{pm}");
        assert_ne!(pts[0]["margins"]["pm"], pts[1]["margins"]["pm"]);
        let svg = r["figure"].as_str().unwrap();
        assert!(svg.starts_with("<svg") && svg.contains("Kp = 0.02, dummy = 2"), "{svg}");
        let v = k.handle("eval", &json!({ "code": "disp(numel(Ls))" })).unwrap();
        assert!(v.to_string().contains('4'), "{v}");
        // errors: no values, no charts
        let bad = json!({ "params": { "Kp": "[]" } });
        assert!(k.handle("linearize_model", &json!({ "model": model, "sweep": bad })).unwrap_err().contains("values of Kp"));
        assert!(k.handle("linearize_model", &json!({ "model": model, "sweep": "charts" })).unwrap_err().contains("no charts"));
    }

    #[test]
    fn model_parameters_see_the_workspace() {
        let _g = CWD_LOCK.lock().unwrap_or_else(|e| e.into_inner()); // saving enters the folder
        let mut k = Kernel::new();
        let model = json!({ "name": "ws", "dt": 0.1, "t_end": 1.0,
            "blocks": [{ "id": "c", "type": "constant", "value": "gain * [1 2]" }, { "id": "y", "type": "outport" }],
            "connections": [["c", "y"]] });
        let e = k.handle("simulate_model", &json!({ "model": model })).unwrap_err();
        assert!(e.contains("c: parameter `value`"), "{e}");
        k.handle("eval", &json!({ "code": "gain = 4;" })).unwrap();
        let s = k.handle("simulate_model", &json!({ "model": model })).unwrap();
        assert_eq!(s["signals"]["y[2]"][0], 8.0);
        // saving keeps the expression
        let p = std::env::temp_dir().join(format!("numera_ws_{}.nsim", std::process::id()));
        k.handle("save_model", &json!({ "path": p.to_str().unwrap(), "model": model })).unwrap();
        assert!(std::fs::read_to_string(&p).unwrap().contains("gain * [1 2]"));
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn live_simulation_streams_and_stops() {
        let mut k = Kernel::new();
        // long enough to be polled while it runs
        let model = json!({ "name": "live", "dt": 1e-4, "t_end": 2000.0, "solver": "rk4",
            "blocks": [{ "id": "s", "type": "sine" }, { "id": "x", "type": "integrator", "x0": [0, 1] },
                       { "id": "y", "type": "scope" }],
            "connections": [["s", "x"], ["x", "y"]] });
        let job = k.handle("simulate_model_start", &json!({ "model": model })).unwrap()["job"].clone();
        let mut frames = 0;
        let mut last_time = 0.0;
        for _ in 0..200 {
            std::thread::sleep(std::time::Duration::from_millis(20));
            // the dashboard asks for recorded signals by name; a vector gives all its elements
            let p = k.handle("simulate_model_poll", &json!({ "job": job, "signals": ["y", "nothing"] })).unwrap();
            assert_eq!(p["done"], false);
            if let Some(f) = p["figures"].as_array().filter(|f| !f.is_empty()) {
                assert_eq!(f.len(), 1);
                assert_eq!(p["figure_ids"], json!(["y"]));
                assert_eq!(p["signal_values"]["y"].as_array().map(Vec::len), Some(2), "{}", p["signal_values"]);
                assert!(p["signal_values"].get("nothing").is_none());
                let t = p["time"].as_f64().unwrap();
                assert!(t >= last_time);
                last_time = t;
                frames += 1;
                if frames == 3 {
                    break;
                }
            }
        }
        assert_eq!(frames, 3, "no live frames");
        k.handle("simulate_model_stop", &json!({ "job": job })).unwrap();
        let mut stopped = false;
        for _ in 0..200 {
            std::thread::sleep(std::time::Duration::from_millis(10));
            match k.handle("simulate_model_poll", &json!({ "job": job })) {
                Err(e) => {
                    assert!(e.contains("stopped"), "{e}");
                    stopped = true;
                    break;
                }
                Ok(p) => assert_eq!(p["done"], false),
            }
        }
        assert!(stopped);
        assert!(k.handle("simulate_model_poll", &json!({ "job": job })).is_err());

        // a short one finishes with the full result, vector signals grouped in one plot
        let mut short = model.clone();
        short["t_end"] = json!(1.0);
        short["dt"] = json!(0.01);
        let job = k.handle("simulate_model_start", &json!({ "model": short })).unwrap()["job"].clone();
        let done = loop {
            std::thread::sleep(std::time::Duration::from_millis(5));
            let p = k.handle("simulate_model_poll", &json!({ "job": job })).unwrap();
            if p["done"] == true {
                break p;
            }
        };
        assert_eq!(done["figures"].as_array().unwrap().len(), 1);
        assert_eq!(done["groups"][0][1], json!(["y[1]", "y[2]"]));
        assert_eq!(done["signals"]["y[2]"].as_array().unwrap().len(), 101);
        // model errors are reported when starting
        let mut bad = short.clone();
        bad["connections"] = json!([]);
        assert!(k.handle("simulate_model_start", &json!({ "model": bad })).unwrap_err().contains("not connected"));
    }

    #[test]
    fn notebook_save_and_open() {
        let _g = CWD_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut k = Kernel::new();
        let p = std::env::temp_dir().join(format!("numera_kernel_{}.nmd", std::process::id()));
        let p = p.to_str().unwrap();
        let cells = json!([{ "kind": "markdown", "source": "# Hi" }, { "kind": "code", "source": "a = 1" }]);
        k.handle("save_notebook", &json!({ "path": p, "cells": cells })).unwrap();
        let r = k.handle("open_notebook", &json!({ "path": p })).unwrap();
        assert_eq!(r["cells"], cells);
        assert!(std::path::Path::new(r["path"].as_str().unwrap()).is_absolute());
        assert_eq!(r["format"], "notebook");
        // the same cells saved as a code-only script, then reopened
        let sp = p.replace(".nmd", ".nm");
        k.handle("save_notebook", &json!({ "path": sp, "cells": cells })).unwrap();
        assert_eq!(std::fs::read_to_string(&sp).unwrap(), "% # Hi\n\n%%\na = 1\n");
        let r = k.handle("open_notebook", &json!({ "path": sp })).unwrap();
        assert_eq!(r["format"], "script");
        assert_eq!(r["cells"], json!([{ "kind": "code", "source": "% # Hi" }, { "kind": "code", "source": "%%\na = 1" }]));
        let _ = std::fs::remove_file(&sp);
        let _ = std::fs::remove_file(p);
    }

    #[test]
    fn c_source_opens_and_saves_as_text() {
        let _g = CWD_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut k = Kernel::new();
        let p = std::env::temp_dir().join(format!("numera_kernel_{}.c", std::process::id()));
        let p = p.to_str().unwrap();
        let text = "#include \"model.h\"\n\n%% not a section\nint main(void) { return 0; }\n";
        std::fs::write(p, text).unwrap();
        let r = k.handle("open_notebook", &json!({ "path": p })).unwrap();
        assert_eq!(r["format"], "c");
        assert_eq!(r["cells"], json!([{ "kind": "code", "source": text }]));
        let edited = text.replace("return 0", "return 1");
        k.handle("save_notebook", &json!({ "path": p, "cells": [{ "kind": "code", "source": edited }] })).unwrap();
        assert_eq!(std::fs::read_to_string(p).unwrap(), edited);
        assert!(is_c_path("a/B.H") && is_c_path("x.c") && !is_c_path("x.cpp") && !is_c_path("c"));
        let _ = std::fs::remove_file(p);
    }
}
