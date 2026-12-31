// physical.js: every built-in component has a symbol with its ports, turning keeps the ports on
// the edges, and values read as on a schematic.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const P = require("../physical.js");

/** The classes of library.mo: ports (connector declarations), signal inputs and outputs, icon, extends. */
function libraryClasses() {
  const text = readFileSync(new URL("../../crates/numera-sim/src/physical/library.mo", import.meta.url), "utf8").replace(/\/\/.*$/gm, "");
  const classes = new Map();
  for (const m of text.matchAll(/(partial\s+)?model\s+(\w+)([\s\S]*?)end\s+\2;/g)) {
    const body = m[3];
    const ports = [];
    for (const d of body.matchAll(/^\s*(?:Pin|Flange|RotFlange|FluidPort|GasPort|HeatPort|Frame)\s+([\w\s,]+);/gm)) ports.push(...d[1].split(",").map((s) => s.trim()));
    classes.set(m[2], {
      partial: !!m[1],
      ports,
      ins: [...body.matchAll(/^\s*input\s+Real\s+(\w+)/gm)].length,
      outs: [...body.matchAll(/^\s*output\s+Real\s+(\w+)/gm)].length,
      icon: body.match(/icon\s*=\s*"(\w+)"/)?.[1],
      extends: [...body.matchAll(/^\s*extends\s+(\w+)/gm)].map((e) => e[1]),
    });
  }
  const portsOf = (c) => [...c.extends.flatMap((b) => portsOf(classes.get(b))), ...c.ports];
  return [...classes.entries()].filter(([, c]) => !c.partial).map(([name, c]) => ({ name, icon: c.icon, ports: portsOf(c), ins: c.ins, outs: c.outs }));
}

test("every built-in component has a symbol with its ports", () => {
  const comps = libraryClasses();
  assert.ok(comps.length >= 61, `found ${comps.length} components`);
  for (const c of comps) {
    const s = P.SYMBOLS[c.icon];
    assert.ok(s, `${c.name}: no symbol ${c.icon}`);
    assert.deepEqual(Object.keys(s.ports).sort(), [...c.ports].sort(), `${c.name}: ports`);
    assert.equal((s.ins || []).length, c.ins, `${c.name}: signal inputs`);
    assert.equal((s.outs || []).length, c.outs, `${c.name}: signal outputs`);
  }
});

test("ports sit on the edge they face, turned or not", () => {
  const onEdge = (w, h, [x, y, side]) =>
    (side === "left" && x === 0) || (side === "right" && x === w) || (side === "top" && y === 0) || (side === "bottom" && y === h);
  for (const [icon, s] of Object.entries(P.SYMBOLS)) {
    for (const r of [0, 90, 180, 270]) {
      const [w, h] = P.turnedSize(s, r);
      for (const p of [...Object.values(s.ports), ...(s.ins || []), ...(s.outs || [])]) {
        const q = P.turnPort(s, r, p);
        assert.ok(onEdge(w, h, q), `${icon} turned ${r}: ${JSON.stringify(p)} -> ${JSON.stringify(q)}`);
      }
    }
  }
  // a quarter turn clockwise: the left port goes to the top
  const s = P.SYMBOLS.resistor;
  assert.deepEqual(P.turnPort(s, 90, s.ports.p), [s.h / 2, 0, "top"]);
  assert.deepEqual(P.turnPort(s, 270, s.ports.p), [s.h / 2, s.w, "bottom"]);
});

test("every symbol keeps its ports a whole number of grid steps apart, turned or not", () => {
  const box = P.symbolOf({ name: "Box", ports: [{ name: "a" }, { name: "b" }, { name: "c" }], inputs: [1, 2], outputs: [1] });
  for (const [name, s] of [...Object.entries(P.SYMBOLS), ["box", box]]) {
    for (const r of [0, 90, 180, 270]) {
      const [dx, dy] = P.gridOffset(s, r);
      for (const p of P.symbolPorts(s)) {
        const [x, y] = P.turnPoint(s, r, p[0], p[1]);
        assert.ok(Number.isInteger((x - dx) / P.GRID) && Number.isInteger((y - dy) / P.GRID), `${name} turned ${r}: port at ${x}, ${y} is off the grid (${dx}, ${dy})`);
      }
    }
  }
});

test("values read as on a schematic", () => {
  assert.equal(P.valueText("C", 1e-5, "F"), "10 µF");
  assert.equal(P.valueText("R", 4700, "Ohm"), "4.7 kΩ");
  assert.equal(P.valueText("L", 0.01, "H"), "10 mH");
  assert.equal(P.valueText("c", 2000, "N/m"), "c = 2000 N/m");
  assert.equal(P.valueText("J", 0.01, "kg.m2"), "J = 0.01 kg·m²");
  assert.equal(P.valueText("C", "Cbig", "F"), "C = Cbig");
  assert.equal(P.valueText("R", undefined, "Ohm"), "");
  const cap = { label: "C", params: [{ name: "C", default: 1e-6, unit: "F" }] };
  assert.equal(P.blockValue(cap, {}), "1 µF");
  assert.equal(P.blockValue(cap, { C: 2.2e-9 }), "2.2 nF");
});

test("links: renaming a block and finding the nodes", () => {
  const links = [["R1.n", "C1.p"], ["C1.n", "G.p"], ["V.n", "G.p", { points: [] }]];
  assert.deepEqual(P.renameLinks(links, "C1", "C2"), [["R1.n", "C2.p"], ["C2.n", "G.p"], ["V.n", "G.p", { points: [] }]]);
  const n = P.nodes(links);
  assert.equal(n.get("C1.n"), n.get("V.n"));
  assert.notEqual(n.get("R1.n"), n.get("G.p"));
  assert.deepEqual(P.linkEnd("motor.flange"), { id: "motor", port: "flange" });
});

test("output times: numbers and logspace, sorted, each once; a long list is summed up", () => {
  assert.deepEqual(P.parseOutputTimes(""), []);
  assert.deepEqual(P.parseOutputTimes("2, 1; 1 0.5"), [0.5, 1, 2]);
  const ts = P.parseOutputTimes("logspace(-5, 8, 14) 0");
  assert.equal(ts.length, 15);
  assert.equal(ts[0], 0);
  assert.ok(Math.abs(ts[1] - 1e-5) < 1e-20 && Math.abs(ts[14] - 1e8) < 1e-4);
  assert.deepEqual(P.parseOutputTimes("linspace(0, 1, 3)"), [0, 0.5, 1]);
  assert.throws(() => P.parseOutputTimes("1 x"), /not a time/);
  assert.throws(() => P.parseOutputTimes("-1"), /≥ 0/);
  assert.equal(P.outputTimesText([1, 2]), "1 2");
  assert.match(P.outputTimesText(ts), /^15 times, 0 … /);
});
