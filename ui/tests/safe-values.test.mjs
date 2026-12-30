// safe-values.js: the safe values of can_transmit and serial_transmit, one per signal.
import { test } from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const S = require("../safe-values.js");
const sig = (...names) => names.map((name) => ({ name }));

test("empty is none; one number per signal", () => {
  assert.equal(S.parseSafe("", sig("a", "b")), undefined);
  assert.equal(S.parseSafe("   ", sig("a")), undefined);
  assert.deepEqual(S.parseSafe("0 1.5", sig("a", "b")), [0, 1.5]);
  assert.deepEqual(S.parseSafe("0, -2; 3", sig("a", "b", "c")), [0, -2, 3]);
  assert.throws(() => S.parseSafe("0", sig("speed", "torque")), /one number per signal: 2 \(speed, torque\), not 1/);
  assert.throws(() => S.parseSafe("0 1 2", sig("a")), /not 3/);
  assert.throws(() => S.parseSafe("0 off", sig("a", "b")), /not a number: off/);
  assert.equal(S.safeText([0, 1.5]), "0 1.5");
  assert.equal(S.safeText(undefined), "");
});

test("values follow their signals when signals change", () => {
  // renamed order, one removed, one added: never a list of the wrong length
  assert.deepEqual(S.refitSafe([1, 2, 3], sig("a", "b", "c"), sig("c", "a")), { safe: [3, 1], added: [] });
  assert.deepEqual(S.refitSafe([1, 2], sig("a", "b"), sig("a", "b", "x")), { safe: [1, 2, 0], added: ["x"] });
  assert.deepEqual(S.refitSafe([1], sig("a"), sig("y")), { safe: [0], added: ["y"] });
  assert.deepEqual(S.refitSafe(undefined, sig("a"), sig("a", "b")), { safe: undefined, added: [] });
  assert.deepEqual(S.refitSafe([1], sig("a"), []), { safe: undefined, added: [] });
  for (const now of [sig("a"), sig("a", "b", "c", "d"), sig("q", "r")]) {
    assert.equal(S.refitSafe([5, 6], sig("a", "b"), now).safe.length, now.length);
  }
});
