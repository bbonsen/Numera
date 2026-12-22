// session.js: what the desktop app reopens after a restart.
import { test } from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const S = require("../session.js");
const L = require("../layout.js");

test("the saved diagrams, the one in front last", () => {
  const copy = { model: {}, path: "/m/b.nsim", others: [{ path: "/m/a.nsim" }, { path: null }, null, { path: "/m/b.nsim" }] };
  assert.deepEqual(S.modelPaths(copy), ["/m/a.nsim", "/m/b.nsim"]);
  // an unsaved diagram in front is left to the recovery copies
  assert.deepEqual(S.modelPaths({ model: {}, path: null, others: [{ path: "/m/a.nsim" }] }), ["/m/a.nsim"]);
  assert.deepEqual(S.modelPaths(null), []);
  assert.deepEqual(S.snapshot(copy, "model"), { models: ["/m/a.nsim", "/m/b.nsim"], view: "model" });
  assert.equal(S.snapshot(null, "both").view, "notebook");
});

test("the main window comes back on the screen, at least 800 × 500", () => {
  const area = { x: 0, y: 25, w: 1512, h: 957 };
  assert.deepEqual(S.mainBounds({ x: 100, y: 80, w: 1200, h: 800 }, area, L.placeWindow), { x: 100, y: 80, w: 1200, h: 800 });
  // from a larger screen that is gone: fitted
  assert.deepEqual(S.mainBounds({ x: 2000, y: 900, w: 2400, h: 1300 }, area, L.placeWindow), { x: 0, y: 25, w: 1512, h: 957 });
  assert.deepEqual(S.mainBounds({ x: 10, y: 30, w: 300, h: 200 }, area, L.placeWindow), { x: 10, y: 30, w: 800, h: 500 });
  assert.equal(S.mainBounds(null, area, L.placeWindow), null);
});
