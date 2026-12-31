// Parameter fitting in the block editor (the Fit dialog around simfit): the pure parts, kept apart
// from model-editor.js so ui/tests/sim-fit.test.mjs can run them without a page.
//
//   fitCode(req, tmp)            Numera code that runs simfit for the dialog's request and prints
//                                one JSON line { p, info, data }. req = { model (JSON text), data
//                                (workspace variable), time (its time column), params: { name:
//                                [start, lower, upper] }, outputs: [{ column, signal }], maxIter? };
//                                tmp = names for the three temporary variables and the output
//                                function, which prints a "numera-fit" line per iteration;
//                                the data keeps the columns' names, opts.outputs maps the signals.
//   fitProgress(text)            those lines in printed text: [{ state, iteration, resnorm, x }]
//   fieldFor(output)             the data's field for an output (its column, or its signal's name)
//   initValues(code)             the plain numbers init code assigns ("J = 1e-3;"): { J: 0.001 }
//   setInitValue(code, n, v)     init code with n's plain number set to v, or null if it has none
(function (root) {
  "use strict";

  /** A string literal for Numera code ("" inside a "…" string is one "). */
  const nmStr = (s) => `"${String(s).replace(/"/g, '""').replace(/\r?\n/g, " ")}"`;
  const bound = (x) => (Number.isFinite(x) ? String(x) : x > 0 ? "Inf" : "-Inf");

  const ident = (n) => /^[A-Za-z_]\w*$/.test(n);
  /** The data's field for an output: its column's own name, else (not a name, or "t") the signal's. */
  const fieldFor = (o) => (ident(o.column) && o.column !== "t" ? o.column : o.signal);

  function fitCode(req, tmp) {
    const [d, p, i, f] = tmp;
    const col = (name) => (ident(name) ? `${req.data}.${name}` : `${req.data}.(${nmStr(name)})`);
    const fields = [...new Map(req.outputs.map((o) => [fieldFor(o), o.column])).entries()];
    const cols = [`"t", ${col(req.time)}(:)`, ...fields.map(([field, column]) => `${nmStr(field)}, ${col(column)}(:)`)];
    const params = Object.entries(req.params).map(([n, b]) => `${nmStr(n)}, [${b.map(bound).join(" ")}]`);
    const outputs = `struct(${req.outputs.map((o) => `${nmStr(o.signal)}, ${nmStr(fieldFor(o))}`).join(", ")})`;
    const opts = `struct("outputs", ${outputs}, "OutputFcn", @${f}${req.maxIter ? `, "MaxIterations", ${req.maxIter}` : ""})`;
    // one line per iteration, read while it runs through the kernel's eval_progress
    const out = `function stop = ${f}(x, o, s)\n  fprintf("numera-fit %s %d %.17g %s\\n", s, o.iteration, o.fval, jsonencode(x(:)'));\n  stop = false;\nend\n`;
    return `${out}${d} = struct(${cols.join(", ")}); [${p}, ${i}] = simfit(${nmStr(req.model)}, ${d}, struct(${params.join(", ")}), ${opts}); `
      + `disp(jsonencode(struct("p", ${p}, "info", ${i}, "data", ${d})))`;
  }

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

  const api = { fitCode, fitProgress, fieldFor, initValues, setInitValue, nmStr };
  if (typeof module !== "undefined" && module.exports) module.exports = api;
  else root.NumeraSimFit = api;
})(typeof window !== "undefined" ? window : globalThis);
