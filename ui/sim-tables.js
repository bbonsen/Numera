// Editors for the model editor that are tables: the truth table block (conditions × decisions,
// actions) and the model's bus types. Kept apart from model-editor.js so the checks run in the
// tests (ui/tests/sim-tables.test.mjs) without a page.
//
//   check(conditions, actions, decisions)   the truth table's errors (missing cases, decisions
//                                           never taken, bad cells) and notes (overlaps), as
//                                           the simulator reports them (numera-sim truth_table.rs)
//   busTypeErrors(types)                    what is wrong with bus types: names, unknown
//                                           nested types, a type that contains itself
//   busWidth(types, name)                   the number of values of a bus type
//   truthTableEditor(box, b, ui)            the grid in the properties panel
//   busTypesEditor(box, m, ui)              the bus types of a model
//
// `ui` is `{ el, mutate }`: the editor's element helper and its undoable change.
(function (root) {
  "use strict";

  const MAX_CONDITIONS = 16;
  /** A cell of a decision: "T", "F", "-", or null when it is none of them. */
  function cell(s) {
    s = String(s ?? "").trim();
    if (["T", "t", "1", "true"].includes(s)) return "T";
    if (["F", "f", "0", "false"].includes(s)) return "F";
    if (["-", "", "x", "X", "*"].includes(s)) return "-";
    return null;
  }
  const matches = (col, c) => col.every((v, k) => v === "-" || (v === "T") === (((c >> k) & 1) === 1));
  const caseText = (n, c) => Array.from({ length: n }, (_, k) => ((c >> k) & 1 ? "T" : "F")).join(" ");

  /** The truth table's errors and notes. */
  function check(conditions, actions, decisions) {
    conditions = conditions || []; actions = actions || []; decisions = decisions || [];
    const n = conditions.length, errors = [], notes = [];
    if (n > MAX_CONDITIONS) return { errors: [`at most ${MAX_CONDITIONS} conditions, not ${n}`], notes };
    if (!decisions.length) return { errors: ["no decisions"], notes };
    conditions.forEach((c, k) => { if (!String(c).trim()) errors.push(`condition ${k + 1} is empty`); });
    const cols = [];
    decisions.forEach((d, j) => {
      const vals = d.values || [];
      if (vals.length !== n) errors.push(`decision ${j + 1} has ${vals.length} value(s); give one (T, F or -) per condition (${n})`);
      const col = vals.map(cell);
      col.forEach((v, k) => { if (v === null) errors.push(`decision ${j + 1}, condition ${k + 1}: \`${vals[k]}\` is not T, F or -`); });
      (d.actions || []).forEach((a) => { if (!(a >= 1 && a <= actions.length)) errors.push(`decision ${j + 1} runs action ${a}, but there are ${actions.length} action(s)`); });
      cols.push(col);
    });
    if (errors.length) return { errors, notes };
    const all = 1 << n;
    const takenBy = [];
    const missing = [];
    for (let c = 0; c < all; c++) {
      const t = cols.findIndex((col) => matches(col, c));
      takenBy.push(t);
      if (t < 0) missing.push(c);
    }
    if (missing.length) {
      const shown = missing.slice(0, 4).map((c) => `[${caseText(n, c)}]`).join(", ");
      errors.push(`misses ${missing.length} case(s) of its conditions: ${shown}${missing.length > 4 ? ` and ${missing.length - 4} more` : ""} (add decisions, or a last decision of - as the default)`);
      return { errors, notes };
    }
    cols.forEach((col, j) => {
      const mine = [];
      for (let c = 0; c < all; c++) if (matches(col, c)) mine.push(c);
      const earlier = [...new Set(mine.map((c) => takenBy[c]).filter((t) => t !== j))].sort((a, b) => a - b).map((e) => e + 1);
      if (mine.every((c) => takenBy[c] !== j)) {
        errors.push(`decision ${j + 1} is never taken: decision${earlier.length === 1 ? "" : "s"} ${earlier.join(", ")} cover${earlier.length === 1 ? "s" : ""} every case it matches`);
      } else if (earlier.length && !col.every((v) => v === "-")) {
        notes.push(`decision ${j + 1} shares cases with decision ${earlier.join(", ")} (the earlier one is taken)`);
      }
    });
    return { errors, notes };
  }

  /** A new truth table block's parameters. */
  function newTable() {
    return {
      inputs: ["u"], outputs: ["y"],
      conditions: ["u > 0"],
      actions: ["y = 1;", "y = 0;"],
      decisions: [{ values: ["T"], actions: [1] }, { values: ["-"], actions: [2] }],
    };
  }

  // ---------------------------------------------------------------- bus types
  const DTYPES = ["double", "single", "boolean", "int8", "uint8", "int16", "uint16", "int32", "uint32"];
  const IDENT = /^[A-Za-z_][A-Za-z0-9_]*$/;

  function busTypeErrors(types) {
    types = types || {};
    const errors = [];
    for (const [name, elems] of Object.entries(types)) {
      if (!IDENT.test(name)) errors.push(`\`${name}\` is not a valid bus type name (letters, digits, _)`);
      if (!Array.isArray(elems) || !elems.length) { errors.push(`bus type ${name} has no elements`); continue; }
      const seen = new Set();
      for (const e of elems) {
        if (!IDENT.test(e.name || "")) errors.push(`bus type ${name}: \`${e.name ?? ""}\` is not a valid element name`);
        if (seen.has(e.name)) errors.push(`bus type ${name}: two elements are named \`${e.name}\``);
        seen.add(e.name);
        if (e.bus && !(e.bus in types)) errors.push(`bus type ${name}, element ${e.name}: there is no bus type \`${e.bus}\``);
        if (!e.bus && e.width !== undefined && !(Number.isInteger(e.width) && e.width >= 1)) errors.push(`bus type ${name}: element ${e.name} needs a width of at least 1`);
        if (e.type && !DTYPES.includes(e.type)) errors.push(`bus type ${name}: element ${e.name} has the unknown data type ${e.type}`);
      }
    }
    // a type that contains itself
    const visit = (name, path) => {
      if (path.includes(name)) return [...path, name];
      for (const e of types[name] || []) {
        if (e.bus && e.bus in types) { const c = visit(e.bus, [...path, name]); if (c) return c; }
      }
      return null;
    };
    for (const name of Object.keys(types)) {
      const c = visit(name, []);
      if (c) { errors.push(`bus type ${c[c.length - 1]} contains itself (${c.join(" → ")})`); break; }
    }
    return errors;
  }

  /** The number of values of bus type `name` (NaN when it cannot be worked out). */
  function busWidth(types, name, depth = 0) {
    const elems = (types || {})[name];
    if (!elems || depth > 32) return NaN;
    return elems.reduce((s, e) => s + (e.bus ? busWidth(types, e.bus, depth + 1) : e.width ?? 1), 0);
  }

  // ---------------------------------------------------------------- the editors
  const NEXT = { T: "F", F: "-", "-": "T" };

  /** The grid of a truth table block: conditions as rows, decisions as columns, then actions. */
  function truthTableEditor(box, b, { el, mutate }) {
    const conds = b.conditions || (b.conditions = []);
    const acts = b.actions || (b.actions = []);
    const decs = b.decisions || (b.decisions = []);
    el("label", {}, box, "Conditions and decisions");
    const wrap = el("div", { class: "me-tt" }, box);
    const table = el("table", {}, wrap);
    const head = el("tr", {}, table);
    el("th", {}, head, "");
    el("th", {}, head, "Condition");
    decs.forEach((d, j) => {
      const th = el("th", { title: `Decision ${j + 1}` }, head, `D${j + 1}`);
      el("button", { class: "tt-x", title: `Remove decision ${j + 1}`, onclick: () => mutate(() => decs.splice(j, 1)) }, th, "×");
    });
    conds.forEach((c, k) => {
      const tr = el("tr", {}, table);
      const td0 = el("td", { class: "tt-n" }, tr, String(k + 1));
      el("button", { class: "tt-x", title: `Remove condition ${k + 1}`, onclick: () => mutate(() => { conds.splice(k, 1); decs.forEach((d) => d.values?.splice(k, 1)); }) }, td0, "×");
      const tdc = el("td", {}, tr);
      const inp = el("input", { type: "text", spellcheck: "false", value: c }, tdc);
      inp.addEventListener("change", () => mutate(() => (conds[k] = inp.value.trim())));
      decs.forEach((d, j) => {
        const v = cell(d.values?.[k]) ?? "?";
        const td = el("td", {}, tr);
        el("button", { class: "tt-cell tt-" + (v === "-" ? "any" : v), title: "T (true), F (false) or - (either): click to change", onclick: () => mutate(() => {
          d.values = d.values || [];
          while (d.values.length < conds.length) d.values.push("-");
          d.values[k] = NEXT[v] || "-";
        }) }, td, v);
      });
    });
    const ar = el("tr", { class: "tt-acts" }, table);
    el("td", {}, ar, "");
    el("td", {}, ar, "Actions");
    decs.forEach((d) => {
      const td = el("td", {}, ar);
      const inp = el("input", { type: "text", spellcheck: "false", value: (d.actions || []).join(","), title: "the actions it runs, by number, in order: 1,3" }, td);
      inp.addEventListener("change", () => {
        const v = inp.value.split(/[\s,]+/).filter(Boolean).map(Number);
        if (v.some((x) => !Number.isInteger(x) || x < 1)) { inp.classList.add("bad"); inp.title = "action numbers: 1, 2, …"; return; }
        mutate(() => (d.actions = v));
      });
    });
    const row = el("div", { class: "row" }, box);
    el("button", { onclick: () => mutate(() => { conds.push(""); decs.forEach((d) => (d.values = [...(d.values || []), "-"])); }) }, row, "+ Condition");
    el("button", { onclick: () => mutate(() => decs.push({ values: conds.map(() => "-"), actions: [] })) }, row, "+ Decision");
    el("label", {}, box, "Actions");
    acts.forEach((a, k) => {
      const line = el("div", { class: "tt-action" }, box);
      el("span", { class: "tt-n" }, line, String(k + 1));
      const ta = el("textarea", { spellcheck: "false", rows: "1" }, line);
      ta.value = a;
      ta.addEventListener("change", () => mutate(() => (acts[k] = ta.value)));
      el("button", { class: "tt-x", title: `Remove action ${k + 1} (later numbers move up)`, onclick: () => mutate(() => {
        acts.splice(k, 1);
        for (const d of decs) d.actions = (d.actions || []).filter((x) => x !== k + 1).map((x) => (x > k + 1 ? x - 1 : x));
      }) }, line, "×");
    });
    el("button", { onclick: () => mutate(() => acts.push("")) }, el("div", { class: "row" }, box), "+ Action");
    el("div", { class: "hint" }, box, "Each run, the conditions are evaluated and the first decision whose column matches (T true, F false, - either) runs its actions, in order. Outputs that no action sets keep their value. Every combination of the conditions must be covered: a last decision of - is the default.");
    const { errors, notes } = check(conds, acts, decs);
    for (const e of errors) el("div", { class: "err" }, box, e);
    for (const n of notes) el("div", { class: "muted" }, box, n);
  }

  /** The model's bus types: one table per type, an element per row. */
  function busTypesEditor(box, m, { el, mutate }) {
    const types = m.bus_types || {};
    const names = Object.keys(types);
    el("label", {}, box, "Bus types");
    const done = (fn) => mutate(() => { if (!m.bus_types) m.bus_types = {}; fn(m.bus_types); if (!Object.keys(m.bus_types).length) delete m.bus_types; });
    for (const name of names) {
      const t = el("div", { class: "me-bt" }, box);
      const top = el("div", { class: "row" }, t);
      const nm = el("input", { type: "text", spellcheck: "false", value: name, title: "the bus type's name" }, top);
      nm.addEventListener("change", () => {
        const v = nm.value.trim();
        if (!IDENT.test(v) || (v !== name && v in types)) { nm.classList.add("bad"); nm.title = "a new name: letters, digits, _"; return; }
        done((bt) => {
          const next = {};
          for (const [k, x] of Object.entries(bt)) next[k === name ? v : k] = x;
          for (const x of Object.values(next)) for (const e of x) if (e.bus === name) e.bus = v;
          Object.keys(bt).forEach((k) => delete bt[k]);
          Object.assign(bt, next);
          renameUses(m, name, v);
        });
      });
      el("span", { class: "muted" }, top, `${busWidth(types, name) || "?"} values`);
      el("button", { class: "tt-x", title: `Remove bus type ${name}`, onclick: () => done((bt) => delete bt[name]) }, top, "×");
      const table = el("table", {}, t);
      const hr = el("tr", {}, table);
      for (const h of ["Element", "Width", "Type", "Unit", ""]) el("th", {}, hr, h);
      types[name].forEach((e, k) => {
        const tr = el("tr", {}, table);
        const text = (key, w, title) => {
          const i = el("input", { type: "text", spellcheck: "false", value: e[key] ?? "", size: String(w), title }, el("td", {}, tr));
          return i;
        };
        const en = text("name", 8, "element name");
        en.addEventListener("change", () => done((bt) => (bt[name][k].name = en.value.trim())));
        const ew = text("width", 2, "number of values (a nested bus: its type's)");
        if (e.bus) { ew.value = String(busWidth(types, e.bus) || ""); ew.disabled = true; }
        ew.addEventListener("change", () => {
          const v = Number(ew.value);
          if (!(Number.isInteger(v) && v >= 1)) { ew.classList.add("bad"); return; }
          done((bt) => { if (v === 1) delete bt[name][k].width; else bt[name][k].width = v; });
        });
        const sel = el("select", { title: "the data type, or a nested bus of another type" }, el("td", {}, tr));
        for (const d of DTYPES) { const o = el("option", { value: d }, sel, d); if (!e.bus && (e.type || "double") === d) o.selected = true; }
        for (const other of names.filter((x) => x !== name)) { const o = el("option", { value: "bus:" + other }, sel, "bus " + other); if (e.bus === other) o.selected = true; }
        sel.addEventListener("change", () => done((bt) => {
          const x = bt[name][k];
          delete x.type; delete x.bus;
          if (sel.value.startsWith("bus:")) { x.bus = sel.value.slice(4); delete x.width; } else if (sel.value !== "double") x.type = sel.value;
        }));
        const eu = text("unit", 4, "unit (for documentation)");
        eu.addEventListener("change", () => done((bt) => { const v = eu.value.trim(); if (v) bt[name][k].unit = v; else delete bt[name][k].unit; }));
        el("button", { class: "tt-x", title: "Remove the element", onclick: () => done((bt) => bt[name].splice(k, 1)) }, el("td", {}, tr), "×");
      });
      el("button", { onclick: () => done((bt) => { let n = bt[name].length + 1; while (bt[name].some((e) => e.name === `e${n}`)) n++; bt[name].push({ name: `e${n}` }); }) }, el("div", { class: "row" }, t), "+ Element");
    }
    el("button", { onclick: () => done((bt) => { let n = Object.keys(bt).length + 1; while (`Bus${n}` in bt) n++; bt[`Bus${n}`] = [{ name: "a" }, { name: "b" }]; }) }, el("div", { class: "row" }, box), "+ Bus type");
    el("div", { class: "hint" }, box, "Typed buses: give a bus creator, an inport or an outport a bus type. A bus creator makes a bus of that type (its inputs in the type's order, converted to the data types), a top-level inport receives one, and subsystem ports and outports check their bus is of that type. A nonvirtual bus (bus creator) is a C struct of the type at the model's inports and outports.");
    for (const e of busTypeErrors(types)) el("div", { class: "err" }, box, e);
  }

  /** A bus type renamed: the blocks (at every level) that name it follow. */
  function renameUses(m, from, to) {
    const walk = (blocks) => {
      for (const b of blocks || []) {
        if (b.bus_type === from) b.bus_type = to;
        if (b.blocks) walk(b.blocks);
      }
    };
    walk(m.blocks);
  }

  // ------------------------------------------------------------ state transition tables
  // as numera-sim's state_table.rs: states (rows) with entry / during / exit, transitions
  // { from, guard, after, every, action, to } tried in the order listed

  const always = (t) => !String(t.guard || "").trim() && t.after == null && t.before == null && t.every == null && !t.event;

  /** { errors, notes } of a state transition table, as the simulator checks it. */
  function stateTableCheck(states, transitions, events = []) {
    const errors = [], notes = [];
    if (!states.length) return { errors: ["a state transition table needs at least one state"], notes };
    const names = states.map((s) => s.name);
    states.forEach((s, k) => {
      if (!String(s.name || "").trim()) errors.push(`state ${k + 1} has no name`);
      else if (names.indexOf(s.name) < k) errors.push(`there are two states named ${s.name}`);
    });
    events.forEach((e, k) => {
      if (!String(e.name || "").trim()) errors.push(`event ${k + 1} has no name`);
      else if (events.findIndex((o) => o.name === e.name) < k) errors.push(`there are two events named ${e.name}`);
    });
    transitions.forEach((t, k) => {
      const which = `transition ${k + 1} (from ${t.from} to ${t.to})`;
      if (!names.includes(t.from)) errors.push(`${which}: there is no state ${t.from}`);
      else if (!names.includes(t.to)) errors.push(`${which}: there is no state ${t.to}`);
      if (t.event) {
        const e = events.find((x) => x.name === t.event);
        if (!e) errors.push(`${which}: there is no event ${t.event}`);
        else if (e.scope === "output") errors.push(`${which}: ${t.event} is an output event: it is sent, not received`);
      }
      if (always(t)) {
        const later = transitions.findIndex((o, j) => j > k && o.from === t.from);
        if (later >= 0) errors.push(`${which} has no condition, so it is always taken and transition ${later + 1} after it never is; give it a condition or an event, or move it last`);
      }
    });
    if (!errors.length) {
      const seen = new Set([names[0]]);
      const todo = [names[0]];
      while (todo.length) {
        const n = todo.pop();
        for (const t of transitions) if (t.from === n && !seen.has(t.to)) { seen.add(t.to); todo.push(t.to); }
      }
      for (const n of names) if (!seen.has(n)) notes.push(`state ${n} is never reached: no transition leads to it from ${names[0]}`);
    }
    return { errors, notes };
  }

  function newStateTable() {
    return {
      inputs: ["u"], outputs: ["y"],
      states: [{ name: "Off", entry: "y = 0;" }, { name: "On", entry: "y = 1;" }],
      transitions: [{ from: "Off", guard: "u > 0.5", to: "On" }, { from: "On", guard: "u < 0.4", to: "Off" }],
    };
  }

  /** Rename state `from` to `to` in a table, with the transitions that name it. */
  function renameState(b, from, to) {
    for (const s of b.states || []) if (s.name === from) s.name = to;
    for (const t of b.transitions || []) {
      if (t.from === from) t.from = to;
      if (t.to === from) t.to = to;
    }
  }

  /** A state per row: its actions, then its transitions in order of priority. */
  function stateTableEditor(box, b, { el, mutate }) {
    const states = b.states || (b.states = []);
    const trs = b.transitions || (b.transitions = []);
    const text = (parent, value, opts, set) => {
      const inp = el("input", { type: "text", spellcheck: "false", value: value ?? "", ...opts }, parent);
      inp.addEventListener("change", () => mutate(() => set(inp.value)));
      return inp;
    };
    el("label", {}, box, "States and transitions");
    states.forEach((st, k) => {
      const card = el("div", { class: "me-st" }, box);
      const head = el("div", { class: "row" }, card);
      el("span", { class: "tt-n", title: k === 0 ? "the first state: where it starts" : "" }, head, k === 0 ? "▶" : String(k + 1));
      text(head, st.name, { class: "st-name", title: "state name" }, (v) => { v = v.trim(); if (v && v !== st.name) renameState(b, st.name, v); });
      if (k > 0) el("button", { class: "tt-x", title: "Move up (the first state is where it starts)", onclick: () => mutate(() => states.splice(k - 1, 0, ...states.splice(k, 1))) }, head, "↑");
      el("button", { class: "tt-x", title: `Remove state ${st.name} and its transitions`, onclick: () => mutate(() => {
        states.splice(k, 1);
        for (let j = trs.length - 1; j >= 0; j--) if (trs[j].from === st.name || trs[j].to === st.name) trs.splice(j, 1);
      }) }, head, "×");
      for (const [key, label] of [["entry", "entry"], ["during", "during"], ["exit", "exit"]]) {
        const line = el("div", { class: "row st-act" }, card);
        el("span", { class: "st-k" }, line, label);
        text(line, st[key], { placeholder: key === "entry" ? "y = 1;" : "" }, (v) => { if (v.trim()) st[key] = v; else delete st[key]; });
      }
      trs.forEach((t, j) => {
        if (t.from !== st.name) return;
        const line = el("div", { class: "row st-tr" }, card);
        const heard = (b.events || []).filter((e) => e.scope !== "output");
        if (heard.length || t.event) {
          const ev = el("select", { class: "st-ev", title: "the event it waits for (with the condition, if any)" }, line);
          el("option", { value: "" }, ev, "—");
          for (const e of heard) el("option", { value: e.name }, ev, "⚡" + e.name);
          if (t.event && !heard.some((e) => e.name === t.event)) el("option", { value: t.event }, ev, "⚡" + t.event + "?");
          ev.value = t.event || "";
          ev.onchange = () => mutate(() => { if (ev.value) t.event = ev.value; else delete t.event; });
        }
        const g = text(line, t.guard, { placeholder: "condition", title: "taken when this holds (a Numera expression of the inputs, outputs and parameters)" }, (v) => { if (v.trim()) t.guard = v.trim(); else delete t.guard; });
        g.classList.add("st-guard");
        text(line, t.after ?? "", { size: "3", placeholder: "after", title: "or: after this many seconds in the state" }, (v) => { const x = Number(v); if (v.trim() && Number.isFinite(x)) t.after = x; else delete t.after; });
        text(line, t.before ?? "", { size: "3", placeholder: "before", title: "only while the state has been active less than this many seconds" }, (v) => { const x = Number(v); if (v.trim() && Number.isFinite(x) && x > 0) t.before = x; else delete t.before; });
        text(line, t.count ?? "", { size: "2", placeholder: "×n", title: "with an event: only the n-th time it comes in the state" }, (v) => { const x = Number(v); if (v.trim() && Number.isInteger(x) && x >= 1) t.count = x; else delete t.count; });
        text(line, t.action, { placeholder: "action", title: "code run when it is taken" }, (v) => { if (v.trim()) t.action = v; else delete t.action; });
        el("span", {}, line, "→");
        const to = el("select", { title: "the next state" }, line);
        for (const s of states) el("option", { value: s.name }, to, s.name);
        to.value = t.to;
        to.onchange = () => mutate(() => (t.to = to.value));
        const prev = trs.slice(0, j).map((o, i) => (o.from === st.name ? i : -1)).filter((i) => i >= 0).pop();
        if (prev !== undefined) el("button", { class: "tt-x", title: "Try it earlier (transitions are tried in order)", onclick: () => mutate(() => { [trs[prev], trs[j]] = [trs[j], trs[prev]]; }) }, line, "↑");
        el("button", { class: "tt-x", title: "Remove this transition", onclick: () => mutate(() => trs.splice(j, 1)) }, line, "×");
      });
      el("button", { title: `A transition from ${st.name}`, onclick: () => mutate(() => trs.push({ from: st.name, guard: "", to: states[(k + 1) % states.length].name })) }, el("div", { class: "row" }, card), "+ Transition");
    });
    el("button", { onclick: () => mutate(() => { let n = states.length + 1; while (states.some((s) => s.name === `S${n}`)) n++; states.push({ name: `S${n}` }); }) }, el("div", { class: "row" }, box), "+ State");
    el("div", { class: "hint" }, box, "It starts in the first state (▶). Each run, the transitions of the active state are tried in order and the first whose event is present, condition holds (or time is up) is taken: exit, action, then the next state's entry; otherwise its during action runs. send(name) in an action sends a local or output event.");
    const { errors, notes } = stateTableCheck(states, trs, b.events || []);
    for (const e of errors) el("div", { class: "err" }, box, e);
    for (const n of notes) el("div", { class: "muted" }, box, n);
  }

  // ------------------------------------------------------------ linearization sweeps

  /** The model each curve of a sweep's figure belongs to: `nPaths` curves drawn panel after
   * panel, `n` models in the same order in each; null when they do not divide evenly. */
  function sweepCurves(nPaths, n) {
    if (!n || !nPaths || nPaths % n) return null;
    return Array.from({ length: nPaths }, (_, k) => k % n);
  }

  /** Highlight model `pick` (or none: null) among a sweep figure's curves; `only` hides the others. */
  function sweepHighlight(svg, n, pick, only) {
    const paths = [...svg.querySelectorAll('path[fill="none"][stroke-linejoin="round"]')];
    // tagged the first time, while they are still in drawing order (a picked curve moves on top)
    if (paths.some((p) => p.dataset.model == null)) {
      const of = sweepCurves(paths.length, n);
      if (!of) return false;
      paths.forEach((p, k) => (p.dataset.model = String(of[k])));
    }
    paths.forEach((p) => {
      const mine = pick == null || Number(p.dataset.model) === pick;
      p.style.opacity = mine ? "" : only ? "0" : "0.15";
      p.style.strokeWidth = pick != null && mine ? "3" : "";
      if (pick != null && mine) p.parentNode.appendChild(p); // on top
    });
    return true;
  }
  // ls.sweep: { kind: "none" | "params" | "charts", params: [{ name, values }] } (values: a
  // Numera expression such as "[1 2 4]" or "linspace(1, 4, 5)", evaluated in the workspace)

  /** The `sweep` argument of linearize_model, or { error }. Null for no sweep. */
  function sweepArg(sw) {
    if (!sw || sw.kind === "none" || !sw.kind) return null;
    if (sw.kind === "charts") return "charts";
    const params = {};
    const rows = (sw.params || []).filter((p) => p.name.trim() || String(p.values).trim());
    if (!rows.length) return { error: "Add a parameter to sweep: a workspace variable the model uses, and its values." };
    for (const p of rows) {
      const n = p.name.trim();
      if (!IDENT.test(n)) return { error: `\`${n}\` is not a variable name.` };
      if (n in params) return { error: `${n} is listed twice.` };
      if (!String(p.values).trim()) return { error: `Give the values of ${n}, e.g. [1 2 4] or linspace(1, 4, 5).` };
      params[n] = String(p.values).trim();
    }
    return { params };
  }

  /** The sweep settings in the Linear tab's form: none, a parameter grid or the chart states. */
  function sweepEditor(box, ls, { el, onchange }) {
    const sw = (ls.sweep ||= { kind: "none", params: [{ name: "", values: "" }] });
    const sel = el("select", { title: "A set of linear models: one per point of a parameter grid, or per combination of active chart states" }, el("label", {}, box, "Sweep "));
    for (const [v, t] of [["none", "none"], ["params", "parameters"], ["charts", "chart states"]]) el("option", { value: v }, sel, t);
    sel.value = sw.kind;
    sel.onchange = () => { sw.kind = sel.value; onchange(); };
    if (sw.kind !== "params") return;
    const grid = el("div", { class: "me-sweep" }, box);
    sw.params.forEach((p, k) => {
      const row = el("div", { class: "row" }, grid);
      const n = el("input", { type: "text", value: p.name, size: "6", placeholder: "Kp", title: "a workspace variable the model's parameters use" }, row);
      n.onchange = () => { p.name = n.value.trim(); };
      el("span", {}, row, "=");
      const v = el("input", { type: "text", value: p.values, size: "14", placeholder: "[1 2 4]", title: "its values: an expression such as [1 2 4] or linspace(1, 4, 5)" }, row);
      v.onchange = () => { p.values = v.value; };
      el("button", { class: "tt-x", title: "Remove this parameter", onclick: () => { sw.params.splice(k, 1); if (!sw.params.length) sw.params.push({ name: "", values: "" }); onchange(); } }, row, "×");
    });
    el("button", { title: "Sweep another parameter too (every combination)", onclick: () => { sw.params.push({ name: "", values: "" }); onchange(); } }, grid, "+ Parameter");
  }

  /** "-1.5 ± 2i" style text of poles [[re, im], …]; the largest real part decides stability. */
  function polesText(poles, fmt) {
    if (!poles) return "";
    return poles.map(([re, im]) => (im ? `${fmt(re)} ${im < 0 ? "−" : "+"} ${fmt(Math.abs(im))}i` : fmt(re))).join(", ");
  }
  /** "stable", "marginal" (poles on the stability boundary, such as an integrator) or "unstable"; null without poles. */
  function stable(poles, ts) {
    if (!poles) return null;
    const tol = 1e-9;
    const d = poles.map(([re, im]) => (ts > 0 ? Math.hypot(re, im) - 1 : re));
    const worst = d.reduce((a, b) => Math.max(a, b), -Infinity);
    return worst > tol ? "unstable" : worst >= -tol ? "marginal" : "stable";
  }

  const api = { check, cell, newTable, DTYPES, busTypeErrors, busWidth, renameUses, truthTableEditor, busTypesEditor, MAX_CONDITIONS, sweepArg, sweepEditor, polesText, stable, stateTableCheck, newStateTable, renameState, stateTableEditor, sweepCurves, sweepHighlight };
  if (typeof module !== "undefined" && module.exports) module.exports = api;
  else root.NumeraSimTables = api;
})(typeof window !== "undefined" ? window : globalThis);
