// Numera desktop UI, main window. Plain JavaScript, no build step. common.js has `call`, which
// talks to the kernel.
"use strict";

const NB_FILTERS = [{ name: "Numera notebook", extensions: ["nmd", "md"] }];
const SCRIPT_FILTERS = [{ name: "Numera script (code only)", extensions: ["nm", "m"] }];
const C_FILTERS = [{ name: "C source", extensions: ["c", "h"] }];
const OPEN_FILTERS = [
  { name: "Notebook, script, block diagram or C source", extensions: ["nmd", "md", "nm", "m", "nsim", "json", "c", "h", "mo", "fmu"] },
  ...NB_FILTERS,
  ...SCRIPT_FILTERS,
  { name: "Simulation model", extensions: ["nsim"] },
  { name: "Older simulation model (.nmodel.json)", extensions: ["json"] },
  { name: "Modelica model or FMU (opened as a new block diagram)", extensions: ["mo", "fmu"] },
  ...C_FILTERS,
];
// Code-only scripts (.nm, .m): `%%` lines split them into sections, no text cells.
const isScriptPath = (p) => /\.(nm|m)$/i.test(p || "");
// C source and headers, such as Generate C writes: edited and saved as text, not run.
const isCPath = (p) => /\.[ch]$/i.test(p || "");

async function pickOpenPath() {
  if (TAURI) return TAURI.dialog.open({ multiple: false, directory: false, filters: OPEN_FILTERS });
  return prompt("Path of the notebook (.nmd), script (.nm), simulation model (.nsim) or C file (.c, .h) to open:", "examples/paper.nmd");
}

// ---------------------------------------------------------------- helpers
const $ = (s, el = document) => el.querySelector(s);
const esc = (s) => s.replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);

let busy = 0;
function setBusy(delta) {
  busy += delta;
  $("#status").classList.toggle("busy", busy > 0);
  $("#statusText").textContent = busy > 0 ? (stopping ? "Stopping…" : "Running…") : "Ready";
  $("#btnStop").disabled = busy === 0;
  if (!busy) stopping = false;
}

// The Stop button, ⌘. or Esc while code runs, Ctrl+C in the console: the kernel answers
// `interrupt` at once (not after the running code), and that code ends with "Interrupted".
// The variables it assigned stay.
let stopping = false;
function stopRun() {
  if (!busy) return false;
  stopping = true;
  $("#statusText").textContent = "Stopping…";
  call("interrupt").catch((e) => toast(`Could not stop: ${e}`, true));
  return true;
}

// One request at a time, in order, so cells and console never interleave.
let queue = Promise.resolve();
// `console`: typed at the prompt, so `hold` and `subplot` go on with the last plot.
// `onOutput(text, svg)`: the text printed so far, a few times a second while the code runs
// (`eval_progress` is answered at once, like `interrupt`); the reply has all of it. `svg`: the
// figure `drawnow` (or `pause`) showed since the last call, or null.
// When plots go to windows, a figure's own window shows what drawnow draws and takes ginput's
// clicks, relayed from here (figure-relay.js); this window then leaves them out.
function run(code, console = false, onOutput = null) {
  const p = queue.then(async () => {
    setBusy(1);
    let polling = !!onOutput;
    let live = "";
    const opened = new Set();
    liveRun = { figures: new Map(), click: null };
    (async () => {
      while (polling) {
        await new Promise((ok) => setTimeout(ok, 250));
        const r = polling ? await call("eval_progress").catch(() => null) : null;
        if (polling && r && (r.output || r.figure)) {
          let svg = r.figure?.svg || null;
          if (r.figure && (await figureToWindow(r.figure.number, console, opened))) {
            liveRun.figures.set(r.figure.number, r.figure.svg);
            relay.send({ type: "figure", number: r.figure.number, svg: r.figure.svg });
            svg = null;
          }
          if (r.output || svg) onOutput((live += r.output || ""), svg);
        }
        // ginput and gtext: the code waits for clicks in the figure shown (the request is sent
        // again each time, so a window that opens late still gets it)
        liveRun.click = polling && r?.click ? r.click : null;
        if (liveRun.click) {
          if (await figureToWindow(r.click.number, console, opened)) relay.send({ type: "click", number: r.click.number, req: r.click });
          else Figures.askClicks(r.click, call, stopRun);
        }
      }
    })();
    try {
      // `clicks`: this window shows figures while the code runs, so ginput may wait for clicks
      const r = await call("eval", { code, console, clicks: polling });
      renderVariables(r.variables);
      if (filesVisible()) listFiles();
      return r;
    } finally {
      polling = false;
      Figures.endClicks(true);
      if (opened.size || liveRun.figures.size) relay.send({ type: "end" });
      liveRun = null;
      setBusy(-1);
    }
  });
  queue = p.catch(() => {});
  return p;
}

// ---------------------------------------------------------------- the code editor
// editor.js: highlighting, line numbers, matching brackets, auto-indent, find/replace.
const Editor = window.NumeraEditor;
// functions of the reference and the user's own, shown in their own colour
let FUNCTIONS = new Set();

// ---------------------------------------------------------------- notebook model
// Each open notebook or script is a document with a tab; `nb` is the one in view. All the
// documents share the one kernel, so they see the same variables.
let nextDocId = 1;
function newDoc() {
  return {
    id: nextDocId++,
    path: null,
    cells: [], // { id, kind: "code"|"markdown", el, output, error, figures, count }
    dirty: false,
    selected: null,
    counter: 0,
    script: false,
    lang: null, // "c" for C source: one plain text, no cells, no Run
    scroll: 0,
  };
}
let nb = newDoc();
const docs = [nb];
let nextId = 1;

function docName(d) {
  return d.path ? d.path.split(/[\\/]/).pop() : d.script ? "Untitled.nm" : "Untitled.nmd";
}
function fileName() {
  return docName(nb);
}
function markDirty(d = true) {
  nb.dirty = d;
  renderTabs();
  setWindowTitle(`${d ? "● " : ""}${fileName()} — Numera`);
}

function cellIndex(cell) {
  return nb.cells.indexOf(cell);
}

function createCell(kind, source = "") {
  const el = $("#cellTemplate").content.firstElementChild.cloneNode(true);
  const cell = { id: nextId++, kind, el, output: "", error: null, figures: [], windows: [], count: null };
  const ta = $(".source", el);
  ta.value = source;
  ta.addEventListener("input", (e) => {
    // a line that is now just `end`, `else`…: back to the indent of its `if`, `for`…
    if (e.inputType === "insertText" && cell.kind === "code" && cell.lang !== "c" && Editor.dedent(ta, Editor.tokens(ta.value, "numera", FUNCTIONS))) return;
    syncEditor(cell);
    markDirty();
    Find.refresh();
  });
  ta.addEventListener("keydown", (e) => onCellKey(e, cell));
  // the brackets and block keywords at the cursor
  for (const ev of ["keyup", "mouseup", "focus", "blur", "select"]) ta.addEventListener(ev, () => cursorMoved(cell));
  ta.addEventListener("focus", () => select(cell));
  el.addEventListener("mousedown", () => select(cell));
  // command mode: the cell itself has the focus, not its text (see onCommandKey)
  el.tabIndex = -1;
  el.addEventListener("keydown", (e) => { if (e.target === el) onCommandKey(e, cell); });
  // while the cell runs, its button stops it
  $(".run", el).addEventListener("click", () => (cell.el.classList.contains("running") ? stopRun() : runCell(cell)));
  $(".rendered", el).addEventListener("dblclick", () => editMarkdown(cell, true));
  el.querySelectorAll(".cell-tools button").forEach((b) => b.addEventListener("click", (e) => { e.stopPropagation(); cellAction(cell, b.dataset.act); }));
  setKind(cell, kind);
  return cell;
}

function setKind(cell, kind) {
  cell.kind = kind;
  cell.el.classList.toggle("code", kind === "code");
  cell.el.classList.toggle("markdown", kind === "markdown");
  const tg = $('[data-act="toggle"]', cell.el);
  tg.innerHTML = `<svg class="icon" aria-hidden="true"><use href="#${kind === "code" ? "i-text" : "i-code"}"/></svg>`;
  tg.title = kind === "code" ? "Make this a text cell" : "Make this a code cell";
  tg.setAttribute("aria-label", tg.title);
  $(".source", cell.el).placeholder = kind === "code" ? "Write Numera code — Shift+Enter to run" : "Write text: # Heading, *italic*, $x^2$, $$\\int f\\,dx$$, {{x}} for the value of x";
  syncEditor(cell);
  if (kind === "markdown") renderMarkdown(cell);
  else renderOutputs(cell);
}

const cellLang = (cell) => (cell.lang === "c" ? "c" : cell.kind === "code" ? "numera" : "text");
function syncEditor(cell) {
  const ta = $(".source", cell.el);
  const hl = $(".highlight", cell.el);
  const text = ta.value;
  const toks = Editor.tokens(text, cellLang(cell), FUNCTIONS);
  const focused = document.activeElement === ta && ta.selectionStart === ta.selectionEnd;
  const marks = [...Find.marks(ta), ...(focused && cell.kind === "code" ? Editor.cursorMarks(text, toks, ta.selectionStart) : [])];
  cell.cursorKey = focused ? ta.selectionStart : -1;
  hl.innerHTML = Editor.render(text, toks, marks);
}
// Draw the bracket marks again when the cursor has moved.
function cursorMoved(cell) {
  const ta = $(".source", cell.el);
  const key = document.activeElement === ta && ta.selectionStart === ta.selectionEnd ? ta.selectionStart : -1;
  if (key !== cell.cursorKey) syncEditor(cell);
}
document.addEventListener("selectionchange", () => {
  const ta = document.activeElement;
  if (!ta?.matches?.("#notebook textarea.source")) return;
  const cell = nb.cells.find((c) => c.el.contains(ta));
  if (cell) cursorMoved(cell);
});

// Find and replace in the cells of the notebook or script in view (Ctrl/⌘ F, Ctrl+H / ⌘⌥F).
const Find = Editor.findBar($("#findBar"), {
  sources: () => nb.cells.map((c) => $(".source", c.el)),
  reveal(ta) {
    const cell = nb.cells.find((c) => c.el.contains(ta));
    if (!cell) return;
    select(cell);
    if (cell.kind === "markdown" && !cell.el.classList.contains("editing")) editMarkdown(cell, true);
    cell.el.scrollIntoView({ block: "nearest" });
  },
  redraw(ta) {
    const cell = nb.cells.find((c) => c.el.contains(ta));
    if (cell) syncEditor(cell);
  },
});

// Text cells may show workspace values with {{name}} (typeset, see help "Values in text").
// A text cell shows the values as of its place in the notebook: it takes them from the
// workspace only `inPlace`, that is when Run all reaches it or the code cell just above it has
// run. It keeps those values (`cell.pinned`, name → LaTeX) through every other render (editing
// the text, opening, running cells elsewhere or the console), so a later `F = …` never changes
// an earlier formula; a name it has no value for yet is read from the workspace as it is.
// `cell.baked` keeps the text with the values in it, for the export, as `numera notebook run`
// writes it.
async function renderMarkdown(cell, inPlace = false) {
  const src = $(".source", cell.el).value;
  const target = $(".rendered", cell.el);
  cell.baked = null;
  cell.valueProblems = false;
  if (!src.trim()) { target.innerHTML = ""; return; }
  try {
    const pinned = inPlace ? null : cell.pinned;
    const doc = docs.find((d) => d.cells.includes(cell));
    const all = await crossRefs(doc, cell);
    const refs = all?.targets;
    // this cell's captioned tables, numbered for the whole notebook
    const tables = all?.tables?.filter((t) => t.cell === doc.cells.indexOf(cell)).map((t) => t.number);
    const { html, text, problems = [], values } = await call("render_markdown", { text: src, values: true, pinned, refs, tables });
    if ($(".source", cell.el).value !== src) return; // edited meanwhile
    target.innerHTML = html;
    cell.baked = text ?? null;
    if (values) cell.pinned = values;
    cell.valueProblems = problems.length > 0;
    if (window.katex) {
      target.querySelectorAll(".math").forEach((m) => {
        try { katex.render(m.textContent, m, { displayMode: m.classList.contains("math-display"), throwOnError: false }); } catch {}
      });
    }
    if (problems.length) {
      const hint = document.createElement("div");
      hint.className = "md-hints";
      const seen = new Set();
      hint.textContent = problems.filter((p) => !seen.has(p.name) && seen.add(p.name)).map((p) => p.message).join(" · ");
      target.appendChild(hint);
    }
  } catch (e) {
    target.textContent = src;
  }
}

