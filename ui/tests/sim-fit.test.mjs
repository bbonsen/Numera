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
  assert.match(code, /\nd_ = struct\("t", meas\.time\(:\), 'speed', meas\.speed\(:\)\);/);
  assert.match(code, /simfit\('\{"name":"m"\}', d_, struct\('J', \[0\.001 0\.000001 Inf\], 'b', \[0\.1 -Inf Inf\]\), struct\("outputs", struct\('w', 'speed'\), "OutputFcn", @f_\)\)/);
  assert.match(code, /disp\(jsonencode\(struct\("p", p_, "info", i_, "data", \{d_\}\)\)\)$/);
});

test("a column that is no name, or is called t, is stored under its signal's name", () => {
  const code = F.fitCode({ model: "{}", data: "T", time: "time", params: { k: [1, 0, 2] }, outputs: [{ column: "speed rpm", signal: "w" }, { column: "t", signal: "temp" }] }, TMP);
  assert.match(code, /'w', T\.\('speed rpm'\)\(:\), 'temp', T\.t\(:\)\);/);
  assert.match(code, /struct\("outputs", struct\('w', 'w', 'temp', 'temp'\)/);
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

test("several experiments: a cell array, one field per signal, workspace values per run, each and weights", () => {
  const req = {
    model: "{}",
    experiments: [
      { data: "m1", time: "time", outputs: [{ column: "speed", signal: "w" }], vars: [["Vin", "Vin1"]] },
      { data: "nrecread('C:\\runs\\a b.nrec')", time: "t", outputs: [{ column: "w_meas", signal: "w" }], vars: [["Vin", "[0 6; 1.2 6]"], ["w0", "100"]] },
    ],
    params: { J: [1e-3, 0, 1], w0: { start: 0, lower: -1000, upper: 1000, each: true } },
    weights: { w: 2, other: 5 },
  };
  const code = F.fitCode(req, TMP);
  assert.match(code, /\nd_x2 = nrecread\('C:\\runs\\a b\.nrec'\); d_ = \{struct\("t", m1\.time\(:\), 'speed', m1\.speed\(:\), "vars", struct\('Vin', \(Vin1\)\)\), struct\("t", d_x2\.t\(:\), 'speed', d_x2\.w_meas\(:\), "vars", struct\('Vin', \(\[0 6; 1\.2 6\]\), 'w0', \(100\)\)\)\};/);
  assert.match(code, /struct\('J', \[0\.001 0 1\], 'w0', struct\("start", 0, "lower", -1000, "upper", 1000, "each", true\)\)/);
  assert.match(code, /struct\("outputs", struct\('w', 'speed'\), "weights", struct\('w', 2\), "OutputFcn", @f_\)/);
  // text is single-quoted and taken as written: a model's \" and a Windows path stay intact
  assert.equal(F.nmStr('{"note":"say \\"hi\\" it\'s"}'), `'{"note":"say \\"hi\\" it''s"}'`);
  assert.equal(F.nmStr("C:\\runs\\new.nrec"), "'C:\\runs\\new.nrec'");
  assert.deepEqual(F.fitTemps(req, TMP), ["d_", "p_", "i_", "d_x2"]);
  // the one-experiment form and a weight of 1 add nothing
  const one = F.fitCode({ model: "{}", data: "m", time: "t", outputs: [{ column: "y", signal: "y" }], params: { k: [1, 0, 2] }, weights: { y: 1 } }, TMP);
  assert.doesNotMatch(one, /weights|\{struct/);
});

test("workspace values for a run", () => {
  assert.deepEqual(F.splitVars("Vin = Vin2; w0 = 0"), [["Vin", "Vin2"], ["w0", "0"]]);
  assert.deepEqual(F.splitVars("Vin = [0 0; 1 12]\nx = \"a;b\""), [["Vin", "[0 0; 1 12]"], ["x", '"a;b"']]);
  assert.deepEqual(F.splitVars("  "), []);
  assert.throws(() => F.splitVars("Vin2"), /not an assignment/);
  assert.throws(() => F.splitVars("a == 1"), /not an assignment/);
});

test("fitted rows and percentages, with a parameter per experiment", () => {
  const r = { p: { J: 0.002, w0: [0.5, 99] }, std: { J: 1e-5, w0: [0.1, 0.2] }, ci95: { J: [0.00198, 0.00202], w0: [[0.3, 0.7], [98.6, 99.4]] },
    determined: { J: true, w0: [true, false] }, names: ["J", "w0(1)", "w0(2)"], fit: { w: [97.5, 95] } };
  assert.deepEqual(F.fitRows(r), [
    { label: "J", name: "J", k: null, value: 0.002, std: 1e-5, ci: [0.00198, 0.00202], determined: true },
    { label: "w0(1)", name: "w0", k: 1, value: 0.5, std: 0.1, ci: [0.3, 0.7], determined: true },
    { label: "w0(2)", name: "w0", k: 2, value: 99, std: 0.2, ci: [98.6, 99.4], determined: false },
  ]);
  assert.deepEqual(F.fitPercents(r), [{ signal: "w", values: [97.5, 95] }]);
  assert.deepEqual(F.fitPercents({ fit: { w: 97.8 } }), [{ signal: "w", values: [97.8] }]);
  // an undetermined interval comes as nulls
  assert.equal(F.fitRows({ p: { J: 1 }, ci95: { J: [null, null] }, names: ["J"] })[0].ci, null);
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

test("fitRows: one parameter, whose name jsonencode gives as a string", () => {
  const rows = F.fitRows({ names: "C", p: { C: 2e-4 }, std: { C: 1e-6 }, ci95: { C: [1.98e-4, 2.02e-4] } });
  assert.equal(rows.length, 1);
  assert.equal(rows[0].label, "C");
  assert.equal(rows[0].value, 2e-4);
  assert.deepEqual(rows[0].ci, [1.98e-4, 2.02e-4]);
});

test("fitCode: recorded controls go into the data, once", () => {
  const code = F.fitCode({ model: "{}", experiments: [{ data: "rec", time: "t", outputs: [{ column: "reading", signal: "T[1]" }], controls: ["setpoint", "enable", "reading"] }], params: { C: [2e-4, 1e-6, 1] } }, ["d_", "p_", "i_", "out_"]);
  assert.match(code, /struct\("t", rec\.t\(:\), 'reading', rec\.reading\(:\), 'setpoint', rec\.setpoint\(:\), 'enable', rec\.enable\(:\)\)/);
});
