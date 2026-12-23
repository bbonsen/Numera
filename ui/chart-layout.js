// Where the states of a state chart go when the chart does not say (a chart written by hand,
// or by a script, has no `pos`). Kept apart from model-editor.js so the tests
// (ui/tests/chart-layout.test.mjs) can run it without a page.
//
//   placeStates(c, size)   gives every state without a `pos` one. When no state has one, the
//                          whole chart is laid out as a tree: each state with substates is a
//                          box around its own substates only, in rows of up to three, and the
//                          top-level states are in rows of up to three below one another. When
//                          some states have a place, each new one goes to the right of its
//                          sisters, so it does not land in the box of another state.
//   boxesOf(c, size)       the box of each state: a state without substates at its `pos`, one
//                          with substates around them, its header above (as the editor draws).
//
// `size` is `{ SW, SH, PAD, headH(state) }`: the size of a simple state, the space around the
// substates in a box, and the height of a state's header.
(function (root) {
  "use strict";

  const GAPX = 90, GAPY = 76, COLS = 3, X0 = 40, Y0 = 60;

  const kidsOf = (c, name) => c.states.filter((x) => (x.parent || null) === (name || null));

  function boxesOf(c, size) {
    const { SW, SH, PAD, headH } = size;
    const boxes = new Map();
    const box = (x, seen) => {
      if (boxes.has(x.name)) return boxes.get(x.name);
      const kids = kidsOf(c, x.name);
      let b;
      if (!kids.length || seen.has(x.name)) b = { x: x.pos[0], y: x.pos[1], w: SW, h: SH };
      else {
        seen.add(x.name);
        const bs = kids.map((k) => box(k, seen));
        const x0 = Math.min(...bs.map((q) => q.x)) - PAD, y0 = Math.min(...bs.map((q) => q.y)) - headH(x) - 6;
        const x1 = Math.max(...bs.map((q) => q.x + q.w)) + PAD, y1 = Math.max(...bs.map((q) => q.y + q.h)) + PAD;
        b = { x: x0, y: y0, w: Math.max(x1 - x0, SW), h: y1 - y0 };
      }
      boxes.set(x.name, b);
      return b;
    };
    c.states.forEach((x) => box(x, new Set()));
    return boxes;
  }

  /** Lay out `list` (sisters) in rows of up to COLS from (ox, oy); returns [w, h] of the lot. */
  function tree(c, size, list, ox, oy, seen) {
    const { SW, SH, PAD, headH } = size;
    // the size of each state's box, laying out what is inside it at (0, 0) first
    const sized = list.map((x) => {
      const kids = seen.has(x.name) ? [] : kidsOf(c, x.name);
      if (!kids.length) return { x, w: SW, h: SH };
      seen.add(x.name);
      const top = headH(x) + 6;
      const [w, h] = tree(c, size, kids, PAD, top, seen);
      return { x, w: Math.max(w + 2 * PAD, SW), h: top + h + PAD, kids };
    });
    let y = oy, wAll = 0;
    for (let i = 0; i < sized.length; i += COLS) {
      const row = sized.slice(i, i + COLS);
      let x = ox;
      for (const s of row) {
        move(c, s, x, y);
        x += s.w + GAPX;
      }
      wAll = Math.max(wAll, x - GAPX - ox);
      y += Math.max(...row.map((s) => s.h)) + GAPY;
    }
    return [wAll, sized.length ? y - GAPY - oy : 0];
  }
  /** Put the box of sized state `s` with its top left at (x, y): its substates move with it. */
  function move(c, s, x, y) {
    if (!s.kids) { s.x.pos = [x, y]; return; }
    // the substates were placed relative to (0, 0): shift the whole subtree
    const shift = (st, seen) => {
      for (const k of kidsOf(c, st.name)) {
        if (seen.has(k.name)) continue;
        seen.add(k.name);
        k.pos = [k.pos[0] + x, k.pos[1] + y];
        shift(k, seen);
      }
    };
    shift(s.x, new Set([s.x.name]));
    s.x.pos = [x, y];
  }

  function placeStates(c, size) {
    c.states = c.states || [];
    const missing = c.states.filter((x) => !Array.isArray(x.pos));
    if (!missing.length) return;
    if (missing.length === c.states.length) {
      const names = new Set(c.states.map((x) => x.name));
      // a state whose parent is not in the chart counts as a top-level state
      const top = c.states.filter((x) => !x.parent || !names.has(x.parent));
      const seen = new Set();
      tree(c, size, top, X0, Y0, seen);
      // what a cycle of parents left out
      c.states.forEach((x, i) => { if (!Array.isArray(x.pos)) x.pos = [X0 + 240 * (i % 3), Y0 + 150 * Math.floor(i / 3)]; });
      return;
    }
    // some states have a place: each new one goes right of its placed sisters (in the box of
    // its parent), or below the chart when it has none
    for (const x of missing) {
      const placed = c.states.filter((s) => Array.isArray(s.pos));
      const boxes = boxesOf({ states: placed }, size);
      const sisters = placed.filter((s) => (s.parent || null) === (x.parent || null));
      if (sisters.length) {
        const bs = sisters.map((s) => boxes.get(s.name));
        x.pos = [Math.max(...bs.map((b) => b.x + b.w)) + GAPX, Math.min(...bs.map((b) => b.y))];
      } else {
        const parent = x.parent && placed.find((s) => s.name === x.parent);
        if (parent) x.pos = [parent.pos[0] + size.PAD, parent.pos[1] + size.headH(parent) + 6];
        else {
          const all = [...boxes.values()];
          x.pos = [X0, (all.length ? Math.max(...all.map((b) => b.y + b.h)) : 0) + GAPY];
        }
      }
    }
  }

  const api = { placeStates, boxesOf };
  if (typeof module !== "undefined" && module.exports) module.exports = api;
  else root.NumeraChartLayout = api;
})(typeof window !== "undefined" ? window : globalThis);
