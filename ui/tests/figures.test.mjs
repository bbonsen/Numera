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
