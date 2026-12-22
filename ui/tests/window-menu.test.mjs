// Tests for ui/window-menu.js (the Window menu's list of open notebooks and diagrams).
import { test } from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const W = require("../window-menu.js");

test("Window menu: notebooks, then the diagrams or the one in its own window", () => {
  const docs = [{ id: "1", title: "Untitled.nmd", dirty: true, current: false }, { id: "2", title: "fit.nm", dirty: false, current: true }];
  const models = [{ id: "0", title: "motor.nsim", dirty: false, current: true }];
  assert.deepEqual(W.tabsFor(docs, models, null).map((t) => `${t.kind}:${t.id}:${t.title}`), ["doc:1:Untitled.nmd", "doc:2:fit.nm", "model:0:motor.nsim"]);
  // a diagram in its own window stands for the editor's tabs
  assert.deepEqual(W.tabsFor(docs, models, "plant.nsim").slice(2), [{ kind: "away", id: "0", title: "plant.nsim", current: false, dirty: false }]);
  assert.deepEqual(W.tabsFor(undefined, undefined, null), []);
});
