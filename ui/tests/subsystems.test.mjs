// subsystems.js: expanding a subsystem joins the wires through its ports again, renames
// blocks whose names are taken, and refuses what would change what the model does; pasted
// blocks land beside the originals, or in view when copied elsewhere.
import { test } from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const S = require("../subsystems.js");

// step → [ sub: in1 → gain1 → out1, in2 → out2 ] → scope (input 1), sub:2 → scope:2
const model = () => ({
  blocks: [
    { id: "step1", type: "step", pos: [0, 0] },
    { id: "gain1", type: "gain", pos: [0, 200], gain: 3 },
    { id: "sub", type: "subsystem", pos: [200, 100],
      blocks: [
        { id: "in1", type: "inport", pos: [40, 40] },
        { id: "in2", type: "inport", pos: [40, 110] },
        { id: "gain1", type: "gain", pos: [180, 40], gain: 2 },
        { id: "int1", type: "integrator", pos: [300, 40] },
        { id: "out1", type: "outport", pos: [420, 40] },
        { id: "out2", type: "outport", pos: [420, 110] },
      ],
      connections: [["in1", "gain1:1"], ["gain1", "int1:1", { points: [[250, 60]] }], ["int1", "out1:1"], ["in2", "out2:1"]] },
    { id: "scope1", type: "scope", pos: [500, 100] },
  ],
  connections: [["step1", "sub:1"], ["gain1", "sub:2"], ["sub", "scope1:1"], ["sub:2", "scope1:2"]],
});

test("expanding a subsystem puts its blocks in its place and joins the wires", () => {
  const d = model();
  const r = S.expand(d, "sub");
  assert.deepEqual(r.ids, ["gain2", "int1"]);
  assert.deepEqual(d.blocks.map((b) => b.id), ["step1", "gain1", "gain2", "int1", "scope1"]);
  // the inner gain was renamed (gain1 is taken), the blocks moved to where the subsystem was
  const g = d.blocks.find((b) => b.id === "gain2");
  assert.deepEqual([g.gain, g.pos], [2, [200, 100]]);
  assert.deepEqual(d.blocks.find((b) => b.id === "int1").pos, [320, 100]);
  assert.deepEqual(new Set(d.connections.map((c) => c.slice(0, 2).join(" → "))), new Set([
    "step1 → gain2:1", // through in1
    "gain2 → int1:1",
    "int1 → scope1:1", // through out1
    "gain1 → scope1:2", // in2 straight to out2
  ]));
  // a wire's route moves with the blocks
  const w = d.connections.find((c) => c[0] === "gain2");
  assert.deepEqual(w[2].points, [[270, 120]]);
});

test("an inport not wired outside leaves its blocks unfed", () => {
  const d = model();
  d.connections = d.connections.filter((c) => c[1] !== "sub:1");
  S.expand(d, "sub");
  assert.ok(!d.connections.some((c) => c[1] === "gain2:1"));
});

test("what cannot be expanded is refused, and nothing changes", () => {
  for (const [change, msg] of [
    [(s) => (s.control = "enable"), /enable/],
    [(s) => (s.mask = { params: [] }), /mask/],
    [(s) => (s.blocks = s.blocks.filter((b) => b.type === "inport")), /empty/],
  ]) {
    const d = model();
    change(d.blocks[2]);
    const before = JSON.stringify(d);
    assert.match(S.expand(d, "sub").error, msg);
    assert.equal(JSON.stringify(d), before);
  }
  assert.match(S.expand(model(), "gain1").error, /not a subsystem/);
});

test("pasting in the place copied from steps aside each time", () => {
  const box = [100, 100, 200, 150];
  assert.deepEqual(S.pasteOffset(box, [0, 0, 800, 600], true, 1), [30, 30]);
  assert.deepEqual(S.pasteOffset(box, [0, 0, 800, 600], true, 2), [60, 60]);
});

test("pasting elsewhere keeps the place when it is in view, else goes to the middle", () => {
  const box = [100, 100, 200, 150];
  // another subsystem, the same place in view: exactly there, then stepping aside
  assert.deepEqual(S.pasteOffset(box, [0, 0, 800, 600], false, 1), [0, 0]);
  assert.deepEqual(S.pasteOffset(box, [0, 0, 800, 600], false, 2), [30, 30]);
  // out of sight: centred in the view
  assert.deepEqual(S.pasteOffset(box, [1000, 1000, 1400, 1300], false, 1), [1050, 1025]);
  // no view known: where they were
  assert.deepEqual(S.pasteOffset(box, null, false, 1), [0, 0]);
});
