// The help's function examples (ui/help/examples/*.js) and tutorial parts (ui/help/tutorial/*.js):
// each file loads on its own, adds what it should, and is loaded by the app's page.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import vm from "node:vm";

const ui = join(dirname(fileURLToPath(import.meta.url)), "..");
const files = (d) => readdirSync(join(ui, "help", d)).filter((f) => f.endsWith(".js")).sort();
const load = (d, f) => {
  const window = {};
  vm.runInNewContext(readFileSync(join(ui, "help", d, f), "utf8"), { window }, { filename: f });
  return window;
};

test("every example and tutorial file is loaded by index.html, before help.js", () => {
  const html = readFileSync(join(ui, "index.html"), "utf8");
  const helpAt = html.indexOf('<script src="help.js"');
  for (const d of ["examples", "tutorial"])
    for (const f of files(d)) {
      // loaded with the help, when it is first opened (help-loader.js)
      const at = html.indexOf(`<script src="help/${d}/${f}" type="numera/help"></script>`);
      assert.ok(at >= 0, `index.html does not load help/${d}/${f}: add <script src="help/${d}/${f}" type="numera/help"></script> before help.js`);
      assert.ok(at < helpAt, `help/${d}/${f} must load before help.js`);
    }
});

test("the help loads when first opened: help.js last, the loader before the app", () => {
  const html = readFileSync(join(ui, "index.html"), "utf8");
  const tags = [...html.matchAll(/<script src="([^"]+)"([^>]*)>/g)].map((m) => ({ src: m[1], lazy: /type="numera\/help"/.test(m[2]) }));
  const lazy = tags.filter((t) => t.lazy).map((t) => t.src);
  assert.equal(lazy.at(-1), "help.js");
  assert.ok(lazy.includes("help/index.js"), "the figure list loads with the help");
  assert.ok(tags.every((t) => t.lazy === (t.src === "help.js" || t.src.startsWith("help/"))), "every help script, and only those, waits for the help");
  const at = (src) => tags.findIndex((t) => t.src === src);
  assert.ok(at("help-loader.js") > at("help.js") && at("help-loader.js") < at("app.js"), "help-loader.js stands in for the help before app.js runs");
});

test("function examples are well formed", () => {
  const figs = new Set();
  for (const f of files("examples")) {
    const w = load("examples", f);
    assert.ok(Array.isArray(w.NUMERA_FN_EXAMPLES), `${f} adds nothing to NUMERA_FN_EXAMPLES`);
    const html = w.NUMERA_FN_EXAMPLES.join("\n");
    const opened = (html.match(/<pre\b/g) || []).length;
    const closed = (html.match(/<\/pre>/g) || []).length;
    assert.equal(opened, closed, `${f}: every <pre> needs its </pre>`);
    for (const m of html.matchAll(/<pre class="ex"([^>]*)>/g)) {
      assert.match(m[1], /^ data-(fig="fn-[\w-]+"|fn="[\w.]+")$/, `${f}: an example needs data-fn="name" or data-fig="fn-name", not${m[1] || " nothing"}`);
      const fig = /data-fig="([\w-]+)"/.exec(m[1]);
      if (fig) {
        assert.ok(!figs.has(fig[1]), `${f}: two examples draw ${fig[1]}`);
        figs.add(fig[1]);
      }
    }
  }
});

test("tutorial parts have their own id and order", () => {
  const ids = new Set();
  const orders = new Set();
  for (const f of files("tutorial")) {
    const parts = load("tutorial", f).NUMERA_TUTORIAL;
    assert.ok(Array.isArray(parts) && parts.length, `${f} adds no tutorial part`);
    for (const p of parts) {
      assert.equal(typeof p.title, "string", `${f}: a part needs a title`);
      assert.equal(typeof p.html, "string", `${f}: a part needs html`);
      assert.match(p.id, /^[\w-]+$/, `${f}: bad id`);
      assert.ok(!ids.has(p.id) && !orders.has(p.order), `${f}: id ${p.id} or order ${p.order} is used twice`);
      ids.add(p.id);
      orders.add(p.order);
    }
  }
});

// help.js `parse`: the console's help text, wrapped by hand, as a page shows it
const parseSrc = readFileSync(join(ui, "help.js"), "utf8");
const parse = new Function(`return (${parseSrc.slice(parseSrc.indexOf("  function parse(f) {"), parseSrc.indexOf("  // Link other functions")).trim().replace(/^function parse/, "function")})`)();

test("help text: wrapped lines join up, lines that end on purpose and code stay", () => {
  // a sentence wrapped over three lines: the description is all of it
  let p = parse({ name: "stepinfo", help: "S = stepinfo(sys) — characteristics: RiseTime, TransientTime,\n  SettlingTime and the Overshoot and\n  Undershoot. A MIMO system gives\n  a struct array." });
  assert.equal(p.sig, "S = stepinfo(sys)");
  assert.equal(p.desc, "characteristics: RiseTime, TransientTime, SettlingTime and the Overshoot and Undershoot.");
  assert.equal(p.more, "A MIMO system gives a struct array.");
  // a short line without punctuation and a new sentence: the break stays
  p = parse({ name: "help", help: "help name — show help; help — list all functions\n  For your own files, the comment." });
  assert.equal(p.desc, "show help; help — list all functions");
  assert.equal(p.more, "For your own files, the comment.");
  // another form of the call starts a line of its own
  p = parse({ name: "head", help: "head(T, n) — the first n rows of a table\n  head(L, n) on a lazy table adds a step" });
  assert.equal(p.more, "head(L, n) on a lazy table adds a step");
  // lines further in are code, kept as they are
  p = parse({ name: "f", help: "f(x) — one thing. Example:\n    y = f(1);\n    z = f(2)" });
  assert.equal(p.desc, "one thing.");
  assert.equal(p.more, "Example:\n  y = f(1);\n  z = f(2)");
  // e.g. does not end the first sentence
  assert.equal(parse({ name: "g", help: "g(x) — a value, e.g. 3. More here." }).desc, "a value, e.g. 3.");
});
