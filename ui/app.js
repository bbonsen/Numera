// Numera desktop UI. Plain JavaScript, no build step.
// Talks to the kernel through `call(cmd, args)`: Tauri's invoke in the desktop app,
// or HTTP in browser mode (`numera web`).
"use strict";

// ---------------------------------------------------------------- backend
const TAURI = window.__TAURI__;
const TOKEN = new URLSearchParams(location.search).get("token") || "";

async function call(cmd, args = {}) {
  if (TAURI) return TAURI.core.invoke("kernel", { cmd, args });
  const r = await fetch(`/api/${cmd}`, {
    method: "POST",
    headers: { "Content-Type": "application/json", "X-Numera-Token": TOKEN },
    body: JSON.stringify(args),
  });
  const j = await r.json();
  if (!r.ok) throw j.error || `request failed (${r.status})`;
  return j;
}

const NB_FILTERS = [{ name: "Numera notebook", extensions: ["nmd", "md"] }];
const SCRIPT_FILTERS = [{ name: "Numera script (code only)", extensions: ["nm", "m"] }];
const OPEN_FILTERS = [
  { name: "Notebook, script or block diagram", extensions: ["nmd", "md", "nm", "m", "json"] },
  ...NB_FILTERS,
  ...SCRIPT_FILTERS,
  { name: "Block diagram", extensions: ["json"] },
];
// Code-only scripts (.nm, .m): `%%` lines split them into sections, no text cells.
const isScriptPath = (p) => /\.(nm|m)$/i.test(p || "");

async function pickOpenPath() {
  if (TAURI) return TAURI.dialog.open({ multiple: false, directory: false, filters: OPEN_FILTERS });
  return prompt("Path of the notebook (.nmd), script (.nm) or block diagram (.nmodel.json) to open:", "examples/paper.nmd");
}
async function pickSavePath(defaultPath, filters = NB_FILTERS) {
  if (TAURI) return TAURI.dialog.save({ defaultPath, filters });
  return prompt("Save to path:", defaultPath);
}
function setWindowTitle(t) {
  document.title = t;
  if (TAURI?.window) TAURI.window.getCurrentWindow().setTitle(t).catch(() => {});
}

// ---------------------------------------------------------------- helpers
const $ = (s, el = document) => el.querySelector(s);
const esc = (s) => s.replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);
const isMac = navigator.platform.toUpperCase().includes("MAC");
const mod = (e) => (isMac ? e.metaKey : e.ctrlKey);

function toast(msg, isError = false) {
  const t = document.createElement("div");
  t.className = "toast" + (isError ? " error" : "");
  t.textContent = msg;
  document.body.appendChild(t);
  setTimeout(() => t.remove(), isError ? 5000 : 2200);
}

let busy = 0;
function setBusy(delta) {
  busy += delta;
  $("#status").classList.toggle("busy", busy > 0);
  $("#statusText").textContent = busy > 0 ? "Running…" : "Ready";
}

// One request at a time, in order, so cells and console never interleave.
let queue = Promise.resolve();
function run(code) {
  const p = queue.then(async () => {
    setBusy(1);
    try {
      const r = await call("eval", { code });
      renderVariables(r.variables);
      if (filesVisible()) listFiles();
      return r;
    } finally {
      setBusy(-1);
    }
  });
  queue = p.catch(() => {});
  return p;
}

// ---------------------------------------------------------------- syntax highlighting
const KEYWORDS = new Set(["if", "elseif", "else", "end", "for", "while", "function", "break", "continue", "return", "endif", "endfor", "endwhile", "endfunction"]);
let FUNCTIONS = new Set();

