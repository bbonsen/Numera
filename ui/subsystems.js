// Block diagram edits that move blocks between levels, kept apart from model-editor.js so the
// tests (ui/tests/subsystems.test.mjs) can run them without a page:
//
//   expand(d, id)       a subsystem's blocks go back into the diagram that holds it, the
//                       wires through its inports and outports joined up again, and the
//                       physical links through its connection ports
//   splitLinks(…)       the physical links when blocks go into a new subsystem: links that
//                       cross its edge get a connection port
//   pasteOffset(…)      where pasted blocks go: beside the originals in the place they were
//                       copied from, elsewhere (another subsystem, another tab) where they
//                       were, or in the middle of the view when that is out of sight
//
// A diagram is `{ blocks, connections, links?, notes? }`; a connection is
// `[source, "target:port", editorData?]`, a source `"id"` or `"id:port"` (ports from 1).
// A link is `["R1.n", "C1.p"]`: physical ports, `block.port`. A connection port block
// (`type: "connection_port"`) in a subsystem is a physical port of the subsystem: inside it
// is linked as `P1.p`, outside the subsystem's port is `sub.P1`.
(function (root) {
  "use strict";

  function parseEnd(s) {
    const i = s.lastIndexOf(":");
    return i < 0 ? { id: s, port: 1 } : { id: s.slice(0, i), port: parseInt(s.slice(i + 1), 10) || 1 };
  }
  const CPORT = "connection_port";
  const linkId = (e) => { const k = e.lastIndexOf("."); return k < 0 ? e : e.slice(0, k); };
  const linkPort = (e) => { const k = e.lastIndexOf("."); return k < 0 ? "" : e.slice(k + 1); };
  /**
   * Links with the nodes taken out: `node(end)` is the name of the node an end stands for (a
   * connection port) or null. The ports linked to one node, directly or through other nodes,
   * are linked directly, in a chain from the first; links without a node stay as they are.
   */
  function joinThrough(links, node) {
    const out = [], parent = new Map(), order = [];
    const find = (a) => { while (parent.get(a) !== a) { parent.set(a, parent.get(parent.get(a))); a = parent.get(a); } return a; };
    const add = (a) => { if (!parent.has(a)) { parent.set(a, a); order.push(a); } return a; };
    for (const l of links) {
      const [a, b] = l, na = node(a), nb = node(b);
      if (na == null && nb == null) { out.push(l); continue; }
      const ra = find(add(na ?? a)), rb = find(add(nb ?? b));
      if (ra !== rb) parent.set(rb, ra);
    }
    const isNode = new Set(links.flatMap(([a, b]) => [node(a), node(b)]).filter((x) => x != null));
    const first = new Map();
    for (const e of order) {
      if (isNode.has(e)) continue;
      const r = find(e);
      if (first.has(r)) out.push([first.get(r), e]);
      else first.set(r, e);
    }
    return out;
  }

  /**
   * The links of a diagram when the blocks `ids` (a Set) go into a new subsystem `subId`.
   * Links between two of them go inside; a link across the edge goes through a connection
   * port, one per port inside (named by `newPort()`); the rest stay. Returns
   * `{ inner, outer, ports }`, `ports` as `[{ id, end, outside }]`: the port inside it serves
   * and the first port outside it is linked to.
   */
  function splitLinks(links, ids, subId, newPort) {
    const inner = [], outer = [], ports = [], byEnd = new Map();
    for (const l of links || []) {
      const [a, b] = l, ia = ids.has(linkId(a)), ib = ids.has(linkId(b));
      if (ia && ib) inner.push(l);
      else if (!ia && !ib) outer.push(l);
      else {
        const [inEnd, outEnd] = ia ? [a, b] : [b, a];
        let p = byEnd.get(inEnd);
        if (!p) {
          p = { id: newPort(), end: inEnd, outside: outEnd };
          byEnd.set(inEnd, p);
          ports.push(p);
          inner.push([inEnd, `${p.id}.p`]);
        }
        outer.push([`${subId}.${p.id}`, outEnd]);
      }
    }
    return { inner, outer, ports };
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
    const inner = (sub.blocks || []).filter((b) => b.type !== "inport" && b.type !== "outport" && b.type !== CPORT);
    const cports = new Set(sub.blocks.filter((b) => b.type === CPORT).map((b) => b.id));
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
    // links: what met at a connection port, inside and outside, is linked directly
    const NODE = "\u0000";
    const inside = (sub.links || []).map(([a, b]) => [a, b].map((e) => (cports.has(linkId(e)) ? NODE + linkId(e) : `${rename.get(linkId(e)) ?? linkId(e)}.${linkPort(e)}`)));
    const outside = (d.links || []).map((l) => (l.slice(0, 2).some((e) => linkId(e) === id) ? l.slice(0, 2).map((e) => (linkId(e) === id ? NODE + linkPort(e) : e)) : l));
    const links = joinThrough([...outside, ...inside], (e) => (e.startsWith(NODE) ? e : null));
    if (links.length) d.links = links;
    else delete d.links;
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

  const api = { expand, pasteOffset, parseEnd, splitLinks, joinThrough };
  if (typeof module !== "undefined" && module.exports) module.exports = api;
  else root.NumeraSubsystems = api;
})(typeof window !== "undefined" ? window : globalThis);