// Figure, table and equation numbers (help "Figures, equations and references"): labels such as
// {#fig:step} after an image or $$…$$, a `Table: …` paragraph next to a table, or `%| label:` /
// `%| caption:` lines at the top of a code cell. The kernel numbers them for the whole notebook
// (`cross_refs`); a change re-renders the cells that show a number.
const hasLabels = (src) => /\{#[a-z]+:|^\s*[%#]\||^Table:/m.test(src);
async function crossRefs(doc, from = null) {
  if (!doc) return null;
  const cells = doc.cells.map((c) => ({ kind: c.kind, source: $(".source", c.el).value }));
  const key = JSON.stringify(cells);
  if (key === doc.refsKey) return doc.refs;
  doc.refsKey = key;
  const before = JSON.stringify(doc.refs ?? null);
  doc.refs = cells.some((c) => hasLabels(c.source)) ? await call("cross_refs", { cells }).catch(() => null) : null;
  if (JSON.stringify(doc.refs ?? null) !== before) {
    // numbers changed: draw again what shows them
    for (const c of doc.cells) {
      if (c === from) continue;
      const src = $(".source", c.el).value;
      if (c.kind === "markdown" && !c.el.classList.contains("editing") && /@(fig|eq|tbl):|\{#|^Table:/m.test(src)) renderMarkdown(c);
      else if (c.kind === "code" && (c.figures.length || c.output.trim())) renderOutputs(c);
    }
  }
  return doc.refs;
}

// The caption (or equation number) of a code cell's first figure, from its `%|` lines.
function addCaption(cell, f) {
  const doc = docs.find((d) => d.cells.includes(cell));
  const c = doc?.refs?.code?.find((x) => x.cell === doc.cells.indexOf(cell));
  if (!c || c.kind === "table") return; // a table caption goes on the text output
  if (c.id) f.id = c.id;
  if (c.kind === "equation") {
    f.classList.add("equation");
    const n = document.createElement("span");
    n.className = "eq-number";
    n.textContent = c.tag;
    f.appendChild(n);
    return;
  }
  const cap = document.createElement("figcaption");
  cap.innerHTML = c.caption ? `${c.label}: ${c.caption}` : c.label; // from the kernel's Markdown renderer (escaped)
  if (window.katex) cap.querySelectorAll(".math").forEach((m) => { try { katex.render(m.textContent, m, { throwOnError: false }); } catch {} });
  f.appendChild(cap);
}

// A code cell labelled `tbl:`: its text output under a numbered caption.
function tableCaption(cell, pre) {
  const doc = docs.find((d) => d.cells.includes(cell));
  const c = doc?.refs?.code?.find((x) => x.cell === doc.cells.indexOf(cell));
  if (c?.kind !== "table") return pre;
  const wrap = document.createElement("div");
  wrap.className = "table-figure";
  if (c.id) wrap.id = c.id;
  const cap = document.createElement("p");
  cap.className = "table-caption";
  cap.innerHTML = `<span class="caption-label">${c.label}</span>${c.caption ? ": " + c.caption : ""}`; // from the kernel's Markdown renderer (escaped)
  if (window.katex) cap.querySelectorAll(".math").forEach((m) => { try { katex.render(m.textContent, m, { throwOnError: false }); } catch {} });
  wrap.append(cap, pre);
  return wrap;
}

const showsValues = (c) => c.kind === "markdown" && !c.el.classList.contains("editing") && $(".source", c.el).value.includes("{{");

// After a code cell runs, the text cells that follow it, up to the next code cell, take the new
// values; after a console command, text cells fill in the values they still miss.
function refreshValueCells(after) {
  const doc = docs.find((d) => d.cells.includes(after));
  if (!doc) return docs.forEach((d) => d.cells.filter((c) => showsValues(c) && c.valueProblems).forEach((c) => renderMarkdown(c)));
  for (const c of doc.cells.slice(doc.cells.indexOf(after) + 1)) {
    if (c.kind !== "markdown") break;
    if (showsValues(c)) renderMarkdown(c, true);
  }
}

function editMarkdown(cell, on) {
  if (cell.kind !== "markdown") return;
  cell.el.classList.toggle("editing", on);
  if (on) { syncEditor(cell); $(".source", cell.el).focus(); }
  else renderMarkdown(cell);
}

// ---------------------------------------------------------------- plot windows
// Plots open in their own window (figure.html), depending on the `plotsIn` setting; a link
// takes their place in the notebook or console. Typeset formulas always stay in the text.
let figureWindows = 0;
// The window of each figure, by figure number: a figure changed later (`title`, `hold on`…)
// is shown again in the same window.
const windowOf = new Map();

// What the running code draws, and the click it waits for, relayed to plot windows
// (figure-relay.js); a window that opens late says hello and gets them again.
let liveRun = null;
const relay = window.NumeraFigureRelay.open((m) => {
  if (m?.type !== "hello" || !liveRun) return;
  const svg = liveRun.figures.get(m.number);
  if (svg) relay.send({ type: "figure", number: m.number, svg });
  if (liveRun.click?.number === m.number) relay.send({ type: "click", number: m.number, req: liveRun.click });
});
// Figure `n`, drawn or waiting for clicks in running code, goes to a window of its own when plots
// go to windows: true if a window shows it (one is opened for it, once per run, if need be).
// A kernel whose click requests carry no figure number keeps them here.
async function figureToWindow(n, console, opened) {
  const mode = window.NumeraSettings.get("plotsIn");
  if (!n || !(mode === "window" || (mode === "console" && console))) return false;
  if (window.NumeraFigureRelay.alive(n) || opened.has(n)) return true;
  const known = windowOf.get(n);
  const w = { key: known ? known.key : `live-${n}`, id: 0, number: n, title: `Figure ${n}`, width: 664, height: 444 };
  try {
    if (!(await openFigureWindow(w))) return false;
  } catch {
    return false;
  }
  opened.add(n);
  // the run's result then shows in this window
  if (!known) windowOf.set(n, w);
  return true;
}

// Opens the window `w` = { key, id, number, title, width, height }, or shows `w` in the window that
// already has this key. False if that is not possible (a browser's pop-up blocker).
// A new window takes the place and size of the plot window last moved on this screen.
async function openFigureWindow(w, activate = false) {
  const at = window.NumeraLayout.windowFor("figure");
  const size = { width: at?.w ?? w.width, height: at?.h ?? w.height };
  if (TAURI) {
    await TAURI.core.invoke("show_figure", { ...w, ...size, x: at?.x ?? null, y: at?.y ?? null, activate });
    return true;
  }
  const q = new URLSearchParams({ id: w.id, number: w.number ?? 0, title: w.title, token: TOKEN });
  const place = at?.x != null ? `,left=${at.x},top=${at.y}` : "";
  return !!window.open(`figure.html?${q}`, `numera-${w.key}`, `popup,width=${size.width},height=${size.height}${place}`);
}

// Open the plots of a run. Returns one entry per figure: its window, or null to draw it inline.
// `place` is "window" for cells and "console" for the console.
async function openFigures(r, place, keyOf) {
  const mode = window.NumeraSettings.get("plotsIn");
  const out = r.figures.map(() => null);
  if (mode === "inline" || (mode === "console" && place !== "console")) return out;
  for (const [i, svg] of r.figures.entries()) {
    const info = r.figure_info?.[i];
    if (!info?.plot) continue;
    const id = r.figure_ids[i];
    const size = svg.match(/viewBox="0 0 ([\d.]+) ([\d.]+)"/) || [0, 640, 400];
    const known = windowOf.get(info.number);
    const w = {
      key: known ? known.key : keyOf(i),
      id,
      number: info.number,
      title: `Figure ${info.number}${info.name ? `: ${info.name}` : ""}${info.title ? ` — ${info.title}` : ""}`,
      width: Math.round(Number(size[1])) + 24,
      height: Math.round(Number(size[2])) + 24,
    };
    try {
      if (!(await openFigureWindow(w))) continue;
      // earlier links to this figure follow the change
      out[i] = known ? Object.assign(known, w) : w;
      for (const [n, other] of windowOf) if (other.key === w.key) windowOf.delete(n);
      windowOf.set(info.number, out[i]);
    } catch (e) {
      toast(`Cannot open a plot window: ${e}`, true);
    }
  }
  return out;
}

// The theme changed: the plots of the tabs not in view are drawn again in it when they are
// shown (those in view redraw themselves, figures.js).
window.addEventListener("numera-theme", (e) => {
  for (const d of docs) {
    if (d === nb) continue;
    for (const c of d.cells) {
      (c.figureIds || []).forEach((id, i) => {
        if (id) call("figure_svg", { id, theme: e.detail }).then((r) => { c.figures[i] = r.svg; }).catch(() => {});
      });
    }
  }
});

// A file name for a plot: its title, if the SVG has one.
function figureName(svg) {
  const t = /font-weight="600">([^<]+)<\/text>/.exec(svg);
  return t ? t[1].replace(/&amp;/g, "&").replace(/&lt;/g, "<").replace(/&gt;/g, ">") : "figure";
}

function figureLink(w) {
  const b = document.createElement("button");
  b.className = "figure-link";
  b.title = "Show the plot window";
  b.textContent = `${w.title} ↗`;
  b.addEventListener("click", () => openFigureWindow(w, true).catch((e) => toast(String(e), true)));
  return b;
}

function renderOutputs(cell) {
  const box = $(".outputs", cell.el);
  box.innerHTML = "";
  if (cell.kind !== "code") return;
  if (cell.output.trim()) {
    const pre = document.createElement("pre");
    pre.textContent = cell.output.replace(/\n+$/, "");
    box.appendChild(tableCaption(cell, pre));
  }
  if (cell.error) {
    const pre = document.createElement("pre");
    pre.className = "error";
    pre.textContent = cell.error;
    box.appendChild(pre);
  }
  cell.figures.forEach((svg, i) => {
    if (cell.windows[i]) return box.appendChild(figureLink(cell.windows[i]));
    const f = document.createElement("figure");
    f.innerHTML = svg; // produced by Numera's own SVG renderer
    box.appendChild(f);
    // figures from this session can be zoomed, panned and read (figures.js)
    Figures.attach(f, cell.figureIds && cell.figureIds[i], call, (s) => { cell.figures[i] = s; }, { name: figureName(svg) });
    if (i === 0) addCaption(cell, f); // after attach, which moves the figure's content into a box of its own
  });
  $(".count", cell.el).textContent = cell.count ? `[${cell.count}]` : "";
}

function renderNotebook() {
  const root = $("#notebook");
  root.innerHTML = "";
  nb.cells.forEach((cell, i) => {
    root.appendChild(inserter(i));
    root.appendChild(cell.el);
  });
  const last = inserter(nb.cells.length);
  last.classList.add("last");
  root.appendChild(last);
  // sizes are only known once attached
  nb.cells.forEach(syncEditor);
  Find.refresh();
}

function inserter(index) {
  const d = document.createElement("div");
  d.className = "inserter";
  const kinds = nb.script ? [["+ Section", "code"]] : [["+ Code", "code"], ["+ Text", "markdown"]];
  for (const [label, kind] of kinds) {
    const b = document.createElement("button");
    b.textContent = label;
    b.addEventListener("click", () => insertCell(index, kind, true));
    d.appendChild(b);
  }
  return d;
}

function insertCell(index, kind, focus) {
  // a new script section starts with a %% marker, so it survives saving
  const cell = createCell(kind, nb.script && index > 0 ? "%% " : "");
  nb.cells.splice(index, 0, cell);
  renderNotebook();
  markDirty();
  if (focus) {
    select(cell);
    if (kind === "markdown") editMarkdown(cell, true);
    else $(".source", cell.el).focus();
  }
  return cell;
}

function select(cell) {
  if (nb.selected === cell) return;
  if (nb.selected) {
    nb.selected.el.classList.remove("selected");
    if (nb.selected.kind === "markdown" && nb.selected.el.classList.contains("editing")) editMarkdown(nb.selected, false);
  }
  nb.selected = cell;
  cell.el.classList.add("selected");
}

function cellAction(cell, act) {
  const i = cellIndex(cell);
  if (act === "delete") {
    nb.cells.splice(i, 1);
    if (nb.selected === cell) nb.selected = null;
    if (!nb.cells.length) nb.cells.push(createCell("code"));
  } else if (act === "up" && i > 0) {
    [nb.cells[i - 1], nb.cells[i]] = [nb.cells[i], nb.cells[i - 1]];
  } else if (act === "down" && i < nb.cells.length - 1) {
    [nb.cells[i + 1], nb.cells[i]] = [nb.cells[i], nb.cells[i + 1]];
  } else if (act === "toggle" && !nb.script) {
    cell.el.classList.remove("editing");
    setKind(cell, cell.kind === "code" ? "markdown" : "code");
    if (cell.kind === "markdown") editMarkdown(cell, true);
  }
  if (act === "delete") lastDeleted = { cell, index: i, doc: nb };
  renderNotebook();
  markDirty();
}

// ---------------------------------------------------------------- keyboard: command mode
// Esc leaves a cell's text but keeps the cell selected, as in Jupyter: then single keys move
// between cells and run, add, move or delete them. Enter edits the cell again.
let lastDeleted = null; // for Z
let lastD = 0; // D D deletes
/** Select `cell` in command mode: the cell has the focus, not its text. */
function commandMode(cell) {
  if (!cell) return;
  select(cell);
  if (cell.kind === "markdown" && cell.el.classList.contains("editing")) editMarkdown(cell, false);
  cell.el.focus({ preventScroll: true });
  cell.el.scrollIntoView({ block: "nearest" });
}
function editMode(cell) {
  select(cell);
  if (cell.kind === "markdown") editMarkdown(cell, true);
  else $(".source", cell.el).focus();
}
/** The selected cell, or the first: what the command-mode keys and commands act on. */
const currentCell = () => (nb.cells.includes(nb.selected) ? nb.selected : nb.cells[0]);
const cellCommands = {
  next: (c) => commandMode(nb.cells[cellIndex(c) + 1] || c),
  prev: (c) => commandMode(nb.cells[cellIndex(c) - 1] || c),
  first: () => commandMode(nb.cells[0]),
  last: () => commandMode(nb.cells[nb.cells.length - 1]),
  edit: (c) => editMode(c),
  run: (c) => { runCell(c); commandMode(c); },
  runNext: (c) => {
    runCell(c);
    const i = cellIndex(c);
    commandMode(nb.cells[i + 1] || insertCell(i + 1, "code", false));
  },
  runInsert: (c) => { runCell(c); commandMode(insertCell(cellIndex(c) + 1, "code", false)); },
  above: (c) => commandMode(insertCell(cellIndex(c), "code", false)),
  below: (c) => commandMode(insertCell(cellIndex(c) + 1, "code", false)),
  up: (c) => { cellAction(c, "up"); commandMode(c); },
  down: (c) => { cellAction(c, "down"); commandMode(c); },
  toText: (c) => { if (c.kind === "code" && !nb.script) { setKind(c, "markdown"); markDirty(); } commandMode(c); },
  toCode: (c) => { if (c.kind === "markdown") { c.el.classList.remove("editing"); setKind(c, "code"); markDirty(); } commandMode(c); },
  remove: (c) => {
    const i = cellIndex(c);
    cellAction(c, "delete");
    commandMode(nb.cells[Math.min(i, nb.cells.length - 1)]);
  },
  undelete: () => {
    const d = lastDeleted;
    if (!d || d.doc !== nb) return;
    lastDeleted = null;
    nb.cells.splice(Math.min(d.index, nb.cells.length), 0, d.cell);
    renderNotebook();
    markDirty();
    commandMode(d.cell);
  },
};
function onCommandKey(e, cell) {
  if (e.key === "Escape" && stopRun()) return e.preventDefault();
  if (cell.lang) { if (e.key === "Enter") { e.preventDefault(); editMode(cell); } return; } // C source: one text, no cells
  if (e.altKey && (e.key === "ArrowUp" || e.key === "ArrowDown")) {
    e.preventDefault();
    return cellCommands[e.key === "ArrowUp" ? "up" : "down"](cell);
  }
  if (mod(e) || e.altKey) {
    if (mod(e) && e.key === "Enter") { e.preventDefault(); e.shiftKey ? runAll() : cellCommands.run(cell); }
    return; // the window's own shortcuts
  }
  const k = e.key.length === 1 ? e.key.toLowerCase() : e.key;
  const act =
    k === "ArrowDown" || k === "j" ? "next" :
    k === "ArrowUp" || k === "k" ? "prev" :
    k === "Home" ? "first" : k === "End" ? "last" :
    k === "Enter" ? (e.shiftKey ? "runNext" : "edit") :
    k === "a" ? "above" : k === "b" ? "below" :
    k === "m" ? "toText" : k === "y" ? "toCode" :
    k === "z" ? "undelete" : null;
  if (k === "d") {
    // D twice deletes, so one stray key press does not
    e.preventDefault();
    if (performance.now() - lastD < 700) { lastD = 0; cellCommands.remove(cell); }
    else { lastD = performance.now(); toast("Press D again to delete the cell"); }
    return;
  }
  if (!act) return;
  e.preventDefault();
  cellCommands[act](cell);
}

let lastInterrupted = false; // did the last cell end with the Stop button?
async function runCell(cell, all = false) {
  if (cell.lang) return true; // C source is not run
  if (cell.kind === "markdown") { editMarkdown(cell, false); return true; }
  const code = $(".source", cell.el).value;
  const doc = nb; // the tab may change while it runs
  if (!(await allowRun(doc))) return false;
  cell.el.classList.add("running");
  // what the cell prints, and the figure drawnow shows, while it runs; its outputs are drawn
  // again at the end
  let liveFigure = null;
  const showLive = (text, svg) => {
    const shown = [];
    if (text) {
      const pre = document.createElement("pre");
      pre.textContent = text.replace(/\n+$/, "");
      shown.push(pre);
    }
    if (svg) {
      liveFigure = liveFigure || Object.assign(document.createElement("div"), { className: "nm-live-figure" });
      liveFigure.innerHTML = svg;
    }
    if (liveFigure) shown.push(liveFigure);
    $(".outputs", cell.el).replaceChildren(...shown);
  };
  try {
    const r = await run(code, false, showLive);
    lastInterrupted = !!r.error?.interrupted;
    cell.count = ++doc.counter;
    cell.output = r.output;
    cell.error = r.error ? r.error.message : null;
    cell.figures = r.figures;
    cell.figureIds = r.figure_ids || [];
    cell.figureInfo = r.figure_info || [];
    // running a cell again reuses its windows
    cell.windowKey = cell.windowKey || `cell-${++figureWindows}`;
    cell.windows = await openFigures(r, "window", (i) => `${cell.windowKey}-${i}`);
    if (doc.script) updateInPlace(doc, cell);
    await crossRefs(doc, cell);
    renderOutputs(cell);
    if (!all) refreshValueCells(cell);
    return !r.error;
  } catch (e) {
    cell.error = String(e);
    renderOutputs(cell);
    return false;
  } finally {
    cell.el.classList.remove("running");
  }
}

// In a script a figure is one plot: drawn into again by a later section (figure(n), hold on,
// title…), it changes where it first appeared instead of showing a second time.
function updateInPlace(doc, cell) {
  const keep = [];
  const shows = (c, n) => (c.figureInfo || []).findIndex((o) => o.plot && o.number === n);
  cell.figures.forEach((svg, i) => {
    const info = cell.figureInfo[i];
    const owner = info?.plot && doc.cells.find((c) => c !== cell && c.kind === "code" && shows(c, info.number) >= 0);
    if (!owner) return keep.push(i);
    const j = shows(owner, info.number);
    owner.figures[j] = svg;
    owner.figureIds[j] = cell.figureIds[i];
    owner.figureInfo[j] = info;
    owner.windows[j] = cell.windows[i] || owner.windows[j];
    renderOutputs(owner);
  });
  for (const k of ["figures", "figureIds", "figureInfo", "windows"]) cell[k] = keep.map((i) => cell[k][i]);
}

async function runAll() {
  showNotebook(); // the results appear there
  const doc = nb;
  if (doc.lang) return toast(`${docName(doc)} is C source: Numera edits it but does not run it`);
  for (const cell of doc.cells) {
    if (nb !== doc) return; // another tab came in view
    if (cell.kind === "markdown") {
      if (showsValues(cell)) await renderMarkdown(cell, true); // with the values computed above it
      continue;
    }
    const ok = await runCell(cell, true);
    if (!ok && doc.trust?.trusted === false) return; // not trusted: nothing ran
    if (!ok) {
      select(cell);
      cell.el.scrollIntoView({ block: "center", behavior: "smooth" });
      toast(lastInterrupted ? "Stopped" : "Stopped: a cell has an error", !lastInterrupted);
      return;
    }
  }
}

function onCellKey(e, cell) {
  const ta = e.target;
  // Esc stops running code first; the next Esc goes to command mode
  if (e.key === "Escape" && !e.shiftKey && stopRun()) return e.preventDefault();
  if (!e.defaultPrevented && !(e.key === "Enter" && (e.shiftKey || mod(e) || e.altKey)) && Editor.onKey(e, ta, cellLang(cell), () => Editor.tokens(ta.value, cellLang(cell), FUNCTIONS))) return;
  if (cell.lang && e.key === "Enter" && (mod(e) || e.altKey)) return e.preventDefault(); // nothing to run
  if (cell.lang && e.key === "Escape") return ta.blur(); // one text: no cells to move between
  if (e.key === "Enter" && e.shiftKey && mod(e)) {
    e.preventDefault();
    runAll();
  } else if (e.key === "Enter" && e.shiftKey) {
    e.preventDefault();
    runCell(cell);
    const i = cellIndex(cell);
    const next = nb.cells[i + 1] || insertCell(i + 1, "code", false);
    select(next);
    if (next.kind === "code") $(".source", next.el).focus();
    else next.el.scrollIntoView({ block: "nearest" });
  } else if (e.key === "Enter" && mod(e)) {
    e.preventDefault();
    runCell(cell);
  } else if (e.key === "Enter" && e.altKey) {
    e.preventDefault();
    runCell(cell);
    editMode(insertCell(cellIndex(cell) + 1, "code", false));
  } else if (e.key === "Escape") {
    e.preventDefault();
    commandMode(cell); // the cell stays selected: arrow keys move on, Enter comes back
  } else if (nb.script && (e.key === "ArrowUp" || e.key === "ArrowDown") && !e.shiftKey && !e.altKey && !mod(e)) {
    // a script reads as one text: the arrow keys move on to the next section
    const up = e.key === "ArrowUp";
    const to = nb.cells[cellIndex(cell) + (up ? -1 : 1)];
    if (!to || ta.selectionStart !== ta.selectionEnd || !atEdge(ta, up)) return;
    e.preventDefault();
    const next = $(".source", to.el);
    const column = ta.selectionStart - (ta.value.lastIndexOf("\n", ta.selectionStart - 1) + 1);
    const start = up ? next.value.lastIndexOf("\n") + 1 : 0;
    const end = up ? next.value.length : (next.value + "\n").indexOf("\n");
    const pos = Math.min(start + column, end);
    next.focus();
    next.setSelectionRange(pos, pos);
    to.el.scrollIntoView({ block: "nearest" });
  }
}

// Is the cursor on the first (or last) line of the text? On a line that wraps, only its very
// start (or end) counts, so that the arrow keys still move between the wrapped rows.
function atEdge(ta, first) {
  const pos = ta.selectionStart;
  const rest = first ? ta.value.slice(0, pos) : ta.value.slice(pos);
  if (rest.includes("\n")) return false;
  const line = first ? ta.value.split("\n", 1)[0] : ta.value.slice(ta.value.lastIndexOf("\n") + 1);
  const ctx = document.createElement("canvas").getContext("2d");
  ctx.font = getComputedStyle(ta).font;
  return !rest || ctx.measureText(line).width < ta.clientWidth;
}

// Like in the console, a click on the empty space of a script puts the cursor in the text.
$("#notebook").addEventListener("click", (e) => {
  if (!nb.script || !window.getSelection().isCollapsed) return;
  if (e.target.id !== "notebook" && !e.target.matches(".inserter.last")) return;
  const ta = $(".source", nb.cells[nb.cells.length - 1].el);
  ta.focus();
  ta.setSelectionRange(ta.value.length, ta.value.length);
});

// ---------------------------------------------------------------- files
function cellsForSave() {
  return nb.cells.map((c) => ({ kind: c.kind, source: $(".source", c.el).value }));
}

function setScriptMode(on, lang = nb.lang) {
  nb.script = on;
  nb.lang = lang;
  document.body.classList.toggle("script-mode", on);
  document.body.classList.toggle("c-mode", !!lang);
  const runAllBtn = $("#btnRunAll");
  if (runAllBtn) runAllBtn.disabled = !!lang;
}

// Bring the notebook in view: not the block diagram, and not hidden in the View menu. An open
// diagram stays open behind it.
function showNotebook() {
  ModelView.show("notebook");
  showPane("showEditor");
}

let started = false; // the first notebook must not bring back a hidden editor
// Fill the current tab with these cells.
function loadCells(cells, path, format = isScriptPath(path) ? "script" : "notebook") {
  if (started) showNotebook();
  const lang = format === "c" ? "c" : null;
  setScriptMode(format === "script" || !!lang, lang);
  nb.cells = cells.map((c) => Object.assign(createCell(c.kind, c.source), lang ? { lang } : {}));
  if (!nb.cells.length) nb.cells.push(createCell("code"));
  nb.path = path;
  nb.trust = null;
  nb.counter = 0;
  nb.selected = null;
  nb.scroll = 0;
  renderNotebook();
  $("#notebook").scrollTop = 0;
  markDirty(false);
  saveTabs();
  // text cells were drawn before they belonged to the tab: number figures and equations now
  // (this draws again the cells that show a number)
  crossRefs(nb);
}

// A tab nobody has used yet: a new file can take its place.
const pristine = (d) => !d.path && !d.dirty && d.counter === 0;

// Open these cells in a tab of their own (or in the current one, if it is unused).
function openDoc(cells, path, format) {
  if (!pristine(nb)) {
    const d = newDoc();
    docs.splice(docs.indexOf(nb) + 1, 0, d);
    switchTo(d, false);
  }
  loadCells(cells, path, format);
}

// Bring another tab in view; its cells keep their results and the place it was scrolled to.
function switchTo(d, draw = true) {
  if (!d) return;
  if (d === nb) return showNotebook();
  if (docs.includes(nb)) nb.scroll = $("#notebook").scrollTop;
  nb = d;
  setScriptMode(d.script, d.lang);
  if (started) showNotebook();
  if (!draw) return;
  renderNotebook();
  $("#notebook").scrollTop = d.scroll;
  markDirty(d.dirty);
  saveTabs();
  const sel = d.selected && $(".source", d.selected.el);
  if (sel && d.selected.kind === "code") sel.focus({ preventScroll: true });
}

function closeDoc(d = nb) {
  if (d.dirty && !confirm(`Close ${docName(d)} without saving?`)) return;
  const i = docs.indexOf(d);
  if (i < 0) return;
  docs.splice(i, 1);
  for (const c of d.cells) for (const w of c.windows || []) windowOf.forEach((v, k) => v === w && windowOf.delete(k));
  if (!docs.length) {
    const blank = newDoc();
    docs.push(blank);
    nb = blank;
    newNotebook();
    return;
  }
  if (d === nb) switchTo(docs[Math.min(i, docs.length - 1)]);
  else renderTabs();
  saveTabs();
}

function cycleTab(step) {
  const i = docs.indexOf(nb);
  switchTo(docs[(i + step + docs.length) % docs.length]);
}

// The tab strip above the editor.
function renderTabs() {
  const bar = $("#docTabs");
  if (!bar) return;
  bar.innerHTML = "";
  for (const d of docs) {
    const t = document.createElement("div");
    t.className = "doc-tab" + (d === nb ? " active" : "") + (d.dirty ? " dirty" : "");
    t.setAttribute("role", "tab");
    t.setAttribute("aria-selected", String(d === nb));
    t.title = d.path || `${docName(d)} (not saved yet)`;
    t.innerHTML = `<svg class="icon" aria-hidden="true"><use href="#${d.lang ? "i-code" : d.script ? "i-script" : "i-notebook"}"/></svg><span class="name"></span><button class="close" title="Close" aria-label="Close"><svg class="icon" aria-hidden="true"><use href="#i-close"/></svg></button>`;
    $(".name", t).textContent = docName(d);
    t.addEventListener("mousedown", (e) => { if (e.button === 1) e.preventDefault(); });
    t.addEventListener("auxclick", (e) => { if (e.button === 1) closeDoc(d); });
    t.addEventListener("click", (e) => {
      if (e.target.closest(".close")) closeDoc(d);
      else switchTo(d);
    });
    bar.appendChild(t);
  }
  const add = document.createElement("button");
  add.className = "doc-add icon-btn";
  add.title = "New notebook (Ctrl/⌘ N) · Shift+click: new script";
  add.setAttribute("aria-label", "New notebook");
  add.innerHTML = '<svg class="icon" aria-hidden="true"><use href="#i-plus"/></svg>';
  add.addEventListener("click", (e) => (e.shiftKey ? newScript() : newNotebook()));
  bar.appendChild(add);
  bar.querySelector(".doc-tab.active")?.scrollIntoView({ block: "nearest", inline: "nearest" });
}

// The files that were open come back at the next start.
function saveTabs() {
  if (!started) return;
  const paths = docs.filter((d) => d.path).map((d) => d.path);
  try { localStorage.setItem("numera.tabs", JSON.stringify({ paths, active: nb.path })); } catch {}
}

function newNotebook() {
  openDoc(
    [
      { kind: "markdown", source: "# Untitled\n\nWrite text and math here — for example $E = mc^2$." },
      { kind: "code", source: "x = linspace(0, 2*pi, 200);\nplot(x, sin(x), \"title\", \"A first plot\")" },
    ],
    null,
  );
}

function newScript() {
  openDoc(
    [
      { kind: "code", source: "% Untitled script — code only. Lines starting with %% begin a new section.\nx = linspace(0, 2*pi, 200);" },
      { kind: "code", source: "%% Plot\nplot(x, sin(x), \"title\", \"A first plot\")" },
    ],
    null,
    "script",
  );
}

async function openNotebook() {
  const path = await pickOpenPath();
  if (path) openPath(path);
}

function openPath(path) {
  // block diagrams open in the model editor (model-editor.js)
  if (window.NumeraModelEditor.isModelPath(path)) return ModelView.open(path);
  return openNotebookAt(path);
}

// ---------------------------------------------------------------- recent files
// Newest first; shown in the desktop app's File menu. Also called by model-editor.js.
const MAX_RECENT = 10;
let recent = [];
try { recent = JSON.parse(localStorage.getItem("numera.recent") || "[]"); } catch {}
function setRecent(list) {
  recent = list.slice(0, MAX_RECENT);
  try { localStorage.setItem("numera.recent", JSON.stringify(recent)); } catch {}
  const name = (p) => p.split(/[\\/]/).pop();
  const files = recent.map((path) => {
    // two files with the same name: show the folder as well
    const twin = recent.some((q) => q !== path && name(q) === name(path));
    return { path, title: twin ? `${name(path)} — ${path.split(/[\\/]/).slice(-2, -1)}` : name(path) };
  });
  TAURI?.core.invoke("set_recent_menu", { files }).catch(() => {});
}
const addRecent = (path) => path && setRecent([path, ...recent.filter((p) => p !== path)]);
const removeRecent = (path) => recent.includes(path) && setRecent(recent.filter((p) => p !== path));
setRecent(recent);

async function saveNotebook(saveAs = false) {
  let path = nb.path;
  if (nb.lang && (!path || saveAs)) {
    // C source stays C source
    path = await pickSavePath(fileName(), C_FILTERS);
    if (!path) return;
    if (!isCPath(path)) path += ".c";
  } else if (!path || saveAs) {
    path = await pickSavePath(fileName(), nb.script ? [...SCRIPT_FILTERS, ...NB_FILTERS] : [...NB_FILTERS, ...SCRIPT_FILTERS]);
    if (!path) return;
    if (!/\.(nmd|md|nm|m)$/i.test(path)) path += nb.script ? ".nm" : ".nmd";
    const toScript = isScriptPath(path);
    if (toScript && !nb.script && nb.cells.some((c) => c.kind === "markdown") &&
        !confirm("Scripts hold code only: text cells will be saved as % comments. Continue?")) return;
  }
  try {
    const saved = await call("save_notebook", { path, cells: cellsForSave() });
    nb.path = path;
    if (!nb.lang && isScriptPath(path) !== !!nb.script) {
      // switched format: reopen so the cells match what is on disk
      const r = await call("open_notebook", { path });
      loadCells(r.cells, r.path, r.format);
    }
    markDirty(false);
    saveTabs();
    addRecent(saved.path);
    toast(`Saved ${fileName()}`);
    if (filesVisible()) listFiles();
  } catch (e) {
    toast(String(e), true);
  }
}

const EXPORT_FORMATS = {
  pdf: { name: "PDF document", extensions: ["pdf"] },
  odt: { name: "OpenDocument text (LibreOffice, Word)", extensions: ["odt"] },
  html: { name: "Web page", extensions: ["html"] },
  zip: { name: "LaTeX with its figures (zip)", extensions: ["zip"] },
};

// The Export dialog: the format, whether the code of code cells goes in, and the layout. The
// LaTeX citations (BibTeX, biblatex or written out). The last choice is remembered. Resolves to
// { format, includeCode, template, citations }, or null when cancelled.
function askExportOptions() {
  const d = $("#exportDialog");
  const form = $("form", d);
  let last = {};
  try { last = JSON.parse(localStorage.getItem("numera.export") || "{}"); } catch {}
  form.elements.format.value = EXPORT_FORMATS[last.format] ? last.format : "pdf";
  // before the dialog had it, this was a setting (exportCode): its value carries over once
  form.elements.includeCode.checked = last.includeCode ?? window.NumeraSettings?.get("exportCode") ?? true;
  form.elements.template.value = ["article", "report", "two-column"].includes(last.template) ? last.template : "auto";
  form.elements.citations.value = ["bibtex", "biblatex", "text"].includes(last.citations) ? last.citations : "bibtex";
  return new Promise((resolve) => {
    const done = (ok) => {
      d.removeEventListener("close", onClose);
      if (!ok) return resolve(null);
      const choice = { format: form.elements.format.value, includeCode: form.elements.includeCode.checked, template: form.elements.template.value, citations: form.elements.citations.value };
      try { localStorage.setItem("numera.export", JSON.stringify(choice)); } catch {}
      resolve(choice);
    };
    const onClose = () => done(d.returnValue === "ok");
    d.addEventListener("close", onClose);
    $("[data-act=cancel]", d).onclick = () => d.close("cancel");
    d.onclick = (e) => { if (e.target === d) d.close("cancel"); }; // outside the box
    d.returnValue = "";
    d.showModal();
    $("button.primary", d).focus();
  });
}

// Export the notebook with its current results, after the Export dialog.
async function exportDocument() {
  if (nb.lang) return toast(`${fileName()} is C source: only notebooks and scripts can be exported`, true);
  const opts = await askExportOptions();
  if (!opts) return;
  const stem = fileName().replace(/\.(nmd|md|nm|m)$/i, "");
  const ext = opts.format;
  let path = await pickSavePath(`${stem}.${ext}`, [EXPORT_FORMATS[ext]]);
  if (!path) return;
  if (!/\.(pdf|odt|html?|zip)$/i.test(path)) path += `.${ext}`;
  // text cells as shown, with their values typeset in (see renderMarkdown)
  const cells = nb.cells.map((c) => ({ kind: c.kind, source: (c.kind === "markdown" && c.baked) || $(".source", c.el).value, output: c.output, error: c.error, figures: c.figures, figure_ids: c.figureIds || [] }));
  const unrun = nb.cells.filter((c) => c.kind === "code" && c.count == null && $(".source", c.el).value.trim()).length;
  try {
    toast(`Exporting ${path.split(/[\\/]/).pop()}…`);
    await call("export_document", { path, title: stem, cells, include_code: opts.includeCode, template: opts.template, citations: opts.citations });
    toast(`Exported ${path.split(/[\\/]/).pop()}` + (unrun ? ` (${unrun} cell${unrun > 1 ? "s were" : " was"} not run, so without results)` : ""));
  } catch (e) {
    toast(String(e), true);
  }
}

async function restart() {
  await call("reset");
  windowOf.clear(); // figures are numbered from 1 again
  for (const d of docs) {
    d.counter = 0;
    d.cells.forEach((c) => { c.count = null; renderOutputs(c); });
  }
  renderVariables([]);
  logConsole("info", "Kernel restarted — all variables cleared.");
}

// ---------------------------------------------------------------- sidebar
function renderVariables(vars) {
  const body = $("#varsBody");
  body.innerHTML = "";
  for (const v of vars) {
    const tr = document.createElement("tr");
    tr.title = `${v.name}: ${v.size} ${v.type}\nClick to show in the console`;
    for (const text of [v.name, v.size, v.preview]) {
      const td = document.createElement("td");
      td.textContent = text;
      tr.appendChild(td);
    }
    tr.addEventListener("click", () => consoleRun(v.name));
    body.appendChild(tr);
  }
  $("#varsEmpty").classList.toggle("hidden", vars.length > 0);
}

let functionDocs = [];
async function loadFunctions() {
  functionDocs = await call("functions");
  FUNCTIONS = new Set(functionDocs.map((f) => f.name));
  window.NumeraHelp?.setFunctions(functionDocs);
  nb.cells.forEach(syncEditor);
}
// ---------------------------------------------------------------- file browser
// The Files tab shows the kernel's current folder. Browsing a folder makes it the
// current folder, so relative paths in code (load, run, simulate) resolve from it.
const files = { path: "", entries: [], selected: null };
const FILE_ICONS = [
  [/\.(nsim|nmodel\.json)$/i, "◇", "model"],
  [/\.nblock$/i, "◇", "model"], // a block of a block library
  [/\.(mo|fmu)$/i, "◇", "model"], // a Modelica model or an FMU: opens as a new block diagram
  [/\.(nmd|md)$/i, "▤", "notebook"],
  [/\.(nm|m)$/i, "ƒ", "script"],
  [/\.[ch]$/i, "C", "csource"],
  [/\.(csv|tsv|txt|dat|json)$/i, "▦", "data"],
  [/\.(svg|png|jpe?g|gif)$/i, "▨", "image"],
];
const fileKind = (name) => FILE_ICONS.find(([re]) => re.test(name)) || [null, "·", "file"];
const quoteStr = (s) => `"${s.replace(/\\/g, "\\\\").replace(/"/g, '\\"')}"`;
const filesVisible = () => !$("#panel-files").classList.contains("hidden");

function fmtSize(n) {
  if (n == null) return "";
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(n < 10240 ? 1 : 0)} kB`;
  return `${(n / 1048576).toFixed(1)} MB`;
}

async function listFiles(path) {
  try {
    const r = await call("list_dir", path ? { path } : {});
    const changed = r.path !== files.path;
    Object.assign(files, { path: r.path, parent: r.parent, entries: r.entries });
    if (changed) files.selected = null;
    try { localStorage.setItem("numera.folder", r.path); } catch {}
    renderFiles(r.truncated);
    listUserFunctions();
  } catch (e) {
    toast(String(e), true);
    $("#filesPath").value = files.path;
  }
}

function renderFiles(truncated = false) {
  const pathBox = $("#filesPath");
  pathBox.value = files.path;
  pathBox.scrollLeft = pathBox.scrollWidth; // keep the folder's own name in view
  $("#filesUp").disabled = !files.parent;
  const list = $("#filesList");
  list.innerHTML = "";
  for (const f of files.entries) {
    const li = document.createElement("li");
    const [, icon, kind] = f.kind === "dir" ? [null, "▸", "folder"] : fileKind(f.name);
    li.className = `file ${kind}`;
    li.setAttribute("role", "option");
    li.dataset.name = f.name;
    li.innerHTML = `<span class="ficon">${icon}</span><span class="fname"></span><span class="fsize">${fmtSize(f.size)}</span>`;
    $(".fname", li).textContent = f.name;
    li.title = f.kind === "dir" ? `${f.name}/ — double-click to open` : `${f.name} — ${fileAction(f).label}`;
    if (f.name === files.selected) li.classList.add("active");
    li.addEventListener("click", () => selectFile(f.name));
    li.addEventListener("dblclick", () => openEntry(f));
    list.appendChild(li);
  }
  if (!files.entries.length) list.innerHTML = '<li class="empty">This folder is empty.</li>';
  if (truncated) list.insertAdjacentHTML("beforeend", '<li class="empty">Showing the first 2000 items.</li>');
}

// "Your functions": the function files on the search path (library folder, packages,
// addpath folders). Click for the help, double-click to open the file.
async function listUserFunctions() {
  let list;
  try {
    list = (await call("user_functions")).filter((f) => !f.current_folder);
  } catch {
    return;
  }
  const ul = $("#userFnList");
  ul.innerHTML = "";
  $("#userFnCount").textContent = list.length ? `(${list.length})` : "";
  for (const f of list) {
    const li = document.createElement("li");
    li.className = "file script";
    li.innerHTML = `<span class="ficon">ƒ</span><span class="fname"></span><span class="fsize"></span>`;
    $(".fname", li).textContent = f.name;
    $(".fsize", li).textContent = f.package || "";
    li.title = `${f.help.split("\n")[0]}\n${f.file}\nClick for help, double-click to open the file`;
    li.addEventListener("click", () => window.NumeraHelp?.open(f.name));
    li.addEventListener("dblclick", () => { window.NumeraHelp?.close(); openNotebookAt(f.file); });
    ul.appendChild(li);
  }
  if (!list.length) ul.innerHTML = '<li class="empty">None yet. Save <code>name.nm</code> files in your library folder to call them by name from anywhere.</li>';
}
async function openLibrary() {
  try {
    const r = await call("library_folder");
    showTab("files");
    await listFiles(r.path);
  } catch (e) {
    toast(String(e), true);
  }
}
// after the path or the files on it may have changed
function refreshFunctions() {
  loadFunctions().catch(() => {});
  if (filesVisible()) listUserFunctions();
}
$("#libOpen").addEventListener("click", (e) => { e.preventDefault(); openLibrary(); });

function selectFile(name) {
  files.selected = name;
  document.querySelectorAll("#filesList li.file").forEach((li) => li.classList.toggle("active", li.dataset.name === name));
  document.querySelector("#filesList li.active")?.scrollIntoView({ block: "nearest" });
}

function joinPath(dir, name) {
  const sep = dir.includes("\\") && !dir.includes("/") ? "\\" : "/";
  return dir.endsWith(sep) ? dir + name : dir + sep + name;
}

function fileAction(f) {
  const kind = fileKind(f.name)[2];
  if (kind === "notebook") return { label: "double-click to open the notebook", run: () => openNotebookAt(joinPath(files.path, f.name)) };
  if (kind === "script") return { label: "double-click to open the script", run: () => openNotebookAt(joinPath(files.path, f.name)) };
  if (kind === "csource") return { label: "double-click to edit the C source", run: () => openNotebookAt(joinPath(files.path, f.name)) };
  if (kind === "model")
    return { label: "double-click to open it in the block editor", run: () => ModelView.open(joinPath(files.path, f.name)) };
  return { label: "no viewer for this file type yet", run: () => toast(`Numera has no viewer for ${f.name} yet`) };
}

function openEntry(f) {
  if (f.kind === "dir") listFiles(joinPath(files.path, f.name));
  else fileAction(f).run();
}

async function openNotebookAt(path, quiet = false) {
  const open = docs.find((d) => d.path && d.path === path);
  if (open) return switchTo(open);
  try {
    const r = await call("open_notebook", { path });
    const same = docs.find((d) => d.path === r.path);
    if (same) return switchTo(same);
    openDoc(r.cells, r.path, r.format);
    nb.trust = r.trust; // a file from elsewhere runs nothing until trusted (allowRun)
    addRecent(r.path);
    if (filesVisible()) listFiles();
  } catch (e) {
    removeRecent(path); // moved or deleted
    if (!quiet) toast(String(e), true);
  }
}

$("#filesUp").addEventListener("click", () => files.parent && listFiles(files.parent));
$("#filesRefresh").addEventListener("click", () => listFiles(files.path));
$("#filesPath").addEventListener("keydown", (e) => {
  if (e.key === "Enter") { e.preventDefault(); listFiles(e.target.value.trim()); $("#filesList").focus(); }
  else if (e.key === "Escape") { e.target.value = files.path; e.target.blur(); }
});
$("#filesList").addEventListener("keydown", (e) => {
  const names = files.entries.map((f) => f.name);
  const i = names.indexOf(files.selected);
  if (e.key === "ArrowDown" || e.key === "ArrowUp") {
    e.preventDefault();
    const j = i < 0 ? 0 : Math.max(0, Math.min(names.length - 1, i + (e.key === "ArrowDown" ? 1 : -1)));
    if (names.length) selectFile(names[j]);
  } else if (e.key === "Enter" && i >= 0) {
    e.preventDefault();
    openEntry(files.entries[i]);
  } else if (e.key === "Backspace" && files.parent) {
    e.preventDefault();
    listFiles(files.parent);
  }
});

/** Settings live in their own dialog (File ▸ Settings…); `section` scrolls to a part of it. */
function openSettings(section) {
  const d = $("#settingsDialog");
  if (!d.open) d.showModal();
  const part = section && document.getElementById(section);
  if (part) {
    part.scrollIntoView({ block: "start" });
    setTimeout(() => part.querySelector("select, input")?.focus(), 50);
  }
}
$("#settingsClose").addEventListener("click", () => $("#settingsDialog").close());
$("#settingsDialog").addEventListener("click", (e) => { if (e.target === e.currentTarget) e.currentTarget.close(); }); // outside the box
$("#btnSettings").addEventListener("click", () => openSettings());

function showTab(name) {
  if (name === "settings") return openSettings();
  if (!document.querySelector(`.sidebar #panel-${name}`)) name = "vars";
  document.querySelectorAll(".tab").forEach((x) => { x.classList.toggle("active", x.dataset.tab === name); x.setAttribute("aria-selected", x.dataset.tab === name); });
  document.querySelectorAll(".sidebar .panel").forEach((p) => p.classList.toggle("hidden", p.id !== `panel-${name}`));
  window.NumeraLayout?.set("tab", name);
  if (name === "files") listFiles(files.path || undefined);
}
document.querySelectorAll(".tab").forEach((t) => t.addEventListener("click", () => showTab(t.dataset.tab)));
/** The sidebar tab remembered for this screen. "settings" was a tab in older versions and is
 *  now a dialog, so a layout saved back then must not open it when the window changes screen. */
function rememberedTab() {
  const tab = window.NumeraLayout?.get("tab");
  return tab && tab !== "settings" ? tab : "vars";
}
// the window moved to another screen: its sidebar tab (the sizes are set by layout.js)
window.addEventListener("numera-layout", () => showTab(rememberedTab()));

// ---------------------------------------------------------------- console
const history = [];
let histPos = 0;

function logConsole(kind, text) {
  const log = $("#consoleLog");
  const el = document.createElement("div");
  el.className = kind === "in" ? "in" : kind === "err" ? "err" : "out";
  if (kind === "info") el.style.color = "var(--muted)";
  el.textContent = text;
  log.appendChild(el);
  log.scrollTop = log.scrollHeight;
  return el;
}

// Console commands display strictly in order: echo, result, next echo, ...
let consoleChain = Promise.resolve();
function consoleRun(code) {
  if (!code.trim()) return;
  // `doc`, `doc name` or `doc("name")` opens the help window instead of running
  const doc = code.match(/^\s*doc\s*(?:\(\s*)?["']?([A-Za-z_][\w.]*)?["']?\s*\)?\s*;?\s*$/);
  if (doc && window.NumeraHelp) {
    history.push(code);
    histPos = history.length;
    // reload the list first, so a function file saved a moment ago has its help
    loadFunctions().catch(() => {}).finally(() => window.NumeraHelp.open(doc[1] ? doc[1] : undefined));
    return;
  }
  ModelView.show("notebook");
  showPane("showConsole"); // also runs from Variables, Files and Help
  history.push(code);
  histPos = history.length;
  consoleChain = consoleChain.then(() => consoleRunNow(code));
}

async function consoleRunNow(code) {
  logConsole("in", code);
  // what the code prints shows while it runs, in one entry that the reply completes
  let live = null;
  let liveFigure = null; // the figure drawnow shows while the code runs
  const showLive = (text, svg) => {
    if (text) {
      live = live || logConsole("out", "");
      live.textContent = text.replace(/\n+$/, "");
    }
    if (svg) {
      liveFigure = liveFigure || $("#consoleLog").appendChild(Object.assign(document.createElement("div"), { className: "nm-live-figure" }));
      liveFigure.innerHTML = svg;
    }
    $("#consoleLog").scrollTop = $("#consoleLog").scrollHeight;
  };
  try {
    const r = await run(code, true, showLive);
    consoleRunNow.last = r;
    if (live) live.remove();
    if (liveFigure) liveFigure.remove();
    if (r.output) logConsole("out", r.output.replace(/\n+$/, ""));
    if (r.error) logConsole("err", r.error.message);
    refreshValueCells(); // text cells still waiting for a value
    const windows = await openFigures(r, "console", () => `console-${++figureWindows}`);
    r.figures.forEach((svg, i) => {
      if (windows[i]) return $("#consoleLog").appendChild(figureLink(windows[i]));
      const d = document.createElement("div");
      d.innerHTML = svg;
      $("#consoleLog").appendChild(d);
      Figures.attach(d, r.figure_ids && r.figure_ids[i], call, null, { name: figureName(svg) });
    });
    $("#consoleLog").scrollTop = $("#consoleLog").scrollHeight;
    if (/\b(pkg|addpath|rmpath|savepath|cd)\b/.test(code)) refreshFunctions();
  } catch (e) {
    logConsole("err", String(e));
    consoleRunNow.last = { output: "", error: { message: String(e) }, figures: [] };
  }
}

const cin = $("#consoleInput");
function autosizeConsole() {
  cin.style.height = "auto";
  cin.style.height = cin.scrollHeight + "px";
}
cin.addEventListener("input", autosizeConsole);
cin.addEventListener("keydown", (e) => {
  // Ctrl+C stops the running code, as in a terminal (with text selected it copies, off a Mac)
  if (e.ctrlKey && !e.metaKey && !e.altKey && e.key.toLowerCase() === "c" && (isMac || cin.selectionStart === cin.selectionEnd) && busy) {
    e.preventDefault();
    stopRun();
    logConsole("info", "^C");
    return;
  }
  if (e.key === "Escape" && stopRun()) return e.preventDefault();
  if (e.key === "Enter" && !e.shiftKey) {
    e.preventDefault();
    const code = cin.value;
    cin.value = "";
    autosizeConsole();
    consoleRun(code);
  } else if (e.key === "ArrowUp" && !cin.value.slice(0, cin.selectionStart).includes("\n")) {
    if (histPos > 0) { histPos--; cin.value = history[histPos]; e.preventDefault(); autosizeConsole(); }
  } else if (e.key === "ArrowDown" && !cin.value.slice(cin.selectionEnd).includes("\n")) {
    if (histPos < history.length) { histPos++; cin.value = history[histPos] ?? ""; e.preventDefault(); autosizeConsole(); }
  }
});
// A click anywhere in the console puts the cursor at the prompt, except on something
// clickable or when the click ends a text selection (to copy output).
$(".console").addEventListener("click", (e) => {
  if (e.target.closest("button, a, textarea, .nm-figure")) return;
  if (!window.getSelection().isCollapsed) return;
  cin.focus();
});
$("#btnClearConsole").addEventListener("click", () => ($("#consoleLog").innerHTML = ""));

// ---------------------------------------------------------------- editor & console visibility
// The settings `showEditor` / `showConsole` hold the state; the View menu and the Settings
// dialog change it, and opening a file or running a command brings back what it needs.
function showPane(key) {
  if (!window.NumeraSettings.get(key)) window.NumeraSettings.set(key, true);
}
function syncViewMenu() {
  const S = window.NumeraSettings;
  TAURI?.core.invoke("set_view_menu", { editor: S.get("showEditor"), console: S.get("showConsole") }).catch(() => {});
}
for (const key of ["showEditor", "showConsole"]) window.NumeraSettings.on(key, syncViewMenu);
window.NumeraSettings.on("showConsole", (v) => {
  if (v) $("#consoleLog").scrollTop = $("#consoleLog").scrollHeight;
});
onAppEvent("toggle-pane", (key) => window.NumeraSettings.set(key, !window.NumeraSettings.get(key)));
document.querySelectorAll("[data-show]").forEach((b) => b.addEventListener("click", () => showPane(b.dataset.show)));
syncViewMenu();

// sidebar: drag its edge to resize; Ctrl/⌘ B hides it
$("#sideGrip").addEventListener("mousedown", (e) => {
  e.preventDefault();
  const grip = e.currentTarget;
  grip.classList.add("dragging");
  const move = (ev) => {
    const w = Math.min(Math.max(ev.clientX, 180), Math.min(560, window.innerWidth - 400));
    document.documentElement.style.setProperty("--side-w", w + "px");
  };
  const up = () => {
    grip.classList.remove("dragging");
    window.removeEventListener("mousemove", move);
    window.removeEventListener("mouseup", up);
    window.NumeraLayout?.keep("side");
    window.dispatchEvent(new Event("resize"));
  };
  window.addEventListener("mousemove", move);
  window.addEventListener("mouseup", up);
});

// console resize
$("#splitter").addEventListener("mousedown", (e) => {
  e.preventDefault();
  const move = (ev) => {
    const h = Math.min(Math.max(window.innerHeight - ev.clientY - 3, 80), window.innerHeight - 220);
    document.documentElement.style.setProperty("--console-h", h + "px");
  };
  const up = () => {
    window.removeEventListener("mousemove", move);
    window.removeEventListener("mouseup", up);
    if (window.NumeraSettings?.get("rememberConsole")) window.NumeraLayout?.keep("console");
  };
  window.addEventListener("mousemove", move);
  window.addEventListener("mouseup", up);
});

// ---------------------------------------------------------------- toolbar & shortcuts
$("#btnSidebar").addEventListener("click", () => window.NumeraSettings.set("showSidebar", !window.NumeraSettings.get("showSidebar")));
$("#btnNew").addEventListener("click", newNotebook);
$("#btnNewScript").addEventListener("click", newScript);
$("#btnNewModel").addEventListener("click", () => ModelView.create());
$("#btnOpen").addEventListener("click", openNotebook);
// Save saves the side in use, as Ctrl/⌘ S does: the block diagram when it is in view
$("#btnSave").addEventListener("click", () => fileCommand("save"));
$("#btnExport").addEventListener("click", exportDocument);
$("#btnRunAll").addEventListener("click", runAll);
$("#btnStop").addEventListener("click", stopRun);
$("#btnRestart").addEventListener("click", restart);
$("#btnHelp").addEventListener("click", () => window.NumeraHelp?.open());
// The desktop app's Help menu sends the page to show ("" for the last one).
onAppEvent("open-help", (page) => window.NumeraHelp?.open(page));
window.NumeraHelp?.onRun((code) => consoleRun(code.trim()));

// for the Settings dialog (settings.js)
window.NumeraApp = {
  currentFolder: async () => files.path || (await call("list_dir", {}).catch(() => ({}))).path || "",
  pickFolder: TAURI ? () => TAURI.dialog.open({ directory: true, multiple: false }) : null,
  // after a simulation put variables into the workspace (to_workspace blocks, Linearize)
  refreshVariables() {
    call("variables", {}).then(renderVariables, () => {});
    if (filesVisible()) listFiles();
  },
  // for the Window menu (window-menu.js)
  docTabs: () => docs.map((d) => ({ id: String(d.id), title: docName(d), dirty: !!d.dirty, current: d === nb })),
  showDoc(id) {
    const d = docs.find((x) => String(x.id) === String(id));
    if (!d) return;
    if (document.body.dataset.view === "model") ModelView.show("notebook");
    if (d !== nb) switchTo(d);
  },
  // for the AI assistant (chat.js)
  showTab,
  openSettings,
  chatContext,
  insertCode(code) {
    if (document.body.dataset.view === "model") ModelView.show("notebook");
    showPane("showEditor");
    if (nb.lang) {
      // C source is one text: the code goes in at the cursor
      const ta = $(".source", nb.cells[0].el);
      ta.setRangeText(code, ta.selectionStart, ta.selectionEnd, "end");
      syncEditor(nb.cells[0]);
      markDirty();
      return ta.focus();
    }
    const at = nb.selected ? nb.cells.indexOf(nb.selected) + 1 : nb.cells.length;
    const cell = createCell("code", nb.script && at > 0 && !/^%%/.test(code) ? `%%\n${code}` : code);
    nb.cells.splice(at, 0, cell);
    renderNotebook();
    markDirty();
    select(cell);
    cell.el.scrollIntoView({ block: "nearest", behavior: "smooth" });
  },
  runInConsole: (code) => consoleRun(code.trim()),
  // the assistant's tools (chat.js, chat-tools.js)
  assistant: assistantApi(),
  // search path (settings.js, help.js)
  refreshFunctions,
  openLibrary,
  openFile: (path) => openNotebookAt(path),
};

// What the assistant's tools do with notebooks, scripts and the console. Changes go through
// the editor like typing does: a cell whose text changes gets one undo step of its own
// (Ctrl/⌘ Z in the cell), the tab is marked as changed, and `restore` takes the whole change
// back (the chat's Undo button).
function assistantApi() {
  const kindOf = (d) => (d.lang ? "C source" : d.script ? "script" : "notebook");
  const sourceOf = (c) => $(".source", c.el).value;
  /** A tab by "#id", id, file name or path; none given: the one in view. */
  function find(ref) {
    if (ref == null || ref === "") return nb;
    const r = String(ref).trim();
    const id = /^#?\d+$/.test(r) ? Number(r.replace("#", "")) : null;
    return docs.find((d) => d.id === id) || docs.find((d) => d.path === r) || docs.find((d) => docName(d) === r) || null;
  }
  function need(ref) {
    const d = find(ref);
    if (!d) throw new Error(`no open notebook or script is called “${ref}”: list_open_files names them`);
    return d;
  }
  /** Bring a tab in view (the change or run happens where the user can see it). */
  function show(d) {
    if (d !== nb) switchTo(d);
    else showNotebook();
  }
  return {
    list: () => docs.map((d) => ({ id: `#${d.id}`, name: docName(d), kind: kindOf(d), path: d.path || null, unsaved: d.dirty, in_view: d === nb })),
    find,
    describe: (d) => ({ id: `#${d.id}`, name: docName(d), kind: kindOf(d), script: !!d.script, lang: d.lang || null }),
    /** The cells of a tab: [{ kind, source, output?, error?, plots? }]. */
    cells(ref) {
      const d = need(ref);
      return d.cells.map((c) => {
        const o = { kind: c.kind, source: sourceOf(c) };
        if (c.count) o.ran = true;
        if (c.output?.trim()) o.output = c.output.replace(/\n+$/, "");
        if (c.error) o.error = String(c.error.message || c.error);
        if (c.figures?.length) o.plots = c.figures.length;
        return o;
      });
    },
    /**
     * Make a planned change (chat-tools.js planCells): cells that stay keep their results and
     * get their new text as an undo step; new cells are made, missing ones removed. Returns
     * what was there before, for `restore`.
     */
    apply(ref, planned) {
      const d = need(ref);
      if (d.lang) throw new Error("C source is not changed by the assistant");
      show(d);
      const before = d.cells.map((c) => ({ kind: c.kind, source: sourceOf(c) }));
      const old = d.cells.slice();
      const cells = planned.map((p) => {
        const c = p.orig != null && old[p.orig];
        if (!c) return createCell(p.kind, p.source);
        if (c.kind !== p.kind) setKind(c, p.kind);
        return c;
      });
      const structural = cells.length !== old.length || cells.some((c, i) => c !== old[i]);
      if (structural) {
        d.cells = cells;
        if (!cells.includes(d.selected)) d.selected = null;
        renderNotebook();
      }
      // the new text of kept cells, as typing would: one undo step each
      planned.forEach((p, i) => {
        const c = cells[i];
        const ta = $(".source", c.el);
        if (ta.value === p.source) return;
        if (c.kind === "markdown" && !c.el.classList.contains("editing")) {
          ta.value = p.source;
          renderMarkdown(c);
        } else Editor.insert(ta, p.source, 0, ta.value.length);
        syncEditor(c);
      });
      if (document.activeElement?.classList?.contains("source")) document.activeElement.blur();
      const first = cells.find((c, i) => c !== old[i] || before[planned[i].orig ?? -1]?.source !== planned[i].source);
      if (first) {
        select(first);
        first.el.scrollIntoView({ block: "nearest", behavior: "smooth" });
      }
      markDirty();
      return before;
    },
    /** Put back the cells `apply` returned (the results of those cells are gone). */
    restore(ref, before) {
      const d = need(ref);
      show(d);
      d.cells = before.map((c) => createCell(c.kind, c.source));
      d.selected = null;
      renderNotebook();
      markDirty();
    },
    /** Run cells (numbers from 1; none: all) in order, stopping at an error. */
    async run(ref, numbers) {
      const d = need(ref);
      if (d.lang) throw new Error("C source is not run");
      show(d);
      const list = numbers?.length ? numbers.map((n) => {
        const c = d.cells[Number(n) - 1];
        if (!c) throw new Error(`there is no cell ${n} (cells 1 to ${d.cells.length})`);
        return [Number(n), c];
      }) : d.cells.map((c, i) => [i + 1, c]);
      const out = [];
      for (const [n, c] of list) {
        if (nb !== d) { out.push({ cell: n, skipped: "another tab came in view" }); break; }
        if (c.kind === "markdown") continue;
        select(c);
        c.el.scrollIntoView({ block: "nearest" });
        const ok = await runCell(c, true);
        const o = { cell: n };
        if (c.output?.trim()) o.output = c.output.replace(/\n+$/, "");
        if (c.error) o.error = String(c.error);
        if (c.figures?.length) o.plots = c.figures.length;
        out.push(o);
        if (!ok) break;
      }
      refreshValueCells();
      return out;
    },
    /** Run code in the console, after what is queued there; resolves to its result. */
    console(code) {
      code = String(code).trim();
      ModelView.show("notebook");
      showPane("showConsole");
      history.push(code);
      histPos = history.length;
      const p = consoleChain.then(() => consoleRunNow(code)).then(() => consoleRunNow.last);
      consoleChain = p.catch(() => {});
      return p;
    },
  };
}

// What the assistant may see when the user shares: the side used last, as Markdown or JSON.
function chatContext(peek) {
  const model = window.NumeraModelEditor;
  const view = document.body.dataset.view;
  if (model?.isOpen() && (view === "model" || (view === "both" && lastPane === "model"))) {
    const info = model.info();
    if (peek) return { kind: "block diagram", name: info?.name || "" };
    return { kind: "block diagram", name: info?.name || "diagram", target: { path: info?.path || null, name: info?.name || "" }, text: "```json\n" + JSON.stringify(model.copy().model) + "\n```" };
  }
  const kind = nb.lang ? "C source file" : nb.script ? "script" : "notebook";
  if (peek) return { kind, name: docName(nb) };
  if (nb.lang) return { kind, name: docName(nb), text: "```c\n" + nb.cells.map((c) => $(".source", c.el).value).join("\n") + "\n```" };
  const clip = (s, n) => (s.length > n ? s.slice(0, n) + "\n…" : s);
  const text = nb.cells
    .map((c) => {
      const src = $(".source", c.el).value;
      if (c.kind === "markdown") return src;
      let t = "```numera\n" + src + "\n```";
      if (c.output) t += "\nOutput:\n```\n" + clip(c.output.replace(/\n+$/, ""), 3000) + "\n```";
      if (c.error) t += `\nError: ${c.error.message || c.error}`;
      if (c.figures?.length) t += `\n(${c.figures.length} plot${c.figures.length > 1 ? "s" : ""})`;
      return t;
    })
    .join("\n\n");
  return { kind, name: docName(nb), text };
}

// The File menu and the keyboard shortcuts. A key press can arrive twice, from the page and
// from the menu's own shortcut, depending on the platform: the second one is ignored.
let lastPane = "notebook";
document.addEventListener("pointerdown", (e) => { lastPane = e.target.closest?.(".me") ? "model" : e.target.closest?.("#notebook, .doc-tabs, .console") ? "notebook" : lastPane; Toolbar.update(); }, true);
document.addEventListener("focusin", (e) => { lastPane = e.target.closest?.(".me") ? "model" : e.target.closest?.("#notebook, .console") ? "notebook" : lastPane; Toolbar.update(); });

// The toolbar shows the buttons of the side in use: the notebook or script, or the block
// diagram (side by side: the side used last). Buttons that do not fit, from the end, go into
// the More menu; their names stay under the icons. Run all and Simulate go there last.
const Toolbar = (() => {
  const nav = $(".toolbar .actions");
  const more = $("#btnMore");
  let menu = null;
  let queued = false;
  // the toolbar's own items in order, the diagram's group opened up
  const items = () => [...nav.children].flatMap((e) => (e.id === "modelActions" ? [...e.children] : [e]));
  const shown = (e) => e.getClientRects().length > 0;
  function active() {
    const view = document.body.dataset.view;
    return view === "model" || (view === "both" && lastPane === "model") ? "model" : "notebook";
  }
  function layout() {
    queued = false;
    const side = active();
    if (document.body.dataset.active !== side) document.body.dataset.active = side;
    const all = items();
    for (const e of all) e.classList.remove("ovf", "off");
    more.hidden = true;
    tidy(all);
    if (nav.scrollWidth > nav.clientWidth + 1) {
      more.hidden = false;
      // from the end, but Run all and Simulate last of all
      const vis = all.filter(shown);
      const order = [...vis.filter((e) => e.classList.contains("primary")), ...vis.filter((e) => !e.classList.contains("primary"))];
      while (order.length && nav.scrollWidth > nav.clientWidth + 1) order.pop().classList.add("ovf");
      tidy(all);
    }
    observer.takeRecords(); // our own changes
    if (menu) fillMenu();
  }
  // no separator at either end or next to another one
  function tidy(all) {
    let prevSep = null, any = false;
    for (const e of all) {
      if (e.classList.contains("ovf") || !shown(e)) continue;
      if (e.classList.contains("sep")) {
        if (!any || prevSep) e.classList.add("off");
        else prevSep = e;
      } else { prevSep = null; any = true; }
    }
    prevSep?.classList.add("off");
  }
  function update() {
    if (queued) return;
    queued = true;
    requestAnimationFrame(layout);
  }

  // The menu: the hidden buttons, each with its icon and name; a click presses the button.
  function fillMenu() {
    menu.textContent = "";
    let sep = false;
    for (const e of items()) {
      if (!e.classList.contains("ovf")) continue;
      if (e.classList.contains("sep")) { sep = menu.children.length > 0; continue; }
      if (sep) { menu.appendChild(document.createElement("hr")); sep = false; }
      if (e.classList.contains("me-rt")) {
        // the real-time options: copies that set the real ones
        const copy = e.cloneNode(true);
        copy.querySelectorAll("select").forEach((c, i) => {
          const orig = e.querySelectorAll("select")[i];
          c.value = orig.value;
          c.addEventListener("change", () => { orig.value = c.value; orig.dispatchEvent(new Event("change", { bubbles: true })); });
        });
        menu.appendChild(copy);
        continue;
      }
      const b = document.createElement("button");
      b.type = "button";
      b.setAttribute("role", "menuitem");
      b.title = e.title;
      b.disabled = e.disabled;
      if (e.hasAttribute("aria-pressed")) b.setAttribute("aria-pressed", e.getAttribute("aria-pressed"));
      const icon = e.querySelector("svg")?.cloneNode(true);
      if (icon) b.appendChild(icon);
      b.append(e.querySelector(".lbl")?.textContent || e.getAttribute("aria-label") || "");
      b.addEventListener("click", () => { closeMenu(); e.click(); });
      menu.appendChild(b);
    }
    if (!menu.children.length) closeMenu();
  }
  function openMenu() {
    menu = document.createElement("div");
    menu.className = "more-menu";
    menu.setAttribute("role", "menu");
    document.body.appendChild(menu);
    fillMenu();
    if (!menu) return;
    const r = more.getBoundingClientRect();
    menu.style.top = `${r.bottom + 4}px`;
    menu.style.left = `${Math.max(8, Math.min(r.right - menu.offsetWidth, innerWidth - menu.offsetWidth - 8))}px`;
    more.setAttribute("aria-expanded", "true");
    menu.querySelector("button")?.focus();
  }
  function closeMenu() {
    menu?.remove();
    menu = null;
    more.setAttribute("aria-expanded", "false");
  }
  more.addEventListener("click", () => (menu ? closeMenu() : openMenu()));
  document.addEventListener("pointerdown", (e) => { if (menu && !menu.contains(e.target) && !more.contains(e.target)) closeMenu(); }, true);
  document.addEventListener("keydown", (e) => { if (menu && e.key === "Escape") { e.stopPropagation(); closeMenu(); more.focus(); } }, true);

  // again when the window, the view, or a button (Stop, Live tuning, Real time) changes
  const observer = new MutationObserver(update);
  observer.observe(nav, { subtree: true, childList: true, attributes: true, attributeFilter: ["class", "disabled", "hidden"] });
  observer.observe(document.body, { attributes: true, attributeFilter: ["data-view", "data-split"] });
  window.addEventListener("resize", update);
  update();
  return { update };
})();
let lastCommand = "";
let lastCommandAt = 0;
function fileCommand(cmd) {
  const same = cmd.startsWith("toggle-view") && lastCommand.startsWith("toggle-view");
  if ((same || cmd === lastCommand) && performance.now() - lastCommandAt < 300) return;
  lastCommand = cmd;
  lastCommandAt = performance.now();
  const model = window.NumeraModelEditor;
  // side by side, Save saves the side that was used last
  const diagram = () => model.isOpen() && (!ModelView.isSplit() || lastPane === "model");
  const save = (as) => (diagram() ? model.save(as) : saveNotebook(as));
  if (cmd === "new") newNotebook();
  else if (cmd === "new-script") newScript();
  else if (cmd === "new-model") ModelView.create();
  else if (cmd.startsWith("toggle-view")) ModelView.toggle(cmd.split(":")[1]);
  else if (cmd === "open") openNotebook();
  else if (cmd === "save") save(false);
  else if (cmd === "save-as") save(true);
  else if (cmd === "export") exportDocument();
  else if (cmd === "settings") openSettings();
  else if (cmd === "clear-recent") setRecent([]);
  else if (cmd.startsWith("recent:")) openPath(cmd.slice("recent:".length));
  lastCommandAt = performance.now(); // a question to the user may have taken a while
}
onAppEvent("file-command", fileCommand);
// files the system asked the desktop app to open (a double-clicked .nsim model)
async function openSystemFiles() {
  for (const path of (await TAURI?.core.invoke("take_opened_files").catch(() => [])) || []) openPath(path);
}
onAppEvent("files-opened", openSystemFiles);
openSystemFiles();
window.addEventListener("keydown", (e) => {
  // tabs: Ctrl+PageUp/PageDown, Ctrl+(Shift+)Tab, Ctrl/⌘ Shift [ and ]
  const tabStep =
    e.ctrlKey && !e.altKey && e.key === "PageDown" ? 1 :
    e.ctrlKey && !e.altKey && e.key === "PageUp" ? -1 :
    e.ctrlKey && !e.metaKey && e.key === "Tab" ? (e.shiftKey ? -1 : 1) :
    mod(e) && e.shiftKey && e.code === "BracketRight" ? 1 :
    mod(e) && e.shiftKey && e.code === "BracketLeft" ? -1 : 0;
  if (tabStep) {
    e.preventDefault();
    return cycleTab(tabStep);
  }
  // ⌘. (Ctrl+. elsewhere) stops the running code anywhere in the window
  if (mod(e) && e.key === "." && !e.altKey) {
    e.preventDefault();
    if (!stopRun()) toast("Nothing is running");
    return;
  }
  // find and replace in the notebook or script: Ctrl/⌘ F, Ctrl+H (⌘⌥F on a Mac)
  const findKey = mod(e) && !e.shiftKey && (e.code === "KeyF" || e.key.toLowerCase() === "f" || e.key === "ƒ");
  const replaceKey = (findKey && e.altKey) || (!isMac && e.ctrlKey && !e.shiftKey && !e.altKey && e.key.toLowerCase() === "h");
  if ((findKey || replaceKey) && document.body.dataset.view !== "model" && !e.target.closest?.(".me, .chat, .help")) {
    e.preventDefault();
    showPane("showEditor");
    return Find.open(replaceKey);
  }
  if (e.key === "F3" || (mod(e) && e.key.toLowerCase() === "g" && Find.visible)) {
    // next (Shift: previous) result
    e.preventDefault();
    return Find.visible ? $(`#findBar [data-find="${e.shiftKey ? "prev" : "next"}"]`).click() : Find.open(false);
  }
  if (!mod(e)) return;
  const k = e.key.toLowerCase();
  const S = window.NumeraSettings;
  if (k === "b" && !e.shiftKey && !e.altKey) {
    e.preventDefault();
    return S.set("showSidebar", !S.get("showSidebar"));
  }
  if (k === "j" && !e.shiftKey && !e.altKey) {
    e.preventDefault();
    S.set("showConsole", !S.get("showConsole"));
    if (S.get("showConsole")) $("#consoleInput").focus();
    return;
  }
  if (k === "k" && !e.shiftKey && !e.altKey) {
    e.preventDefault();
    return openPalette();
  }
  if (e.key === "Enter" && e.shiftKey && !e.target.closest?.(".me, .chat, .cell")) {
    e.preventDefault();
    return runAll();
  }
  if (e.key === "," && !e.shiftKey && !e.altKey) {
    e.preventDefault();
    return fileCommand("settings");
  }
  const cmd = k === "s" ? (e.shiftKey ? "save-as" : "save") : k === "o" ? "open" : k === "n" ? (e.shiftKey ? "new-script" : "new") : k === "e" ? "toggle-view" : null;
  if (!cmd) return;
  e.preventDefault();
  fileCommand(cmd);
});
// ---------------------------------------------------------------- command palette
// Every toolbar and menu action, the open tabs and the panels, found by typing (Ctrl/⌘ K).
function paletteCommands() {
  const S = window.NumeraSettings;
  const M = isMac ? "⌘" : "Ctrl+";
  const toggle = (k) => () => S.set(k, !S.get(k));
  const list = [
    ["New notebook", `${M}N`, () => fileCommand("new")],
    ["New script", `${M}⇧N`, () => fileCommand("new-script")],
    ["New block diagram", "", () => fileCommand("new-model")],
    ["Open…", `${M}O`, () => fileCommand("open")],
    ["Save", `${M}S`, () => fileCommand("save")],
    ["Save as…", `${M}⇧S`, () => fileCommand("save-as")],
    ["Export as PDF, ODT or HTML…", "", exportDocument],
    ["Run all cells", `${M}⇧Enter`, runAll],
    ...[
      ["Cell: edit", "Enter", "edit"],
      ["Cell: leave the text (command mode)", "Esc", null],
      ["Cell: run and go to the next", "⇧Enter", "runNext"],
      ["Cell: run and insert a cell below", "⌥Enter", "runInsert"],
      ["Cell: go to the next", "↓ / J", "next"],
      ["Cell: go to the previous", "↑ / K", "prev"],
      ["Cell: insert a code cell above", "A", "above"],
      ["Cell: insert a code cell below", "B", "below"],
      ["Cell: move up", "⌥↑", "up"],
      ["Cell: move down", "⌥↓", "down"],
      ["Cell: make it text", "M", "toText"],
      ["Cell: make it code", "Y", "toCode"],
      ["Cell: delete", "D D", "remove"],
      ["Cell: bring back the deleted cell", "Z", "undelete"],
    ].map(([label, keys, act]) => [label, keys, () => { showNotebook(); const c = currentCell(); if (c) (act ? cellCommands[act] : commandMode)(c); }]),
    ["Restart: clear all variables", "", restart],
    ["Stop the running code", `${M}.`, () => stopRun() || toast("Nothing is running")],
    ["Find in the notebook or script", `${M}F`, () => { showNotebook(); Find.open(false); }],
    ["Find and replace", isMac ? "⌘⌥F" : "Ctrl+H", () => { showNotebook(); Find.open(true); }],
    ["Comment or uncomment lines", `${M}/`, () => { const ta = currentCell() && $(".source", currentCell().el); if (ta && currentCell().kind === "code") Editor.commentToggle(ta, cellLang(currentCell())); }],
    ["Close tab", "", () => closeDoc(nb)],
    ["View: notebook", "", () => ModelView.choose("notebook")],
    ["View: notebook and diagram side by side", "", () => ModelView.choose("both")],
    ["View: block diagram", `${M}E`, () => ModelView.choose("model")],
    ["Show or hide the sidebar", `${M}B`, toggle("showSidebar")],
    ["Show or hide the console", `${M}J`, toggle("showConsole")],
    ["Show or hide the editor", "", toggle("showEditor")],
    ["Show or hide the AI assistant", `${M}⇧L`, () => window.NumeraChat?.toggle()],
    ["Clear the console", "", () => ($("#consoleLog").innerHTML = "")],
    ["Variables", "", () => { S.set("showSidebar", true); showTab("vars"); }],
    ["Files", "", () => { S.set("showSidebar", true); showTab("files"); }],
    ["Settings", "Ctrl/⌘ ,", () => openSettings()],
    ["Connections for live data", "", () => window.NumeraConnections?.open()],
    ["Help and function reference", "F1", () => window.NumeraHelp?.open()],
  ].map(([label, keys, run]) => ({ label, keys, run }));
  for (const d of docs) if (d !== nb) list.push({ label: `Go to ${docName(d)}`, keys: "", run: () => switchTo(d), tab: true });
  return list;
}

function openPalette() {
  if ($(".palette")) return $(".palette input").focus();
  const back = document.activeElement;
  const dlg = document.createElement("div");
  dlg.className = "palette";
  dlg.setAttribute("role", "dialog");
  dlg.setAttribute("aria-label", "Commands");
  dlg.innerHTML = `<div class="palette-box"><input type="text" placeholder="Type a command or the name of an open file…" spellcheck="false" autocomplete="off" aria-label="Command"><ul role="listbox"></ul></div>`;
  document.body.appendChild(dlg);
  const input = $("input", dlg);
  const ul = $("ul", dlg);
  const all = paletteCommands();
  let shown = [];
  let at = 0;
  const close = (restore = true) => {
    dlg.remove();
    if (restore) back?.focus?.();
  };
  const draw = () => {
    const words = input.value.toLowerCase().split(/\s+/).filter(Boolean);
    shown = all.filter((c) => words.every((w) => c.label.toLowerCase().includes(w)));
    if (!words.length) shown.sort((a, b) => (b.tab ? 1 : 0) - (a.tab ? 1 : 0));
    at = Math.min(at, Math.max(0, shown.length - 1));
    ul.innerHTML = shown.length
      ? shown.map((c, i) => `<li role="option" data-i="${i}" aria-selected="${i === at}"><span>${esc(c.label)}</span>${c.keys ? `<kbd>${esc(c.keys)}</kbd>` : ""}</li>`).join("")
      : `<li class="none">No command matches.</li>`;
    ul.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: "nearest" });
  };
  const run = (c) => {
    if (!c) return;
    close(false);
    c.run();
  };
  input.addEventListener("input", () => { at = 0; draw(); });
  input.addEventListener("keydown", (e) => {
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      at = (at + (e.key === "ArrowDown" ? 1 : -1) + shown.length) % Math.max(1, shown.length);
      draw();
    } else if (e.key === "Enter") {
      e.preventDefault();
      run(shown[at]);
    } else if (e.key === "Escape") {
      e.preventDefault();
      close();
    }
  });
  ul.addEventListener("mousedown", (e) => {
    const li = e.target.closest("li[data-i]");
    if (!li) return;
    e.preventDefault();
    run(shown[+li.dataset.i]);
  });
  dlg.addEventListener("mousedown", (e) => { if (e.target === dlg) close(); });
  draw();
  input.focus();
}
$("#btnPalette").addEventListener("click", openPalette);

window.addEventListener("beforeunload", (e) => { if (docs.some((d) => d.dirty) && !TAURI) e.preventDefault(); });

// Closing the desktop app with unsaved work: list it and offer Save, Discard or Cancel.
// (The browser's own question covers `numera web`.)
function unsavedWork() {
  const out = docs.filter((d) => d.dirty).map((d) => ({ name: docName(d), doc: d }));
  const away = ModelView.awayName?.();
  const info = window.NumeraModelEditor.info();
  if (info?.dirty) out.push({ name: `${info.name} (block diagram${info.tabs > 1 ? "s" : ""})`, model: true });
  else if (away && ModelView.awayDirty()) out.push({ name: `${away} (block diagram, in its own window)`, model: true, away: true });
  return out;
}
function askUnsaved(list) {
  return new Promise((resolve) => {
    const d = document.createElement("dialog");
    d.className = "nm-dialog";
    d.innerHTML = `<form method="dialog"><h3>Save your changes before closing?</h3><p>These have changes that are not saved:</p><ul class="unsaved-list"></ul>
      <div class="nm-dialog-buttons"><button value="cancel">Cancel</button><button value="discard">Don’t save</button><button value="save" class="primary">Save</button></div></form>`;
    for (const u of list) d.querySelector("ul").appendChild(Object.assign(document.createElement("li"), { textContent: u.name }));
    d.addEventListener("close", () => { d.remove(); resolve(d.returnValue || "cancel"); });
    document.body.appendChild(d);
    d.showModal();
    d.querySelector("button.primary").focus();
  });
}
// Copies of unsaved work (kernel recovery.rs), every 45 s and when the window loses focus;
// a copy goes once its document is saved or closed. Ids start with this run's own prefix.
const RECOVERY = `r${Date.now().toString(36)}${Math.random().toString(36).slice(2, 6)}`;
const recoveryKept = new Map(); // id -> the text last written
async function autosave() {
  const want = new Map();
  for (const d of docs) {
    if (!d.dirty) continue;
    const cells = d.cells.map((c) => ({ kind: c.kind, source: $(".source", c.el).value }));
    want.set(`${RECOVERY}-nb${d.id}`, { kind: "notebook", name: docName(d), path: d.path || null, format: d.lang ? "c" : d.script ? "script" : "notebook", data: { cells } });
  }
  const ed = window.NumeraModelEditor;
  const copy = ed.hasModel() ? ed.copy() : ModelView.awayCopy();
  if (copy?.model && (copy.dirty || copy.others?.some((o) => o.dirty))) {
    want.set(`${RECOVERY}-models`, { kind: "models", name: copy.path ? copy.path.split(/[\\/]/).pop() : "unsaved block diagram", path: copy.path || null, data: copy });
  }
  for (const [id, entry] of want) {
    const text = JSON.stringify(entry);
    if (recoveryKept.get(id) === text) continue;
    try { await call("recovery_save", { id, ...entry }); recoveryKept.set(id, text); } catch { /* try again next time */ }
  }
  const gone = [...recoveryKept.keys()].filter((id) => !want.has(id));
  if (gone.length) {
    await call("recovery_drop", { ids: gone }).catch(() => {});
    gone.forEach((id) => recoveryKept.delete(id));
  }
}
setInterval(autosave, 45000);
// Whether quitting from the Dock or at logout must ask first (main.rs quit.rs): told every
// second when it changes. With nothing unsaved, copies of work saved since go now, as closing would.
let reportedUnsaved = null;
if (TAURI) setInterval(() => {
  const unsaved = unsavedWork().length > 0;
  if (!unsaved && recoveryKept.size) dropRecovery();
  if (unsaved !== reportedUnsaved) TAURI.core.invoke("set_unsaved", { unsaved }).then(() => (reportedUnsaved = unsaved), () => {});
}, 1000);
window.addEventListener("blur", () => autosave());
async function dropRecovery() {
  await call("recovery_drop", { ids: [...recoveryKept.keys()] }).catch(() => {});
  recoveryKept.clear();
}
// numera web: a page closed without unsaved work leaves no copies
if (!TAURI) window.addEventListener("pagehide", () => { if (!unsavedWork().length) dropRecovery(); });

// What an earlier run left unsaved: offered once at start.
async function offerRecovery() {
  const r = await call("recovery_list").catch(() => null);
  const old = (r?.entries || []).filter((e) => !e.id.startsWith(RECOVERY));
  if (!old.length) return;
  const d = document.createElement("dialog");
  d.className = "nm-dialog";
  d.innerHTML = `<form method="dialog"><h3>Recover unsaved work?</h3><p>Numera closed last time before these were saved:</p><ul class="unsaved-list"></ul>
    <div class="nm-dialog-buttons"><button value="discard">Discard</button><button value="later">Later</button><button value="restore" class="primary">Restore</button></div></form>`;
  for (const e of old) {
    const when = new Date((e.saved || 0) * 1000).toLocaleString();
    d.querySelector("ul").appendChild(Object.assign(document.createElement("li"), { textContent: `${e.name}${e.kind === "models" ? " (block diagram)" : ""} — ${when}` }));
  }
  document.body.appendChild(d);
  const choice = await new Promise((resolve) => { d.addEventListener("close", () => resolve(d.returnValue || "later")); d.showModal(); });
  d.remove();
  if (choice === "later") return;
  if (choice === "restore") {
    for (const e of old) {
      try {
        if (e.kind === "models") {
          window.NumeraModelEditor.importState({ ...e.data, dirty: true });
          ModelView.show("model");
          continue;
        }
        const open = e.path && docs.find((x) => x.path === e.path);
        if (open && !open.dirty) { switchTo(open); loadCells(e.data.cells, e.path, e.format); }
        else openDoc(e.data.cells, e.path, e.format);
        if (e.path) nb.trust = await call("file_trust", { path: e.path }).catch(() => null);
        markDirty(true);
      } catch (err) {
        toast(`Could not restore ${e.name}: ${err}`, true);
      }
    }
  }
  await call("recovery_drop", { ids: old.map((e) => e.id) }).catch(() => {});
  autosave(); // the restored work is unsaved again: keep a copy under this run
}

let closing = false;
async function saveAllForClose(list) {
  for (const u of list.filter((x) => x.doc)) {
    switchTo(u.doc);
    await saveNotebook();
    if (u.doc.dirty) return false; // the save was cancelled or failed
  }
  if (list.some((x) => x.away)) {
    toast("Save the block diagram in its own window, then close Numera again", true);
    return false;
  }
  if (list.some((x) => x.model)) {
    ModelView.show("model");
    await window.NumeraModelEditor.save(false);
    if (window.NumeraModelEditor.info()?.dirty) {
      toast("Some block diagrams are not saved yet: save them, then close Numera again", true);
      return false;
    }
  }
  return true;
}
if (TAURI) {
  TAURI.window.getCurrentWindow().onCloseRequested(async (e) => {
    if (closing) return;
    window.NumeraSession?.remember(); // the diagrams to reopen next time (session.js)
    const list = unsavedWork();
    if (!list.length && !recoveryKept.size) return;
    e.preventDefault();
    if (!list.length) {
      // all saved since the last copy: leave none behind
      closing = true;
      await dropRecovery();
      return TAURI.window.getCurrentWindow().destroy();
    }
    const choice = await askUnsaved(list);
    if (choice === "cancel" || (choice === "save" && !(await saveAllForClose(list)))) return;
    closing = true;
    await dropRecovery(); // saved, or the user chose not to keep it
    TAURI.window.getCurrentWindow().destroy();
  });
}

// Before an update restarts the app (updates.js): code that runs and simulations stop only
// when the user says so (update_busy; the update stops the simulations as their Stop button
// does, after their live outputs send their safe values), then the same question as closing.
function askStopRuns(what) {
  return new Promise((resolve) => {
    const d = document.createElement("dialog");
    d.className = "nm-dialog";
    d.innerHTML = `<form method="dialog"><h3>Stop and restart?</h3><p>Restarting for the update stops:</p><ul class="unsaved-list"></ul><p class="hint"></p>
      <div class="nm-dialog-buttons"><button value="cancel">Cancel</button><button value="stop" class="primary">Stop and Restart</button></div></form>`;
    for (const w of what.items) d.querySelector("ul").appendChild(Object.assign(document.createElement("li"), { textContent: w }));
    d.querySelector(".hint").textContent = what.hint;
    d.addEventListener("close", () => { d.remove(); resolve(d.returnValue === "stop"); });
    document.body.appendChild(d);
    d.showModal();
    d.querySelector('button[value="cancel"]').focus();
  });
}
window.NumeraApp.prepareForRestart = async () => {
  const what = window.NumeraUpdates.runsToStop(await TAURI.core.invoke("update_busy").catch(() => null));
  if (what) {
    if (!(await askStopRuns(what))) return false;
    const b = await TAURI.core.invoke("update_busy").catch(() => null);
    if (b?.code) {
      call("interrupt").catch(() => {});
      for (let i = 0; i < 50 && (await TAURI.core.invoke("update_busy").catch(() => null))?.code; i++) await new Promise((r) => setTimeout(r, 100));
      if ((await TAURI.core.invoke("update_busy").catch(() => null))?.code) {
        toast("The running code did not stop: stop it, then choose Install and Restart again", true);
        return false;
      }
    }
  }
  window.NumeraSession?.remember();
  const list = unsavedWork();
  if (list.length) {
    const choice = await askUnsaved(list);
    if (choice === "cancel" || (choice === "save" && !(await saveAllForClose(list)))) return false;
  }
  closing = true;
  await dropRecovery();
  return true;
};
// The install failed after prepareForRestart: Numera goes on, so closing asks again and the
// unsaved work gets its recovery copies back.
window.NumeraApp.restartFailed = () => {
  closing = false;
  autosave();
};

// ---------------------------------------------------------------- start
(async function start() {
  newNotebook();
  markDirty(false);
  try {
    await loadFunctions();
    // the files that were open last time
    let tabs = null;
    try { tabs = JSON.parse(localStorage.getItem("numera.tabs") || "null"); } catch {}
    for (const p of tabs?.paths || []) await openNotebookAt(p, true);
    const active = docs.find((d) => d.path && d.path === tabs?.active);
    if (active) switchTo(active);
    await window.NumeraSession?.restore(); // the block diagrams that were open (session.js)
    started = true;
    saveTabs();
    offerRecovery(); // unsaved work an earlier run left behind
    // Start in the folder used last time; fall back to the kernel's own folder.
    let last = window.NumeraSettings?.get("startFolder") || null;
    if (!last) try { last = localStorage.getItem("numera.folder"); } catch {}
    if (last) await call("list_dir", { path: last }).then((r) => (files.path = r.path), () => {});
    const tab = rememberedTab();
    if (tab !== "vars") showTab(tab);
    logConsole("info", "Numera ready. Type commands here, or write a notebook above. Press F1 or type doc for help.");
    TAURI?.core.invoke("startup_ready").catch(() => {}); // NUMERA_STARTUP_LOG only
  } catch (e) {
    started = true;
    showPane("showConsole");
    logConsole("err", `Cannot reach the Numera kernel: ${e}`);
  }
})();