function highlight(src) {
  const re = /(%[^\n]*|#[^\n]*)|("(?:[^"\\\n]|\\.)*"?)|((?:\b\d+\.?\d*|\.\d+)(?:[eE][+-]?\d+)?)|([A-Za-z_]\w*)|('[^'\n]*'?)|([\s\S])/g;
  let out = "";
  let prev = "";
  for (const m of src.matchAll(re)) {
    const [tok, com, dstr, num, id, sstr] = m;
    if (com) out += `<span class="tok-com">${esc(com)}</span>`;
    else if (dstr) out += `<span class="tok-str">${esc(dstr)}</span>`;
    else if (num) out += `<span class="tok-num">${esc(num)}</span>`;
    else if (id) out += KEYWORDS.has(id) ? `<span class="tok-kw">${id}</span>` : FUNCTIONS.has(id) ? `<span class="tok-fn">${id}</span>` : id;
    else if (sstr) {
      // ' after a value is a transpose, otherwise a string
      if (/[\w)\]'.]$/.test(prev)) { out += "'"; prev = "'"; const rest = sstr.slice(1); out += highlight(rest); prev = rest.slice(-1) || prev; continue; }
      out += `<span class="tok-str">${esc(sstr)}</span>`;
    } else out += esc(tok);
    if (!/\s/.test(tok)) prev = tok;
  }
  return out;
}

// ---------------------------------------------------------------- notebook model
const nb = {
  path: null,
  cells: [], // { id, kind: "code"|"markdown", el, output, error, figures, count }
  dirty: false,
  selected: null,
  counter: 0,
};
let nextId = 1;

function fileName() {
  return nb.path ? nb.path.split(/[\\/]/).pop() : nb.script ? "Untitled.nm" : "Untitled.nmd";
}
function markDirty(d = true) {
  nb.dirty = d;
  $("#docTitle").textContent = fileName();
  $("#docTitle").classList.toggle("dirty", d);
  setWindowTitle(`${d ? "● " : ""}${fileName()} — Numera`);
}

function cellIndex(cell) {
  return nb.cells.indexOf(cell);
}

function createCell(kind, source = "") {
  const el = $("#cellTemplate").content.firstElementChild.cloneNode(true);
  const cell = { id: nextId++, kind, el, output: "", error: null, figures: [], count: null };
  const ta = $(".source", el);
  ta.value = source;
  ta.addEventListener("input", () => { syncEditor(cell); markDirty(); });
  ta.addEventListener("keydown", (e) => onCellKey(e, cell));
  ta.addEventListener("focus", () => select(cell));
  el.addEventListener("mousedown", () => select(cell));
  $(".run", el).addEventListener("click", () => runCell(cell));
  $(".rendered", el).addEventListener("dblclick", () => editMarkdown(cell, true));
  el.querySelectorAll(".cell-tools button").forEach((b) => b.addEventListener("click", (e) => { e.stopPropagation(); cellAction(cell, b.dataset.act); }));
  setKind(cell, kind);
  return cell;
}

function setKind(cell, kind) {
  cell.kind = kind;
  cell.el.classList.toggle("code", kind === "code");
  cell.el.classList.toggle("markdown", kind === "markdown");
  $('[data-act="toggle"]', cell.el).textContent = kind === "code" ? "→ Text" : "→ Code";
  $(".source", cell.el).placeholder = kind === "code" ? "Write Numera code — Shift+Enter to run" : "Write text: # Heading, *italic*, $x^2$, $$\\int f\\,dx$$";
  syncEditor(cell);
  if (kind === "markdown") renderMarkdown(cell);
  else renderOutputs(cell);
}

function syncEditor(cell) {
  const ta = $(".source", cell.el);
  const hl = $(".highlight", cell.el);
  const text = ta.value;
  // trailing newline keeps the overlay the same height as the textarea
  hl.innerHTML = (cell.kind === "code" ? highlight(text) : esc(text)) + "\n";
}

async function renderMarkdown(cell) {
  const src = $(".source", cell.el).value;
  const target = $(".rendered", cell.el);
  if (!src.trim()) { target.innerHTML = ""; return; }
  try {
    const { html } = await call("render_markdown", { text: src });
    target.innerHTML = html;
    if (window.katex) {
      target.querySelectorAll(".math").forEach((m) => {
        try { katex.render(m.textContent, m, { displayMode: m.classList.contains("math-display"), throwOnError: false }); } catch {}
      });
    }
  } catch (e) {
    target.textContent = src;
  }
}

function editMarkdown(cell, on) {
  if (cell.kind !== "markdown") return;
  cell.el.classList.toggle("editing", on);
  if (on) { syncEditor(cell); $(".source", cell.el).focus(); }
  else renderMarkdown(cell);
}

function renderOutputs(cell) {
  const box = $(".outputs", cell.el);
  box.innerHTML = "";
  if (cell.kind !== "code") return;
  if (cell.output.trim()) {
    const pre = document.createElement("pre");
    pre.textContent = cell.output.replace(/\n+$/, "");
    box.appendChild(pre);
  }
  if (cell.error) {
    const pre = document.createElement("pre");
    pre.className = "error";
    pre.textContent = cell.error;
    box.appendChild(pre);
  }
  cell.figures.forEach((svg, i) => {
    const f = document.createElement("figure");
    f.innerHTML = svg; // produced by Numera's own SVG renderer
    box.appendChild(f);
    // figures from this session can be zoomed, panned and read (figures.js)
    Figures.attach(f, cell.figureIds && cell.figureIds[i], call, (s) => { cell.figures[i] = s; });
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
  renderNotebook();
  markDirty();
}

async function runCell(cell) {
  if (cell.kind === "markdown") { editMarkdown(cell, false); return true; }
  const code = $(".source", cell.el).value;
  cell.el.classList.add("running");
  try {
    const r = await run(code);
    cell.count = ++nb.counter;
    cell.output = r.output;
    cell.error = r.error ? r.error.message : null;
    cell.figures = r.figures;
    cell.figureIds = r.figure_ids || [];
    renderOutputs(cell);
    return !r.error;
  } catch (e) {
    cell.error = String(e);
    renderOutputs(cell);
    return false;
  } finally {
    cell.el.classList.remove("running");
  }
}

async function runAll() {
  for (const cell of nb.cells) {
    if (cell.kind === "markdown") continue;
    const ok = await runCell(cell);
    if (!ok) {
      select(cell);
      cell.el.scrollIntoView({ block: "center", behavior: "smooth" });
      toast("Stopped: a cell has an error", true);
      return;
    }
  }
}

function onCellKey(e, cell) {
  const ta = e.target;
  if (e.key === "Enter" && e.shiftKey) {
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
  } else if (e.key === "Escape") {
    if (cell.kind === "markdown") editMarkdown(cell, false);
    ta.blur();
  } else if (e.key === "Tab" && !e.shiftKey) {
    e.preventDefault();
    const { selectionStart: s, selectionEnd: en } = ta;
    ta.setRangeText("  ", s, en, "end");
    syncEditor(cell);
    markDirty();
  }
}

// ---------------------------------------------------------------- files
function cellsForSave() {
  return nb.cells.map((c) => ({ kind: c.kind, source: $(".source", c.el).value }));
}

function setScriptMode(on) {
  nb.script = on;
  document.body.classList.toggle("script-mode", on);
}

function loadCells(cells, path, format = isScriptPath(path) ? "script" : "notebook") {
  setScriptMode(format === "script");
  nb.cells = cells.map((c) => createCell(c.kind, c.source));
  if (!nb.cells.length) nb.cells.push(createCell("code"));
  nb.path = path;
  nb.counter = 0;
  nb.selected = null;
  renderNotebook();
  markDirty(false);
}

function newNotebook() {
  if (nb.dirty && !confirm("Discard unsaved changes?")) return;
  loadCells(
    [
      { kind: "markdown", source: "# Untitled\n\nWrite text and math here — for example $E = mc^2$." },
      { kind: "code", source: "x = linspace(0, 2*pi, 200);\nplot(x, sin(x), \"title\", \"A first plot\")" },
    ],
    null,
  );
}

function newScript() {
  if (nb.dirty && !confirm("Discard unsaved changes?")) return;
  loadCells(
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
  if (!path) return;
  // block diagrams open in the model editor (model-editor.js)
  if (window.NumeraModelEditor?.isModelPath(path)) return window.NumeraModelEditor.open(path);
  if (nb.dirty && !confirm("Discard unsaved changes?")) return;
  try {
    const r = await call("open_notebook", { path });
    loadCells(r.cells, r.path, r.format);
    if (filesVisible()) listFiles();
  } catch (e) {
    toast(String(e), true);
  }
}

async function saveNotebook(saveAs = false) {
  let path = nb.path;
  if (!path || saveAs) {
    path = await pickSavePath(fileName(), nb.script ? [...SCRIPT_FILTERS, ...NB_FILTERS] : [...NB_FILTERS, ...SCRIPT_FILTERS]);
    if (!path) return;
    if (!/\.(nmd|md|nm|m)$/i.test(path)) path += nb.script ? ".nm" : ".nmd";
    const toScript = isScriptPath(path);
    if (toScript && !nb.script && nb.cells.some((c) => c.kind === "markdown") &&
        !confirm("Scripts hold code only: text cells will be saved as % comments. Continue?")) return;
  }
  try {
    await call("save_notebook", { path, cells: cellsForSave() });
    nb.path = path;
    if (isScriptPath(path) !== !!nb.script) {
      // switched format: reopen so the cells match what is on disk
      const r = await call("open_notebook", { path });
      loadCells(r.cells, r.path, r.format);
    }
    markDirty(false);
    toast(`Saved ${fileName()}`);
    if (filesVisible()) listFiles();
  } catch (e) {
    toast(String(e), true);
  }
}

const EXPORT_FILTERS = [
  { name: "PDF document", extensions: ["pdf"] },
  { name: "OpenDocument text (LibreOffice, Word)", extensions: ["odt"] },
  { name: "Web page", extensions: ["html"] },
];

// Export the notebook with its current results; the file extension picks the format.
async function exportDocument() {
  const stem = fileName().replace(/\.(nmd|md|nm|m)$/i, "");
  let path = await pickSavePath(stem + ".pdf", EXPORT_FILTERS);
  if (!path) return;
  if (!/\.(pdf|odt|html?)$/i.test(path)) path += ".pdf";
  const cells = nb.cells.map((c) => ({ kind: c.kind, source: $(".source", c.el).value, output: c.output, error: c.error, figures: c.figures }));
  const unrun = nb.cells.filter((c) => c.kind === "code" && c.count == null && $(".source", c.el).value.trim()).length;
  try {
    toast(`Exporting ${path.split(/[\\/]/).pop()}…`);
    await call("export_document", { path, title: stem, cells, include_code: window.NumeraSettings?.get("exportCode") ?? true });
    toast(`Exported ${path.split(/[\\/]/).pop()}` + (unrun ? ` (${unrun} cell${unrun > 1 ? "s were" : " was"} not run, so without results)` : ""));
  } catch (e) {
    toast(String(e), true);
  }
}

async function restart() {
  await call("reset");
  nb.counter = 0;
  nb.cells.forEach((c) => { c.count = null; renderOutputs(c); });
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
  [/\.nmodel\.json$/i, "◇", "model"],
  [/\.(nmd|md)$/i, "▤", "notebook"],
  [/\.(nm|m)$/i, "ƒ", "script"],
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
  if (kind === "model")
    return window.NumeraModelEditor
      ? { label: "double-click to open it in the block editor", run: () => window.NumeraModelEditor.open(joinPath(files.path, f.name)) }
      : {
          label: "double-click to simulate and plot",
          run: () => consoleRun(`[t, y] = simulate(${quoteStr(f.name)}); plot(t, y, "title", ${quoteStr(f.name.replace(/\.nmodel\.json$/i, ""))})`),
        };
  return { label: "no viewer for this file type yet", run: () => toast(`Numera has no viewer for ${f.name} yet`) };
}

function openEntry(f) {
  if (f.kind === "dir") listFiles(joinPath(files.path, f.name));
  else fileAction(f).run();
}

async function openNotebookAt(path) {
  if (nb.dirty && !confirm("Discard unsaved changes?")) return;
  try {
    const r = await call("open_notebook", { path });
    loadCells(r.cells, r.path, r.format);
    if (filesVisible()) listFiles();
  } catch (e) {
    toast(String(e), true);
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

function showTab(name) {
  if (!document.getElementById(`panel-${name}`)) name = "vars";
  document.querySelectorAll(".tab").forEach((x) => { x.classList.toggle("active", x.dataset.tab === name); x.setAttribute("aria-selected", x.dataset.tab === name); });
  document.querySelectorAll(".sidebar .panel").forEach((p) => p.classList.toggle("hidden", p.id !== `panel-${name}`));
  try { localStorage.setItem("numera.tab", name); } catch {}
  if (name === "files") listFiles(files.path || undefined);
}
document.querySelectorAll(".tab").forEach((t) => t.addEventListener("click", () => showTab(t.dataset.tab)));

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
    window.NumeraHelp.open(doc[1] ? doc[1] : undefined);
    return;
  }
  history.push(code);
  histPos = history.length;
  consoleChain = consoleChain.then(() => consoleRunNow(code));
}

async function consoleRunNow(code) {
  logConsole("in", code);
  try {
    const r = await run(code);
    if (r.output) logConsole("out", r.output.replace(/\n+$/, ""));
    if (r.error) logConsole("err", r.error.message);
    r.figures.forEach((svg, i) => {
      const d = document.createElement("div");
      d.innerHTML = svg;
      $("#consoleLog").appendChild(d);
      Figures.attach(d, r.figure_ids && r.figure_ids[i], call);
    });
    $("#consoleLog").scrollTop = $("#consoleLog").scrollHeight;
  } catch (e) {
    logConsole("err", String(e));
  }
}

const cin = $("#consoleInput");
function autosizeConsole() {
  cin.style.height = "auto";
  cin.style.height = cin.scrollHeight + "px";
}
cin.addEventListener("input", autosizeConsole);
cin.addEventListener("keydown", (e) => {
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
$("#btnClearConsole").addEventListener("click", () => ($("#consoleLog").innerHTML = ""));

// console resize
$("#splitter").addEventListener("mousedown", (e) => {
  e.preventDefault();
  const move = (ev) => {
    const h = Math.min(Math.max(window.innerHeight - ev.clientY - 3, 80), window.innerHeight - 200);
    document.documentElement.style.setProperty("--console-h", h + "px");
  };
  const up = () => {
    window.removeEventListener("mousemove", move);
    window.removeEventListener("mouseup", up);
    if (window.NumeraSettings?.get("rememberConsole")) {
      try { localStorage.setItem("numera.consoleHeight", getComputedStyle(document.documentElement).getPropertyValue("--console-h").trim()); } catch {}
    }
  };
  window.addEventListener("mousemove", move);
  window.addEventListener("mouseup", up);
});

// ---------------------------------------------------------------- toolbar & shortcuts
$("#btnNew").addEventListener("click", newNotebook);
$("#btnNewScript").addEventListener("click", newScript);
$("#btnOpen").addEventListener("click", openNotebook);
$("#btnSave").addEventListener("click", () => saveNotebook(false));
$("#btnExport").addEventListener("click", exportDocument);
$("#btnRunAll").addEventListener("click", runAll);
$("#btnRestart").addEventListener("click", restart);
$("#btnHelp").addEventListener("click", () => window.NumeraHelp?.open());
window.NumeraHelp?.onRun((code) => consoleRun(code.trim()));

// for the Settings tab (settings.js)
window.NumeraApp = {
  currentFolder: async () => files.path || (await call("list_dir", {}).catch(() => ({}))).path || "",
  pickFolder: TAURI ? () => TAURI.dialog.open({ directory: true, multiple: false }) : null,
};
window.addEventListener("keydown", (e) => {
  if (!mod(e)) return;
  const k = e.key.toLowerCase();
  if (k === "s") { e.preventDefault(); saveNotebook(e.shiftKey); }
  else if (k === "o") { e.preventDefault(); openNotebook(); }
  else if (k === "n") { e.preventDefault(); e.shiftKey ? newScript() : newNotebook(); }
});
window.addEventListener("beforeunload", (e) => { if (nb.dirty && !TAURI) e.preventDefault(); });

// ---------------------------------------------------------------- start
(async function start() {
  newNotebook();
  markDirty(false);
  try {
    await loadFunctions();
    // Start in the folder used last time; fall back to the kernel's own folder.
    let last = window.NumeraSettings?.get("startFolder") || null;
    if (!last) try { last = localStorage.getItem("numera.folder"); } catch {}
    if (last) await call("list_dir", { path: last }).then((r) => (files.path = r.path), () => {});
    let tab = "vars";
    try { tab = localStorage.getItem("numera.tab") || "vars"; } catch {}
    if (tab !== "vars") showTab(tab);
    logConsole("info", "Numera ready. Type commands here, or write a notebook above. Press F1 or type doc for help.");
  } catch (e) {
    logConsole("err", `Cannot reach the Numera kernel: ${e}`);
  }
})();
