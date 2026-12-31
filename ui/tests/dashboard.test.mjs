// dashboard.js: the grid, values, zones and the probes that let a dashboard show any signal.
import { test } from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const D = require("../dashboard.js");

test("values are shown with digits and a unit", () => {
  assert.equal(D.fmtValue(3.14159, { digits: 2, unit: "bar" }), "3.14 bar");
  assert.equal(D.fmtValue(-0.5), "−0.5");
  assert.equal(D.fmtValue(null), "–");
  assert.equal(D.fmtValue(NaN), "–");
  assert.equal(D.fmtValue(1234567), "1.235e+6");
  assert.equal(D.fmtValue(1 / 3), "0.33333");
});

test("zones are read, written and coloured", () => {
  const z = D.parseZones("70..90 yellow; 90.. red\n..10 Blue");
  assert.deepEqual(z, [{ from: 70, to: 90, color: "yellow" }, { from: 90, color: "red" }, { to: 10, color: "blue" }]);
  assert.equal(D.zonesText(z), "70..90 yellow; 90.. red; ..10 blue");
  assert.equal(D.zoneColor(95, z), "#e03131");
  assert.equal(D.zoneColor(90, z), "#e03131", "the last zone that holds it");
  assert.equal(D.zoneColor(50, z), null);
  assert.equal(D.zoneColor(5, z), "#3b5bdb");
  assert.equal(D.zoneColor(5, [{ from: 0, color: "#123456" }]), "#123456");
  assert.throws(() => D.parseZones("90 red"), /from\.\.to colour/);
  assert.throws(() => D.parseZones("1..2 pink"), /not a colour/);
  assert.deepEqual(D.parseZones(""), []);
});

test("ranges and fractions", () => {
  assert.deepEqual(D.rangeOf({ type: "dial" }), [0, 100]);
  assert.deepEqual(D.rangeOf({ type: "knob" }), [0, 1]);
  assert.deepEqual(D.rangeOf({ type: "dial", min: 5, max: 5 }), [5, 6]);
  assert.equal(D.frac(150, 0, 100), 1);
  assert.equal(D.frac(-1, 0, 100), 0);
  assert.equal(D.frac(25, 0, 100), 0.25);
  assert.equal(D.pick([1, 2, 3], { element: 2 }), 2);
  assert.equal(D.pick([1, 2, 3], {}), 1);
  assert.equal(D.pick(null, {}), null);
});

test("new widgets go to a free place; narrow widths stack them", () => {
  const ws = [];
  ws.push(D.newWidget("dial", ws));
  ws.push(D.newWidget("scope", ws));
  ws.push(D.newWidget("scope", ws));
  assert.deepEqual(ws.map((w) => [w.id, w.x, w.y]), [["w1", 0, 0], ["w2", 3, 0], ["w3", 0, 4]]);
  assert.deepEqual(D.newWidget("switch", ws).on, 1);
  assert.deepEqual(D.layout(ws, 12), ws.map((w) => ({ x: w.x, y: w.y, w: w.w, h: w.h })));
  const narrow = D.layout(ws, 4);
  assert.deepEqual(narrow, [{ x: 0, y: 0, w: 2, h: 3 }, { x: 2, y: 0, w: 2, h: 4 }, { x: 0, y: 3, w: 2, h: 4 }]);
  assert.deepEqual(D.layout([{ x: 0, y: 0, w: 12, h: 1 }, { x: 0, y: 1, w: 1, h: 1 }], 5).map((b) => b.w), [5, 3], "at least half, at most all");
  assert.equal(D.colsFor(1000), 12);
  assert.equal(D.colsFor(400), 5);
  assert.equal(D.colsFor(100), 2);
  assert.deepEqual(D.clampBox({ x: 11, y: -2, w: 4, h: 0 }), { x: 8, y: 0, w: 4, h: 1 });
});

const MODEL = {
  name: "m", t_end: 1,
  blocks: [
    { id: "c", type: "constant", value: 2 },
    { id: "s", type: "subsystem", blocks: [{ id: "in1", type: "inport" }, { id: "g", type: "gain", k: 3 }, { id: "out1", type: "outport" }], connections: [["in1", "g"], ["g", "out1"]] },
    { id: "y", type: "outport" },
  ],
  connections: [["c", "s"], ["s", "y"]],
  dashboard: { widgets: [{ id: "w1", type: "dial", signal: "c" }, { id: "w2", type: "number", signal: "s__g" }, { id: "w3", type: "bar", signal: "c" }, { id: "w4", type: "knob", block: "c", param: "value" }] },
};

test("with sinks, each shown signal gets a hidden display, in its own diagram", () => {
  const { model, where } = D.probeModel(MODEL);
  assert.notEqual(model, MODEL, "a copy");
  assert.equal(MODEL.blocks.length, 3, "the model itself is untouched");
  assert.deepEqual(where, { w1: { key: "nm_dash_1" }, w2: { key: "s__nm_dash_2" }, w3: { key: "nm_dash_1" } });
  assert.deepEqual(model.blocks.find((b) => b.id === "nm_dash_1"), { id: "nm_dash_1", type: "display" });
  assert.deepEqual(model.connections.at(-1), ["c", "nm_dash_1"]);
  const sub = model.blocks.find((b) => b.id === "s");
  assert.deepEqual(sub.connections.at(-1), ["g", "nm_dash_2"]);
  assert.equal(D.valueOf(where.w2, { values: { s__nm_dash_2: [6] } }).length, 1);
});

