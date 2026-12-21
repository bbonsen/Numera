// What the AI assistant can do with the user's open files: the tools it is offered, and the
// pure helpers behind them (no DOM): planning a change to the cells of a notebook or script,
// a line diff for the preview, and a short summary of a simulation for the model to read.
//
// chat.js runs the tools: reading is free, every change is shown as a diff or a list with
// Apply and Reject, and running code asks first unless Settings › AI assistant says otherwise.
// The app's own editors make the change (app.js `NumeraApp.assistant`, model-editor.js
// `NumeraModelEditor.assistant`), so it is marked as unsaved and can be undone.
(function (root) {
  "use strict";

  // ------------------------------------------------------------ the tools
  const FILE = {
    type: "string",
    description: "The file as list_open_files names it (its name, or #id for notebooks and scripts). Leave out for the one in view.",
  };
  const TOOLS = [
    {
      name: "list_open_files",
      description: "List the notebooks, scripts and block diagrams open in Numera, with which one is in view and which have unsaved changes.",
      input_schema: { type: "object", properties: {} },
    },
    {
      name: "read_file",
      description:
        "Read an open file. Notebooks and scripts come as numbered cells (scripts: one cell per %% section) with the output, " +
        "error and plot count of cells that ran; a script also comes as one text. A block diagram comes as its JSON model.",
      input_schema: { type: "object", properties: { file: FILE } },
    },
    {
      name: "edit_file",
      description:
        "Change an open notebook or script. The user sees the change as a diff and applies or rejects it; the result says which. " +
        "Give `changes`, applied in order, with cell numbers as read_file gave them (before this change): " +
        '{"op":"edit","cell":2,"old":"exact text","new":"replacement"} (old must occur once in that cell), ' +
        '{"op":"replace","cell":2,"source":"whole new text"}, ' +
        '{"op":"insert","after":2,"kind":"code","source":"..."} (after 0: at the top; kind code or markdown, scripts take code only; ' +
        "a new script section starts with a %% line), " +
        '{"op":"delete","cell":3}. ' +
        "For a script you may instead give `text`, the whole new script.",
      input_schema: {
        type: "object",
        properties: {
          file: FILE,
          summary: { type: "string", description: "One sentence: what the change does." },
          changes: { type: "array", items: { type: "object" }, description: "Cell operations, applied in order." },
          text: { type: "string", description: "Scripts only: the whole new text, instead of changes." },
        },
        required: ["summary"],
      },
    },
    {
      name: "edit_diagram",
      description:
        "Change an open block diagram (.nsim). The user sees the list of changes and applies or rejects it (one undo step). " +
        "Operations, applied in order: " +
        '{"op":"add","type":"gain","id":"k2","params":{"k":3},"near":"sum1"} (params override the defaults; near is optional), ' +
        '{"op":"remove","id":"k2"} (its wires go too), {"op":"set","id":"k2","params":{"k":"2*Kp"}} (null restores the default), ' +
        '{"op":"connect","from":"sum1","to":"k2:1"} (ports "id:n" counted from 1; a wire into an input that has one replaces it), ' +
        '{"op":"disconnect","from":"sum1","to":"k2:1"}, {"op":"rename","id":"k2","to":"gain2"}, ' +
        'and for physical components (Resistor, Capacitor, Mass, …), joined port to port: {"op":"link","a":"R1.n","b":"C1.p"}, {"op":"unlink","a":"R1.n","b":"C1.p"}. ' +
        'Add "in":"sub1/inner" to work inside a subsystem. Parameters are numbers or Numera expressions in strings. ' +
        "The system prompt lists the block types when a diagram is open.",
      input_schema: {
        type: "object",
        properties: {
          file: FILE,
          summary: { type: "string", description: "One sentence: what the change does." },
          changes: { type: "array", items: { type: "object" } },
        },
        required: ["summary", "changes"],
      },
    },
    {
      name: "run_code",
      description: "Run Numera code in the console, in the shared workspace, and return its output, error and plot count.",
      input_schema: { type: "object", properties: { code: { type: "string" } }, required: ["code"] },
    },
    {
      name: "run_cells",
      description:
        "Run cells of an open notebook or script, in order, as the Run button does; stops at the first error. " +
        "Returns each cell's output, error and plot count. Leave out `cells` to run them all.",
      input_schema: {
        type: "object",
        properties: { file: FILE, cells: { type: "array", items: { type: "integer" }, description: "Cell numbers, from 1." } },
      },
    },
    {
      name: "simulate",
      description: "Simulate an open block diagram as its Simulate button does, and return a summary: signals (first, last, min, max), solver statistics, variables saved to the workspace, or the error.",
      input_schema: { type: "object", properties: { file: FILE } },
    },
  ];
  const CHANGES = new Set(["edit_file", "edit_diagram"]);
  const RUNS = new Set(["run_code", "run_cells", "simulate"]);

  /** The tools as each provider wants them. */
  function toolsFor(provider) {
    if (provider === "anthropic") return TOOLS.map((t) => ({ name: t.name, description: t.description, input_schema: t.input_schema }));
    return TOOLS.map((t) => ({ type: "function", function: { name: t.name, description: t.description, parameters: t.input_schema } }));
  }

  const PROMPT =
    "You can work on the user's open files with tools: list_open_files and read_file to look, edit_file (notebooks and " +
    "scripts) and edit_diagram (block diagrams) to change them, and run_code, run_cells and simulate to run code and check " +
    "the result. Read a file before you change it. Every change is shown to the user, who applies or rejects it; a running " +
    "request may be declined too. After a change, run it and fix what fails, but do not run code with lasting effects " +
    "(writing or deleting files, long loops) without saying why. Keep the answer short: the user sees the changes and " +
    "the results.";

  // ------------------------------------------------------------ changes to cells
  const SECTION = /^[ \t]*%%/;
  /** A script's text as cells: a line starting with %% begins a new section. */
  function splitScript(text) {
    const lines = String(text).replace(/\r\n?/g, "\n").split("\n");
    const out = [];
    let cur = [];
    const flush = () => {
      const s = cur.join("\n").replace(/\n+$/, "");
      if (s.trim() || out.length === 0) out.push(s);
      cur = [];
    };
    for (const l of lines) {
      if (SECTION.test(l) && cur.some((x) => x.trim())) flush();
      cur.push(l);
    }
    flush();
    if (out.length > 1 && !out[0].trim()) out.shift();
    return out.map((source) => ({ kind: "code", source }));
  }
  /** The cells of a script as the text saved to disk. */
  const joinScript = (cells) => cells.map((c) => c.source).join("\n\n");

  /**
   * Apply `input` (edit_file's arguments) to `cells` ([{ kind, source }]) without touching
   * them. Returns { cells: [{ kind, source, orig }], lines: [{ text, error }], error }: `orig`
   * is the cell's index before the change (null for new cells).
   */
  function planCells(cells, input, script) {
    const list = cells.map((c, i) => ({ kind: c.kind, source: c.source, orig: i }));
    const lines = [];
    if (typeof input.text === "string") {
      if (!script) return { cells: list, lines, error: "`text` is for scripts only: give `changes` for a notebook" };
      return { cells: splitScript(input.text).map((c) => ({ ...c, orig: null })), lines, whole: true };
    }
    const changes = Array.isArray(input.changes) ? input.changes : [];
    if (!changes.length) return { cells: list, lines, error: "give `changes` (or, for a script, `text`)" };
    const at = (n) => {
      const k = Number(n);
      if (!Number.isInteger(k) || k < 1 || k > cells.length) throw new Error(`there is no cell ${n} (cells 1 to ${cells.length})`);
      const j = list.findIndex((c) => c.orig === k - 1);
      if (j < 0) throw new Error(`cell ${n} was deleted by an earlier change`);
      return j;
    };
    for (const op of changes) {
      const line = { text: String(op?.op ?? "?") };
      lines.push(line);
      try {
        switch (op?.op) {
          case "edit": {
            line.text = `Edit cell ${op.cell}`;
            const j = at(op.cell);
            const old = String(op.old ?? "");
            if (!old) throw new Error("`old` is empty");
            const n = list[j].source.split(old).length - 1;
            if (n !== 1) throw new Error(n ? `the text occurs ${n} times: give more of it` : "the text is not in this cell");
            list[j].source = list[j].source.replace(old, () => String(op.new ?? ""));
            break;
          }
          case "replace": {
            line.text = `Replace cell ${op.cell}`;
            const j = at(op.cell);
            if (typeof op.source !== "string") throw new Error("`source` is missing");
            list[j].source = op.source;
            break;
          }
          case "insert": {
            const kind = op.kind === "markdown" || op.kind === "text" ? "markdown" : "code";
            if (script && kind !== "code") throw new Error("scripts hold code only");
            const after = Number(op.after ?? cells.length);
            line.text = after ? `New ${kind === "code" ? "code" : "text"} cell after cell ${after}` : `New ${kind === "code" ? "code" : "text"} cell at the top`;
            const j = after === 0 ? -1 : at(after);
            // after the cell and anything already inserted after it
            let k = j + 1;
            while (k < list.length && list[k].orig === null) k++;
            let source = String(op.source ?? "");
            if (script && k > 0 && !SECTION.test(source.split("\n", 1)[0])) source = `%%\n${source}`;
            list.splice(k, 0, { kind, source, orig: null });
            break;
          }
          case "delete": {
            line.text = `Delete cell ${op.cell}`;
            list.splice(at(op.cell), 1);
            break;
          }
          default:
            throw new Error("unknown operation (edit, replace, insert, delete)");
        }
      } catch (e) {
        line.error = e.message;
      }
    }
    if (!list.length) list.push({ kind: "code", source: "", orig: null });
    const bad = lines.find((l) => l.error);
    return { cells: list, lines, error: bad ? `${bad.text}: ${bad.error}` : null };
  }

  // ------------------------------------------------------------ diff
  /** Lines of `a` and `b` compared: [{ t: " " | "-" | "+", s }]. */
  function diffLines(a, b) {
    const x = String(a).split("\n");
    const y = String(b).split("\n");
    // the common start and end first, then a longest common subsequence of the middle
    let s = 0;
    while (s < x.length && s < y.length && x[s] === y[s]) s++;
    let e = 0;
    while (e < x.length - s && e < y.length - s && x[x.length - 1 - e] === y[y.length - 1 - e]) e++;
    const xm = x.slice(s, x.length - e);
    const ym = y.slice(s, y.length - e);
    const out = x.slice(0, s).map((l) => ({ t: " ", s: l }));
    if (xm.length * ym.length > 4e6) {
      // too long to compare line by line: all out, all in
      xm.forEach((l) => out.push({ t: "-", s: l }));
      ym.forEach((l) => out.push({ t: "+", s: l }));
    } else {
      const n = xm.length;
      const m = ym.length;
      const L = Array.from({ length: n + 1 }, () => new Uint32Array(m + 1));
      for (let i = n - 1; i >= 0; i--) for (let j = m - 1; j >= 0; j--) L[i][j] = xm[i] === ym[j] ? L[i + 1][j + 1] + 1 : Math.max(L[i + 1][j], L[i][j + 1]);
      let i = 0;
      let j = 0;
      while (i < n || j < m) {
        if (i < n && j < m && xm[i] === ym[j]) { out.push({ t: " ", s: xm[i] }); i++; j++; }
        else if (i < n && (j === m || L[i + 1][j] >= L[i][j + 1])) out.push({ t: "-", s: xm[i++] });
        else out.push({ t: "+", s: ym[j++] });
      }
    }
    x.slice(x.length - e).forEach((l) => out.push({ t: " ", s: l }));
    return out;
  }
  /** Only the changed lines and `ctx` lines around them; gaps as { t: "…", n }. */
  function trimDiff(d, ctx = 2) {
    const keep = d.map((l, i) => d.slice(Math.max(0, i - ctx), i + ctx + 1).some((q) => q.t !== " "));
    const out = [];
    let skipped = 0;
    d.forEach((l, i) => {
      if (keep[i]) {
        if (skipped) out.push({ t: "…", n: skipped });
        skipped = 0;
        out.push(l);
      } else skipped++;
    });
    if (skipped) out.push({ t: "…", n: skipped });
    return out;
  }

  /**
   * The preview of a planned change, cell by cell: [{ title, diff }], only the cells that
   * change (diff from trimDiff).
   */
  function previewCells(before, plan) {
    if (plan.whole) return [{ title: "Script", diff: trimDiff(diffLines(joinScript(before), joinScript(plan.cells))) }];
    const out = [];
    const kindName = (k) => (k === "markdown" ? "text" : "code");
    const kept = new Set(plan.cells.map((c) => c.orig).filter((o) => o !== null));
    let n = 0;
    // a deleted cell shows after the cell that came before it
    const placeOf = (i) => {
      let at = 0;
      plan.cells.forEach((c, k) => { if (c.orig !== null && c.orig < i) at = k + 1; });
      return at + 0.5;
    };
    before.forEach((c, i) => {
      if (!kept.has(i)) out.push({ at: placeOf(i), title: `Cell ${i + 1} (${kindName(c.kind)}) deleted`, diff: diffLines(c.source, "").filter((l) => l.t === "-") });
    });
    for (const c of plan.cells) {
      n++;
      if (c.orig === null) out.push({ at: n, title: `New ${kindName(c.kind)} cell (cell ${n} after the change)`, diff: c.source.split("\n").map((s) => ({ t: "+", s })) });
      else if (c.source !== before[c.orig].source) out.push({ at: n, title: `Cell ${c.orig + 1} (${kindName(c.kind)})`, diff: trimDiff(diffLines(before[c.orig].source, c.source)) });
    }
    return out.sort((a, b) => a.at - b.at).map(({ title, diff }) => ({ title, diff }));
  }

  // ------------------------------------------------------------ results for the model
  const MAX_OUT = 4000;
  const clip = (s, n = MAX_OUT) => {
    s = String(s ?? "");
    return s.length > n ? s.slice(0, n) + `\n… (${s.length - n} more characters)` : s;
  };
  const num = (v) => (Number.isFinite(v) ? Number(v.toPrecision(6)) : v === Infinity ? "Inf" : v === -Infinity ? "-Inf" : "NaN");

  /** A simulation result (simulate_model_poll when done) as a short object for the model. */
  function summarizeSim(r, maxSignals = 40) {
    const t = r?.t || [];
    const names = Object.keys(r?.signals || {});
    const signals = {};
    for (const name of names.slice(0, maxSignals)) {
      const v = (r.signals[name] || []).filter((x) => typeof x === "number");
      if (!v.length) continue;
      let lo = Infinity;
      let hi = -Infinity;
      for (const x of v) { if (x < lo) lo = x; if (x > hi) hi = x; }
      signals[name] = { first: num(v[0]), last: num(v[v.length - 1]), min: num(lo), max: num(hi) };
    }
    const out = { t_start: num(t[0] ?? 0), t_end: num(t[t.length - 1] ?? 0), points: t.length, signals };
    if (names.length > maxSignals) out.more_signals = names.length - maxSignals;
    if (r?.stats) out.solver = r.stats;
    if (r?.events?.length) out.events = r.events.length;
    if (r?.saved?.length) out.saved_to_workspace = r.saved;
    if (r?.figures?.length) out.plots = r.figures.length;
    return out;
  }

  const api = { TOOLS, CHANGES, RUNS, PROMPT, toolsFor, splitScript, joinScript, planCells, diffLines, trimDiff, previewCells, summarizeSim, clip };
  root.NumeraChatTools = api;
  if (typeof module === "object" && module.exports) module.exports = api;
})(typeof window !== "undefined" ? window : globalThis);
