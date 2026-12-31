// sim-fit.js: the Numera code of the Fit dialog, and start values from and back to init code.
import { test } from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const F = require("../sim-fit.js");
const TMP = ["d_", "p_", "i_", "f_"];

test("the fit code: data under the columns' names, outputs mapping signals to columns, bounds", () => {
  const code = F.fitCode({ model: '{"name":"m"}', data: "meas", time: "time", params: { J: [1e-3, 1e-6, Infinity], b: [0.1, -Infinity, Infinity] }, outputs: [{ column: "speed", signal: "w" }] }, TMP);
  assert.match(code, /^function stop = f_\(x, o, s\)\n/);
  assert.match(code, /\nd_ = struct\("t", meas\.time\(:\), "speed", meas\.speed\(:\)\);/);
  assert.match(code, /simfit\("\{""name"":""m""\}", d_, struct\("J", \[0\.001 0\.000001 Inf\], "b", \[0\.1 -Inf Inf\]\), struct\("outputs", struct\("w", "speed"\), "OutputFcn", @f_\)\)/);
  assert.match(code, /disp\(jsonencode\(struct\("p", p_, "info", i_, "data", d_\)\)\)$/);
});

test("a column that is no name, or is called t, is stored under its signal's name", () => {
  const code = F.fitCode({ model: "{}", data: "T", time: "time", params: { k: [1, 0, 2] }, outputs: [{ column: "speed rpm", signal: "w" }, { column: "t", signal: "temp" }] }, TMP);
  assert.match(code, /"w", T\.\("speed rpm"\)\(:\), "temp", T\.t\(:\)\);/);
  assert.match(code, /struct\("outputs", struct\("w", "w", "temp", "temp"\)/);
  assert.equal(F.fieldFor({ column: "speed", signal: "w" }), "speed");
});

test("progress lines of the output function", () => {
  const text = "numera-fit init 0 2.5 [0.001,0.001]\nnumera-fit iter 1 0.125 [0.0019,0.0004]\nother\nnumera-fit iter 2 1e-05 [0.002]\n";
  assert.deepEqual(F.fitProgress(text), [
    { state: "init", iteration: 0, resnorm: 2.5, x: [0.001, 0.001] },
    { state: "iter", iteration: 1, resnorm: 0.125, x: [0.0019, 0.0004] },
    { state: "iter", iteration: 2, resnorm: 1e-5, x: [0.002] },
  ]);
  assert.deepEqual(F.fitProgress(""), []);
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
