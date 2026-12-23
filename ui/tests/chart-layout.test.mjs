// chart-layout.js: states without a place are laid out so that a state's box holds its own
// substates and nothing else, and new states in a chart with places land beside their sisters.
import { test } from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const L = require("../chart-layout.js");

const size = { SW: 150, SH: 74, PAD: 16, headH: (x) => 30 + 14 * ["entry", "during", "exit"].filter((k) => x[k]).length };

const inside = (a, b) => a.x >= b.x && a.y >= b.y && a.x + a.w <= b.x + b.w && a.y + a.h <= b.y + b.h;
const overlap = (a, b) => a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;
const under = (c, x, anc) => { for (let p = x; p; p = c.states.find((s) => s.name === p.parent)) if (p.name === anc) return true; return false; };

/** Every box holds exactly the boxes of what is inside it; others do not touch it. */
function checkNesting(c) {
  const boxes = L.boxesOf(c, size);
  for (const a of c.states) for (const b of c.states) {
    if (a === b) continue;
    const A = boxes.get(a.name), B = boxes.get(b.name);
    if (under(c, a, b.name)) assert.ok(inside(A, B), `${a.name} is drawn inside ${b.name}`);
    else if (!under(c, b, a.name)) assert.ok(!overlap(A, B), `${a.name} and ${b.name} overlap`);
  }
}

test("a hand-written chart: a top-level state is not drawn in a composite's box", () => {
  // the chart where this was found: Wait came out inside Run's box
  const c = {
    states: [
      { name: "Run", entry: "y = 1;" },
      { name: "Fast", parent: "Run", during: "y = 2;" },
      { name: "Slow", parent: "Run" },
      { name: "Wait" },
      { name: "Idle" },
      { name: "Deep", parent: "Slow" },
      { name: "Deeper", parent: "Slow", entry: "y = 3;", exit: "y = 0;" },
    ],
    transitions: [],
  };
  L.placeStates(c, size);
  assert.ok(c.states.every((x) => Array.isArray(x.pos)));
  checkNesting(c);
});

test("many top-level states and a composite with many substates", () => {
  const c = { states: [] };
  for (let i = 0; i < 5; i++) c.states.push({ name: "T" + i });
  c.states.splice(2, 0, { name: "Box" });
  for (let i = 0; i < 7; i++) c.states.push({ name: "K" + i, parent: "Box" });
  L.placeStates(c, size);
  checkNesting(c);
});

test("states with a place keep it; a new one goes beside its sisters", () => {
  const c = {
    states: [
      { name: "A", pos: [40, 60] },
      { name: "B", pos: [300, 60] },
      { name: "A1", parent: "A", pos: [60, 120] },
      { name: "A2", parent: "A" },
      { name: "C" },
    ],
  };
  L.placeStates(c, size);
  assert.deepEqual(c.states[0].pos, [40, 60]);
  assert.deepEqual(c.states[2].pos, [60, 120]);
  const boxes = L.boxesOf(c, size);
  assert.ok(!overlap(boxes.get("A1"), boxes.get("A2")));
  assert.ok(!overlap(boxes.get("C"), boxes.get("A")) && !overlap(boxes.get("C"), boxes.get("B")));
});

test("a cycle of parents does not hang and every state gets a place", () => {
  const c = { states: [{ name: "P", parent: "Q" }, { name: "Q", parent: "P" }, { name: "R" }] };
  L.placeStates(c, size);
  assert.ok(c.states.every((x) => Array.isArray(x.pos)));
});
