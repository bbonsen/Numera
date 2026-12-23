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
      const at = html.indexOf(`<script src="help/${d}/${f}" defer></script>`);
      assert.ok(at >= 0, `index.html does not load help/${d}/${f}`);
      assert.ok(at < helpAt, `help/${d}/${f} must load before help.js`);
    }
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
