// Parameter fitting in the block editor (the Fit dialog around simfit): the pure parts, kept apart
// from model-editor.js so ui/tests/sim-fit.test.mjs can run them without a page.
//
//   fitCode(req, tmp)            Numera code that runs simfit for the dialog's request and prints
//                                one JSON line { p, info, data }. req = { model (JSON text), data
//                                (workspace variable), time (its time column), params: { name:
//                                [start, lower, upper] }, outputs: [{ column, signal }], maxIter? };
//                                tmp = three names for the temporary variables.
//   initValues(code)             the plain numbers init code assigns ("J = 1e-3;"): { J: 0.001 }
//   setInitValue(code, n, v)     init code with n's plain number set to v, or null if it has none
(function (root) {
  "use strict";

  /** A string literal for Numera code ("" inside a "…" string is one "). */
  const nmStr = (s) => `"${String(s).replace(/"/g, '""').replace(/\r?\n/g, " ")}"`;
  const bound = (x) => (Number.isFinite(x) ? String(x) : x > 0 ? "Inf" : "-Inf");

  function fitCode(req, tmp) {
    const [d, p, i] = tmp;
    const col = (name) => (/^[A-Za-z_]\w*$/.test(name) ? `${req.data}.${name}` : `${req.data}.(${nmStr(name)})`);
    const cols = [`"t", ${col(req.time)}(:)`, ...req.outputs.map((o) => `${nmStr(o.signal)}, ${col(o.column)}(:)`)];
    const params = Object.entries(req.params).map(([n, b]) => `${nmStr(n)}, [${b.map(bound).join(" ")}]`);
    const opts = `struct("outputs", [${req.outputs.map((o) => nmStr(o.signal)).join(", ")}]${req.maxIter ? `, "MaxIterations", ${req.maxIter}` : ""})`;
    return `${d} = struct(${cols.join(", ")}); [${p}, ${i}] = simfit(${nmStr(req.model)}, ${d}, struct(${params.join(", ")}), ${opts}); `
      + `disp(jsonencode(struct("p", ${p}, "info", ${i}, "data", ${d})))`;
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

  const api = { fitCode, initValues, setInitValue, nmStr };
  if (typeof module !== "undefined" && module.exports) module.exports = api;
  else root.NumeraSimFit = api;
})(typeof window !== "undefined" ? window : globalThis);
