// Block diagram edits that move blocks between levels, kept apart from model-editor.js so the
// tests (ui/tests/subsystems.test.mjs) can run them without a page:
//
//   expand(d, id)       a subsystem's blocks go back into the diagram that holds it, the
//                       wires through its inports and outports joined up again
//   pasteOffset(…)      where pasted blocks go: beside the originals in the place they were
//                       copied from, elsewhere (another subsystem, another tab) where they
//                       were, or in the middle of the view when that is out of sight
//
// A diagram is `{ blocks, connections, links?, notes? }`; a connection is
// `[source, "target:port", editorData?]`, a source `"id"` or `"id:port"` (ports from 1).
(function (root) {
  "use strict";

  function parseEnd(s) {
    const i = s.lastIndexOf(":");
    return i < 0 ? { id: s, port: 1 } : { id: s.slice(0, i), port: parseInt(s.slice(i + 1), 10) || 1 };
  }
  function shiftWire(m, dx, dy) {
    if (!m || typeof m !== "object") return m;
    const o = JSON.parse(JSON.stringify(m));
    if (Array.isArray(o.points)) o.points = o.points.map(([x, y]) => [x + dx, y + dy]);
    return o;
  }
  function uniqueId(taken, base) {
    base = base.replace(/\d+$/, "") || "block";
    let i = 1;
    while (taken.has(`${base}${i}`)) i++;
    return `${base}${i}`;
  }

  /**
   * Put the blocks of subsystem `id` back into diagram `d` (changed in place), where the
   * subsystem was. Its inports and outports go: a wire that came into inport k now runs from
   * the subsystem's source straight to the blocks inside, and likewise for the outports.
   * Blocks whose names are taken in `d` are renamed. Returns `{ ids }` (the blocks now in
   * `d`) or `{ error }` (and leaves `d` as it was).
   */
  function expand(d, id) {
    const at = d.blocks.findIndex((b) => b.id === id);
    const sub = d.blocks[at];
    if (!sub || sub.type !== "subsystem") return { error: `${id} is not a subsystem` };
    if (sub.control) return { error: `${id} runs only when its ${sub.control} input says so: expanded, its blocks would run always` };
    if (sub.mask) return { error: `${id} has a mask: its blocks use the mask's parameters` };
    const inner = (sub.blocks || []).filter((b) => b.type !== "inport" && b.type !== "outport");
    if (!inner.length) return { error: `${id} is empty` };
    const ins = sub.blocks.filter((b) => b.type === "inport").map((b) => b.id);
    const outs = sub.blocks.filter((b) => b.type === "outport").map((b) => b.id);

    // the blocks go where the subsystem was, keeping their places relative to each other
    const dx = (sub.pos?.[0] ?? 0) - Math.min(...inner.map((b) => b.pos?.[0] ?? 0));
    const dy = (sub.pos?.[1] ?? 0) - Math.min(...inner.map((b) => b.pos?.[1] ?? 0));
    const taken = new Set(d.blocks.filter((b) => b !== sub).map((b) => b.id));
    const rename = new Map();
    const moved = inner.map((b0) => {
      const b = JSON.parse(JSON.stringify(b0));
      const nid = taken.has(b.id) ? uniqueId(taken, b.id) : b.id;
      taken.add(nid);
      rename.set(b.id, nid);
      b.id = nid;
      if (Array.isArray(b.pos)) b.pos = [b.pos[0] + dx, b.pos[1] + dy];
      return b;
    });
    const ren = (s) => {
      const e = parseEnd(s);
      return rename.get(e.id) + s.slice(e.id.length);
    };

    // what feeds inport k from outside, and what feeds outport k from inside
    const feed = new Map();
    for (const [s, t] of d.connections) {
      const e = parseEnd(t);
      if (e.id === id) feed.set(e.port, s);
    }
    const outSrc = new Map();
    const wires = [];
    const pending = []; // wires from an inport, joined once every source is known
    for (const [s, t, m] of sub.connections || []) {
      const ik = ins.indexOf(parseEnd(s).id), ok = outs.indexOf(parseEnd(t).id);
      if (ik >= 0 && ok >= 0) pending.push({ ik, ok });
      else if (ik >= 0) pending.push({ ik, t: ren(t) });
      else if (ok >= 0) outSrc.set(ok + 1, ren(s));
      else wires.push(m ? [ren(s), ren(t), shiftWire(m, dx, dy)] : [ren(s), ren(t)]);
    }
    for (const p of pending) {
      const src = feed.get(p.ik + 1);
      if (!src) continue; // the inport was not wired outside
      if (p.ok != null && p.t == null) outSrc.set(p.ok + 1, src); // straight through
      else wires.push([src, p.t]);
    }
    const kept = [];
    for (const c of d.connections) {
      const se = parseEnd(c[0]), te = parseEnd(c[1]);
      if (te.id === id) continue;
      if (se.id === id) {
        const src = outSrc.get(se.port);
        if (src) kept.push([src, c[1]]);
      } else kept.push(c);
    }

    d.blocks.splice(at, 1, ...moved);
    d.connections = [...kept, ...wires];
    const links = (sub.links || []).map(([a, b]) => [a, b].map((e) => {
      const i = e.lastIndexOf(".");
      return `${rename.get(e.slice(0, i)) ?? e.slice(0, i)}${e.slice(i)}`;
    }));
    if (links.length) d.links = [...(d.links || []), ...links];
    const notes = (sub.notes || []).map((n) => ({ ...n, pos: [n.pos[0] + dx, n.pos[1] + dy] }));
    if (notes.length) d.notes = [...(d.notes || []), ...notes];
    return { ids: moved.map((b) => b.id) };
  }

  /**
   * How far to move pasted blocks: `[dx, dy]`. `box` is the copied blocks' extent
   * `[x0, y0, x1, y1]`, `view` the part of the diagram in sight (same units), `same` whether
   * this is the place they were copied from and `n` the how-manyth paste of this copy (1, 2, …).
   */
  function pasteOffset(box, view, same, n) {
    const step = 30 * (same ? n : n - 1);
    const [x0, y0, x1, y1] = box;
    if (!view) return [step, step];
    const inView = x0 + step >= view[0] && y0 + step >= view[1] && x1 + step <= view[2] && y1 + step <= view[3];
    if (same || inView) return [step, step];
    // out of sight: the middle of the view (the top left in sight when it is larger)
    const cx = (view[0] + view[2]) / 2, cy = (view[1] + view[3]) / 2;
    const dx = Math.max(view[0] + 20, cx - (x1 - x0) / 2) - x0 + step;
    const dy = Math.max(view[1] + 20, cy - (y1 - y0) / 2) - y0 + step;
    return [Math.round(dx), Math.round(dy)];
  }

  const api = { expand, pasteOffset, parseEnd };
  if (typeof module !== "undefined" && module.exports) module.exports = api;
  else root.NumeraSubsystems = api;
})(typeof window !== "undefined" ? window : globalThis);
