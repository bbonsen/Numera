// Builds the web version of the help: the app's help window as a page of its own.
//
//   node scripts/help-site.mjs [out-dir]     (default: site; uses the newer of the release and debug builds)
//   NUMERA=/path/to/numera node scripts/help-site.mjs site
//
// The guides, styles and pictures are the app's (ui/help.js, ui/help.css, ui/help/); the function
// reference comes from `numera functions`, so it lists the built-ins of that build. The colours
// come from ui/style.css and the icons from ui/index.html. The result is plain files: open
// out-dir/index.html, or serve the folder anywhere (the Pages workflow publishes it).
//
// There are two versions of every page, from the same text. index.html is the interactive help
// (search, contents, no page loads). Next to it, each guide, tutorial part, topic and function is
// a plain file that needs no JavaScript (guide/, tutorial/, topic/, fn/, listed in sitemap.xml):
// search engines and AI crawlers read those. SITE_URL is the address they are published at.
import { execFileSync } from "node:child_process";
import { cpSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import vm from "node:vm";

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
const partFiles = ["examples", "tutorial"]
  .flatMap((d) => readdirSync(join(ui, "help", d)).filter((f) => f.endsWith(".js")).sort().map((f) => `help/${d}/${f}`));
const helpParts = partFiles.map((f) => `  <script src="${f}" defer></script>`).join("\n");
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
/* the interactive help covers the list of pages index.html has for readers without JavaScript */
.js body > .static { display: none; }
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

// ---- the static pages ----

const site = (process.env.SITE_URL || "https://bbonsen.github.io/Numera/").replace(/\/*$/, "/");

// help.js makes the HTML of its pages without a document
const window = { NUMERA_MOD: "Ctrl/⌘", addEventListener() {} };
const context = vm.createContext({ window, navigator: { platform: "" } });
for (const f of ["help/index.js", ...partFiles, "help.js"]) vm.runInContext(readFileSync(join(ui, f), "utf8"), context, { filename: f });
const pages = window.NumeraHelp.pages(functions);

const attr = (s) => s.replace(/"/g, "&quot;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
// a description of at most 160 characters, cut between words
const clip = (s) => (s.length <= 160 ? s : s.slice(0, 159).replace(/\s+\S*$/, "") + "…");
const paths = new Map(pages.map((p) => [p.target, p.path]));
const problems = [];
const seenPaths = new Set();
for (const p of pages) {
  if (seenPaths.has(p.path.toLowerCase())) problems.push(`two pages are ${p.path}`);
  seenPaths.add(p.path.toLowerCase());
}

// the links, from a page in a folder `up` below the root
const unescape = (s) => s.replace(/&quot;/g, '"').replace(/&lt;/g, "<").replace(/&gt;/g, ">").replace(/&amp;/g, "&");
const resolveLinks = (html, up, from) =>
  html
    .replace(/<a\b[^>]*\bdata-goto="([^"]*)"[^>]*>/g, (tag, goto) => {
      const path = paths.get(unescape(goto));
      if (!path) problems.push(`${from}: no page for the link to ${goto}`);
      return tag.replace(/ data-goto="[^"]*"/, "").replace('href="#"', `href="${up}${path}"`);
    })
    .replace(/(<img\b[^>]*\bsrc=")help\//g, `$1${up}help/`);

const navLinks = (kind) => pages.filter((p) => p.target.startsWith(kind));
const contents = (current, up) => {
  const link = (p, cls = "") =>
    `<a href="${up}${p.path}"${cls ? ` class="${cls}${p === current ? " active" : ""}"` : p === current ? ' class="active"' : ""}${p === current ? ' aria-current="page"' : ""}>${attr(p.title.replace(/&/g, "&amp;"))}</a>`;
  const inTutorial = current && (current.target === "guide:tutorial" || current.target.startsWith("tut:"));
  return `<div class="help-group">Guides</div>
${navLinks("guide:").map((p) => link(p) + (p.target === "guide:tutorial" && inTutorial ? "\n" + navLinks("tut:").map((t) => link(t, "sub")).join("\n") : "")).join("\n")}
<div class="help-group">Function reference</div>
<a href="${up}functions.html"${current?.target === "fn:" ? ' class="active" aria-current="page"' : ""}>All functions by topic</a>
${navLinks("group:").map((p) => link(p, "sub")).join("\n")}`;
};

// title, headline and description of a page, for its head and for search results
function about(p) {
  const kind = p.target.slice(0, p.target.indexOf(":"));
  const title = p.title.replace(/&/g, "&amp;");
  if (p.target === "fn:") return ["Function reference | Numera help", `All ${functions.length} built-in functions of Numera, free and open-source math software with a MATLAB/Octave-style language, by topic.`];
  if (kind === "fn") return [`${title} function | Numera help`, clip(`${title} in Numera, free and open-source math software: ${p.summary}`)];
  if (kind === "group") return [`${title} functions | Numera help`, clip(`${title} functions in Numera, free and open-source math software: ${p.names.join(", ")}.`)];
  if (kind === "tut") return [`${title}: tutorial | Numera help`, clip(p.summary)];
  return [`${title} | Numera help`, clip(p.summary || `${title} in Numera, free and open-source math software for engineers.`)];
}

const headLinks = links.map(([label, url]) => `<a href="${url}">${label}</a>`).join("");
const themeScript = `    // follow the system's light or dark theme, as the app does by default
    const dark = matchMedia("(prefers-color-scheme: dark)");
    const theme = () => (document.documentElement.dataset.theme = dark.matches ? "dark" : "light");
    theme(); dark.addEventListener("change", theme);
    document.documentElement.classList.add("js");`;

for (const p of pages) {
  const up = "../".repeat(p.path.split("/").length - 1);
  const [title, description] = about(p);
  // a page of its own: its title is the h1, and the headings below move up with it; the button
  // for the app's console has no use here
  const body = resolveLinks(p.html, up, p.path)
    .replace(/<p hidden><button[\s\S]*?<\/p>/, "")
    .replace(/<(\/?)h([234])\b/g, (m, end, n) => `<${end}h${n - 1}`);
  mkdirSync(dirname(join(out, p.path)), { recursive: true });
  writeFileSync(
    join(out, p.path),
    `<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>${title}</title>
  <meta name="description" content="${attr(description)}">
  <link rel="canonical" href="${site}${p.path}">
  <meta property="og:type" content="article">
  <meta property="og:site_name" content="Numera help">
  <meta property="og:title" content="${attr(title)}">
  <meta property="og:description" content="${attr(description)}">
  <meta property="og:url" content="${site}${p.path}">
  <link rel="icon" href="${up}favicon.png">
  <script>
${themeScript}
  </script>
  <link rel="stylesheet" href="${up}site.css">
  <link rel="stylesheet" href="${up}help.css">
  <link rel="stylesheet" href="${up}static.css">
  <script src="${up}static.js" defer></script>
</head>
<body class="static-page">
  <header class="help-head">
    <a class="help-title" href="${up}index.html">Numera ${version} help</a>
    <a class="interactive" href="${up}index.html#${encodeURIComponent(p.target)}">Search in the interactive help</a>
    <nav class="help-links" aria-label="Numera">${headLinks}</nav>
  </header>
  <div class="static-body">
    <main class="help-page">
${body}
    </main>
    <nav class="help-nav" aria-label="Help contents">
${contents(p, up)}
    </nav>
  </div>
</body>
</html>
`,
  );
}
if (problems.length) throw new Error(`The help has broken links or pages:\n  ${[...new Set(problems)].join("\n  ")}`);

writeFileSync(
  join(out, "static.css"),
  `/* the pages without JavaScript: the look of the help window, on a page that scrolls */
.static-page { height: auto; min-height: 100%; }
.static-page .help-head { flex-wrap: wrap; background: var(--panel); }
.static-page .help-title { color: var(--text); text-decoration: none; }
.static-page .interactive { margin-left: 12px; font-size: 13.5px; color: var(--accent); }
.static-body { display: grid; grid-template-columns: 230px minmax(0, 1fr); background: var(--panel); }
.static-body .help-nav { grid-column: 1; grid-row: 1; }
.static-body .help-page { grid-column: 2; grid-row: 1; overflow: visible; max-width: 900px; }
.static-page .help-page h1 { margin: 0 0 12px; font-size: 1.45em; }
.static-page .help-page h1 code { font-size: .95em; }
.static-page .help-page h2 { margin: 1.4em 0 .4em; font-size: 1.05em; }
.static-page .help-page h2 code { font-size: .9em; }
.static-page .help-page h3 { margin: 1.2em 0 .3em; font-size: 1em; }
.static-page .fn-card h2 { margin-bottom: .2em; }
.static-page .gallery h3 { margin: .9em 0 .2em; }
.static-page .help-fig img, .static-page .help-shot img { cursor: auto; }
/* Copy needs JavaScript */
html:not(.js) [data-copy] { display: none; }
@media (max-width: 720px) {
  .static-page .help-links { display: flex; margin-left: 0; }
  .static-body { grid-template-columns: minmax(0, 1fr); }
  .static-body .help-page { grid-column: 1; padding: 14px 16px 24px; }
  .static-body .help-nav { display: block; grid-row: 2; border-right: 0; border-top: 1px solid var(--line); }
}
`,
);
writeFileSync(
  join(out, "static.js"),
  `// The Copy buttons of the examples; the pages work without this.
addEventListener("click", (e) => {
  const b = e.target.closest("[data-copy]");
  if (!b) return;
  navigator.clipboard?.writeText(b.closest(".ex-wrap").querySelector("pre").textContent).then(() => {
    b.textContent = "Copied";
    setTimeout(() => (b.textContent = "Copy"), 1500);
  });
});
`,
);
writeFileSync(
  join(out, "sitemap.xml"),
  `<?xml version="1.0" encoding="UTF-8"?>
<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">
${["", ...pages.map((p) => p.path)].map((p) => `  <url><loc>${site}${p}</loc></url>`).join("\n")}
</urlset>
`,
);

// ---- the interactive help ----

writeFileSync(
  join(out, "index.html"),
  `<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>Numera help: guides and function reference</title>
  <meta name="description" content="Guides and the function reference of Numera ${version}, an open-source math environment: language, notebooks, plots, symbolic math, control and a block-diagram simulator.">
  <link rel="canonical" href="${site}">
  <link rel="icon" href="favicon.png">
  <script>
${themeScript}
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
  <div class="static help-page">
    <h1>Numera help</h1>
    <p>Guides and the function reference of Numera ${version}, free and open-source math software for engineers: a MATLAB/Octave-style
    language, notebooks, plots, symbolic math, control design, a block-diagram simulator and C code for microcontrollers.</p>
    <p>${links.map(([label, url]) => `<a href="${url}">${label}</a>`).join(" · ")}</p>
    <h2>Guides</h2>
    <ul>${navLinks("guide:").map((p) => `<li><a href="${p.path}">${p.title.replace(/&/g, "&amp;")}</a></li>`).join("")}</ul>
    <h2>Tutorial</h2>
    <ul>${navLinks("tut:").map((p) => `<li><a href="${p.path}">${p.title.replace(/&/g, "&amp;")}</a></li>`).join("")}</ul>
    <h2>Function reference</h2>
    <p><a href="functions.html">All ${functions.length} functions by topic</a></p>
    <ul>${navLinks("group:").map((p) => `<li><a href="${p.path}">${p.title.replace(/&/g, "&amp;")}</a></li>`).join("")}</ul>
  </div>
</body>
</html>
`,
);
// GitHub Pages: serve the files as they are
writeFileSync(join(out, ".nojekyll"), "");
console.log(`Numera ${version} help: ${functions.length} functions, ${pages.length} static pages, written to ${out}`);
