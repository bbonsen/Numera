// sim-fit.js: the Numera code of the Fit dialog, and start values from and back to init code.
import { test } from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const F = require("../sim-fit.js");
const TMP = ["d_", "p_", "i_"];

test("the fit code: columns renamed to signals, bounds, outputs", () => {
  const code = F.fitCode({ model: '{"name":"m"}', data: "meas", time: "time", params: { J: [1e-3, 1e-6, Infinity], b: [0.1, -Infinity, Infinity] }, outputs: [{ column: "speed", signal: "w" }] }, TMP);
  assert.match(code, /^d_ = struct\("t", meas\.time\(:\), "w", meas\.speed\(:\)\);/);
  assert.match(code, /simfit\("\{""name"":""m""\}", d_, struct\("J", \[0\.001 0\.000001 Inf\], "b", \[0\.1 -Inf Inf\]\), struct\("outputs", \["w"\]\)\)/);
  assert.match(code, /disp\(jsonencode\(struct\("p", p_, "info", i_, "data", d_\)\)\)$/);
});

test("a column name that is no identifier is read with a dynamic field", () => {
  const code = F.fitCode({ model: "{}", data: "T", time: "t", params: { k: [1, 0, 2] }, outputs: [{ column: "speed rpm", signal: "w" }] }, TMP);
  assert.match(code, /"w", T\.\("speed rpm"\)\(:\)/);
});

test("start values from init code, and written back", () => {
  const init = "J = 1e-3; b = 1e-3; J2 = 0;\nK = [1 2]; name = \"x\"; tau = .5 % s";
  assert.deepEqual(F.initValues(init), { J: 1e-3, b: 1e-3, J2: 0, tau: 0.5 });
  assert.equal(F.setInitValue(init, "b", "0.000402"), "J = 1e-3; b = 0.000402; J2 = 0;\nK = [1 2]; name = \"x\"; tau = .5 % s");
  assert.equal(F.setInitValue(init, "J", "0.002"), "J = 0.002; b = 1e-3; J2 = 0;\nK = [1 2]; name = \"x\"; tau = .5 % s");
  assert.equal(F.setInitValue(init, "tau", "0.7"), "J = 1e-3; b = 1e-3; J2 = 0;\nK = [1 2]; name = \"x\"; tau = 0.7 % s");
  assert.equal(F.setInitValue(init, "K", "3"), null); // not a plain number
  assert.equal(F.setInitValue(init, "missing", "1"), null);
  assert.equal(F.setInitValue("J2 = 5;", "J", "1"), null); // whole names only
});
