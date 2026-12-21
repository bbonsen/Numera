// Tests of the AI assistant's tools and provider formats (ui/chat-tools.js, ui/chat.js).
// Run with `node --test ui/tests/` — Node's own test runner, no packages.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import vm from "node:vm";

const require = createRequire(import.meta.url);
const T = require("../chat-tools.js");

// chat.js in a sandbox with just enough of a page to load
function loadChat() {
  const window = { NumeraChatTools: T };
  const document = { addEventListener() {}, body: { classList: { contains: () => false } } };
  const ctx = vm.createContext({ window, document, console, setTimeout, call: async () => ({}) });
  vm.runInContext(readFileSync(new URL("../chat.js", import.meta.url), "utf8"), ctx);
  return window.NumeraChat._test;
}

test("scripts split into sections at %% lines", () => {
  const cells = T.splitScript("% top\nx = 1\n\n%% Plot\nplot(x)\n%%\ny = 2\n");
  assert.deepEqual(cells.map((c) => c.source), ["% top\nx = 1", "%% Plot\nplot(x)", "%%\ny = 2"]);
  assert.deepEqual(T.splitScript("%% only\na = 1").map((c) => c.source), ["%% only\na = 1"]);
  assert.equal(T.joinScript(cells), "% top\nx = 1\n\n%% Plot\nplot(x)\n\n%%\ny = 2");
});

test("cell changes use the numbers as read, before the change", () => {
  const cells = [
    { kind: "markdown", source: "# Title" },
    { kind: "code", source: "x = 1;\ny = x + 1" },
    { kind: "code", source: "plot(x)" },
  ];
  const plan = T.planCells(cells, {
    changes: [
      { op: "delete", cell: 1 },
      { op: "edit", cell: 2, old: "x + 1", new: "x + 2" },
      { op: "insert", after: 2, kind: "code", source: "disp(y)" },
      { op: "replace", cell: 3, source: "plot(y)" },
    ],
  });
  assert.equal(plan.error, null);
  assert.deepEqual(plan.cells.map((c) => [c.orig, c.source]), [[1, "x = 1;\ny = x + 2"], [null, "disp(y)"], [2, "plot(y)"]]);
  // the original cells are not touched
  assert.equal(cells[1].source, "x = 1;\ny = x + 1");
});

test("bad cell changes are reported, not applied", () => {
  const cells = [{ kind: "code", source: "a = 1\na = 1" }];
  assert.match(T.planCells(cells, { changes: [{ op: "edit", cell: 1, old: "a = 1", new: "b" }] }).error, /occurs 2 times/);
  assert.match(T.planCells(cells, { changes: [{ op: "edit", cell: 1, old: "zzz", new: "b" }] }).error, /not in this cell/);
  assert.match(T.planCells(cells, { changes: [{ op: "replace", cell: 4, source: "" }] }).error, /no cell 4/);
  assert.match(T.planCells(cells, { changes: [{ op: "delete", cell: 1 }, { op: "replace", cell: 1, source: "" }] }).error, /deleted by an earlier change/);
  assert.match(T.planCells(cells, { changes: [{ op: "frobnicate" }] }).error, /unknown operation/);
  assert.match(T.planCells(cells, {}).error, /give `changes`/);
  assert.match(T.planCells(cells, { text: "x" }, false).error, /scripts only/);
  assert.match(T.planCells(cells, { changes: [{ op: "insert", after: 1, kind: "markdown", source: "hi" }] }, true).error, /code only/);
});

test("a new script section gets its %% line; a whole new script is split", () => {
  const cells = [{ kind: "code", source: "x = 1" }];
  const plan = T.planCells(cells, { changes: [{ op: "insert", after: 1, source: "y = 2" }] }, true);
  assert.deepEqual(plan.cells.map((c) => c.source), ["x = 1", "%%\ny = 2"]);
  const whole = T.planCells(cells, { text: "a = 1\n%% B\nb = 2" }, true);
  assert.equal(whole.whole, true);
  assert.deepEqual(whole.cells.map((c) => c.source), ["a = 1", "%% B\nb = 2"]);
});

test("line diff and its trimmed preview", () => {
  const d = T.diffLines("a\nb\nc\nd", "a\nB\nc\nd\ne");
  assert.deepEqual(d.map((l) => l.t + l.s), [" a", "-b", "+B", " c", " d", "+e"]);
  const long = Array.from({ length: 20 }, (_, i) => `l${i}`);
  const changed = long.slice();
  changed[10] = "X";
  const t = T.trimDiff(T.diffLines(long.join("\n"), changed.join("\n")));
  assert.deepEqual(t[0], { t: "…", n: 8 });
  assert.deepEqual(t.filter((l) => l.t === "-" || l.t === "+").map((l) => l.s), ["l10", "X"]);
  assert.deepEqual(t[t.length - 1], { t: "…", n: 7 });
});

