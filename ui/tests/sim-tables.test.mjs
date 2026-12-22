// sim-tables.js: the truth table checks agree with the simulator's (numera-sim truth_table.rs),
// and bus types are checked and measured.
import { test } from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const T = require("../sim-tables.js");
const acts = ["y = 1;", "y = 2;", "y = 3;"];
const d = (values, a) => ({ values, actions: [a] });

test("a complete table has no errors; a default column is no overlap", () => {
  const r = T.check(["a > 0", "a > 2"], acts, [d(["T", "F"], 1), d(["T", "T"], 2), d(["-", "-"], 3)]);
  assert.deepEqual(r, { errors: [], notes: [] });
  assert.deepEqual(T.check(T.newTable().conditions, T.newTable().actions, T.newTable().decisions), { errors: [], notes: [] });
});

test("missing cases are listed", () => {
  const r = T.check(["a > 0", "a > 2"], acts, [d(["T", "-"], 1)]);
  assert.equal(r.errors.length, 1);
  assert.match(r.errors[0], /misses 2 case\(s\) of its conditions: \[F F\], \[F T\]/);
});

test("a decision that earlier ones cover is never taken; a partial overlap is a note", () => {
  let r = T.check(["a > 0", "a > 2"], acts, [d(["T", "F"], 1), d(["F", "-"], 2), d(["-", "F"], 3), d(["T", "T"], 3)]);
  assert.match(r.errors[0], /decision 3 is never taken: decisions 1, 2 cover every case/);
  r = T.check(["a > 0", "a > 2"], acts, [d(["T", "-"], 1), d(["-", "T"], 2), d(["-", "-"], 3)]);
  assert.deepEqual(r.errors, []);
  assert.deepEqual(r.notes, ["decision 2 shares cases with decision 1 (the earlier one is taken)"]);
});

test("bad cells, counts and action numbers", () => {
  assert.match(T.check(["a"], acts, [d(["Y"], 1)]).errors[0], /`Y` is not T, F or -/);
  assert.match(T.check(["a"], acts, [d(["T", "F"], 1)]).errors[0], /decision 1 has 2 value/);
  assert.match(T.check(["a"], acts, [d(["-"], 4)]).errors[0], /action 4/);
  assert.equal(T.cell("true"), "T");
  assert.equal(T.cell(""), "-");
});

test("bus types: widths, errors and renames", () => {
  const types = { Motion: [{ name: "speed" }, { name: "pos", width: 2 }], Status: [{ name: "motion", bus: "Motion" }, { name: "mode", type: "int8" }] };
  assert.equal(T.busWidth(types, "Status"), 4);
  assert.deepEqual(T.busTypeErrors(types), []);
  assert.match(T.busTypeErrors({ A: [{ name: "x", bus: "B" }] })[0], /no bus type `B`/);
  assert.match(T.busTypeErrors({ A: [{ name: "x", bus: "A" }] })[0], /contains itself/);
  assert.match(T.busTypeErrors({ A: [{ name: "x" }, { name: "x" }] })[0], /two elements are named `x`/);
  assert.match(T.busTypeErrors({ A: [{ name: "x", type: "int64" }] })[0], /unknown data type int64/);
  const m = { blocks: [{ id: "b", type: "bus_creator", bus_type: "Motion" }, { id: "s", type: "subsystem", blocks: [{ id: "i", type: "inport", bus_type: "Motion" }] }] };
  T.renameUses(m, "Motion", "Move");
  assert.equal(m.blocks[0].bus_type, "Move");
  assert.equal(m.blocks[1].blocks[0].bus_type, "Move");
});

