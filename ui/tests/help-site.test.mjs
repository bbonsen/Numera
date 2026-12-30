// The web help (scripts/help-pages.mjs): every page is plain HTML with its own address and title.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { dirname, join, posix } from "node:path";
import { fileURLToPath } from "node:url";
import { BASE, helpPages } from "../../scripts/help-pages.mjs";

const ui = join(dirname(fileURLToPath(import.meta.url)), "..");
const sources = ["help.js", ...["examples", "tutorial"].flatMap((d) => readdirSync(join(ui, "help", d)).filter((f) => f.endsWith(".js")).map((f) => `help/${d}/${f}`))];
// the functions the guides link to stand in for the program's list
const names = new Set(["plot", "yyaxis", "inf", "Inf"]);
for (const f of sources) for (const m of readFileSync(join(ui, f), "utf8").matchAll(/data-goto="fn:([\w.]+)"/g)) names.add(m[1]);
const functions = [...names].map((name) => ({ name, help: `${name}(x) — what ${name} does <here> & there. See plot(x) too.` }));
const files = helpPages({ ui, functions, version: "1.2.3" });
const pages = [...files].filter(([f]) => f.endsWith(".html"));

test("a page of its own for every guide, tutorial part and function", () => {
  for (const f of ["index.html", "functions.html", "guide/plots.html", "guide/tutorial.html", "topic/plotting.html", "fn/plot.html"]) assert.ok(files.has(f), `no ${f}`);
  assert.equal(pages.filter(([f]) => f.startsWith("tutorial/")).length, readdirSync(join(ui, "help", "tutorial")).filter((f) => f.endsWith(".js")).length);
  assert.equal(pages.filter(([f]) => f.startsWith("fn/")).length, functions.length);
  // no two files that Windows and macOS take for one
  assert.equal(new Set(pages.map(([f]) => f.toLowerCase())).size, pages.length);
});

test("the text is in the page, with a title, description and address of its own", () => {
  const plot = files.get("fn/plot.html");
  assert.match(plot, /<h1><code>plot<\/code><\/h1>/);
  assert.match(plot, /what plot does &lt;here&gt; &amp; there\./);
  assert.match(plot, /<title>plot - Numera function reference<\/title>/);
  assert.match(plot, new RegExp(`<link rel="canonical" href="${BASE}fn/plot.html">`));
  assert.equal(new Set(pages.map(([, h]) => /<title>(.*?)<\/title>/.exec(h)[1])).size, pages.length, "titles must differ");
  for (const [f, h] of pages) {
    assert.equal((h.match(/<h1>/g) || []).length, 1, `${f} needs one h1`);
    assert.match(h, /<meta name="description" content="[^"]{10,}">/, f);
    assert.ok(!/data-goto|href="#"|undefined|data-run|data-insert/.test(h.replace(/<pre[\s\S]*?<\/pre>/g, "")), `${f} has a part that needs the app`);
  }
});

test("every link and picture leads to a file, and the sitemap lists every page", () => {
  for (const [f, h] of pages)
    for (const m of h.matchAll(/\b(?:href|src)="([^"]+)"/g)) {
      if (/^https?:/.test(m[1]) || /(^|\/)(favicon\.png|site\.css|help\.css|site\.js)$/.test(m[1])) continue;
      const to = posix.join(posix.dirname(f), m[1]);
      if (to.startsWith("help/")) assert.doesNotThrow(() => readFileSync(join(ui, to)), `${f}: no picture ${to}`);
      else assert.ok(files.has(to), `${f} links to ${m[1]}`);
    }
  assert.equal(files.get("sitemap.xml").match(/<loc>/g).length, pages.length);
});
