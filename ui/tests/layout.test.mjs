// layout.js: each screen keeps its own layout, a new screen starts from the one used last,
// and remembered sizes are fitted to the window.
import { test } from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const L = require("../layout.js");

test("a screen is known by its size", () => {
  assert.equal(L.screenKey({ width: 1512, height: 982 }), "1512x982");
  assert.equal(L.screenKey({ width: 2560.4, height: 1440 }), "2560x1440");
  assert.equal(L.screenKey(undefined), "default");
});

test("each screen keeps its own layout", () => {
  let all = { screens: {} };
  all = L.store(all, "1512x982", "side", 220);
  all = L.store(all, "1512x982", "chat", 300);
  all = L.store(all, "2560x1440", "side", 400);
  assert.deepEqual(L.pick(all, "1512x982"), { side: 220, chat: 300 });
  // the big screen started from the laptop's layout and changed the sidebar only
  assert.deepEqual(L.pick(all, "2560x1440"), { side: 400, chat: 300 });
  assert.equal(all.last, "2560x1440");
  // changing one screen leaves the other alone
  all = L.store(all, "1512x982", "tab", "files");
  assert.equal(L.pick(all, "2560x1440").tab, undefined);
  assert.equal(L.pick(all, "1512x982").tab, "files");
});

test("a screen seen for the first time starts from the one used last", () => {
  const all = { screens: { a: { side: 250 }, b: { side: 300 } }, last: "b" };
  assert.deepEqual(L.pick(all, "c"), { side: 300 });
  assert.deepEqual(L.pick({ screens: {} }, "c"), {});
  assert.deepEqual(L.pick(null, "c"), {});
});

test("remembered sizes are fitted to the window", () => {
  // a wide sidebar and chat from a big screen, in a small window
  assert.deepEqual(L.fit({ side: 540, chat: 700, console: 600, tab: "files" }, 1000, 700), { side: 540, chat: 520, console: 480, tab: "files" });
  assert.deepEqual(L.fit({ side: 50, chat: "320px" }, 1600, 900), { side: 180, chat: 320 });
  // nonsense is dropped
  assert.deepEqual(L.fit({ side: "wide" }, 1600, 900), {});
});

test("a remembered window is fitted to the screen it opens on", () => {
  const area = { x: 0, y: 25, w: 1512, h: 920 };
  // on screen: as it was
  assert.deepEqual(L.placeWindow({ x: 100, y: 80, w: 800, h: 600 }, area), { x: 100, y: 80, w: 800, h: 600 });
  // from a larger screen: no larger than this one, and inside it
  assert.deepEqual(L.placeWindow({ x: 2400, y: -40, w: 2000, h: 600 }, area), { x: 0, y: 25, w: 1512, h: 600 });
  // a size alone stays a size; nothing remembered is nothing
  assert.deepEqual(L.placeWindow({ w: 100, h: 90 }, area), { w: 240, h: 180 });
  assert.equal(L.placeWindow(undefined, area), null);
  // kept per screen, beside the panel sizes
  const all = L.store(L.store({}, "1512x982", "side", 300), "1512x982", "windows", { figure: { x: 1, y: 2, w: 3, h: 4 } });
  assert.deepEqual(L.pick(all, "1512x982"), { side: 300, windows: { figure: { x: 1, y: 2, w: 3, h: 4 } } });
});

test("a Settings tab saved by an older version is not restored", () => {
  // Settings became a dialog; restoring the old tab opened it whenever the window changed screen
  const all = { screens: { a: { side: 250, tab: "settings" }, b: { tab: "files" } }, last: "a" };
  assert.deepEqual(L.pick(all, "a"), { side: 250 });
  assert.deepEqual(L.pick(all, "c"), { side: 250 }); // a new screen starting from the last one
  assert.equal(L.pick(all, "b").tab, "files");
});
