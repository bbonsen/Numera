// The dashboard of a block diagram: widgets on a grid that show signals while a simulation
// runs (dial, bar, number, LED, scope) and widgets that change it (knob, slider, switch, push
// button, number entry). Stored in the model as `dashboard: { widgets: [...] }`, so it is
// saved, undone and copied with the diagram. model-editor.js gives it the values and applies
// the controls (see `create`); the parts without a page are tested in ui/tests/dashboard.test.mjs.
//
// A widget: { id, type, x, y, w, h (grid cells, 12 columns), label?,
//   signal?: "block" | "block:port" (inside subsystems "sub__block"), element? (1-based),
//   block?, param?: a number parameter of a block that a control sets,
//   min?, max?, step?, unit?, digits?, zones?: [{ from?, to?, color }],
//   color?, threshold? (LED), scope? (the scope block a scope widget shows),
//   on?, off? (switch and push button values) }
(function (root) {
  "use strict";

  const COLS = 12;
  const ROW = 56; // px per grid row
  const GAP = 10;

  const TYPES = {
    dial: { kind: "show", label: "Dial", w: 3, h: 3, about: "a needle on a scale" },
    bar: { kind: "show", label: "Bar", w: 2, h: 3, about: "a level or bar that fills with the value" },
    number: { kind: "show", label: "Number", w: 2, h: 2, about: "the value as a number" },
    led: { kind: "show", label: "LED", w: 2, h: 2, about: "a light that is on above a threshold" },
    scope: { kind: "show", label: "Scope", w: 6, h: 4, about: "the live plot of a scope block" },
    knob: { kind: "control", label: "Knob", w: 2, h: 3, about: "a rotary knob" },
    slider: { kind: "control", label: "Slider", w: 4, h: 1, about: "a slider" },
    switch: { kind: "control", label: "Switch", w: 2, h: 1, about: "on or off" },
    button: { kind: "control", label: "Push button", w: 2, h: 1, about: "on while pressed" },
    entry: { kind: "control", label: "Number entry", w: 2, h: 1, about: "type a value" },
    text: { kind: "text", label: "Text", w: 4, h: 1, about: "a heading or a note" },
  };

  const COLORS = { green: "#2f9e44", yellow: "#f2c94c", orange: "#f08c00", red: "#e03131", blue: "#3b5bdb", gray: "#868e96", grey: "#868e96" };

  // ---------------------------------------------------------------- values and zones
  const num = (v) => (typeof v === "number" ? v : Number(v));
  const finite = (v) => typeof v === "number" && Number.isFinite(v);

  /** The range of a widget: its own, or 0 to 1 (0 to 100 for a dial or bar without one). */
  function rangeOf(w) {
    const lo = finite(w.min) ? w.min : 0;
    let hi = finite(w.max) ? w.max : w.type === "dial" || w.type === "bar" ? 100 : 1;
    if (!(hi > lo)) hi = lo + 1;
    return [lo, hi];
  }
  /** Where v is on [lo, hi], from 0 to 1. */
  function frac(v, lo, hi) {
    if (!finite(v)) return 0;
    return Math.min(1, Math.max(0, (v - lo) / (hi - lo)));
  }
  /** The value shown as text: `digits` decimals (default: as needed), its unit after it. */
  function fmtValue(v, w = {}) {
    if (v == null || (typeof v === "number" && Number.isNaN(v))) return "–";
    if (!finite(v)) return v > 0 ? "∞" : "−∞";
    let s;
    if (Number.isInteger(w.digits) && w.digits >= 0) s = v.toFixed(Math.min(w.digits, 12));
    else {
      const a = Math.abs(v);
      s = a !== 0 && (a >= 1e6 || a < 1e-3) ? v.toExponential(3) : String(Number(v.toPrecision(5)));
    }
    s = s.replace(/^-/, "−");
    return w.unit ? `${s} ${w.unit}` : s;
  }
  const cssColor = (c) => COLORS[String(c || "").toLowerCase()] || (/^#[0-9a-f]{3,8}$/i.test(c || "") ? c : null);
  /** The colour of the zone v is in (the last zone that holds it), or null. */
  function zoneColor(v, zones) {
    if (!finite(v)) return null;
    let c = null;
    for (const z of zones || []) {
      if ((!finite(z.from) || v >= z.from) && (!finite(z.to) || v <= z.to)) c = cssColor(z.color) || c;
    }
    return c;
  }
  /** Zones written as `70..90 yellow; 90.. red` (one per line or after `;`; an open end is
   *  unbounded). Throws on a mistake. */
  function parseZones(text) {
    const out = [];
    for (const part of String(text || "").split(/[;\n]/).map((s) => s.trim()).filter(Boolean)) {
      const m = part.match(/^(-?[\d.eE+-]*)\s*\.\.\s*(-?[\d.eE+-]*)\s+(\S+)$/);
      if (!m) throw new Error(`write a zone as "from..to colour", such as "90.. red" (not "${part}")`);
      const z = {};
      if (m[1] !== "") { z.from = Number(m[1]); if (!Number.isFinite(z.from)) throw new Error(`not a number: ${m[1]}`); }
      if (m[2] !== "") { z.to = Number(m[2]); if (!Number.isFinite(z.to)) throw new Error(`not a number: ${m[2]}`); }
      if (!cssColor(m[3])) throw new Error(`not a colour: ${m[3]} (green, yellow, orange, red, blue, gray or #rrggbb)`);
      z.color = m[3].toLowerCase();
      out.push(z);
    }
    return out;
  }
  const zonesText = (zones) => (zones || []).map((z) => `${finite(z.from) ? z.from : ""}..${finite(z.to) ? z.to : ""} ${z.color}`).join("; ");

  /** The number a widget shows of a value that may be a vector (its `element`, default 1). */
  function pick(v, w) {
    if (Array.isArray(v)) return v.length ? num(v[Math.min(v.length, Math.max(1, w.element || 1)) - 1]) : null;
    return v == null ? null : num(v);
  }

  // ---------------------------------------------------------------- the grid
  const overlap = (a, b) => a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;
  /** A free place for a w × h widget among `widgets`: the first row from the top, then left. */
  function freeSpot(widgets, w, h, cols = COLS) {
    w = Math.min(w, cols);
    for (let y = 0; y < 1000; y++) {
      for (let x = 0; x + w <= cols; x++) {
        const r = { x, y, w, h };
        if (!widgets.some((o) => overlap(r, o))) return { x, y };
      }
    }
    return { x: 0, y: 0 };
  }
  /** A widget kept on the grid: whole cells, at least 1 × 1, inside the columns. */
  function clampBox(b, cols = COLS) {
    const w = Math.max(1, Math.min(cols, Math.round(b.w || 1)));
    const h = Math.max(1, Math.min(40, Math.round(b.h || 1)));
    return { x: Math.max(0, Math.min(cols - w, Math.round(b.x || 0))), y: Math.max(0, Math.round(b.y || 0)), w, h };
  }
  /** Where each widget goes with `cols` columns: as placed on 12; on fewer (a narrow window)
   *  they keep their reading order and their height, each at least half as wide as the window
   *  (so that a dial stays readable), packed from the top. */
  function layout(widgets, cols = COLS) {
    if (cols >= COLS) return widgets.map((w) => clampBox(w));
    const order = widgets.map((w, i) => [w, i]).sort((a, b) => (a[0].y - b[0].y) || (a[0].x - b[0].x) || (a[1] - b[1]));
    const placed = new Array(widgets.length);
    const taken = [];
    for (const [w, i] of order) {
      const bw = Math.min(cols, Math.max(Math.ceil(cols / 2), Math.round((clampBox(w).w * cols) / COLS)));
      const bh = clampBox(w).h;
      const at = freeSpot(taken, bw, bh, cols);
      const box = { x: at.x, y: at.y, w: bw, h: bh };
      taken.push(box);
      placed[i] = box;
    }
    return placed;
  }
  /** Columns for a width in pixels: 12 when there is room, else fewer (at least 2). */
  const colsFor = (px) => (px >= 720 ? COLS : Math.max(2, Math.min(COLS, Math.floor((px + GAP) / 80))));

  /** A new widget of `type`, placed in a free spot. */
  /** A new widget at a free spot of `widgets` (its page), with an id not used by `taken`
   *  (all widgets of the dashboard, every page). */
  function newWidget(type, widgets, extra = {}, taken = widgets) {
    const t = TYPES[type];
    if (!t) throw new Error(`no widget type ${type}`);
    const at = freeSpot(widgets, t.w, t.h);
    const w = { id: freeId(taken), type, x: at.x, y: at.y, w: t.w, h: t.h, ...extra };
    if (type === "switch" || type === "button") Object.assign(w, { on: 1, off: 0 }, extra);
    if (type === "text") Object.assign(w, { text: "Heading", style: "heading" }, extra);
    return w;
  }
  function freeId(taken) {
    let n = 1;
    while (taken.some((w) => w.id === `w${n}`)) n++;
    return `w${n}`;
  }

  // ---------------------------------------------------------------- pages
  // One page: `{ widgets }`, as before pages existed (older files stay as they are). More:
  // `{ pages: [{ name, widgets }] }`. Widget ids are unique over all pages.
  /** The pages: `{ name, widgets }` each; the widgets arrays are the dashboard's own. */
  function pagesOf(dash) {
    if (Array.isArray(dash?.pages) && dash.pages.length) return dash.pages;
    return [{ name: "", widgets: dash?.widgets || [] }];
  }
  const pageName = (dash, i) => pagesOf(dash)[i]?.name || `Page ${i + 1}`;
  const allWidgets = (dash) => pagesOf(dash).flatMap((p) => p.widgets || []);
  const pageIndex = (dash, i) => Math.max(0, Math.min(pagesOf(dash).length - 1, i | 0));
  /** The widgets array of page i (to change in place). */
  function pageWidgets(dash, i) {
    if (!Array.isArray(dash.pages) || !dash.pages.length) return (dash.widgets ??= []);
    const p = dash.pages[pageIndex(dash, i)];
    return (p.widgets ??= []);
  }
  /** The page that has widget id, or -1. */
  const pageOf = (dash, id) => pagesOf(dash).findIndex((p) => (p.widgets || []).some((w) => w.id === id));
  /** Add a page at the end; returns its index. */
  function addPage(dash, name) {
    if (!Array.isArray(dash.pages) || !dash.pages.length) {
      dash.pages = [{ name: "Page 1", widgets: dash.widgets || [] }];
      delete dash.widgets;
    }
    dash.pages.push({ name: name || `Page ${dash.pages.length + 1}`, widgets: [] });
    return dash.pages.length - 1;
  }
  /** Remove page i with its widgets; one page left with no name of its own: back to `{ widgets }`. */
  function removePage(dash, i) {
    if (!Array.isArray(dash.pages) || dash.pages.length < 2) return;
    dash.pages.splice(pageIndex(dash, i), 1);
    tidyPages(dash);
  }
  /** Move page i by d (-1 or 1). */
  function movePage(dash, i, d) {
    const j = i + d;
    if (!Array.isArray(dash.pages) || j < 0 || j >= dash.pages.length) return i;
    [dash.pages[i], dash.pages[j]] = [dash.pages[j], dash.pages[i]];
    return j;
  }
  function tidyPages(dash) {
    if (Array.isArray(dash.pages) && dash.pages.length === 1 && /^(Page 1)?$/.test(dash.pages[0].name || "")) {
      dash.widgets = dash.pages[0].widgets || [];
      delete dash.pages;
    }
  }
  /** Does the dashboard hold nothing (no widgets, one page)? Then the model needs no key. */
  const isEmpty = (dash) => !dash || (!allWidgets(dash).length && !(Array.isArray(dash.pages) && dash.pages.length > 1));

  // ---------------------------------------------------------------- copy and paste
  const CLIP_MARK = "numera-widgets";
  /** The clipboard text for widgets (JSON, marked as ours). */
  const clipOf = (list) => ({ [CLIP_MARK]: 1, widgets: JSON.parse(JSON.stringify(list)) });
  /** Paste widgets onto page i: new ids, each at its own place if free, else at a free spot.
   *  Returns the new widgets. */
  function pasteWidgets(dash, i, list, cols = COLS) {
    const page = pageWidgets(dash, i);
    const made = [];
    for (const src of list || []) {
      if (!TYPES[src?.type]) continue;
      const w = { ...JSON.parse(JSON.stringify(src)), id: freeId(allWidgets(dash)) };
      const box = clampBox(w, cols);
      Object.assign(w, page.some((o) => overlap(o, box)) ? { ...box, ...freeSpot(page, box.w, box.h, cols) } : box);
      page.push(w);
      made.push(w);
    }
    return made;
  }

  // ---------------------------------------------------------------- signals in a run
  const SINKS = new Set(["scope", "xy_scope", "to_workspace", "to_file", "display", "led"]);
  /** Does the model record its sinks only (a scope, display… anywhere, or a top-level outport)?
   *  Without any, the simulator records every block output. */
  function hasSinks(model) {
    const inside = (d) => (d.blocks || []).some((b) => SINKS.has(b.type) || (b.type === "subsystem" && inside(b)));
    return (model.blocks || []).some((b) => b.type === "outport") || inside(model);
  }
  /** The block a flattened id names ("sub__gain"), with the diagram it is in. */
  function findBlock(model, flat) {
    const parts = String(flat).split("__");
    let d = model;
    for (let i = 0; i < parts.length - 1; i++) {
      d = (d.blocks || []).find((b) => b.id === parts[i]);
      if (!d) return null;
      if (d.type === "library_block") d = d.copy;
      if (!d) return null;
    }
    const b = (d.blocks || []).find((x) => x.id === parts[parts.length - 1]);
    return b ? { block: b, diagram: d } : null;
  }
  const splitSig = (sig) => {
    const m = String(sig || "").match(/^(.*?)(?::(\d+))?$/);
    return { id: m[1], port: m[2] ? Number(m[2]) : 1 };
  };
  /** The model to simulate for a dashboard, and where each widget's value will be.
   *  With sinks in the model, each shown signal gets a hidden display block wired to it
   *  (`nm_dash_k`, in the signal's own diagram), and the value is that display's (`key` in the
   *  run's `values`). Without sinks every output is recorded already: then the value is the
   *  recorded signal `name` (`id`, or `id:p` for a block with several outputs, `[k]` per element).
   *  `outputsOf(block)` gives a block's number of outputs. Returns `{ model, where }`, with
   *  `where[widget id] = { key } | { name }`; the model is the same object when nothing is added. */
  function probeModel(model, outputsOf = () => 1) {
    const widgets = allWidgets(model.dashboard).filter((w) => w.signal && TYPES[w.type]?.kind === "show" && w.type !== "scope");
    const where = {};
    if (!widgets.length) return { model, where };
    if (!hasSinks(model)) {
      for (const w of widgets) {
        const { id, port } = splitSig(w.signal);
        const f = findBlock(model, id);
        if (!f) continue;
        where[w.id] = { name: outputsOf(f.block) > 1 ? `${id}:${port}` : id };
      }
      return { model, where };
    }
    const copy = JSON.parse(JSON.stringify(model));
    const bySig = new Map();
    let k = 0;
    for (const w of widgets) {
      const { id, port } = splitSig(w.signal);
      const sig = `${id}:${port}`;
      if (!bySig.has(sig)) {
        const f = findBlock(copy, id);
        if (!f) continue;
        const parts = id.split("__");
        const prefix = parts.slice(0, -1).map((p) => `${p}__`).join("");
        let pid;
        do pid = `nm_dash_${++k}`; while ((f.diagram.blocks || []).some((b) => b.id === pid));
        f.diagram.blocks.push({ id: pid, type: "display" });
        f.diagram.connections = f.diagram.connections || [];
        f.diagram.connections.push([port > 1 ? `${parts[parts.length - 1]}:${port}` : parts[parts.length - 1], pid]);
        bySig.set(sig, `${prefix}${pid}`);
      }
      where[w.id] = { key: bySig.get(sig) };
    }
    return { model: copy, where };
  }
  /** A widget's value from a run's `values` (display blocks) or recorded `signals`
   *  (whole histories: the last value; or `signal_values` from a poll: the last values). */
  function valueOf(spot, run) {
    if (!spot || !run) return null;
    if (spot.key) return run.values?.[spot.key] ?? null;
    const last = (s) => (Array.isArray(s) ? s[s.length - 1] : s);
    if (run.signal_values && spot.name in run.signal_values) return run.signal_values[spot.name];
    const sig = run.signals;
    if (!sig) return null;
    if (spot.name in sig) return last(sig[spot.name]);
    const els = [];
    for (let i = 1; `${spot.name}[${i}]` in sig; i++) els.push(last(sig[`${spot.name}[${i}]`]));
    return els.length ? els : null;
  }
  /** The names of recorded signals a poll should send back (`signals` of simulate_model_poll). */
  const polledNames = (where) => [...new Set(Object.values(where).filter((s) => s.name).map((s) => s.name))];

  /** A dashboard's references after block `oldId` (flattened) is renamed `newId`. */
  function renameRefs(dash, oldId, newId) {
    if (!dash) return;
    const re = (s) => {
      if (typeof s !== "string") return s;
      if (s === oldId) return newId;
      if (s.startsWith(`${oldId}:`)) return newId + s.slice(oldId.length);
      if (s.startsWith(`${oldId}__`)) return newId + s.slice(oldId.length);
      return s;
    };
    for (const w of allWidgets(dash)) for (const k of ["signal", "block", "scope"]) if (w[k]) w[k] = re(w[k]);
  }

  // ---------------------------------------------------------------- drawing
  const SVGNS = "http://www.w3.org/2000/svg";
  /** A point on a circle, `deg` clockwise from straight up. */
  const polar = (cx, cy, r, deg) => [cx + r * Math.sin((deg * Math.PI) / 180), cy - r * Math.cos((deg * Math.PI) / 180)];
  function arcPath(cx, cy, r, a0, a1) {
    if (a1 - a0 < 0.01) return "";
    const [x0, y0] = polar(cx, cy, r, a0);
    const [x1, y1] = polar(cx, cy, r, a1);
    return `M${x0.toFixed(2)} ${y0.toFixed(2)}A${r} ${r} 0 ${a1 - a0 > 180 ? 1 : 0} 1 ${x1.toFixed(2)} ${y1.toFixed(2)}`;
  }
  const SWEEP = 270;
  const angleOf = (f) => -SWEEP / 2 + SWEEP * f;
  /** The coloured zones along a scale from a0 to a0 + sweep (degrees) or a length. */
  function zoneSpans(w) {
    const [lo, hi] = rangeOf(w);
    return (w.zones || []).map((z) => ({ f0: frac(finite(z.from) ? z.from : lo, lo, hi), f1: frac(finite(z.to) ? z.to : hi, lo, hi), color: cssColor(z.color) })).filter((s) => s.color && s.f1 > s.f0);
  }
  /** The scale of a dial or knob as SVG (viewBox 0 0 100 84). */
  function scaleSvg(w, knob) {
    const [lo, hi] = rangeOf(w);
    const zones = zoneSpans(w).map((s) => `<path class="db-zone" d="${arcPath(50, 50, 40, angleOf(s.f0), angleOf(s.f1))}" stroke="${s.color}"/>`).join("");
    const ticks = [];
    for (let i = 0; i <= 10; i++) {
      const a = angleOf(i / 10);
      const [x0, y0] = polar(50, 50, i % 5 ? 35 : 33, a);
      const [x1, y1] = polar(50, 50, 38, a);
      ticks.push(`M${x0.toFixed(1)} ${y0.toFixed(1)}L${x1.toFixed(1)} ${y1.toFixed(1)}`);
    }
    const [lx, ly] = polar(50, 50, 40, angleOf(0));
    const [hx, hy] = polar(50, 50, 40, angleOf(1));
    const ends = `<text class="db-end" x="${lx.toFixed(1)}" y="${(ly + 11).toFixed(1)}" text-anchor="middle">${esc(fmtValue(lo, { digits: w.digits }))}</text><text class="db-end" x="${hx.toFixed(1)}" y="${(hy + 11).toFixed(1)}" text-anchor="middle">${esc(fmtValue(hi, { digits: w.digits }))}</text>`;
    const body = knob
      ? `<circle class="db-knob-cap" cx="50" cy="50" r="27"/><g class="db-needle"><line class="db-knob-mark" x1="50" y1="50" x2="50" y2="28"/></g>`
      : `<g class="db-needle"><line x1="50" y1="54" x2="50" y2="16"/></g><circle class="db-hub" cx="50" cy="50" r="3.5"/>`;
    return `<svg viewBox="0 0 100 84" class="db-scale" aria-hidden="true">
      <path class="db-track" d="${arcPath(50, 50, 40, angleOf(0), angleOf(1))}"/>${zones}
      <path class="db-fill" d=""/>
      <path class="db-ticks" d="${ticks.join("")}"/>${ends}${body}</svg>`;
  }
  const esc = (s) => String(s).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);

  // ---------------------------------------------------------------- the view
  /**
   * A dashboard in `host`. `api` (from the editor):
   *   dashboard()          the model's dashboard object (or undefined)
   *   edit(fn)             change it as one undo step: fn(dashboard)
   *   value(widget)        the shown number (or vector), null without a run
   *   figure(scopeId)      the live or last SVG of a scope block, or null
   *   control(widget)      a control's current value
   *   setControl(widget, v, phase)   phase "start" | "move" | "end" (one undo step per drag)
   *   select(id | null)    a widget was selected in edit mode (the editor shows its properties)
   *   name(widget)         a short name of what it shows or sets
   */
  function create(host, api) {
    const st = { editing: false, sel: null, nodes: new Map(), raf: 0, full: false, cols: COLS, drag: null };
    host.classList.add("db");
    host.innerHTML = `
      <div class="db-tools" role="toolbar" aria-label="Dashboard">
        <button type="button" class="db-edit-btn" aria-pressed="false" title="Place, move and resize widgets">Edit layout</button>
        <label class="db-add-wrap hidden">Add <select class="db-add" aria-label="Add a widget"><option value="">widget…</option>
          <optgroup label="Show a signal">${Object.entries(TYPES).filter(([, t]) => t.kind === "show").map(([k, t]) => `<option value="${k}">${t.label}</option>`).join("")}</optgroup>
          <optgroup label="Control">${Object.entries(TYPES).filter(([, t]) => t.kind === "control").map(([k, t]) => `<option value="${k}">${t.label}</option>`).join("")}</optgroup>
          <optgroup label="Other"><option value="text">Text or heading</option></optgroup>
        </select></label>
        <div class="db-pages" role="tablist" aria-label="Dashboard pages"></div>
        <button type="button" class="db-page-add hidden" title="Add a page to the dashboard">+ Page</button>
        <span class="db-note"></span>
        <span class="grow"></span>
        <button type="button" class="db-full-btn" title="Show only the dashboard (Esc to leave)">Full screen</button>
      </div>
      <div class="db-scroll"><div class="db-grid" role="list" aria-label="Widgets" tabindex="-1"></div><div class="db-empty hidden"></div></div>
      <div class="db-live" aria-live="polite" role="status"></div>`;
    const grid = host.querySelector(".db-grid");
    const live = host.querySelector(".db-live");
    /** Said by a screen reader (and shown nowhere): what a key in edit mode did. */
    const say = (text) => { live.textContent = ""; setTimeout(() => (live.textContent = text), 30); };
    const nameOf = (w) => (w.type === "text" ? w.text || "text" : w.label || api.name(w) || TYPES[w.type]?.label || w.type);
    const placeOf = (w) => `column ${w.x + 1}, row ${w.y + 1}, ${w.w} wide and ${w.h} high`;
    const editBtn = host.querySelector(".db-edit-btn");
    const add = host.querySelector(".db-add");
    const note = host.querySelector(".db-note");
    const dashOf = () => api.dashboard() || { widgets: [] };
    // the page shown: the editor keeps it per tab (api.page), else here
    const page = () => pageIndex(dashOf(), api.page ? api.page() : st.page || 0);
    const setPage = (i) => { if (api.setPage) api.setPage(i); else st.page = i; select(null); render(); };
    const widgets = () => pagesOf(dashOf())[page()]?.widgets || [];
    /** Change the dashboard; `fn(page widgets, dashboard)`. */
    const editPage = (fn) => api.edit((d) => fn(pageWidgets(d, page()), d));
    const pagesEl = host.querySelector(".db-pages");
    pagesEl.addEventListener("click", (e) => { const b = e.target.closest("[data-page]"); if (b) setPage(Number(b.dataset.page)); });
    pagesEl.addEventListener("keydown", (e) => {
      const d = { ArrowLeft: -1, ArrowRight: 1 }[e.key];
      if (!d) return;
      e.preventDefault();
      const n = pagesOf(dashOf()).length;
      setPage((page() + d + n) % n);
      pagesEl.querySelector(`[data-page="${page()}"]`)?.focus();
    });
    host.querySelector(".db-page-add").addEventListener("click", () => {
      let i = 0;
      api.edit((d) => { i = addPage(d); });
      setPage(i);
    });

    editBtn.addEventListener("click", () => setEditing(!st.editing));
    add.addEventListener("change", () => {
      const type = add.value;
      add.value = "";
      if (!type) return;
      let made;
      editPage((ws, d) => { made = newWidget(type, ws, {}, allWidgets(d)); ws.push(made); });
      select(made.id);
      render();
    });
    host.querySelector(".db-full-btn").addEventListener("click", () => setFull(!st.full));
    const onKey = (e) => { if (e.key === "Escape" && st.full && !e.defaultPrevented) { setFull(false); e.preventDefault(); } };
    document.addEventListener("keydown", onKey);
    const onFs = () => { if (!document.fullscreenElement && st.full && st.fsUsed) setFull(false); };
    document.addEventListener("fullscreenchange", onFs);
    const ro = typeof ResizeObserver !== "undefined" ? new ResizeObserver(() => { if (colsFor(grid.clientWidth || host.clientWidth) !== st.cols) render(); }) : null;
    ro?.observe(host);

    function setFull(on) {
      st.full = on;
      host.classList.toggle("db-full", on);
      host.querySelector(".db-full-btn").textContent = on ? "Leave full screen" : "Full screen";
      if (on) {
        if (st.editing) setEditing(false);
        st.fsUsed = false;
        host.requestFullscreen?.().then(() => (st.fsUsed = true)).catch(() => {});
      } else if (document.fullscreenElement === host) document.exitFullscreen?.().catch(() => {});
      render();
    }
    function setEditing(on) {
      st.editing = on;
      editBtn.setAttribute("aria-pressed", String(on));
      editBtn.textContent = on ? "Done" : "Edit layout";
      if (on !== st.saidEditing) { st.saidEditing = on; say(on ? "Editing the layout. Tab to a widget; arrow keys move it, Shift and arrow keys resize it, Delete removes it, Escape ends." : "Layout done."); }
      host.classList.toggle("db-editing", on);
      host.querySelector(".db-add-wrap").classList.toggle("hidden", !on);
      host.querySelector(".db-page-add").classList.toggle("hidden", !on);
      select(on ? st.sel : null); // the panel beside it shows the page's settings in edit mode
      render();
    }
    function select(id) {
      st.sel = id;
      for (const [wid, n] of st.nodes) n.el.classList.toggle("sel", wid === id);
      api.select(id);
    }

    function renderPages() {
      const ps = pagesOf(dashOf()), cur = page();
      pagesEl.classList.toggle("hidden", ps.length < 2);
      const want = ps.map((p, i) => `${i}:${pageName(dashOf(), i)}:${i === cur}`).join("|");
      if (pagesEl.dataset.sig === want) return;
      pagesEl.dataset.sig = want;
      pagesEl.innerHTML = ps.map((p, i) => `<button type="button" role="tab" data-page="${i}" aria-selected="${i === cur}" tabindex="${i === cur ? 0 : -1}">${esc(pageName(dashOf(), i))}</button>`).join("");
    }
    function render() {
      renderPages();
      const list = widgets();
      st.cols = colsFor(grid.clientWidth || host.clientWidth || 1000);
      const boxes = layout(list, st.cols);
      grid.style.gridTemplateColumns = `repeat(${st.cols}, minmax(0, 1fr))`;
      grid.style.setProperty("--db-cols", st.cols);
      grid.style.gridAutoRows = `${ROW}px`;
      const empty = host.querySelector(".db-empty");
      empty.classList.toggle("hidden", list.length > 0);
      empty.innerHTML = st.editing
        ? "Add a widget with <b>Add</b> above: a dial, bar, number or LED shows a signal; a knob, slider, switch or button changes a value while the model runs."
        : "This diagram has no dashboard yet. Press <b>Edit layout</b> to add dials, knobs and more.";
      note.textContent = st.editing && st.cols < COLS ? "Widen the window to move widgets: it is narrow, so they are stacked." : "";
      const seen = new Set();
      list.forEach((w, i) => {
        seen.add(w.id);
        let n = st.nodes.get(w.id);
        // a widget with no unit of its own shows the unit its signal has in the model
        const unit = w.unit ? "" : api.unitOf?.(w) || "";
        const sig = JSON.stringify(w) + unit;
        if (!n || n.sig !== sig) {
          n?.el.remove();
          n = build(unit ? { ...w, unit } : w);
          n.sig = sig;
          st.nodes.set(w.id, n);
        }
        const b = boxes[i];
        n.el.style.gridColumn = `${b.x + 1} / span ${b.w}`;
        n.el.style.gridRow = `${b.y + 1} / span ${b.h}`;
        n.el.classList.toggle("h1", b.h === 1);
        n.el.classList.toggle("sel", st.sel === w.id);
        n.el.tabIndex = st.editing ? 0 : -1;
        // while editing, a widget's own controls do nothing: out of the Tab order, the widget's label says what it is
        const inner = n.el.querySelector(".db-body");
        if (inner) inner.inert = st.editing;
        if (st.editing) n.el.setAttribute("aria-label", `${nameOf(w)}, ${TYPES[w.type]?.label || w.type}, ${placeOf(b)}`);
        else if (w.type === "text") n.el.setAttribute("aria-label", w.text || "text");
        else n.el.removeAttribute("aria-label");
        if (n.el.parentNode !== grid || grid.children[i] !== n.el) grid.insertBefore(n.el, grid.children[i] || null);
      });
      for (const [id, n] of st.nodes) if (!seen.has(id)) { n.el.remove(); st.nodes.delete(id); }
      if (st.sel && !seen.has(st.sel)) select(null);
      update(true);
    }

    // values: drawn on the next frame after they change, not at every step of the run
    function refresh() {
      if (st.raf) return;
      st.raf = (root.requestAnimationFrame || ((f) => setTimeout(f, 16)))(() => { st.raf = 0; update(false); });
    }
    function update(all) {
      for (const w of widgets()) {
        const n = st.nodes.get(w.id);
        if (!n) continue;
        if (w.type === "text") continue;
        const v = TYPES[w.type]?.kind === "control" ? api.control(w) : w.type === "scope" ? api.figure(w.scope) : api.value(w);
        const key = typeof v === "string" ? v : JSON.stringify(v);
        if (!all && key === n.last) continue;
        n.last = key;
        n.show(v);
      }
    }

    // ------------------------------------------------------------ widgets
    function build(w) {
      const t = TYPES[w.type] || TYPES.number;
      const el = document.createElement("div");
      el.className = `db-w db-t-${w.type}`;
      el.setAttribute("role", "listitem");
      el.dataset.id = w.id;
      const name = w.label || api.name(w) || t.label;
      el.innerHTML = `<div class="db-label" title="${esc(name)}">${esc(name)}</div><div class="db-body"></div>`;
      const body = el.querySelector(".db-body");
      const n = { el, show: () => {} };
      if (w.type === "text") {
        // a heading or a note: no value, no label above it
        el.querySelector(".db-label").remove();
        const tx = document.createElement(w.style === "note" ? "p" : "h2");
        tx.className = `db-text db-text-${w.style === "note" ? "note" : "heading"}`;
        tx.textContent = w.text ?? "";
        if (w.align === "center" || w.align === "right") tx.style.textAlign = w.align;
        body.appendChild(tx);
        el.setAttribute("aria-label", w.text || "text");
      }
      const [lo, hi] = rangeOf(w);
      // a dial or bar is a meter for a screen reader: its name, range and value
      const meter = (box, v, w) => {
        box.setAttribute("role", "meter");
        box.setAttribute("aria-label", name);
        box.setAttribute("aria-valuemin", String(lo));
        box.setAttribute("aria-valuemax", String(hi));
        box.setAttribute("aria-valuenow", String(finite(v) ? Math.min(hi, Math.max(lo, v)) : lo));
        box.setAttribute("aria-valuetext", v == null ? "no value" : fmtValue(v, w));
      };
      const setVal = (v, phase) => { if (!st.editing) api.setControl(w, v, phase); };
      const step = finite(w.step) && w.step > 0 ? w.step : (hi - lo) / 100;
      const snap = (v) => Math.min(hi, Math.max(lo, Math.round((v - lo) / step) * step + lo));
      if (w.type === "dial" || w.type === "knob") {
        body.innerHTML = `${scaleSvg(w, w.type === "knob")}<div class="db-val"></div>`;
        const needle = body.querySelector(".db-needle");
        const fill = body.querySelector(".db-fill");
        const val = body.querySelector(".db-val");
        n.show = (raw) => {
          const v = pick(raw, w);
          const f = frac(v, lo, hi);
          needle.style.transform = `rotate(${angleOf(f)}deg)`;
          fill.setAttribute("d", v == null ? "" : arcPath(50, 50, 40, angleOf(0), angleOf(f)));
          const c = zoneColor(v, w.zones);
          fill.style.stroke = c || "";
          val.textContent = fmtValue(v, w);
          val.style.color = c || "";
          if (w.type === "dial") meter(body, v, w);
          if (w.type === "knob") { knobEl.setAttribute("aria-valuenow", String(v ?? lo)); knobEl.setAttribute("aria-valuetext", fmtValue(v, w)); }
        };
        let knobEl = null;
        if (w.type === "knob") {
          knobEl = body.querySelector(".db-scale");
          knobEl.removeAttribute("aria-hidden");
          Object.entries({ role: "slider", tabindex: "0", "aria-label": name, "aria-valuemin": String(lo), "aria-valuemax": String(hi) }).forEach(([k, v]) => knobEl.setAttribute(k, v));
          let drag = null;
          knobEl.addEventListener("pointerdown", (e) => {
            if (st.editing) return;
            e.preventDefault();
            knobEl.focus();
            knobEl.setPointerCapture?.(e.pointerId);
            drag = { y: e.clientY, x: e.clientX, v: num(api.control(w) ?? lo) };
            setVal(drag.v, "start");
          });
          knobEl.addEventListener("pointermove", (e) => {
            if (!drag) return;
            // up or right turns it up: the whole range in 200 px
            const d = (drag.y - e.clientY + (e.clientX - drag.x)) / 200;
            setVal(snap(drag.v + d * (hi - lo)), "move");
          });
          const end = () => { if (drag) { drag = null; setVal(num(api.control(w) ?? lo), "end"); } };
          knobEl.addEventListener("pointerup", end);
          knobEl.addEventListener("pointercancel", end);
          knobEl.addEventListener("keydown", (e) => keyStep(e, w, lo, hi, step, setVal));
          knobEl.addEventListener("wheel", (e) => {
            if (st.editing) return;
            e.preventDefault();
            const v = num(api.control(w) ?? lo);
            setVal(snap(v + (e.deltaY < 0 ? step : -step)), "start");
            setVal(num(api.control(w) ?? lo), "end");
          }, { passive: false });
        }
      } else if (w.type === "bar") {
        const across = w.w >= 2 * w.h;
        el.classList.add(across ? "across" : "up");
        const zones = zoneSpans(w).map((s) => across
          ? `<rect class="db-bzone" x="${s.f0 * 100}" y="0" width="${(s.f1 - s.f0) * 100}" height="4" fill="${s.color}"/>`
          : `<rect class="db-bzone" x="0" y="${100 - s.f1 * 100}" width="4" height="${(s.f1 - s.f0) * 100}" fill="${s.color}"/>`).join("");
        body.innerHTML = across
          ? `<svg class="db-bars" viewBox="0 0 100 20" preserveAspectRatio="none" aria-hidden="true">${zones}<rect class="db-btrack" x="0" y="6" width="100" height="14"/><rect class="db-bfill" x="0" y="6" width="0" height="14"/></svg><div class="db-val"></div>`
          : `<svg class="db-bars" viewBox="0 0 20 100" preserveAspectRatio="none" aria-hidden="true">${zones}<rect class="db-btrack" x="6" y="0" width="14" height="100"/><rect class="db-bfill" x="6" y="100" width="14" height="0"/></svg><div class="db-val"></div>`;
        const fillEl = body.querySelector(".db-bfill");
        const val = body.querySelector(".db-val");
        n.show = (raw) => {
          const v = pick(raw, w);
          const f = frac(v, lo, hi) * 100;
          if (across) fillEl.setAttribute("width", String(f));
          else { fillEl.setAttribute("y", String(100 - f)); fillEl.setAttribute("height", String(f)); }
          const c = zoneColor(v, w.zones);
          fillEl.style.fill = c || "";
          val.textContent = fmtValue(v, w);
          meter(body, v, w);
        };
      } else if (w.type === "number") {
        body.innerHTML = `<div class="db-big" aria-live="off"></div>`;
        const big = body.firstChild;
        n.show = (raw) => {
          const v = Array.isArray(raw) && !w.element ? raw : pick(raw, w);
          big.textContent = Array.isArray(v) ? v.map((x) => fmtValue(num(x), { digits: w.digits })).join("  ") + (w.unit ? ` ${w.unit}` : "") : fmtValue(v, w);
          big.style.color = Array.isArray(v) ? "" : zoneColor(v, w.zones) || "";
        };
      } else if (w.type === "led") {
        body.innerHTML = `<span class="db-lamp" role="img"></span><span class="db-val"></span>`;
        const lamp = body.firstChild;
        const val = body.lastChild;
        const thr = finite(w.threshold) ? w.threshold : 0.5;
        n.show = (raw) => {
          const v = pick(raw, w);
          const on = finite(v) && v > thr;
          const c = zoneColor(v, w.zones) || (on ? cssColor(w.color) || COLORS.green : null);
          lamp.classList.toggle("on", !!c);
          lamp.style.setProperty("--lamp", c || "");
          lamp.setAttribute("aria-label", `${name}: ${v == null ? "no value" : on ? "on" : "off"}`);
          val.textContent = w.unit || Number.isInteger(w.digits) ? fmtValue(v, w) : "";
        };
      } else if (w.type === "scope") {
        body.innerHTML = `<div class="db-plot" role="img" aria-label="${esc(`Plot: ${name}`)}"></div>`;
        const plot = body.firstChild;
        n.show = (svgText) => {
          if (svgText) plot.innerHTML = svgText; // Numera's own SVG renderer
          else plot.innerHTML = `<div class="db-none">${w.scope ? "Simulate to see the plot." : "Choose a scope block in the properties."}</div>`;
        };
      } else if (w.type === "slider") {
        const vertical = w.h >= 2 * w.w;
        el.classList.add(vertical ? "up" : "across");
        body.innerHTML = `<input type="range" class="db-range" min="${lo}" max="${hi}" step="${finite(w.step) ? w.step : "any"}" aria-label="${esc(name)}"><div class="db-val"></div>`;
        const input = body.querySelector("input");
        const val = body.querySelector(".db-val");
        let dragging = false;
        input.addEventListener("pointerdown", () => { if (!st.editing) { dragging = true; setVal(Number(input.value), "start"); } });
        // a drag is one change (one undo step); a key press is one too
        input.addEventListener("input", () => {
          const v = Number(input.value);
          if (dragging) setVal(v, "move");
          else { setVal(v, "start"); setVal(v, "end"); }
        });
        const end = () => { if (dragging) { dragging = false; setVal(Number(input.value), "end"); } };
        input.addEventListener("pointerup", end);
        input.addEventListener("pointercancel", end);
        n.show = (v) => {
          if (!dragging && finite(v)) input.value = String(v);
          input.setAttribute("aria-valuetext", fmtValue(v, w));
          val.textContent = fmtValue(v, w);
        };
      } else if (w.type === "switch") {
        const on = finite(w.on) ? w.on : 1, off = finite(w.off) ? w.off : 0;
        body.innerHTML = `<button type="button" class="db-switch" role="switch" aria-label="${esc(name)}"><span class="db-thumb"></span></button><span class="db-val"></span>`;
        const b = body.firstChild;
        const val = body.lastChild;
        b.addEventListener("click", () => {
          const now = num(api.control(w)) === on;
          setVal(now ? off : on, "start");
          setVal(now ? off : on, "end");
        });
        n.show = (v) => {
          const isOn = num(v) === on;
          b.setAttribute("aria-checked", String(isOn));
          val.textContent = isOn ? "On" : "Off";
        };
      } else if (w.type === "button") {
        const on = finite(w.on) ? w.on : 1, off = finite(w.off) ? w.off : 0;
        body.innerHTML = `<button type="button" class="db-push" aria-label="${esc(name)}" aria-pressed="false">${esc(w.label || "Press")}</button>`;
        const b = body.firstChild;
        let down = false;
        const press = () => { if (st.editing || down) return; down = true; b.setAttribute("aria-pressed", "true"); setVal(on, "start"); };
        const release = () => { if (!down) return; down = false; b.setAttribute("aria-pressed", "false"); setVal(off, "move"); setVal(off, "end"); };
        b.addEventListener("pointerdown", (e) => { e.preventDefault(); b.focus(); b.setPointerCapture?.(e.pointerId); press(); });
        b.addEventListener("pointerup", release);
        b.addEventListener("pointercancel", release);
        b.addEventListener("lostpointercapture", release);
        b.addEventListener("keydown", (e) => { if ((e.key === " " || e.key === "Enter") && !e.repeat) { e.preventDefault(); press(); } });
        b.addEventListener("keyup", (e) => { if (e.key === " " || e.key === "Enter") { e.preventDefault(); release(); } });
        b.addEventListener("blur", release);
        n.show = () => {};
      } else if (w.type === "entry") {
        body.innerHTML = `<input type="number" class="db-entry" step="${finite(w.step) ? w.step : "any"}" aria-label="${esc(name)}"${finite(w.min) ? ` min="${w.min}"` : ""}${finite(w.max) ? ` max="${w.max}"` : ""}>${w.unit ? `<span class="db-unit">${esc(w.unit)}</span>` : ""}`;
        const input = body.firstChild;
        const apply = () => {
          const v = Number(input.value);
          if (input.value.trim() === "" || !Number.isFinite(v)) return;
          setVal(v, "start");
          setVal(v, "end");
        };
        input.addEventListener("change", apply);
        input.addEventListener("keydown", (e) => { if (e.key === "Enter") apply(); });
        n.show = (v) => { if (document.activeElement !== input && finite(v)) input.value = String(v); };
      }
      // edit mode: drag to move, the corner to resize; keys too
      const grip = document.createElement("span");
      grip.className = "db-grip";
      grip.title = "Drag to resize";
      el.appendChild(grip);
      el.addEventListener("pointerdown", (e) => onEditDown(e, w, e.target === grip));
      el.addEventListener("keydown", (e) => onEditKey(e, w));
      el.addEventListener("focus", () => { if (st.editing && st.sel !== w.id) select(w.id); });
      return n;
    }

    function cellSize() {
      const r = grid.getBoundingClientRect();
      return { cw: (r.width - GAP * (st.cols - 1)) / st.cols + GAP, ch: ROW + GAP, r };
    }
    function onEditDown(e, w, resize) {
      if (!st.editing) return;
      e.preventDefault();
      select(w.id);
      if (st.cols < COLS) return;
      const { cw, ch } = cellSize();
      const n = st.nodes.get(w.id);
      const start = clampBox(w);
      st.drag = { id: w.id, resize, x0: e.clientX, y0: e.clientY, start, box: { ...start } };
      n.el.setPointerCapture?.(e.pointerId);
      const move = (ev) => {
        const dx = Math.round((ev.clientX - st.drag.x0) / cw), dy = Math.round((ev.clientY - st.drag.y0) / ch);
        const b = resize ? { ...start, w: start.w + dx, h: start.h + dy } : { ...start, x: start.x + dx, y: start.y + dy };
        st.drag.box = clampBox(b);
        n.el.style.gridColumn = `${st.drag.box.x + 1} / span ${st.drag.box.w}`;
        n.el.style.gridRow = `${st.drag.box.y + 1} / span ${st.drag.box.h}`;
      };
      const up = () => {
        n.el.removeEventListener("pointermove", move);
        n.el.removeEventListener("pointerup", up);
        n.el.removeEventListener("pointercancel", up);
        const b = st.drag.box;
        st.drag = null;
        if (b.x !== start.x || b.y !== start.y || b.w !== start.w || b.h !== start.h) {
          editPage((ws) => { const x = ws.find((o) => o.id === w.id); if (x) Object.assign(x, b); });
        }
        render();
      };
      n.el.addEventListener("pointermove", move);
      n.el.addEventListener("pointerup", up);
      n.el.addEventListener("pointercancel", up);
    }
    function onEditKey(e, w) {
      if (!st.editing || e.target !== st.nodes.get(w.id)?.el) return;
      const d = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[e.key];
      if (d) {
        e.preventDefault();
        if (st.cols < COLS) return;
        const b = clampBox(e.shiftKey ? { ...w, w: w.w + d[0], h: w.h + d[1] } : { ...w, x: w.x + d[0], y: w.y + d[1] });
        editPage((ws) => { const x = ws.find((o) => o.id === w.id); if (x) Object.assign(x, b); });
        render();
        st.nodes.get(w.id)?.el.focus();
        say(`${nameOf(w)}: ${placeOf(b)}`);
      } else if (e.key === "Escape") {
        e.preventDefault();
        setEditing(false);
        editBtn.focus();
      } else if (e.key === "Delete" || e.key === "Backspace") {
        e.preventDefault();
        removeSel();
      } else if ((e.ctrlKey || e.metaKey) && !e.shiftKey && !e.altKey && e.key.toLowerCase() === "d") {
        e.preventDefault();
        e.stopPropagation();
        duplicate(w.id);
        say(`${nameOf(w)} duplicated`);
      }
    }
    // copy, cut, paste and duplicate: the editor's clipboard calls these (see model-editor.js)
    function copySel() {
      const w = st.editing && widgets().find((o) => o.id === st.sel);
      return w ? clipOf([w]) : null;
    }
    function removeSel() {
      const id = st.sel;
      if (!st.editing || !id) return;
      const gone = widgets().find((o) => o.id === id);
      let k = -1;
      editPage((ws) => { k = ws.findIndex((o) => o.id === id); if (k >= 0) ws.splice(k, 1); });
      select(null);
      render();
      const next = widgets()[Math.min(k, widgets().length - 1)];
      if (next) st.nodes.get(next.id)?.el.focus(); else grid.focus?.();
      if (gone) say(`${nameOf(gone)} removed`);
    }
    function paste(clip) {
      if (!clip?.[CLIP_MARK]) return [];
      if (!st.editing) setEditing(true);
      let made = [];
      api.edit((d) => { made = pasteWidgets(d, page(), clip.widgets, st.cols); });
      render();
      if (made.length) { select(made[made.length - 1].id); st.nodes.get(st.sel)?.el.focus(); say(made.length === 1 ? `${nameOf(made[0])} pasted` : `${made.length} widgets pasted`); }
      return made;
    }
    function duplicate(id) {
      const w = widgets().find((o) => o.id === id);
      if (!w) return;
      const copy = { ...w, ...freeSpot(widgets(), w.w, w.h, st.cols) };
      paste(clipOf([copy]));
    }
    /** Add a widget to the page shown (from the diagram: see the editor's "Show on dashboard"). */
    function addWidget(type, extra) {
      let made = null;
      editPage((ws, d) => { made = newWidget(type, ws, extra, allWidgets(d)); ws.push(made); });
      render();
      return made;
    }

    function destroy() {
      document.removeEventListener("keydown", onKey);
      document.removeEventListener("fullscreenchange", onFs);
      ro?.disconnect();
      if (st.full) setFull(false);
    }

    render();
    return { render, refresh, setEditing, editing: () => st.editing, selected: () => st.sel, select, setFull, destroy,
      page, setPage, copySel, removeSel, paste, duplicate, addWidget };
  }

  /** Arrow keys, Page Up/Down, Home and End on a knob. */
  function keyStep(e, w, lo, hi, step, setVal) {
    const cur = Number(e.currentTarget.getAttribute("aria-valuenow"));
    const v0 = Number.isFinite(cur) ? cur : lo;
    const to = { ArrowUp: v0 + step, ArrowRight: v0 + step, ArrowDown: v0 - step, ArrowLeft: v0 - step, PageUp: v0 + 10 * step, PageDown: v0 - 10 * step, Home: lo, End: hi }[e.key];
    if (to === undefined) return;
    e.preventDefault();
    const v = Math.min(hi, Math.max(lo, to));
    setVal(v, "start");
    setVal(v, "end");
  }

  const api = { TYPES, COLS, ROW, rangeOf, frac, fmtValue, zoneColor, parseZones, zonesText, pick, freeSpot, clampBox, layout, colsFor, newWidget,
    pagesOf, pageName, allWidgets, pageWidgets, pageOf, pageIndex, addPage, removePage, movePage, tidyPages, isEmpty, CLIP_MARK, clipOf, pasteWidgets,
    hasSinks, findBlock, probeModel, valueOf, polledNames, renameRefs, arcPath, angleOf, create };
  if (typeof module !== "undefined" && module.exports) module.exports = api;
  else root.NumeraDashboard = api;
})(typeof window !== "undefined" ? window : globalThis);
