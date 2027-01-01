// Parameter fitting in the block editor (the Fit dialog around simfit): the pure parts, kept apart
// from model-editor.js so ui/tests/sim-fit.test.mjs can run them without a page.
//
//   fitCode(req, tmp)            Numera code that runs simfit for the dialog's request and prints
//                                one JSON line { p, info, data }. req = { model (JSON text),
//                                experiments: [{ data (a workspace variable, or any expression
//                                such as nrecread("run.nrec")), time (its time column), outputs:
//                                [{ column, signal }], vars?: [[name, expression]] (workspace
//                                values for that run only) }], params: { name: [start, lower,
//                                upper] or { start, lower, upper, each: true } (one value per
//                                experiment) }, weights?: { signal: w }, maxIter? }. The old
//                                one-experiment form { data, time, outputs } still works.
//                                tmp = names for the three temporary variables and the output
//                                function, which prints a "numera-fit" line per iteration;
//                                an experiment that is no plain variable gets a temporary
//                                `${tmp[0]}x<k>` (fitTemps lists them all).
//                                A signal's field in the data is its column's name in the first
//                                experiment (fieldFor); opts.outputs maps the signals to them.
//   experimentsOf(req)           req's experiments (the old form as one)
//   fitTemps(req, tmp)           every temporary variable the code makes
//   splitVars(text)              "Vin = Vin2; w0 = 0" as [["Vin", "Vin2"], ["w0", "0"]]; throws on
//                                a part that is no assignment
//   fitRows(r)                   the fitted values as rows, one per entry of info.names:
//                                [{ label, name, k (experiment, 1-based, or null), value, std,
//                                ci: [lo, hi] or null, determined }]
//   fitPercents(r)               info.fit as [{ signal, values: [per experiment] }]
//   fitProgress(text)            those lines in printed text: [{ state, iteration, resnorm, x }]
//   fieldFor(output)             the data's field for an output (its column, or its signal's name)
//   initValues(code)             the plain numbers init code assigns ("J = 1e-3;"): { J: 0.001 }
//   setInitValue(code, n, v)     init code with n's plain number set to v, or null if it has none
(function (root) {
  "use strict";

  /** A text literal for Numera code: single quotes, taken as written (no \n or \\ escapes, which
   *  "…" strings have: a model's JSON or a Windows path stays intact); '' inside is one '. */
  const nmStr = (s) => `'${String(s).replace(/'/g, "''").replace(/\r?\n/g, " ")}'`;
  const bound = (x) => (Number.isFinite(x) ? String(x) : x > 0 ? "Inf" : "-Inf");

  const ident = (n) => /^[A-Za-z_]\w*$/.test(n);
  /** The data's field for an output: its column's own name, else (not a name, or "t") the signal's. */
  const fieldFor = (o) => (ident(o.column) && o.column !== "t" ? o.column : o.signal);

  const experimentsOf = (req) => req.experiments || [{ data: req.data, time: req.time, outputs: req.outputs, vars: req.vars }];
  const srcTemp = (tmp, k) => `${tmp[0]}x${k + 1}`;
  const fitTemps = (req, tmp) => [...tmp.slice(0, 3), ...experimentsOf(req).flatMap((e, k) => (ident(e.data) ? [] : [srcTemp(tmp, k)]))];

  function fitCode(req, tmp) {
    const [d, p, i, f] = tmp;
    const exps = experimentsOf(req);
    if (!exps.length) throw new Error("no experiment");
    // a signal keeps one field in every experiment: its column's name in the first that has it
    const field = new Map();
    for (const e of exps) for (const o of e.outputs) if (!field.has(o.signal)) field.set(o.signal, fieldFor(o));
    const pre = [];
    const structs = exps.map((e, k) => {
      let src = e.data;
      if (!ident(src)) { pre.push(`${srcTemp(tmp, k)} = ${src};`); src = srcTemp(tmp, k); }
      const col = (name) => (ident(name) ? `${src}.${name}` : `${src}.(${nmStr(name)})`);
      const parts = [`"t", ${col(e.time)}(:)`];
      const seen = new Set();
      for (const o of e.outputs) {
        const fl = field.get(o.signal);
        if (seen.has(fl)) continue;
        seen.add(fl);
        parts.push(`${nmStr(fl)}, ${col(o.column)}(:)`);
      }
      // recorded controls, which simfit plays into their blocks
      for (const c of e.controls || []) {
        if (seen.has(c) || !ident(c)) continue;
        seen.add(c);
        parts.push(`${nmStr(c)}, ${col(c)}(:)`);
      }
      if (e.vars?.length) parts.push(`"vars", struct(${e.vars.map(([n, x]) => `${nmStr(n)}, (${x})`).join(", ")})`);
      return `struct(${parts.join(", ")})`;
    });
    const data = structs.length === 1 ? structs[0] : `{${structs.join(", ")}}`;
    const params = Object.entries(req.params).map(([n, b]) => {
      if (Array.isArray(b)) return `${nmStr(n)}, [${b.map(bound).join(" ")}]`;
      return `${nmStr(n)}, struct("start", ${bound(b.start)}, "lower", ${bound(b.lower ?? -Infinity)}, "upper", ${bound(b.upper ?? Infinity)}, "each", ${b.each ? "true" : "false"})`;
    });
    const outputs = `struct(${[...field].map(([sig, fl]) => `${nmStr(sig)}, ${nmStr(fl)}`).join(", ")})`;
    const w = Object.entries(req.weights || {}).filter(([sig, x]) => field.has(sig) && Number.isFinite(x) && x !== 1);
    const weights = w.length ? `, "weights", struct(${w.map(([sig, x]) => `${nmStr(sig)}, ${x}`).join(", ")})` : "";
    const opts = `struct("outputs", ${outputs}${weights}, "OutputFcn", @${f}${req.maxIter ? `, "MaxIterations", ${req.maxIter}` : ""})`;
    // one line per iteration, read while it runs through the kernel's eval_progress
    const out = `function stop = ${f}(x, o, s)\n  fprintf("numera-fit %s %d %.17g %s\\n", s, o.iteration, o.fval, jsonencode(x(:)'));\n  stop = false;\nend\n`;
    return `${out}${pre.join(" ")}${pre.length ? " " : ""}${d} = ${data}; [${p}, ${i}] = simfit(${nmStr(req.model)}, ${d}, struct(${params.join(", ")}), ${opts}); `
      + `disp(jsonencode(struct("p", ${p}, "info", ${i}, "data", {${d}})))`;
  }

  /** "Vin = Vin2; w0 = 0": assignments split at ; or a line break outside brackets and quotes. */
  function splitVars(text) {
    const parts = [];
    let depth = 0, q = null, cur = "";
    for (const c of String(text || "")) {
      if (q) { if (c === q) q = null; cur += c; continue; }
      if (c === '"' || c === "'") { q = c; cur += c; continue; }
      if ("([{".includes(c)) depth++;
      if (")]}".includes(c)) depth--;
      if ((c === ";" || c === "\n") && depth <= 0) { parts.push(cur); cur = ""; continue; }
      cur += c;
    }
    parts.push(cur);
    return parts.map((x) => x.trim()).filter(Boolean).map((x) => {
      const m = /^([A-Za-z_]\w*)\s*=(?!=)\s*(.+)$/s.exec(x);
      if (!m) throw new Error(`“${x}” is not an assignment such as Vin = Vin2`);
      return [m[1], m[2].trim()];
    });
  }

  function fitRows(r) {
    // one parameter: jsonencode gives its name as a string, not a list
    const names = [].concat(r.names ?? Object.keys(r.p || {}));
    return names.map((label) => {
      const m = /^(.+)\((\d+)\)$/.exec(label);
      const name = m ? m[1] : label, k = m ? +m[2] : null;
      const pick = (v) => (k != null && Array.isArray(v) ? v[k - 1] : v);
      let ci = pick(r.ci95?.[name] ?? r.interval?.[name]);
      if (!(Array.isArray(ci) && ci.length === 2 && ci.every(Number.isFinite))) ci = null;
      const std = pick(r.std?.[name]);
      return { label, name, k, value: pick(r.p?.[name]), std: Number.isFinite(std) ? std : null, ci, determined: pick(r.determined?.[name]) !== false };
    });
  }

  const fitPercents = (r) => Object.entries(r.fit || {}).map(([signal, v]) => ({ signal, values: [].concat(v).map(Number) }));

  /** The progress lines in printed text: [{ state, iteration, resnorm, x }]. */
  function fitProgress(text) {
    const out = [];
    for (const m of String(text || "").matchAll(/^numera-fit (\w+) (\d+) (\S+) (\[.*\])$/gm)) {
      let x = [];
      try { x = [].concat(JSON.parse(m[4])); } catch { /* keep none */ }
      out.push({ state: m[1], iteration: +m[2], resnorm: Number(m[3]), x });
    }
    return out;
  }

  const NUM = String.raw`[-+]?(?:\d+\.?\d*|\.\d+)(?:[eE][-+]?\d+)?`;
  function initValues(code) {
    const out = {};
    const re = new RegExp(String.raw`(?:^|[;\n,])\s*([A-Za-z_]\w*)\s*=\s*(${NUM})\s*(?=[;\n,%]|$)`, "g");
    for (const m of String(code || "").matchAll(re)) out[m[1]] = Number(m[2]);
    return out;
  }
  function setInitValue(code, name, value) {
    const re = new RegExp(String.raw`((?:^|[;\n,])\s*${name}\s*=\s*)(${NUM})(\s*(?=[;\n,%]|$))`);
    const c = String(code || "");
    return re.test(c) ? c.replace(re, `$1${value}$3`) : null;
  }

  const api = { fitCode, fitProgress, fieldFor, experimentsOf, fitTemps, splitVars, fitRows, fitPercents, initValues, setInitValue, nmStr };
  if (typeof module !== "undefined" && module.exports) module.exports = api;
  else root.NumeraSimFit = api;
})(typeof window !== "undefined" ? window : globalThis);