test("without sinks, the recorded signals are read by name", () => {
  const m = JSON.parse(JSON.stringify(MODEL));
  m.blocks = m.blocks.filter((b) => b.id !== "y");
  m.dashboard.widgets.push({ id: "w5", type: "led", signal: "s:2" });
  const { model, where } = D.probeModel(m, (b) => (b.id === "s" ? 2 : 1));
  assert.equal(model, m, "nothing added");
  assert.deepEqual(where, { w1: { name: "c" }, w2: { name: "s__g" }, w3: { name: "c" }, w5: { name: "s:2" } });
  assert.deepEqual(D.polledNames(where), ["c", "s__g", "s:2"]);
  assert.equal(D.valueOf(where.w1, { signals: { c: [1, 2, 3] } }), 3);
  assert.deepEqual(D.valueOf(where.w2, { signals: { "s__g[1]": [0, 4], "s__g[2]": [0, 5] } }), [4, 5]);
  assert.deepEqual(D.valueOf(where.w2, { signal_values: { s__g: [7] } }), [7]);
  assert.equal(D.valueOf(where.w1, null), null);
});

test("a model without a dashboard is simulated as it is", () => {
  const m = { name: "m", t_end: 1, blocks: [], connections: [] };
  assert.deepEqual(D.probeModel(m), { model: m, where: {} });
});

test("renaming a block renames what the widgets refer to", () => {
  const dash = { widgets: [{ signal: "s__g:2" }, { signal: "s" }, { block: "s__g", param: "k" }, { scope: "sc" }, { signal: "sx" }] };
  D.renameRefs(dash, "s", "t");
  assert.deepEqual(dash.widgets, [{ signal: "t__g:2" }, { signal: "t" }, { block: "t__g", param: "k" }, { scope: "sc" }, { signal: "sx" }]);
});

test("arcs on a dial", () => {
  assert.equal(D.angleOf(0), -135);
  assert.equal(D.angleOf(1), 135);
  assert.equal(D.arcPath(50, 50, 40, 0, 0), "");
  assert.match(D.arcPath(50, 50, 40, -135, 135), /^M21\.72 78\.28A40 40 0 1 1 78\.28 78\.28$/);
});

test("a one-page dashboard keeps its old form; pages come and go", () => {
  const old = { widgets: [{ id: "w1", type: "dial", x: 0, y: 0, w: 3, h: 3, signal: "a" }] };
  const before = JSON.stringify(old);
  assert.equal(D.pagesOf(old).length, 1);
  assert.equal(D.pageName(old, 0), "Page 1");
  assert.deepEqual(D.allWidgets(old).map((w) => w.id), ["w1"]);
  D.tidyPages(old);
  assert.equal(JSON.stringify(old), before, "an older file stays as it is");

  const d = JSON.parse(before);
  assert.equal(D.addPage(d, "Controls"), 1);
  assert.equal(d.widgets, undefined);
  assert.deepEqual(d.pages.map((p) => p.name), ["Page 1", "Controls"]);
  D.pageWidgets(d, 1).push(D.newWidget("knob", D.pageWidgets(d, 1), {}, D.allWidgets(d)));
  assert.deepEqual(D.allWidgets(d).map((w) => w.id), ["w1", "w2"], "ids are unique over pages");
  assert.equal(D.pageOf(d, "w2"), 1);
  assert.equal(D.movePage(d, 1, -1), 0);
  assert.deepEqual(d.pages.map((p) => p.name), ["Controls", "Page 1"]);
  D.removePage(d, 0);
  assert.equal(JSON.stringify(d), before, "back to one page: the old form again");
  assert.equal(D.pageIndex(d, 5), 0);

  // a single page with a name of its own stays a page
  const named = { pages: [{ name: "Plant", widgets: [] }, { name: "B", widgets: [] }] };
  D.removePage(named, 1);
  assert.deepEqual(named, { pages: [{ name: "Plant", widgets: [] }] });
  assert.equal(D.isEmpty(named), true);
  assert.equal(D.isEmpty({ pages: [{ name: "A", widgets: [] }, { name: "B", widgets: [] }] }), false);
});

test("probes and renames see the widgets of every page", () => {
  const model = { blocks: [{ id: "g", type: "gain", gain: 2 }, { id: "y", type: "scope" }], connections: [["g", "y"]],
    dashboard: { pages: [{ name: "A", widgets: [] }, { name: "B", widgets: [{ id: "w1", type: "number", x: 0, y: 0, w: 2, h: 2, signal: "g" }] }] } };
  assert.ok(Object.keys(D.probeModel(model).where).includes("w1"));
  D.renameRefs(model.dashboard, "g", "k");
  assert.equal(model.dashboard.pages[1].widgets[0].signal, "k");
});

test("pasted widgets get new ids and a free place", () => {
  const d = { widgets: [{ id: "w1", type: "dial", x: 0, y: 0, w: 3, h: 3 }] };
  const clip = D.clipOf(d.widgets);
  assert.equal(clip[D.CLIP_MARK], 1);
  const made = D.pasteWidgets(d, 0, clip.widgets);
  assert.equal(made.length, 1);
  assert.equal(made[0].id, "w2");
  assert.ok(!(made[0].x === 0 && made[0].y === 0), "not on top of the first");
  // on an empty page it keeps its place; an unknown type is left out
  D.addPage(d);
  const there = D.pasteWidgets(d, 1, [...clip.widgets, { id: "z", type: "nonsense" }]);
  assert.deepEqual(there.map((w) => [w.id, w.x, w.y]), [["w3", 0, 0]]);
  assert.notEqual(clip.widgets[0], d.widgets?.[0], "the clipboard holds a copy");
});

test("a text widget has text and no signal", () => {
  const w = D.newWidget("text", []);
  assert.equal(w.type, "text");
  assert.equal(w.style, "heading");
  assert.equal(typeof w.text, "string");
  assert.equal(D.TYPES.text.kind, "text");
});
