// Draws the pictures of the help's examples (ui/help/*.svg) by running each example.
//
//   node scripts/help-figures.mjs            (uses the newer of target/release/numera and target/debug/numera)
//   NUMERA=/path/to/numera node scripts/help-figures.mjs
//
// An example in ui/help.js gets a picture when its block is written <pre class="ex" data-fig="name">.
// Each such example runs on its own in a fresh folder with the command-line program, which saves
// every figure it draws as SVG. They become ui/help/name.svg (name-2.svg, … for more figures), and
// ui/help/index.js lists them, so the help shows only pictures that exist. Run this again after
// changing an example or the way plots are drawn; files of examples that are gone are removed.
import { execFileSync } from "node:child_process";
import { existsSync, mkdtempSync, readdirSync, readFileSync, rmSync, statSync, unlinkSync, writeFileSync, copyFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const out = join(root, "ui", "help");
// the newest build, so a stale release build is not used by mistake
// absolute: the program runs in other folders
const bin = process.env.NUMERA ? resolve(process.env.NUMERA) : ["release", "debug"].map((p) => join(root, "target", p, "numera")).filter(existsSync)
  .sort((a, b) => statSync(b).mtimeMs - statSync(a).mtimeMs)[0];
if (!bin) throw new Error("No numera program: build it (cargo build -p numera-cli) or set NUMERA");

// The code as the help shows it: help.js holds it in template literals, as HTML.
const unescape = (s) =>
  s.replace(/\\([\\`$])/g, "$1").replace(/&lt;/g, "<").replace(/&gt;/g, ">").replace(/&quot;/g, '"').replace(/&#39;/g, "'").replace(/&amp;/g, "&");

// help.js, plus the function examples and tutorial parts in ui/help/examples and ui/help/tutorial
const sources = [join(root, "ui", "help.js")].concat(
  ["examples", "tutorial"].flatMap((d) => readdirSync(join(out, d)).filter((f) => f.endsWith(".js")).sort().map((f) => join(out, d, f))),
);
const src = sources.map((f) => readFileSync(f, "utf8")).join("\n");
// data-fig="name": draws, and its pictures are kept; data-fn="name": a function example that only has to run
const examples = [...src.matchAll(/<pre class="ex" data-(fig|fn)="([\w.-]+)">([\s\S]*?)<\/pre>/g)].map((m) => ({
  draws: m[1] === "fig",
  name: m[1] === "fig" ? m[2] : `fn ${m[2]}`,
  code: unescape(m[3]),
}));
const seen = new Map();
for (const e of examples) {
  // several examples of one function are fine when none of them draws
  if (!e.draws) { const n = (seen.get(e.name) || 0) + 1; seen.set(e.name, n); if (n > 1) e.name += ` (${n})`; continue; }
  if (seen.has(e.name)) throw new Error(`Two examples are called ${e.name}`);
  seen.set(e.name, 1);
}
for (const e of examples)
  if (e.code.includes("${")) throw new Error(`${e.name}: the code has a \${…} in it, which this script cannot read`);

const index = {};
let failed = 0;
// the pictures wait here until every example has run, so a failure changes nothing
const staged = mkdtempSync(join(tmpdir(), "numera-help-figs-"));
for (const e of examples) {
  const dir = mkdtempSync(join(tmpdir(), "numera-help-"));
  try {
    writeFileSync(join(dir, "example.m"), e.code + "\n");
    execFileSync(bin, ["example.m"], { cwd: dir, stdio: ["ignore", "ignore", "pipe"], timeout: 120000, env: { ...process.env, NUMERA_HOME: dir } });
    const figs = readdirSync(dir)
      .map((f) => /^figure(\d+)\.svg$/.exec(f))
      .filter(Boolean)
      .sort((a, b) => a[1] - b[1]);
    if (!e.draws) { console.log(`${e.name}: ran`); continue; }
    if (!figs.length) throw new Error("it drew no figure");
    index[e.name] = figs.map((m, i) => {
      const file = i ? `${e.name}-${i + 1}.svg` : `${e.name}.svg`;
      copyFileSync(join(dir, m[0]), join(staged, file));
      return file;
    });
    console.log(`${e.name}: ${index[e.name].join(", ")}`);
  } catch (err) {
    failed++;
    console.error(`${e.name}: ${String(err.stderr || err.message).trim()}`);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}
if (failed) {
  rmSync(staged, { recursive: true, force: true });
  console.error(`${failed} example(s) failed; nothing else was changed.`);
  process.exit(1);
}

const keep = new Set(Object.values(index).flat());
for (const f of keep) copyFileSync(join(staged, f), join(out, f));
rmSync(staged, { recursive: true, force: true });
for (const f of readdirSync(out)) if (f.endsWith(".svg") && !keep.has(f)) unlinkSync(join(out, f));
writeFileSync(
  join(out, "index.js"),
  "// Written by scripts/help-figures.mjs: the pictures of the help's examples.\n" +
    `window.NUMERA_HELP_FIGURES = ${JSON.stringify(index, null, 1)};\n`,
);
console.log(`${examples.length} examples, ${keep.size} pictures in ui/help.`);
