// Safe values of the sending blocks (can_transmit, serial_transmit): `safe` is a list with exactly
// one number per signal, sent once when a real-time run stops, ends or fails (the run refuses to
// start with a wrong count). Kept apart from model-editor.js so ui/tests/safe-values.test.mjs can
// run it without a page.
//
//   parseSafe(text, signals)     the list typed in the field: undefined when empty (none), else one
//                                number per signal; throws with a message on a wrong count
//   safeText(safe)               the list as the field shows it
//   refitSafe(safe, old, now)    the list after the signals changed from `old` to `now` (arrays of
//                                { name }): values follow their signal by name, a removed signal's
//                                value goes; a new signal gets 0, and its name is in `added` so the
//                                editor can say so. Returns { safe, added } (safe undefined: none).
(function (root) {
  "use strict";

  function parseSafe(text, signals) {
    const s = String(text ?? "").trim();
    if (s === "") return undefined;
    const parts = s.split(/[\s,;]+/).filter(Boolean);
    const v = parts.map(Number);
    const bad = parts.find((p, i) => !Number.isFinite(v[i]));
    if (bad !== undefined) throw new Error(`not a number: ${bad}`);
    const n = (signals || []).length;
    if (v.length !== n) {
      const names = (signals || []).map((x) => x.name).join(", ");
      throw new Error(`one number per signal: ${n} (${names}), not ${v.length}; empty sends nothing`);
    }
    return v;
  }

  const safeText = (safe) => (Array.isArray(safe) ? safe.join(" ") : "");

  function refitSafe(safe, old, now) {
    if (!Array.isArray(safe)) return { safe: undefined, added: [] };
    const byName = new Map((old || []).map((x, i) => [x.name, safe[i]]));
    const added = [];
    const out = (now || []).map((x) => {
      const v = byName.get(x.name);
      if (Number.isFinite(v)) return v;
      added.push(x.name);
      return 0;
    });
    return { safe: out.length ? out : undefined, added };
  }

  const api = { parseSafe, safeText, refitSafe };
  if (typeof module !== "undefined" && module.exports) module.exports = api;
  else root.NumeraSafeValues = api;
})(typeof window !== "undefined" ? window : globalThis);
