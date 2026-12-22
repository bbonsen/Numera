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

// V1 and G outside; R1 and C1 inside `plant`, reached through its connection ports p and n
const circuit = () => ({
  blocks: [
    { id: "V1", type: "ConstantVoltage", pos: [0, 0] },
    { id: "G", type: "Ground", pos: [0, 200] },
    { id: "plant", type: "subsystem", pos: [200, 100],
      blocks: [
        { id: "p", type: "connection_port", pos: [40, 40] },
        { id: "n", type: "connection_port", pos: [40, 140] },
        { id: "R1", type: "Resistor", pos: [140, 40] },
        { id: "C1", type: "Capacitor", pos: [260, 40] },
      ],
      connections: [],
      links: [["p.p", "R1.p"], ["R1.n", "C1.p"], ["C1.n", "n.p"]] },
  ],
  connections: [],
  links: [["V1.p", "plant.p"], ["plant.n", "G.p"], ["V1.n", "G.p"]],
});

test("expanding joins the links through the connection ports", () => {
  const d = circuit();
  const r = S.expand(d, "plant");
  assert.deepEqual(r.ids, ["R1", "C1"]);
  assert.ok(!d.blocks.some((b) => b.type === "connection_port"));
  const set = (ls) => ls.map(([a, b]) => [a, b].sort().join(" — ")).sort();
  assert.deepEqual(set(d.links), set([["V1.n", "G.p"], ["V1.p", "R1.p"], ["R1.n", "C1.p"], ["G.p", "C1.n"]]));
});

test("a port linked to several ports joins them all", () => {
  const nodes = S.joinThrough([["A.p", "X"], ["X", "B.p"], ["X", "Y"], ["Y", "C.p"], ["D.p", "E.p"]], (e) => (/^[XY]$/.test(e) ? e : null));
  assert.deepEqual(nodes, [["D.p", "E.p"], ["A.p", "B.p"], ["A.p", "C.p"]]);
});

test("grouping gives a link across the edge a connection port", () => {
  const links = [["V1.p", "R1.p"], ["R1.n", "C1.p"], ["C1.n", "G.p"], ["V1.n", "G.p"], ["R1.p", "S.p"]];
  let k = 0;
  const r = S.splitLinks(links, new Set(["R1", "C1"]), "sub", () => `P${++k}`);
  assert.deepEqual(r.ports.map((p) => [p.id, p.end]), [["P1", "R1.p"], ["P2", "C1.n"]]);
  assert.deepEqual(r.inner, [["R1.p", "P1.p"], ["R1.n", "C1.p"], ["C1.n", "P2.p"]]);
  assert.deepEqual(r.outer, [["sub.P1", "V1.p"], ["sub.P2", "G.p"], ["V1.n", "G.p"], ["sub.P1", "S.p"]]);
  // grouped and expanded again: the same circuit
  const d = { blocks: [{ id: "V1", type: "x" }, { id: "G", type: "x" }, { id: "S", type: "x" },
    { id: "sub", type: "subsystem", pos: [0, 0], blocks: [{ id: "P1", type: "connection_port" }, { id: "P2", type: "connection_port" }, { id: "R1", type: "Resistor", pos: [0, 0] }, { id: "C1", type: "Capacitor", pos: [0, 0] }],
      connections: [], links: r.inner }], connections: [], links: r.outer };
  S.expand(d, "sub");
  const set = (ls) => ls.map(([a, b]) => [a, b].sort().join(" — ")).sort();
  assert.deepEqual(set(d.links), set([["V1.p", "R1.p"], ["R1.n", "C1.p"], ["C1.n", "G.p"], ["V1.n", "G.p"], ["V1.p", "S.p"]]));
});