test("linearization sweeps: the argument for the kernel", () => {
  assert.equal(T.sweepArg(undefined), null);
  assert.equal(T.sweepArg({ kind: "none" }), null);
  assert.equal(T.sweepArg({ kind: "charts" }), "charts");
  assert.deepEqual(T.sweepArg({ kind: "params", params: [{ name: "Kp", values: " [1 2] " }, { name: "", values: "" }, { name: "tau", values: "linspace(0.1, 1, 3)" }] }), {
    params: { Kp: "[1 2]", tau: "linspace(0.1, 1, 3)" },
  });
  assert.match(T.sweepArg({ kind: "params", params: [{ name: "", values: "" }] }).error, /Add a parameter/);
  assert.match(T.sweepArg({ kind: "params", params: [{ name: "2k", values: "1" }] }).error, /not a variable name/);
  assert.match(T.sweepArg({ kind: "params", params: [{ name: "k", values: "1" }, { name: "k", values: "2" }] }).error, /twice/);
  assert.match(T.sweepArg({ kind: "params", params: [{ name: "k", values: "" }] }).error, /values of k/);
  assert.equal(T.stable([[-1, 0], [-2, 3]], 0), "stable");
  assert.equal(T.stable([[0, 0], [-10, 0]], 0), "marginal");
  assert.equal(T.stable([[0.5, 0.9]], 0.1), "unstable");
  assert.equal(T.stable(null, 0), null);
  assert.equal(T.polesText([[-1, 2]], String), "-1 + 2i");
});

test("state transition tables are checked as the simulator checks them", () => {
  const t = T.newStateTable();
  assert.deepEqual(T.stateTableCheck(t.states, t.transitions), { errors: [], notes: [] });
  const st = [{ name: "A" }, { name: "B" }, { name: "C" }];
  let r = T.stateTableCheck(st, [{ from: "A", to: "B" }, { from: "A", guard: "u > 0", to: "C" }]);
  assert.deepEqual(r.errors, ["transition 1 (from A to B) has no condition, so it is always taken and transition 2 after it never is; give it a condition or an event, or move it last"]);
  r = T.stateTableCheck(st, [{ from: "A", after: 2, to: "B" }, { from: "A", guard: "u > 0", to: "B" }]);
  assert.deepEqual(r, { errors: [], notes: ["state C is never reached: no transition leads to it from A"] });
  assert.match(T.stateTableCheck(st, [{ from: "A", to: "D" }]).errors[0], /there is no state D/);
  assert.match(T.stateTableCheck([{ name: "A" }, { name: "A" }], []).errors[0], /two states named A/);
  assert.match(T.stateTableCheck([], []).errors[0], /at least one state/);
  const b = { states: [{ name: "A" }, { name: "B" }], transitions: [{ from: "A", to: "B" }, { from: "B", to: "A" }] };
  T.renameState(b, "A", "Start");
  assert.deepEqual(b.transitions, [{ from: "Start", to: "B" }, { from: "B", to: "Start" }]);
  assert.equal(b.states[0].name, "Start");
});

test("state transition tables check their events", () => {
  const st = [{ name: "Run" }, { name: "Halt" }];
  const ev = [{ name: "stop" }, { name: "done", scope: "output" }];
  assert.deepEqual(T.stateTableCheck(st, [{ from: "Run", event: "stop", to: "Halt" }, { from: "Run", guard: "u > 1", to: "Halt" }, { from: "Halt", after: 1, to: "Run" }], ev), { errors: [], notes: [] });
  assert.match(T.stateTableCheck(st, [{ from: "Run", event: "go", to: "Halt" }], ev).errors[0], /there is no event go/);
  assert.match(T.stateTableCheck(st, [{ from: "Run", event: "done", to: "Halt" }], ev).errors[0], /done is an output event/);
  assert.match(T.stateTableCheck(st, [], [{ name: "a" }, { name: "a" }]).errors[0], /two events named a/);
});

test("the curves of a sweep's figure map to its models", () => {
  assert.deepEqual(T.sweepCurves(6, 3), [0, 1, 2, 0, 1, 2]);
  assert.equal(T.sweepCurves(5, 3), null);
  assert.equal(T.sweepCurves(0, 3), null);
});
