// figures.js: the axis limits typed in a plot's edit dialog.
import { test } from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const F = require("../figures.js");

test("empty limits are automatic", () => {
  assert.equal(F.limitsFrom("x", "", ""), null);
  assert.equal(F.limitsFrom("x", "  ", undefined), null);
});

test("two numbers make the limits", () => {
  assert.deepEqual(F.limitsFrom("y", "-1.5", "2e3"), [-1.5, 2000]);
  assert.deepEqual(F.limitsFrom("z", 0, 4), [0, 4]);
});

test("mistakes are reported, not sent", () => {
  assert.throws(() => F.limitsFrom("x", "1", ""), /both the x minimum and maximum/);
  assert.throws(() => F.limitsFrom("y", "3", "1"), /y minimum must be below/);
  assert.throws(() => F.limitsFrom("z", "2", "2"), /below the maximum/);
  assert.throws(() => F.limitsFrom("x", "a", "1"), /must be numbers/);
});

test("each zoom can be stepped back, newest first", () => {
  const h = F.zoomHistory(3);
  assert.equal(h.pop(), undefined);
  for (const k of [1, 2, 3, 4]) h.push({ xlim: [0, k] });
  assert.equal(h.size(), 3, "the oldest step is dropped past the limit");
  assert.deepEqual(h.pop(), { xlim: [0, 4] });
  assert.deepEqual(h.pop(), { xlim: [0, 3] });
  h.clear();
  assert.equal(h.size(), 0);
});

test("zoomed limits show with six significant digits", () => {
  assert.equal(F.limitText([1.989062585622074, 5.973437661617997], 0), "1.98906");
  assert.equal(F.limitText([1.989062585622074, 5.973437661617997], 1), "5.97344");
  assert.equal(F.limitText(null, 0), "");
});

test("the colour limits get a row when the plot has a colour scale", () => {
  assert.deepEqual(F.limitAxes({ limits: true, is3d: false }), ["x", "y"]);
  assert.deepEqual(F.limitAxes({ limits: true, is3d: true, colour: true }), ["x", "y", "z", "c"]);
  // a map's density has no plain axes but still a colour scale
  assert.deepEqual(F.limitAxes({ limits: false, colour: true }), ["c"]);
  assert.throws(() => F.limitsFrom("colour", "1", ""), /both the colour minimum and maximum/);
});

test("two-axis plots: a row of limits for each side, named by side", () => {
  // the right side is active: its fields are the panel's, the left side's are in yy
  const q = { limits: true, yy: { right: true } };
  assert.deepEqual(F.limitAxes(q), ["x", "y2", "y"]);
  assert.deepEqual(F.limitAxes({ limits: true, yy: { right: false } }), ["x", "y", "y2"]);
  assert.equal(F.axisName("y", q), "y right");
  assert.equal(F.axisName("y2", q), "y left");
  assert.equal(F.axisName("y2", { yy: { right: false } }), "y right");
  assert.equal(F.axisName("y", { limits: true }), "y");
});

test("ticks typed in the dialog", () => {
  assert.equal(F.ticksFrom("x", ""), null);
  assert.deepEqual(F.ticksFrom("x", "none"), []);
  assert.deepEqual(F.ticksFrom("x", "0, 5; 10 1e2"), [0, 5, 10, 100]);
  assert.throws(() => F.ticksFrom("y left", "1, a"), /y left ticks must be numbers/);
  assert.equal(F.ticksText(null), "");
  assert.equal(F.ticksText([]), "none");
  assert.equal(F.ticksText([0, 0.1 + 0.2, 10]), "0, 0.3, 10");
});
