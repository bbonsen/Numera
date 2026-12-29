// The help's pages made without a document, as scripts/help-site.mjs writes them to files.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import vm from "node:vm";

const ui = join(dirname(fileURLToPath(import.meta.url)), "..");
const window = { NUMERA_MOD: "Ctrl/⌘", addEventListener() {} };
const context = vm.createContext({ window, navigator: { platform: "" } });
const parts = ["examples", "tutorial"].flatMap((d) => readdirSync(join(ui, "help", d)).filter((f) => f.endsWith(".js")).map((f) => `help/${d}/${f}`));
for (const f of ["help/index.js", ...parts, "help.js"]) vm.runInContext(readFileSync(join(ui, f), "utf8"), context, { filename: f });

const functions = [
  { name: "inf", help: "inf — positive infinity" },
  { name: "Inf", help: "Inf — positive infinity" },
  { name: "bode", help: "bode(sys) — Bode diagram of a & b <c>. See nyquist(sys)." },
  { name: "nyquist", help: "nyquist(sys) — Nyquist diagram" },
];
const pages = window.NumeraHelp.pages(functions);
const page = (target) => pages.find((p) => p.target === target);

test("every page has a title, text and a file of its own", () => {
  const seen = new Set();
  for (const p of pages) {
    assert.ok(p.title, `${p.target} has no title`);
    assert.match(p.html, /<h2>/, `${p.target} has no heading`);
    assert.match(p.path, /^[\w./-]+\.html$/, `${p.target}: bad address ${p.path}`);
    // also different on a file system that ignores case
    assert.ok(!seen.has(p.path.toLowerCase()), `two pages are ${p.path}`);
    seen.add(p.path.toLowerCase());
  }
  assert.equal(page("fn:bode").path, "fn/bode.html");
  assert.equal(page("fn:Inf").path, "fn/Inf.html");
  assert.equal(page("fn:inf").path, "fn/inf-2.html");
});

test("function pages have their help, escaped, their example and links", () => {
  const { html, summary } = page("fn:bode");
  assert.equal(summary, "Bode diagram of a &amp; b &lt;c&gt;.");
  assert.match(html, /data-goto="fn:nyquist"/);
  assert.match(html, /src="help\/fn-bode\.svg"/);
});

test("links between guides, tutorial parts and topics lead to a page", () => {
  const known = new Set(pages.map((p) => p.target));
  for (const p of pages)
    for (const [, goto] of p.html.matchAll(/data-goto="((?:guide|tut):[^"]*)"/g)) assert.ok(known.has(goto), `${p.target}: no page ${goto}`);
});
