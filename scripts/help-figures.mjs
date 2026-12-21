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

const src = readFileSync(join(root, "ui", "help.js"), "utf8");
const examples = [...src.matchAll(/<pre class="ex" data-fig="([\w-]+)">([\s\S]*?)<\/pre>/g)].map((m) => ({ name: m[1], code: unescape(m[2]) }));
const seen = new Set();
for (const e of examples) {
  if (seen.has(e.name)) throw new Error(`Two examples are called ${e.name}`);
  if (e.code.includes("${")) throw new Error(`${e.name}: the code has a \${…} in it, which this script cannot read`);
  seen.add(e.name);
}

const index = {};
let failed = 0;
for (const e of examples) {
  const dir = mkdtempSync(join(tmpdir(), "numera-help-"));
  try {
    writeFileSync(join(dir, "example.m"), e.code + "\n");
    execFileSync(bin, ["example.m"], { cwd: dir, stdio: ["ignore", "ignore", "pipe"], timeout: 120000, env: { ...process.env, NUMERA_HOME: dir } });
    const figs = readdirSync(dir)
      .map((f) => /^figure(\d+)\.svg$/.exec(f))
      .filter(Boolean)
      .sort((a, b) => a[1] - b[1]);
    if (!figs.length) throw new Error("it drew no figure");
    index[e.name] = figs.map((m, i) => {
      const file = i ? `${e.name}-${i + 1}.svg` : `${e.name}.svg`;
      copyFileSync(join(dir, m[0]), join(out, file));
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
  console.error(`${failed} example(s) failed; nothing else was changed.`);
  process.exit(1);
}

const keep = new Set(Object.values(index).flat());
for (const f of readdirSync(out)) if (f.endsWith(".svg") && !keep.has(f)) unlinkSync(join(out, f));
writeFileSync(
  join(out, "index.js"),
  "// Written by scripts/help-figures.mjs: the pictures of the help's examples.\n" +
    `window.NUMERA_HELP_FIGURES = ${JSON.stringify(index, null, 1)};\n`,
);
console.log(`${examples.length} examples, ${keep.size} pictures in ui/help.`);
