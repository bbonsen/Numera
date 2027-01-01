// help-loader.js: the help's scripts load, in their order, the first time the help is opened,
// and what the app gave the stand-in before reaches the help.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";

const src = readFileSync(new URL("../help-loader.js", import.meta.url), "utf8");

function page(srcs) {
  const appended = [];
  const keys = [];
  const doc = {
    head: { appendChild: (s) => appended.push(s) },
    querySelectorAll: (sel) => (sel === 'script[type="numera/help"]' ? srcs.map((s) => ({ getAttribute: () => s })) : []),
    createElement: () => {
      const on = {};
      return { on, addEventListener: (k, f) => (on[k] = f) };
    },
  };
  const win = { document: doc, addEventListener: (k, f) => keys.push(f), toasts: [] };
  win.toast = (m) => win.toasts.push(m);
  vm.runInNewContext(src, { window: win, globalThis: win });
  return { win, appended, keys };
}

test("the help's scripts load once, in order, and get what was given before", async () => {
  const { win, appended } = page(["help/index.js", "help/examples/a.js", "help.js"]);
  const stub = win.NumeraHelp;
  assert.equal(stub.isOpen(), false);
  stub.setFunctions([{ name: "sin" }]);
  const run = () => {};
  stub.onRun(run);
  const opened = stub.open("fn:sin");
  stub.open("again"); // a second press while loading loads nothing more
  assert.deepEqual(appended.map((s) => [s.src, s.async]), [["help/index.js", false], ["help/examples/a.js", false], ["help.js", false]]);
  // help.js runs and replaces the stand-in
  const calls = [];
  win.NumeraHelp = { open: (t) => calls.push(["open", t]), setFunctions: (l) => calls.push(["functions", l.length]), onRun: (f) => calls.push(["onRun", f === run]) };
  appended.at(-1).on.load();
  await opened;
  assert.deepEqual(calls.slice(0, 3), [["functions", 1], ["onRun", true], ["open", "fn:sin"]]);
});

test("a help that cannot be loaded says so, and the next open tries again", async () => {
  const { win, appended } = page(["help.js"]);
  const first = win.NumeraHelp.open();
  appended[0].on.error();
  await first;
  assert.match(win.toasts[0], /could not be loaded/);
  win.NumeraHelp.open();
  assert.equal(appended.length, 2);
});

test("F1 opens the help through the stand-in only until help.js has its own key", () => {
  const { win, appended, keys } = page(["help.js"]);
  let prevented = 0;
  keys[0]({ key: "F1", preventDefault: () => prevented++ });
  assert.equal(appended.length, 1);
  win.NumeraHelp = { open() {} };
  keys[0]({ key: "F1", preventDefault: () => prevented++ });
  assert.equal(prevented, 1);
});
