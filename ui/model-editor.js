// Numera graphical block-diagram editor for .nmodel.json files.
// Plain JavaScript, no build step. Uses `call`, `toast`, `pickSavePath` and
// `setWindowTitle` from app.js, and the kernel commands open_model, save_model,
// check_model, simulate_model_start/_poll/_stop (live plots) and codegen_model.
//
// Public API: window.NumeraModelEditor.open(path), .create(), .close(), .isOpen().
"use strict";

(function () {
  // ------------------------------------------------------------ block catalog
  // Defaults for new blocks, grouped as in the palette. Optional parameters (ts, reset)
  // are edited in the properties panel but not created by default.
  const CATALOG = [
    ["Sources", {
      constant: { value: 1 },
      step: { time: 1, before: 0, after: 1 },
      sine: { amplitude: 1, frequency: 1, phase: 0, bias: 0 },
      ramp: { slope: 1, start: 0 },
      pulse: { amplitude: 1, period: 1, duty: 0.5, delay: 0 },
      inport: { value: 0 },
    }],
    ["Math", {
      gain: { k: 1 },
      sum: { signs: "+-" },
      product: {},
      abs: {},
      sign: {},
      min_max: { function: "min", inputs: 2 },
    }],
    ["Logic", {
      relational: { op: "<" },
      logic: { op: "and", inputs: 2 },
    }],
    ["Signals", {
      mux: { inputs: 2 },
      demux: { outputs: 2 },
    }],
    ["Lookup tables", {
      lookup1d: { breakpoints: [0, 1, 2], table: [0, 1, 4], interp: "linear", extrap: "clip" },
      lookup2d: { row_breakpoints: [0, 1], col_breakpoints: [0, 1], table: [[0, 1], [1, 2]], interp: "linear", extrap: "clip" },
    }],
    ["Discontinuities", {
      saturation: { lower: -1, upper: 1 },
      dead_zone: { start: -0.5, end: 0.5 },
      switch: { threshold: 0 },
      relay: { on_point: 0.5, off_point: -0.5, on_value: 1, off_value: 0 },
      quantizer: { interval: 0.5 },
      backlash: { width: 1, x0: 0 },
      rate_limiter: { rising: 1, falling: -1 },
    }],
    ["Continuous", {
      integrator: { x0: 0 },
      transfer_fn: { num: [1], den: [1, 1] },
      state_space: { a: [[-1]], b: [1], c: [1], d: 0 },
      pid: { kp: 1, ki: 0, kd: 0, n: 100 },
    }],
    ["Discrete", {
      unit_delay: { x0: 0 },
      discrete_integrator: { k: 1, x0: 0 },
      zoh: {},
      discrete_tf: { num: [1], den: [1, -0.5] },
    }],
    ["Sinks", { scope: {}, outport: {} }],
    ["Hierarchy", {
      subsystem: {
        blocks: [
          { id: "in1", pos: [40, 60], type: "inport", value: 0 },
          { id: "out1", pos: [260, 60], type: "outport" },
        ],
        connections: [["in1", "out1"]],
      },
    }],
  ];
  const DEFAULTS = Object.assign({}, ...CATALOG.map(([, g]) => g));
  const LABEL = {
    constant: "Constant", step: "Step", sine: "Sine", ramp: "Ramp", inport: "Inport",
    gain: "Gain", sum: "Sum", product: "Product", abs: "Abs", sign: "Sign",
    saturation: "Saturation", switch: "Switch", relay: "Relay",
    integrator: "Integrator", transfer_fn: "Transfer fn", state_space: "State space", pid: "PID",
    unit_delay: "Unit delay", discrete_integrator: "Discrete integrator", zoh: "Zero-order hold", discrete_tf: "Discrete tf",
    scope: "Scope", outport: "Outport", subsystem: "Subsystem",
    pulse: "Pulse", min_max: "MinMax", relational: "Relational", logic: "Logic", mux: "Mux", demux: "Demux",
    lookup1d: "1-D lookup", lookup2d: "2-D lookup", dead_zone: "Dead zone", quantizer: "Quantizer",
    backlash: "Backlash", rate_limiter: "Rate limiter",
  };
  const DISCRETE = new Set(["unit_delay", "discrete_integrator", "zoh", "discrete_tf", "rate_limiter"]);
  // parameters chosen from a list
  const OPTIONS = {
    function: [["min", "min"], ["max", "max"]],
    interp: [["linear", "linear"], ["nearest", "nearest"], ["previous", "previous (staircase)"]],
    extrap: [["clip", "clip (hold the end values)"], ["linear", "linear (linear interpolation only)"]],
    "relational.op": ["<", "<=", ">", ">=", "==", "!="].map((o) => [o, o]),
    "logic.op": ["and", "or", "xor", "not", "nand", "nor"].map((o) => [o, o]),
  };
  // a number or a vector (one value per element of a vector signal)
  const isVals = (b, k) => k === "value" || (k === "x0" && b.type !== "rate_limiter" && b.type !== "state_space") || (k === "k" && b.type === "gain");
  const PARAM_HINT = {
    signs: "one + or − per input, e.g. +-+",
    num: "coefficients, highest power first: 1 2",
    den: "coefficients, highest power first: 0.1 1",
    a: "rows separated by ;  e.g. 0 1; -2 -3",
    ts: "sample time in s (empty: the model's dt)",
    n: "derivative filter coefficient",
    threshold: "pass input 1 when input 2 ≥ threshold, else input 3",
    reset: "adds a reset trigger input and a reset value input",
    value: "a number, or a vector such as 1 2 3",
    x0: "a number, or a vector for a vector signal",
    breakpoints: "strictly increasing, e.g. 0 1 2",
    table: "one value per breakpoint",
    row_breakpoints: "for input 1 (rows of the table)",
    col_breakpoints: "for input 2 (columns of the table)",
    duty: "fraction of the period that the pulse is high",
    rising: "largest rate of increase per second",
    falling: "largest rate of decrease per second (negative)",
    width: "total play: the output moves once the input is width/2 away",
    inputs: "number of inputs",
    outputs: "number of equal parts the input vector is split into",
  };
  const SS_MATS = new Set(["a", "b", "c", "d"]);

  const nInputs = (b) => {
    switch (b.type) {
      case "constant": case "step": case "sine": case "ramp": case "pulse": case "inport": return 0;
      case "sum": return (String(b.signs || "").match(/[+-]/g) || []).length;
      case "product": case "relational": case "lookup2d": return 2;
      case "min_max": return b.inputs ?? 1;
      case "mux": return b.inputs ?? 2;
      case "logic": return b.op === "not" ? 1 : b.inputs ?? 2;
      case "switch": return 3;
      case "integrator": return b.reset ? 3 : 1;
      case "subsystem": return (b.blocks || []).filter((x) => x.type === "inport").length;
      default: return 1;
    }
  };
  const nOutputs = (b) => {
    if (b.type === "scope" || b.type === "outport") return 0;
    if (b.type === "subsystem") return (b.blocks || []).filter((x) => x.type === "outport").length;
    if (b.type === "demux") return b.outputs ?? 2;
    return 1;
  };
  const inLabels = (b) => {
    if (b.type === "switch") return ["u1", "ctl", "u3"];
    if (b.type === "integrator" && b.reset) return ["u", "rst", "x0"];
    if (b.type === "lookup2d") return ["row", "col"];
    if (b.type === "sum") return (String(b.signs).match(/[+-]/g) || []);
    if (b.type === "subsystem") return b.blocks.filter((x) => x.type === "inport").map((x) => x.id);
    return [];
  };
  const outLabels = (b) => (b.type === "subsystem" ? b.blocks.filter((x) => x.type === "outport").map((x) => x.id) : []);
  const vfmt = (v) => (Array.isArray(v) ? `[${v.map(fmt).join(" ")}]` : fmt(v));

  // ------------------------------------------------------------ formatting
  const fmt = (v) => {
    if (typeof v !== "number") return String(v);
    if (v === 0) return "0";
    const a = Math.abs(v);
    return a >= 1e4 || a < 1e-3 ? v.toExponential(2).replace("e+", "e") : String(+v.toPrecision(4));
  };
  function poly(c, x) {
    const n = c.length - 1;
    const terms = [];
    c.forEach((v, i) => {
      if (v === 0) return;
      const p = n - i;
      const coef = p === 0 ? fmt(Math.abs(v)) : Math.abs(v) === 1 ? "" : fmt(Math.abs(v));
      const pow = p === 0 ? "" : p === 1 ? x : `${x}^${p}`;
      terms.push((v < 0 ? "−" : "+") + coef + pow);
    });
    if (!terms.length) return "0";
    const s = terms.join(" ").replace(/^\+/, "").replace(/ ([+−])/g, " $1 ");
    return s;
  }
  function summary(b) {
    switch (b.type) {
      case "constant": return vfmt(b.value);
      case "step": return `${fmt(b.before ?? 0)}→${fmt(b.after ?? 1)} @${fmt(b.time ?? 0)}`;
      case "sine": return `${fmt(b.amplitude ?? 1)}·sin ${fmt(b.frequency ?? 1)}Hz`;
      case "ramp": return `slope ${fmt(b.slope ?? 1)}`;
      case "inport": case "outport": return "";
      case "gain": return `× ${vfmt(b.k)}`;
      case "sum": return "Σ " + String(b.signs);
      case "product": return "×";
      case "abs": return "|u|";
      case "sign": return "sgn u";
      case "saturation": return `[${fmt(b.lower)}, ${fmt(b.upper)}]`;
      case "switch": return `ctl ≥ ${fmt(b.threshold ?? 0)}`;
      case "relay": return `on ≥${fmt(b.on_point ?? 0)} off ≤${fmt(b.off_point ?? 0)}`;
      case "integrator": return b.reset ? "1/s ↺" : "1/s";
      case "transfer_fn": return `${poly(b.num, "s")} / ${poly(b.den, "s")}`;
      case "discrete_tf": return `${poly(b.num, "z")} / ${poly(b.den, "z")}`;
      case "state_space": return `ẋ = Ax + Bu`;
      case "pid": return `P${fmt(b.kp ?? 0)} I${fmt(b.ki ?? 0)} D${fmt(b.kd ?? 0)}`;
      case "unit_delay": return "1/z";
      case "discrete_integrator": return "K·T/(z−1)";
      case "zoh": return "ZOH";
      case "scope": return "⎍ scope";
      case "pulse": return `⊓ ${fmt(b.period ?? 1)}s ${Math.round(100 * (b.duty ?? 0.5))}%`;
      case "min_max": return b.function === "max" ? "max" : "min";
      case "relational": return `a ${b.op} b`;
      case "logic": return String(b.op).toUpperCase();
      case "mux": return "▕ mux";
      case "demux": return "demux ▏";
      case "lookup1d": return `table ${b.breakpoints?.length ?? 0} pts`;
      case "lookup2d": return `table ${b.row_breakpoints?.length ?? 0}×${b.col_breakpoints?.length ?? 0}`;
      case "dead_zone": return `0 in [${fmt(b.start)}, ${fmt(b.end)}]`;
      case "quantizer": return `q = ${fmt(b.interval)}`;
      case "backlash": return `play ${fmt(b.width)}`;
      case "rate_limiter": return `+${fmt(b.rising ?? 1)}/${fmt(b.falling ?? -1)} /s`;
      case "subsystem": return `${b.blocks.length} blocks`;
      default: return "";
    }
  }
  const clip = (s, n) => (s.length > n ? s.slice(0, n - 1) + "…" : s);

  // ------------------------------------------------------------ state
  const st = {
    root: null,      // the section element
    model: null,     // top-level model JSON
    path: null,
    dirty: false,
    stack: [],       // ids of the subsystems entered, outermost first
    sel: null,       // { kind: "block", id } | { kind: "wire", index }
    view: { x: 40, y: 30, s: 1 },
    undo: [],
    redo: [],
    drag: null,
    result: null,
    code: null,
    codeTab: 0,
    resultTab: "plots",
    error: null,
  };

  const diagram = () => {
    let d = st.model;
    for (const id of st.stack) d = d.blocks.find((b) => b.id === id);
    return d;
  };
  const blockById = (id) => diagram().blocks.find((b) => b.id === id);

  function snapshot() {
    st.undo.push(JSON.stringify({ model: st.model, stack: st.stack }));
    if (st.undo.length > 100) st.undo.shift();
    st.redo = [];
  }
  function restore(from, to) {
    if (!from.length) return;
    to.push(JSON.stringify({ model: st.model, stack: st.stack }));
    const s = JSON.parse(from.pop());
    st.model = s.model;
    st.stack = s.stack.filter((_, i) => { let d = st.model; for (const id of s.stack.slice(0, i + 1)) d = d && d.blocks.find((b) => b.id === id); return !!d; });
    st.sel = null;
    setDirty(true);
    render();
  }
  function setDirty(d) {
    st.dirty = d;
    const f = st.root && st.root.querySelector(".me-file");
    if (f) {
      f.textContent = st.path ? st.path.split(/[\\/]/).pop() : "unsaved model";
      f.classList.toggle("dirty", d);
    }
    if (typeof setWindowTitle === "function") setWindowTitle(`${d ? "● " : ""}${fileName()} — Numera`);
  }
  const fileName = () => (st.path ? st.path.split(/[\\/]/).pop() : `${st.model?.name || "model"}.nmodel.json`);

  // ------------------------------------------------------------ connections
  function parseEnd(s) {
    const i = s.lastIndexOf(":");
    return i < 0 ? { id: s, port: 1 } : { id: s.slice(0, i), port: parseInt(s.slice(i + 1), 10) || 1 };
  }
  function srcString(b, port) {
    return port !== 1 || nOutputs(b) > 1 ? `${b.id}:${port}` : b.id;
  }
  /** Drop connections whose blocks or ports no longer exist. */
  function prune(d) {
    const by = new Map(d.blocks.map((b) => [b.id, b]));
    d.connections = d.connections.filter(([s, t]) => {
      const a = parseEnd(s), b = parseEnd(t);
      const sb = by.get(a.id), tb = by.get(b.id);
      return sb && tb && a.port >= 1 && a.port <= nOutputs(sb) && b.port >= 1 && b.port <= nInputs(tb);
    });
  }
  function renameBlock(d, oldId, newId) {
    const ren = (s) => (parseEnd(s).id === oldId ? newId + s.slice(oldId.length) : s);
    d.connections = d.connections.map(([s, t]) => [ren(s), ren(t)]);
  }
  function uniqueId(d, base) {
    base = base.replace(/[^A-Za-z0-9_]/g, "_");
    let i = 1;
    while (d.blocks.some((b) => b.id === `${base}${i}`)) i++;
    return `${base}${i}`;
  }

  // ------------------------------------------------------------ layout
  const W = 110;
  // blocks with named ports keep the ports below the title line
  const headerH = (b) => (inLabels(b).length > 1 || outLabels(b).length > 1 ? 20 : 0);
  const blockH = (b) => Math.max(46, 20 * Math.max(nInputs(b), nOutputs(b)) + 14 + headerH(b));
  const portY = (b, k, n) => headerH(b) + ((blockH(b) - headerH(b)) * (k + 0.5)) / Math.max(1, n);
  const inPort = (b, k) => [b.pos[0], b.pos[1] + portY(b, k, nInputs(b))];
  const outPort = (b, k) => [b.pos[0] + W, b.pos[1] + portY(b, k, nOutputs(b))];

  /** Give blocks without a position a layered left-to-right layout. */
  function autoLayout(d) {
    const missing = d.blocks.filter((b) => !Array.isArray(b.pos));
    if (!missing.length) return;
    // breadth-first from the sources: feedback edges point back and are ignored
    const edges = d.connections.map(([s, t]) => [parseEnd(s).id, parseEnd(t).id]);
    const layer = new Map();
    const queue = d.blocks.filter((b) => nInputs(b) === 0).map((b) => b.id);
    queue.forEach((id) => layer.set(id, 0));
    while (queue.length) {
      const id = queue.shift();
      for (const [s, t] of edges) {
        if (s === id && !layer.has(t)) { layer.set(t, layer.get(id) + 1); queue.push(t); }
      }
    }
    for (const b of d.blocks) if (!layer.has(b.id)) layer.set(b.id, 0);
    const rows = new Map();
    for (const b of d.blocks) {
      if (Array.isArray(b.pos)) continue;
      const l = layer.get(b.id);
      const r = rows.get(l) || 0;
      rows.set(l, r + 1);
      b.pos = [40 + 180 * l, 40 + 110 * r];
    }
  }

  // ------------------------------------------------------------ DOM helpers
  const NS = "http://www.w3.org/2000/svg";
  function svgEl(tag, attrs = {}, parent) {
    const e = document.createElementNS(NS, tag);
    for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, v);
    if (parent) parent.appendChild(e);
    return e;
  }
  function el(tag, attrs = {}, parent, text) {
    const e = document.createElement(tag);
    for (const [k, v] of Object.entries(attrs)) {
      if (k === "class") e.className = v;
      else if (k.startsWith("on")) e.addEventListener(k.slice(2), v);
      else e.setAttribute(k, v);
    }
    if (text !== undefined) e.textContent = text;
    if (parent) parent.appendChild(e);
    return e;
  }

  // ------------------------------------------------------------ build UI
  function build() {
    const root = el("section", { class: "me hidden", "aria-label": "Block diagram editor" }, document.body);
    root.innerHTML = `
      <header class="me-bar">
        <nav class="me-crumbs" aria-label="Subsystem path"></nav>
        <span class="me-file"></span>
        <span class="grow"></span>
        <button data-act="undo" title="Undo (Ctrl/⌘ Z)">↶</button>
        <button data-act="redo" title="Redo (Ctrl/⌘ Shift Z)">↷</button>
        <span class="sep"></span>
        <button data-act="save" title="Save model (Ctrl/⌘ S)">Save</button>
        <button data-act="saveas" title="Save model as…">Save as…</button>
        <span class="sep"></span>
        <button data-act="simulate" class="primary" title="Simulate and plot the scopes and outports">▶ Simulate</button>
        <button data-act="codegen" title="Generate C99 code for a microcontroller">Generate C</button>
        <span class="sep"></span>
        <button data-act="close" title="Back to the notebook">✕ Close</button>
      </header>
      <div class="me-body">
        <aside class="me-palette" aria-label="Block palette"></aside>
        <div class="me-canvas-wrap">
          <svg class="me-canvas" tabindex="0" aria-label="Diagram canvas">
            <defs>
              <pattern id="meGrid" width="20" height="20" patternUnits="userSpaceOnUse"><circle class="me-grid-dot" cx="1" cy="1" r="1"></circle></pattern>
              <marker id="meArrow" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto-start-reverse"><path class="me-arrow" d="M0,0 L10,5 L0,10 z"></path></marker>
            </defs>
            <g class="me-view"><rect class="me-bg" x="-50000" y="-50000" width="100000" height="100000" fill="url(#meGrid)"></rect><g class="me-wires"></g><g class="me-blocks"></g><g class="me-temp"></g></g>
          </svg>
          <div class="me-empty-hint hidden">Drag blocks here from the palette</div>
          <div class="me-zoom">
            <button data-act="zoomout" title="Zoom out">−</button>
            <button data-act="fit" class="wide" title="Fit the diagram in view">Fit</button>
            <button data-act="zoomin" title="Zoom in">+</button>
          </div>
        </div>
        <aside class="me-props" aria-label="Properties"></aside>
      </div>
      <section class="me-results hidden" aria-label="Results">
        <div class="me-results-head">
          <button class="tab" data-tab="plots">Plots</button>
          <button class="tab" data-tab="code">C code</button>
          <span class="meta"></span>
          <span class="grow" style="flex:1"></span>
          <button class="link" data-act="hideresults" title="Hide results">✕</button>
        </div>
        <div class="me-results-body"></div>
      </section>`;
    st.root = root;

    // palette
    const pal = root.querySelector(".me-palette");
    for (const [group, types] of CATALOG) {
      el("h4", {}, pal, group);
      for (const type of Object.keys(types)) {
        const b = el("button", { class: "item", draggable: "true", title: `Drag onto the canvas (or click) to add a ${LABEL[type]} block` }, pal, LABEL[type]);
        b.addEventListener("dragstart", (e) => { e.dataTransfer.setData("application/x-numera-block", type); e.dataTransfer.effectAllowed = "copy"; });
        b.addEventListener("click", () => {
          const r = svg().getBoundingClientRect();
          const [x, y] = toDiagram(r.left + r.width / 2, r.top + r.height / 2);
          addBlock(type, x - W / 2, y - 23);
        });
      }
    }

    root.addEventListener("click", (e) => {
      const b = e.target.closest("[data-act]");
      if (b) action(b.dataset.act);
      const t = e.target.closest(".me-results-head .tab");
      if (t) { st.resultTab = t.dataset.tab; renderResults(); }
    });

    const canvas = svg();
    canvas.addEventListener("dragover", (e) => { if (e.dataTransfer.types.includes("application/x-numera-block")) { e.preventDefault(); e.dataTransfer.dropEffect = "copy"; } });
    canvas.addEventListener("drop", (e) => {
      const type = e.dataTransfer.getData("application/x-numera-block");
      if (!type) return;
      e.preventDefault();
      const [x, y] = toDiagram(e.clientX, e.clientY);
      addBlock(type, x - W / 2, y - 23);
    });
    canvas.addEventListener("pointerdown", onPointerDown);
    canvas.addEventListener("wheel", onWheel, { passive: false });
    window.addEventListener("pointermove", onPointerMove);
    window.addEventListener("pointerup", onPointerUp);
    window.addEventListener("keydown", onKey, true);
    window.addEventListener("resize", () => isOpen() && renderView());
  }

  const svg = () => st.root.querySelector(".me-canvas");
  function toDiagram(cx, cy) {
    const r = svg().getBoundingClientRect();
    return [(cx - r.left - st.view.x) / st.view.s, (cy - r.top - st.view.y) / st.view.s];
  }
  function renderView() {
    st.root.querySelector(".me-view").setAttribute("transform", `translate(${st.view.x} ${st.view.y}) scale(${st.view.s})`);
  }
  function zoomAt(f, cx, cy) {
    const r = svg().getBoundingClientRect();
    const px = cx - r.left, py = cy - r.top;
    const s = Math.min(4, Math.max(0.2, st.view.s * f));
    st.view.x = px - ((px - st.view.x) * s) / st.view.s;
    st.view.y = py - ((py - st.view.y) * s) / st.view.s;
    st.view.s = s;
    renderView();
  }
  function fit() {
    const d = diagram();
    const r = svg().getBoundingClientRect();
    if (!d.blocks.length || !r.width) { st.view = { x: 40, y: 30, s: 1 }; renderView(); return; }
    const xs = d.blocks.flatMap((b) => [b.pos[0] - 20, b.pos[0] + W + 20]);
    const ys = d.blocks.flatMap((b) => [b.pos[1] - 20, b.pos[1] + blockH(b) + 34]);
    const [x0, x1, y0, y1] = [Math.min(...xs), Math.max(...xs), Math.min(...ys), Math.max(...ys)];
    const s = Math.min(1.5, Math.max(0.2, Math.min(r.width / (x1 - x0), r.height / (y1 - y0))));
    st.view = { s, x: (r.width - (x1 - x0) * s) / 2 - x0 * s, y: (r.height - (y1 - y0) * s) / 2 - y0 * s };
    renderView();
  }

  // ------------------------------------------------------------ rendering
  function render() {
    const d = diagram();
    autoLayout(d);
    prune(d);
    renderCrumbs();
    renderDiagram();
    renderProps();
    renderView();
    setDirty(st.dirty);
  }

  function renderCrumbs() {
    const nav = st.root.querySelector(".me-crumbs");
    nav.innerHTML = "";
    const names = [st.model.name || "model", ...st.stack];
    names.forEach((n, i) => {
      if (i) el("span", { class: "chev" }, nav, "›");
      const last = i === names.length - 1;
      el("button", { class: last ? "cur" : "", title: last ? "" : "Go up to this level", onclick: () => { if (!last) { st.stack = st.stack.slice(0, i); st.sel = null; render(); fit(); } } }, nav, n);
    });
  }

  function renderDiagram() {
    const d = diagram();
    const gw = st.root.querySelector(".me-wires");
    const gb = st.root.querySelector(".me-blocks");
    gw.innerHTML = "";
    gb.innerHTML = "";
    st.root.querySelector(".me-empty-hint").classList.toggle("hidden", d.blocks.length > 0);
    const by = new Map(d.blocks.map((b) => [b.id, b]));
    const usedIn = new Set(), usedOut = new Set();
    d.connections.forEach(([s, t], i) => {
      const a = parseEnd(s), b = parseEnd(t);
      const sb = by.get(a.id), tb = by.get(b.id);
      if (!sb || !tb) return;
      usedOut.add(`${a.id}:${a.port}`);
      usedIn.add(`${b.id}:${b.port}`);
      const p = wirePath(outPort(sb, a.port - 1), inPort(tb, b.port - 1));
      const sel = st.sel && st.sel.kind === "wire" && st.sel.index === i;
      svgEl("path", { d: p, class: "me-wire" + (sel ? " selected" : ""), "marker-end": "url(#meArrow)" }, gw);
      svgEl("path", { d: p, class: "me-wire-hit", "data-wire": i }, gw);
    });
    for (const b of d.blocks) {
      const h = blockH(b);
      const sel = st.sel && st.sel.kind === "block" && st.sel.id === b.id;
      const g = svgEl("g", { class: `me-block ${b.type}${sel ? " selected" : ""}`, "data-block": b.id, transform: `translate(${b.pos[0]} ${b.pos[1]})` }, gb);
      const title = svgEl("title", {}, g);
      title.textContent = `${b.id} (${LABEL[b.type] || b.type})${b.type === "subsystem" ? " — double-click to open" : ""}`;
      svgEl("rect", { class: "body", width: W, height: h, rx: b.type === "subsystem" ? 3 : 7 }, g);
      if (b.type === "subsystem") svgEl("rect", { class: "body", x: 4, y: 4, width: W - 8, height: h - 8, rx: 2, "fill-opacity": 0 }, g);
      const kind = svgEl("text", { class: "kind", x: W / 2, y: 15, "text-anchor": "middle" }, g);
      kind.textContent = clip(LABEL[b.type] || b.type, 17);
      const sm = svgEl("text", { class: "summary", x: W / 2, y: headerH(b) ? (h + headerH(b)) / 2 + 4 : h / 2 + 11, "text-anchor": "middle" }, g);
      sm.textContent = clip(summary(b), headerH(b) ? 8 : 15);
      const idt = svgEl("text", { class: "bid", x: W / 2, y: h + 15, "text-anchor": "middle" }, g);
      idt.textContent = b.id + (DISCRETE.has(b.type) ? ` · Ts ${b.ts ?? st.model.dt}` : "");
      const il = inLabels(b), ol = outLabels(b);
      for (let k = 0; k < nInputs(b); k++) {
        const y = portY(b, k, nInputs(b));
        svgEl("circle", { class: "me-port in" + (usedIn.has(`${b.id}:${k + 1}`) ? " connected" : ""), cx: 0, cy: y, r: 5, "data-port": "in", "data-k": k }, g);
        if (il[k] && nInputs(b) > 1) { const t = svgEl("text", { class: "plabel", x: 8, y: y + 3 }, g); t.textContent = clip(il[k], 6); }
      }
      for (let k = 0; k < nOutputs(b); k++) {
        const y = portY(b, k, nOutputs(b));
        svgEl("circle", { class: "me-port out" + (usedOut.has(`${b.id}:${k + 1}`) ? " connected" : ""), cx: W, cy: y, r: 5, "data-port": "out", "data-k": k }, g);
        if (ol[k] && nOutputs(b) > 1) { const t = svgEl("text", { class: "plabel", x: W - 8, y: y + 3, "text-anchor": "end" }, g); t.textContent = clip(ol[k], 6); }
      }
    }
  }

  function wirePath([x1, y1], [x2, y2]) {
    if (x2 < x1) {
      // feedback: leave right, run below both ends, come back in from the left
      const yb = Math.max(y1, y2) + 50;
      return `M${x1},${y1} H${x1 + 16} Q${x1 + 26},${y1} ${x1 + 26},${y1 + 10} V${yb - 10} Q${x1 + 26},${yb} ${x1 + 16},${yb} H${x2 - 16} Q${x2 - 26},${yb} ${x2 - 26},${yb - 10} V${y2 + 10} Q${x2 - 26},${y2} ${x2 - 16},${y2} H${x2 - 6}`;
    }
    const dx = Math.max(30, Math.abs(x2 - x1) / 2);
    return `M${x1},${y1} C${x1 + dx},${y1} ${x2 - dx},${y2} ${x2 - 6},${y2}`;
  }

  // ------------------------------------------------------------ properties panel
  function vecText(v) { return Array.isArray(v) ? v.map((x) => (Array.isArray(x) ? x.join(" ") : x)).join(Array.isArray(v[0]) ? "; " : " ") : String(v ?? ""); }
  function parseVec(s) {
    const t = s.replace(/[[\],]/g, " ").trim();
    if (!t) return [];
    const v = t.split(/\s+/).map(Number);
    if (v.some((x) => !Number.isFinite(x))) throw new Error("not a list of numbers");
    return v;
  }
  function parseMat(s) {
    const rows = s.replace(/[[\]]/g, "").split(";").map((r) => parseVec(r)).filter((r) => r.length);
    if (rows.some((r) => r.length !== rows[0].length)) throw new Error("rows must have equal length");
    return rows;
  }
  function parseNum(s) {
    const v = Number(s.trim());
    if (s.trim() === "" || !Number.isFinite(v)) throw new Error("not a number");
    return v;
  }

  function field(box, label, value, apply, opts = {}) {
    el("label", {}, box, label);
    let input;
    if (opts.options) {
      input = el("select", {}, box);
      for (const [v, t] of opts.options) { const o = el("option", { value: v }, input, t); if (String(value ?? "") === v) o.selected = true; }
    } else {
      input = el("input", { type: "text", spellcheck: "false", value: value ?? "" }, box);
      if (opts.placeholder) input.placeholder = opts.placeholder;
    }
    if (opts.hint) el("div", { class: "hint" }, box, opts.hint);
    input.addEventListener("change", () => {
      try {
        apply(input.value);
        input.classList.remove("bad");
      } catch (e) {
        input.classList.add("bad");
        input.title = e.message;
      }
    });
    return input;
  }

  function mutate(fn) {
    snapshot();
    fn();
    setDirty(true);
    render();
  }

  function renderProps() {
    const box = st.root.querySelector(".me-props");
    box.innerHTML = "";
    const d = diagram();
    if (st.sel && st.sel.kind === "block") {
      const b = blockById(st.sel.id);
      if (!b) { st.sel = null; return renderProps(); }
      const h = el("h3", {}, box, b.id);
      el("span", { class: "type" }, h, LABEL[b.type] || b.type);
      field(box, "Name", b.id, (v) => {
        v = v.trim();
        if (!/^[A-Za-z_][A-Za-z0-9_]*$/.test(v)) throw new Error("letters, digits and _ only, not starting with a digit");
        if (v !== b.id && d.blocks.some((x) => x.id === v)) throw new Error("name already used");
        if (v.includes("__")) throw new Error("double underscores are reserved for subsystem paths");
        mutate(() => { renameBlock(d, b.id, v); b.id = v; st.sel.id = v; });
      });
      const keys = Object.keys(DEFAULTS[b.type] || {}).filter((k) => k !== "blocks" && k !== "connections");
      for (const k of Object.keys(b)) if (!["id", "pos", "type", "blocks", "connections", "ts", "reset"].includes(k) && !keys.includes(k)) keys.push(k);
      for (const k of keys) {
        const def = DEFAULTS[b.type]?.[k];
        const val = b[k] ?? def;
        const opts = OPTIONS[`${b.type}.${k}`] || OPTIONS[k];
        if (opts) {
          field(box, k, val, (v) => mutate(() => { b[k] = v; prune(d); }), { options: opts, hint: PARAM_HINT[k] });
        } else if (isVals(b, k)) {
          field(box, k, vecText(val), (s) => { const v = parseVec(s); if (!v.length) throw new Error("not a number"); mutate(() => (b[k] = v.length === 1 ? v[0] : v)); }, { hint: PARAM_HINT[k] });
        } else if (b.type === "state_space" && SS_MATS.has(k)) {
          // a number, a vector or rows separated by ;
          field(box, k, vecText(val), (s) => {
            const m = s.includes(";") || k === "a" ? parseMat(s) : parseVec(s);
            mutate(() => (b[k] = !s.includes(";") && k !== "a" && m.length === 1 && k === "d" ? m[0] : m));
          }, { hint: k === "a" ? PARAM_HINT.a : "a vector, or rows separated by ; for several inputs or outputs" });
        } else if (Array.isArray(def) && Array.isArray(def[0]) || Array.isArray(val) && Array.isArray(val[0])) {
          field(box, k, vecText(val), (s) => { const m = parseMat(s); mutate(() => (b[k] = m)); }, { hint: PARAM_HINT[k] });
        } else if (Array.isArray(def) || Array.isArray(val)) {
          field(box, k, vecText(val), (s) => { const v = parseVec(s); mutate(() => (b[k] = v)); }, { hint: PARAM_HINT[k] });
        } else if (typeof def === "string" || typeof val === "string") {
          field(box, k, val, (s) => { if (k === "signs" && !/^[+\-| ]+$/.test(s)) throw new Error("use + and -"); mutate(() => (b[k] = s.trim())); }, { hint: PARAM_HINT[k] });
        } else {
          field(box, k, val, (s) => {
            const v = parseNum(s);
            if ((k === "inputs" || k === "outputs") && !(Number.isInteger(v) && v >= 1)) throw new Error("a whole number ≥ 1");
            mutate(() => { b[k] = v; prune(d); });
          }, { hint: PARAM_HINT[k] });
        }
      }
      if (DISCRETE.has(b.type)) {
        field(box, "ts", b.ts ?? "", (s) => { const v = s.trim() === "" ? undefined : parseNum(s); if (v !== undefined && !(v > 0)) throw new Error("must be > 0"); mutate(() => { if (v === undefined) delete b.ts; else b.ts = v; }); },
          { placeholder: `dt = ${st.model.dt}`, hint: PARAM_HINT.ts });
      }
      if (b.type === "integrator") {
        field(box, "reset", b.reset ?? "", (v) => mutate(() => { if (v) b.reset = v; else delete b.reset; }),
          { options: [["", "none"], ["rising", "rising"], ["falling", "falling"], ["either", "either"]], hint: PARAM_HINT.reset });
      }
      const row = el("div", { class: "row" }, box);
      if (b.type === "subsystem") el("button", { onclick: () => enter(b.id) }, row, "Open subsystem");
      el("button", { onclick: () => deleteSelection(), title: "Delete (Del)" }, row, "Delete block");
      return;
    }
    if (st.sel && st.sel.kind === "wire") {
      const c = d.connections[st.sel.index];
      el("h3", {}, box, "Connection");
      el("div", { class: "info" }, box, `${c[0]} → ${c[1]}`);
      el("div", { class: "row" }, box).appendChild(el("button", { onclick: () => deleteSelection() }, null, "Delete connection"));
      return;
    }
    // model settings
    const m = st.model;
    el("h3", {}, box, st.stack.length ? `Subsystem ${st.stack[st.stack.length - 1]}` : "Model");
    if (st.stack.length) {
      el("div", { class: "info" }, box, "Inport blocks are the subsystem's inputs and outport blocks its outputs, numbered in the order they were added.");
    }
    field(box, "Model name", m.name, (v) => { if (!v.trim()) throw new Error("required"); mutate(() => (m.name = v.trim())); });
    field(box, "Solver", m.solver || "rk4", (v) => mutate(() => (m.solver = v)), {
      options: [["rk4", "RK4 (fixed step)"], ["euler", "Euler (fixed step)"], ["dopri45", "Dormand–Prince 4(5) (adaptive)"], ["rosenbrock", "Rosenbrock 2(3) (stiff, loose tol.)"], ["rodas4", "Rodas4 (stiff, tight tol.)"]],
      hint: "Code generation needs a fixed-step solver.",
    });
    field(box, "Stop time t_end [s]", m.t_end, (s) => { const v = parseNum(s); if (v < 0) throw new Error("must be ≥ 0"); mutate(() => (m.t_end = v)); });
    const adaptive = ["dopri45", "ode45", "rosenbrock", "ode23s", "rodas4", "rodas"].includes(m.solver);
    field(box, adaptive ? "Output interval dt [s]" : "Step size dt [s]", m.dt ?? 0.001, (s) => { const v = parseNum(s); if (!(v > 0)) throw new Error("must be > 0"); mutate(() => (m.dt = v)); },
      { hint: "Also the default sample time of discrete blocks." });
    if (adaptive) {
      const opt = (k, label, def) => field(box, label, m[k] ?? "", (s) => { const v = s.trim() === "" ? undefined : parseNum(s); if (v !== undefined && !(v > 0)) throw new Error("must be > 0"); mutate(() => { if (v === undefined) delete m[k]; else m[k] = v; }); }, { placeholder: def });
      opt("rtol", "Relative tolerance rtol", "1e-6");
      opt("atol", "Absolute tolerance atol", "1e-8");
      opt("max_step", "Max step [s]", "t_end / 10");
    }
    const info = el("div", { class: "info" }, box, "");
    call("check_model", { model: st.model }).then(
      (r) => { info.textContent = `${r.blocks} blocks after flattening · ${r.states} continuous + ${r.discrete_states} discrete states · ${r.zero_crossings} zero crossings`; },
      (e) => { info.className = "err"; info.textContent = String(e); },
    );
    const help = el("div", { class: "help" }, box);
    help.innerHTML = `<b>How to</b><br>Drag blocks from the palette (or click them). Drag from an output port (right) to an input port (left) to connect. Click a block to edit it; double-click a subsystem to open it.<br>
      Scroll or pinch to zoom, drag the background to pan.<br><kbd>Del</kbd> deletes the selection, <kbd>Ctrl/⌘ Z</kbd> undoes, <kbd>Ctrl/⌘ D</kbd> duplicates.`;
  }

  // ------------------------------------------------------------ editing
  function addBlock(type, x, y) {
    const d = diagram();
    const def = JSON.parse(JSON.stringify(DEFAULTS[type] || {}));
    const base = type === "inport" ? "in" : type === "outport" ? "out" : type;
    const b = Object.assign({ id: uniqueId(d, base), pos: [Math.round(x / 10) * 10, Math.round(y / 10) * 10], type }, def);
    mutate(() => { d.blocks.push(b); st.sel = { kind: "block", id: b.id }; });
  }
  function deleteSelection() {
    const d = diagram();
    if (!st.sel) return;
    mutate(() => {
      if (st.sel.kind === "block") {
        const id = st.sel.id;
        d.blocks = d.blocks.filter((b) => b.id !== id);
        d.connections = d.connections.filter(([s, t]) => parseEnd(s).id !== id && parseEnd(t).id !== id);
      } else {
        d.connections.splice(st.sel.index, 1);
      }
      st.sel = null;
    });
  }
  function duplicateSelection() {
    if (!st.sel || st.sel.kind !== "block") return;
    const d = diagram();
    const b = JSON.parse(JSON.stringify(blockById(st.sel.id)));
    b.id = uniqueId(d, b.id.replace(/\d+$/, ""));
    b.pos = [b.pos[0] + 30, b.pos[1] + 30];
    mutate(() => { d.blocks.push(b); st.sel = { kind: "block", id: b.id }; });
  }
  function connect(src, srcPort, dst, dstPort) {
    const d = diagram();
    mutate(() => {
      d.connections = d.connections.filter(([, t]) => { const e = parseEnd(t); return !(e.id === dst.id && e.port === dstPort); });
      d.connections.push([srcString(src, srcPort), `${dst.id}:${dstPort}`]);
      st.sel = null;
    });
  }
  function enter(id) {
    st.stack.push(id);
    st.sel = null;
    render();
    fit();
  }

  // ------------------------------------------------------------ pointer interaction
  function onPointerDown(e) {
    if (e.button !== 0 && e.button !== 1) return;
    svg().focus({ preventScroll: true });
    const port = e.target.closest("[data-port]");
    const g = e.target.closest("[data-block]");
    const wire = e.target.closest("[data-wire]");
    const [x, y] = toDiagram(e.clientX, e.clientY);
    if (e.button === 0 && port && g) {
      const b = blockById(g.dataset.block);
      st.drag = { kind: "wire", from: port.dataset.port, block: b, k: +port.dataset.k };
      e.preventDefault();
      return;
    }
    if (e.button === 0 && g) {
      const b = blockById(g.dataset.block);
      // double-click (detected here: selecting re-renders the block between the clicks)
      const now = performance.now();
      if (st.lastDown && st.lastDown.id === b.id && now - st.lastDown.t < 450) {
        st.lastDown = null;
        if (b.type === "subsystem") { enter(b.id); e.preventDefault(); return; }
      } else {
        st.lastDown = { id: b.id, t: now };
      }
      if (!st.sel || st.sel.kind !== "block" || st.sel.id !== b.id) { st.sel = { kind: "block", id: b.id }; renderDiagram(); renderProps(); }
      st.drag = { kind: "move", block: b, dx: x - b.pos[0], dy: y - b.pos[1], moved: false, before: JSON.stringify({ model: st.model, stack: st.stack }) };
      e.preventDefault();
      return;
    }
    if (e.button === 0 && wire) {
      st.sel = { kind: "wire", index: +wire.dataset.wire };
      renderDiagram();
      renderProps();
      return;
    }
    if (st.sel) { st.sel = null; renderDiagram(); renderProps(); }
    st.drag = { kind: "pan", x0: e.clientX, y0: e.clientY, vx: st.view.x, vy: st.view.y };
    svg().classList.add("panning");
  }

  function onPointerMove(e) {
    const dr = st.drag;
    if (!dr) return;
    if (dr.kind === "pan") {
      st.view.x = dr.vx + e.clientX - dr.x0;
      st.view.y = dr.vy + e.clientY - dr.y0;
      renderView();
    } else if (dr.kind === "move") {
      const [x, y] = toDiagram(e.clientX, e.clientY);
      const nx = Math.round((x - dr.dx) / 10) * 10, ny = Math.round((y - dr.dy) / 10) * 10;
      if (nx !== dr.block.pos[0] || ny !== dr.block.pos[1]) {
        dr.block.pos = [nx, ny];
        dr.moved = true;
        renderDiagram();
      }
    } else if (dr.kind === "wire") {
      const [x, y] = toDiagram(e.clientX, e.clientY);
      const b = dr.block;
      const p = dr.from === "out" ? outPort(b, dr.k) : inPort(b, dr.k);
      const t = st.root.querySelector(".me-temp");
      t.innerHTML = "";
      svgEl("path", { class: "me-wire temp", d: dr.from === "out" ? wirePath(p, [x + 6, y]) : wirePath([x, y], [p[0] + 6, p[1]]) }, t);
      st.root.querySelectorAll(".me-port.target").forEach((c) => c.classList.remove("target"));
      const over = document.elementFromPoint(e.clientX, e.clientY);
      const op = over && over.closest && over.closest("[data-port]");
      if (op && op.dataset.port !== dr.from) op.classList.add("target");
    }
  }

  function onPointerUp(e) {
    const dr = st.drag;
    if (!dr) return;
    st.drag = null;
    svg().classList.remove("panning");
    if (dr.kind === "move" && dr.moved) {
      st.undo.push(dr.before);
      st.redo = [];
      setDirty(true);
    } else if (dr.kind === "wire") {
      st.root.querySelector(".me-temp").innerHTML = "";
      const over = document.elementFromPoint(e.clientX, e.clientY);
      const op = over && over.closest && over.closest("[data-port]");
      const og = op && op.closest("[data-block]");
      if (op && og && op.dataset.port !== dr.from) {
        const other = blockById(og.dataset.block);
        if (dr.from === "out") connect(dr.block, dr.k + 1, other, +op.dataset.k + 1);
        else connect(other, +op.dataset.k + 1, dr.block, dr.k + 1);
      } else {
        renderDiagram();
      }
    }
  }

  function onWheel(e) {
    e.preventDefault();
    if (e.ctrlKey || e.metaKey || Math.abs(e.deltaY) > 40 && !e.deltaX) {
      zoomAt(Math.exp(-e.deltaY * (e.ctrlKey ? 0.01 : 0.002)), e.clientX, e.clientY);
    } else {
      st.view.x -= e.deltaX;
      st.view.y -= e.deltaY;
      renderView();
    }
  }

  function onKey(e) {
    if (!isOpen()) return;
    const typing = /^(INPUT|TEXTAREA|SELECT)$/.test(document.activeElement?.tagName || "");
    const modKey = navigator.platform.toUpperCase().includes("MAC") ? e.metaKey : e.ctrlKey;
    const k = e.key.toLowerCase();
    if (modKey && k === "s") { e.preventDefault(); e.stopImmediatePropagation(); save(e.shiftKey); return; }
    if (modKey && k === "n") { e.preventDefault(); e.stopImmediatePropagation(); return; }
    if (typing) return;
    if (modKey && k === "z") { e.preventDefault(); e.stopImmediatePropagation(); e.shiftKey ? restore(st.redo, st.undo) : restore(st.undo, st.redo); }
    else if (modKey && k === "y") { e.preventDefault(); e.stopImmediatePropagation(); restore(st.redo, st.undo); }
    else if (modKey && k === "d") { e.preventDefault(); e.stopImmediatePropagation(); duplicateSelection(); }
    else if (e.key === "Delete" || e.key === "Backspace") { if (st.sel) { e.preventDefault(); deleteSelection(); } }
    else if (e.key === "Escape") { if (st.stack.length) { st.stack.pop(); st.sel = null; render(); fit(); } else if (st.sel) { st.sel = null; render(); } }
  }

  // ------------------------------------------------------------ toolbar actions
  async function action(act) {
    switch (act) {
      case "undo": return restore(st.undo, st.redo);
      case "redo": return restore(st.redo, st.undo);
      case "save": return save(false);
      case "saveas": return save(true);
      case "simulate": return simulate();
      case "codegen": return codegen();
      case "close": return close();
      case "zoomin": { const r = svg().getBoundingClientRect(); return zoomAt(1.25, r.left + r.width / 2, r.top + r.height / 2); }
      case "zoomout": { const r = svg().getBoundingClientRect(); return zoomAt(0.8, r.left + r.width / 2, r.top + r.height / 2); }
      case "fit": return fit();
      case "hideresults": st.root.querySelector(".me-results").classList.add("hidden"); return;
      case "savecode": return saveCode();
    }
  }

  async function save(saveAs) {
    let path = st.path;
    if (!path || saveAs) {
      path = await pickSavePath(fileName(), [{ name: "Block diagram", extensions: ["json"] }]);
      if (!path) return;
      if (!/\.json$/i.test(path)) path += ".nmodel.json";
    }
    try {
      const r = await call("save_model", { path, model: st.model });
      st.path = r.path;
      setDirty(false);
      toast(`Saved ${fileName()}`);
    } catch (e) {
      toast(String(e), true);
    }
  }

  function showResults(tab) {
    st.resultTab = tab;
    st.root.querySelector(".me-results").classList.remove("hidden");
    renderResults();
  }

  // Simulations run in the kernel's background; the plots are refreshed from snapshots
  // while they run (live scopes), and the button stops them.
  async function simulate() {
    const btn = st.root.querySelector('[data-act="simulate"]');
    if (st.job) {
      // second press: stop the running simulation
      try { await call("simulate_model_stop", { job: st.job }); } catch (e) { /* already finished */ }
      return;
    }
    let job;
    try {
      job = (await call("simulate_model_start", { model: st.model })).job;
    } catch (e) {
      st.result = null;
      st.live = null;
      st.error = String(e);
      showResults("plots");
      return;
    }
    st.job = job;
    st.result = null;
    st.live = { time: 0, t_end: st.model.t_end, figures: [] };
    st.error = null;
    btn.textContent = "■ Stop";
    btn.title = "Stop the simulation";
    showResults("plots");
    try {
      for (;;) {
        await new Promise((r) => setTimeout(r, 150));
        if (st.job !== job) return; // the editor was closed or another run started
        const p = await call("simulate_model_poll", { job });
        if (p.done) {
          st.result = p;
          st.live = null;
          break;
        }
        if (p.figures.length) {
          st.live = p;
          if (st.resultTab === "plots") renderResults();
        }
      }
    } catch (e) {
      st.result = null;
      if (/simulation stopped/.test(String(e)) && st.live && st.live.figures.length) {
        st.live.stopped = true; // keep the plots up to where it stopped
        st.error = null;
      } else {
        st.live = null;
        st.error = /simulation stopped/.test(String(e)) ? "Simulation stopped." : String(e);
      }
    } finally {
      if (st.job === job) {
        st.job = null;
        btn.textContent = "▶ Simulate";
        btn.title = "Simulate and plot the scopes and outports";
      }
    }
    showResults("plots");
  }

  async function codegen() {
    try {
      st.code = await call("codegen_model", { model: st.model });
      st.codeError = null;
      st.codeTab = 1;
    } catch (e) {
      st.code = null;
      st.codeError = String(e);
    }
    showResults("code");
  }

  async function saveCode() {
    let dir;
    if (window.__TAURI__) dir = await window.__TAURI__.dialog.open({ directory: true, multiple: false });
    else dir = prompt("Folder to write the C files to:", `${(st.model.name || "model").replace(/\W/g, "_")}_c`);
    if (!dir) return;
    try {
      await call("codegen_model", { model: st.model, dir });
      toast(`Wrote ${st.code.files.length} files to ${dir}`);
    } catch (e) {
      toast(String(e), true);
    }
  }

  function renderResults() {
    const head = st.root.querySelector(".me-results-head");
    head.querySelectorAll(".tab").forEach((t) => t.classList.toggle("active", t.dataset.tab === st.resultTab));
    const meta = head.querySelector(".meta");
    const body = st.root.querySelector(".me-results-body");
    body.innerHTML = "";
    meta.textContent = meta.title = "";
    if (st.resultTab === "plots") {
      if (st.live) {
        const pct = st.live.t_end > 0 ? Math.min(100, (100 * st.live.time) / st.live.t_end) : 0;
        meta.textContent = `${st.live.stopped ? "stopped" : "running"} · t = ${fmt(st.live.time)} s of ${fmt(st.live.t_end)} s (${pct.toFixed(0)}%)`;
        meta.title = meta.textContent;
        const grid = el("div", { class: "me-plots" }, body);
        for (const f of st.live.figures) el("figure", { style: "margin:0" }, grid).innerHTML = f; // Numera's own SVG renderer
        if (!st.live.figures.length) el("div", { class: "empty" }, body, "Simulating…");
        return;
      }
      if (st.error) { el("div", { class: "me-error" }, body, st.error); return; }
      if (!st.result) { el("div", { class: "empty" }, body, "Press ▶ Simulate to plot the scopes and outports."); return; }
      const r = st.result;
      const s = r.stats;
      meta.title = meta.textContent = `${r.solver || st.model.solver || "rk4"} · ${s.steps} steps${s.rejected ? ` (${s.rejected} rejected${s.dense_rejected ? `, ${s.dense_rejected} for output accuracy` : ""})` : ""} · ${s.rhs_evals} evaluations${s.jacobians ? ` · ${s.jacobians} Jacobians` : ""}${r.events.length ? ` · ${r.events.length} events` : ""} · ${r.t.length} points`;
      const grid = el("div", { class: "me-plots" }, body);
      for (const f of r.figures) {
        const fig = el("figure", { style: "margin:0" }, grid);
        fig.innerHTML = f; // produced by Numera's own SVG renderer
      }
      if (!r.figures.length) el("div", { class: "empty" }, body, "Add a scope or outport block to see signals here.");
    } else {
      if (st.codeError) { el("div", { class: "me-error" }, body, st.codeError); return; }
      if (!st.code) { el("div", { class: "empty" }, body, "Press Generate C to produce allocation-free C99 code."); return; }
      meta.textContent = "C99, static memory: call init() once, then step() every dt.";
      const tabs = el("div", { class: "me-code-tabs" }, body);
      st.code.files.forEach((f, i) => el("button", { class: i === st.codeTab ? "active" : "", onclick: () => { st.codeTab = i; renderResults(); } }, tabs, f.name));
      el("span", { style: "flex:1" }, tabs);
      el("button", { "data-act": "savecode", title: "Write the files to a folder" }, tabs, "Save files…");
      el("pre", { class: "me-code" }, body, st.code.files[st.codeTab].content);
    }
  }

  // ------------------------------------------------------------ open / close
  function show(model, path) {
    if (!st.root) build();
    stopJob();
    st.model = model;
    st.path = path;
    st.stack = [];
    st.sel = null;
    st.undo = [];
    st.redo = [];
    st.result = st.code = st.error = st.codeError = st.live = null;
    st.root.classList.remove("hidden");
    st.root.querySelector(".me-results").classList.add("hidden");
    st.dirty = false;
    render();
    requestAnimationFrame(fit);
  }

  async function open(path) {
    if (isOpen() && st.dirty && !confirm("Discard unsaved changes to the model?")) return;
    try {
      const r = await call("open_model", { path });
      show(r.model, r.path);
    } catch (e) {
      toast(String(e), true);
    }
  }

  function create() {
    if (isOpen() && st.dirty && !confirm("Discard unsaved changes to the model?")) return;
    show({
      name: "untitled",
      dt: 0.01,
      t_end: 10,
      solver: "rk4",
      blocks: [
        { id: "input", pos: [40, 60], type: "step", time: 1, before: 0, after: 1 },
        { id: "plant", pos: [240, 60], type: "transfer_fn", num: [1], den: [1, 1] },
        { id: "output", pos: [440, 60], type: "scope" },
      ],
      connections: [["input", "plant:1"], ["plant", "output:1"]],
    }, null);
    st.dirty = true;
    setDirty(true);
  }

  /** Stop a running simulation (its polling loop ends when it sees st.job change). */
  function stopJob() {
    if (!st.job) return;
    call("simulate_model_stop", { job: st.job }).catch(() => {});
    st.job = null;
    st.live = null;
    const btn = st.root && st.root.querySelector('[data-act="simulate"]');
    if (btn) { btn.textContent = "▶ Simulate"; btn.title = "Simulate and plot the scopes and outports"; }
  }

  function close() {
    if (st.dirty && !confirm("Close the model without saving?")) return;
    stopJob();
    st.root.classList.add("hidden");
    st.dirty = false;
    if (typeof markDirty === "function") markDirty(typeof nb !== "undefined" && nb.dirty);
  }

  const isOpen = () => !!st.root && !st.root.classList.contains("hidden");

  window.NumeraModelEditor = { open, create, close, isOpen, isModelPath: (p) => /\.nmodel\.json$/i.test(p || "") };

  // "New model" button next to the notebook actions
  document.addEventListener("DOMContentLoaded", () => {
    const nav = document.querySelector(".toolbar .actions");
    const anchor = document.getElementById("btnExport");
    if (!nav || !anchor) return;
    const b = document.createElement("button");
    b.id = "btnNewModel";
    b.className = "icon-btn";
    b.innerHTML = '<svg class="icon" aria-hidden="true"><use href="#i-model"/></svg>';
    b.title = "New block diagram (opens the block editor)";
    b.setAttribute("aria-label", "New block diagram");
    b.addEventListener("click", create);
    anchor.after(b);
  });
  window.addEventListener("beforeunload", (e) => { if (isOpen() && st.dirty && !window.__TAURI__) e.preventDefault(); });
})();
