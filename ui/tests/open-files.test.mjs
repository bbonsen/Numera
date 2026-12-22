// open-files.js: Modelica models and FMUs opened from the system or the Files tab.
import { test } from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const O = require("../open-files.js");

test("which files it takes", () => {
  assert.equal(O.kindOf("/a/motor.mo"), "modelica");
  assert.equal(O.kindOf("C:\\a\\Plant.FMU"), "fmu");
  assert.equal(O.kindOf("/a/model.nsim"), null);
  assert.equal(O.kindOf("/a/memo"), null);
  assert.equal(O.kindOf(undefined), null);
});

test("the new block diagram never overwrites a file", () => {
  assert.equal(O.freeModelPath("/m/motor.mo", ["motor.mo"]), "/m/motor.nsim");
  assert.equal(O.freeModelPath("/m/motor.mo", ["motor.mo", "Motor.nsim", "motor-2.nsim"]), "/m/motor-3.nsim");
  assert.equal(O.freeModelPath("C:\\m\\plant.fmu", []), "C:\\m\\plant.nsim");
  assert.equal(O.freeModelPath("plant.v2.fmu", []), "plant.v2.nsim");
});

test("the import call quotes paths safely", () => {
  assert.equal(O.importCode("C:\\Users\\a\\x.mo", "C:\\Users\\a\\x.nsim"), "importmodelica('C:\\Users\\a\\x.mo', 'C:\\Users\\a\\x.nsim');");
  assert.equal(O.importCode("/it's/a.mo", "/b.nsim"), "importmodelica('/it''s/a.mo', '/b.nsim');");
});

test("an FMU gets a diagram with one FMU block that names it relative to the model", () => {
  const m = O.fmuModel("plant.fmu", "plant");
  assert.equal(m.name, "plant");
  assert.deepEqual(m.blocks, [{ id: "fmu", type: "fmu", file: "plant.fmu", pos: [200, 100] }]);
  assert.deepEqual(m.connections, []);
});
