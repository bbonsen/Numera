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