test("the preview lists only the cells that change", () => {
  const before = [{ kind: "code", source: "a = 1" }, { kind: "code", source: "b = 2" }, { kind: "markdown", source: "text" }];
  const plan = T.planCells(before, { changes: [{ op: "edit", cell: 2, old: "2", new: "3" }, { op: "delete", cell: 3 }, { op: "insert", after: 0, source: "z = 0" }] });
  const p = T.previewCells(before, plan);
  assert.deepEqual(p.map((b) => b.title), ["New code cell (cell 1 after the change)", "Cell 2 (code)", "Cell 3 (text) deleted"]);
});

test("a simulation is summarized for the model", () => {
  const s = T.summarizeSim({ t: [0, 0.5, 1], signals: { y: [0, 2, 1], u: [1, 1, 1] }, stats: { steps: 3 }, saved: ["yout"], figures: ["<svg/>"] });
  assert.deepEqual(s.signals.y, { first: 0, last: 1, min: 0, max: 2 });
  assert.equal(s.t_end, 1);
  assert.equal(s.points, 3);
  assert.deepEqual(s.saved_to_workspace, ["yout"]);
  assert.equal(s.plots, 1);
});

test("tool definitions in both providers' formats", () => {
  const a = T.toolsFor("anthropic");
  const o = T.toolsFor("openai");
  assert.equal(a.length, T.TOOLS.length);
  assert.ok(a.every((t) => t.name && t.input_schema?.type === "object"));
  assert.ok(o.every((t) => t.type === "function" && t.function.parameters?.type === "object"));
  for (const n of ["read_file", "edit_file", "edit_diagram", "run_code", "run_cells", "simulate"]) assert.ok(a.some((t) => t.name === n), n);
});

test("streamed tool calls are collected from both providers", () => {
  const C = loadChat();
  const note = () => {};
  // Anthropic: a tool_use block whose input arrives in pieces
  const calls = {};
  let text = "";
  for (const e of [
    { type: "content_block_delta", index: 0, delta: { type: "text_delta", text: "Let me look." } },
    { type: "content_block_start", index: 1, content_block: { type: "tool_use", id: "toolu_1", name: "read_file", input: {} } },
    { type: "content_block_delta", index: 1, delta: { type: "input_json_delta", partial_json: '{"fi' } },
    { type: "content_block_delta", index: 1, delta: { type: "input_json_delta", partial_json: 'le":"a.nm"}' } },
    { type: "message_delta", delta: { stop_reason: "tool_use" } },
  ]) text += C.eventText(JSON.stringify(e), note, calls);
  assert.equal(text, "Let me look.");
  assert.deepEqual(JSON.parse(JSON.stringify(C.finishCalls(calls))), [{ id: "toolu_1", name: "read_file", input: { file: "a.nm" } }]);
  // OpenAI: tool_calls deltas, arguments in pieces
  const oc = {};
  for (const e of [
    { choices: [{ delta: { tool_calls: [{ index: 0, id: "call_9", type: "function", function: { name: "run_code", arguments: '{"code":' } }] } }] },
    { choices: [{ delta: { tool_calls: [{ index: 0, function: { arguments: '"x = 1"}' } }] } }] },
    { choices: [{ delta: {}, finish_reason: "tool_calls" }] },
  ]) C.eventText(JSON.stringify(e), note, oc);
  assert.deepEqual(JSON.parse(JSON.stringify(C.finishCalls(oc))), [{ id: "call_9", name: "run_code", input: { code: "x = 1" } }]);
  // arguments that do not parse are reported, not guessed
  const bad = C.finishCalls({ o0: { id: "c", name: "run_code", json: "{oops" } });
  assert.ok(bad[0].bad);
});

test("the conversation with tool calls in each provider's format", () => {
  const C = loadChat();
  C.messages.push(
    { role: "user", content: "Fix my script" },
    { role: "assistant", content: "", calls: [{ id: "t1", name: "read_file", input: {} }] },
    { role: "tool", results: [{ id: "t1", content: "{}" }] },
    { role: "assistant", content: "Done." },
    { role: "user", content: "Thanks" },
  );
  // no settings: the OpenAI-compatible default
  const o = JSON.parse(C.buildRequest("", null, true).body);
  assert.deepEqual(o.messages.slice(1).map((m) => m.role), ["user", "assistant", "tool", "assistant", "user"]);
  assert.equal(o.messages[2].tool_calls[0].function.name, "read_file");
  assert.equal(o.messages[3].tool_call_id, "t1");
  assert.equal(o.tools.length, T.TOOLS.length);
  assert.match(o.messages[0].content, /read_file/);
  // without tools nothing about them is sent
  const plain = JSON.parse(C.buildRequest("", null, false).body);
  assert.equal(plain.tools, undefined);
});
