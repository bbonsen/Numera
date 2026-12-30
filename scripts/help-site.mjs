// Builds the web version of the help: every guide, tutorial part, topic and function as a plain
// HTML page of its own, readable without JavaScript, so search engines find them.
//
//   node scripts/help-site.mjs [out-dir]     (default: site; uses the newer of the release and debug builds)
//   NUMERA=/path/to/numera node scripts/help-site.mjs site
//
// The text, styles and pictures are the app's (ui/help.js, ui/help.css, ui/help/); the function
// reference comes from `numera functions`, so it lists the built-ins of that build. The colours
// come from ui/style.css. scripts/help-pages.mjs makes the pages; scripts/help-site.js, the only
// script on them, adds search, copy buttons and full-size pictures. The result is plain files:
// open out-dir/index.html, or serve the folder anywhere (the Pages workflow publishes it).
import { execFileSync } from "node:child_process";
import { cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { helpPages } from "./help-pages.mjs";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const ui = join(root, "ui");
const out = resolve(process.argv[2] || join(root, "site"));
// absolute: the program runs in other folders
const bin = process.env.NUMERA ? resolve(process.env.NUMERA) : ["release", "debug"].map((p) => join(root, "target", p, "numera")).filter(existsSync)
  .sort((a, b) => statSync(b).mtimeMs - statSync(a).mtimeMs)[0];
if (!bin) throw new Error("No numera program: build it (cargo build -p numera-cli) or set NUMERA");

// built-ins only: an empty home folder, so nothing of this computer's library gets in
const home = mkdtempSync(join(tmpdir(), "numera-help-site-"));
let functions, version;
try {
  const env = { ...process.env, NUMERA_HOME: home };
  functions = JSON.parse(execFileSync(bin, ["functions"], { cwd: home, env, maxBuffer: 64 << 20 }).toString());
  version = execFileSync(bin, ["--version"], { env }).toString().trim().replace(/^numera /, "");
} finally {
  rmSync(home, { recursive: true, force: true });
}

rmSync(out, { recursive: true, force: true });
mkdirSync(out, { recursive: true });
// the pictures only: the scripts of the help are made into pages
cpSync(join(ui, "help"), join(out, "help"), { recursive: true, filter: (f) => !/\.js$|[\\/](examples|tutorial)$/.test(f) });
cpSync(join(ui, "help.css"), join(out, "help.css"));
cpSync(join(root, "scripts", "help-site.js"), join(out, "site.js"));
cpSync(join(root, "crates", "numera-app", "icons", "32x32.png"), join(out, "favicon.png"));

// the theme colours of the app, light and dark
const style = readFileSync(join(ui, "style.css"), "utf8");
const vars = [/^:root \{[\s\S]*?^\}/m, /^:root\[data-theme="dark"\] \{[\s\S]*?^\}/m].map((re) => {
  const m = style.match(re);
  if (!m) throw new Error(`ui/style.css no longer has ${re}`);
  return m[0];
});
writeFileSync(
  join(out, "site.css"),
  `${vars.join("\n")}
:root[data-theme="dark"] { color-scheme: dark; }
* { box-sizing: border-box; }
html, body { height: 100%; margin: 0; }
body { background: var(--bg); color: var(--text); font: 15px/1.45 var(--sans); }
.icon { width: 18px; height: 18px; fill: none; stroke: currentColor; stroke-width: 1.8; stroke-linecap: round; stroke-linejoin: round; flex: none; display: block; }
button { font: inherit; color: inherit; background: var(--panel); border: 1px solid var(--line); border-radius: 6px; padding: 4px 10px; cursor: pointer; }
button:hover { border-color: var(--accent); color: var(--accent); }
`,
);

const files = helpPages({ ui, functions, version });
for (const [path, text] of files) {
  mkdirSync(dirname(join(out, path)), { recursive: true });
  writeFileSync(join(out, path), text);
}
// GitHub Pages: serve the files as they are
writeFileSync(join(out, ".nojekyll"), "");
console.log(`Numera ${version} help: ${functions.length} functions, ${[...files.keys()].filter((f) => f.endsWith(".html")).length} pages, written to ${out}`);
