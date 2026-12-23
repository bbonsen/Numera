// Builds the web version of the help: the app's help window as a page of its own.
//
//   node scripts/help-site.mjs [out-dir]     (default: site; uses the newer of the release and debug builds)
//   NUMERA=/path/to/numera node scripts/help-site.mjs site
//
// The guides, styles and pictures are the app's (ui/help.js, ui/help.css, ui/help/); the function
// reference comes from `numera functions`, so it lists the built-ins of that build. The colours
// come from ui/style.css and the icons from ui/index.html. The result is plain files: open
// out-dir/index.html, or serve the folder anywhere (the Pages workflow publishes it).
import { execFileSync } from "node:child_process";
import { cpSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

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
cpSync(join(ui, "help"), join(out, "help"), { recursive: true });
cpSync(join(ui, "help.js"), join(out, "help.js"));
cpSync(join(ui, "help.css"), join(out, "help.css"));
// the function examples and tutorial parts (ui/help/examples, ui/help/tutorial), loaded before help.js
const helpParts = ["examples", "tutorial"]
  .flatMap((d) => readdirSync(join(ui, "help", d)).filter((f) => f.endsWith(".js")).sort().map((f) => `  <script src="help/${d}/${f}" defer></script>`))
  .join("\n");
cpSync(join(root, "crates", "numera-app", "icons", "32x32.png"), join(out, "favicon.png"));
writeFileSync(join(out, "functions.js"), `window.NUMERA_FUNCTIONS = ${JSON.stringify(functions)};\n`);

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

// the icons the help uses, from the app's sprite
const index = readFileSync(join(ui, "index.html"), "utf8");
const icons = ["i-help", "i-close", "i-play"].map((id) => {
  const m = index.match(new RegExp(`<symbol id="${id}"[\\s\\S]*?</symbol>`));
  if (!m) throw new Error(`ui/index.html no longer has the icon ${id}`);
  return m[0];
});

const links = [
  ["Website", "https://www.bonsenlabs.nl/numera"],
  ["Download", "https://github.com/bbonsen/Numera/releases/latest"],
  ["GitHub", "https://github.com/bbonsen/Numera"],
  ["Discord", "https://discord.gg/GsVyBTpZK"],
];
writeFileSync(
  join(out, "index.html"),
  `<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>Numera help</title>
  <meta name="description" content="Guides and the function reference of Numera ${version}, an open-source math environment: language, notebooks, plots, symbolic math, control and a block-diagram simulator.">
  <link rel="icon" href="favicon.png">
  <script>
    // follow the system's light or dark theme, as the app does by default
    const dark = matchMedia("(prefers-color-scheme: dark)");
    const theme = () => (document.documentElement.dataset.theme = dark.matches ? "dark" : "light");
    theme(); dark.addEventListener("change", theme);
  </script>
  <link rel="stylesheet" href="site.css">
  <link rel="stylesheet" href="help.css">
  <script src="functions.js" defer></script>
  <script src="help/index.js" defer></script>
${helpParts}
  <script src="help.js" defer></script>
  <script>
    addEventListener("DOMContentLoaded", () =>
      NumeraHelp.site({ functions: NUMERA_FUNCTIONS, title: "Numera ${version} help", links: ${JSON.stringify(links)} }));
  </script>
</head>
<body>
  <svg width="0" height="0" style="position:absolute" aria-hidden="true">
    ${icons.join("\n    ")}
  </svg>
  <noscript><p style="padding:20px">The Numera help needs JavaScript.</p></noscript>
</body>
</html>
`,
);
// GitHub Pages: serve the files as they are
writeFileSync(join(out, ".nojekyll"), "");
console.log(`Numera ${version} help: ${functions.length} functions, written to ${out}`);
