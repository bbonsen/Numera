// The pages of the web help as text: { path -> contents }, for scripts/help-site.mjs.
// ui/help.js makes each page as the app shows it; here it gets an address, a title, a
// description and real links.
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import vm from "node:vm";

export const BASE = "https://bbonsen.github.io/Numera/";
const LINKS = [
  ["Website", "https://www.bonsenlabs.nl/numera"],
  ["Download", "https://github.com/bbonsen/Numera/releases/latest"],
  ["GitHub", "https://github.com/bbonsen/Numera"],
  ["Discord", "https://discord.gg/GsVyBTpZK"],
];

const esc = (s) => s.replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);
const unesc = (s) => s.replace(/&(amp|lt|gt|quot|nbsp|#39);/g, (_, n) => ({ amp: "&", lt: "<", gt: ">", quot: '"', nbsp: " ", "#39": "'" })[n]);
const plain = (html) => unesc(html.replace(/<[^>]+>/g, " ")).replace(/\s+/g, " ").trim();
const slug = (s) => s.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "");
const cut = (s, n) => (s.length <= n ? s : s.slice(0, n - 1).replace(/\s+\S*$/, "") + "…");

/// The help of the app, loaded without a browser.
function loadHelp(ui) {
  const window = { NUMERA_HELP_MOD: "Ctrl/⌘", addEventListener() {} };
  const context = vm.createContext({ window, navigator: { platform: "" } });
  const run = (f) => vm.runInContext(readFileSync(join(ui, f), "utf8"), context, { filename: f });
  run("help/index.js");
  for (const d of ["examples", "tutorial"]) for (const f of readdirSync(join(ui, "help", d)).filter((f) => f.endsWith(".js")).sort()) run(`help/${d}/${f}`);
  run("help.js");
  return window.NumeraHelp;
}

/// The address of every page. File names that differ only in case (`inf`, `Inf`) would be one
/// file on Windows and macOS: the later ones get a number.
function addresses(pages) {
  const used = new Map();
  const at = new Map();
  for (const { target } of pages) {
    const [kind, arg] = [target.slice(0, target.indexOf(":")), target.slice(target.indexOf(":") + 1)];
    let path = target === "guide:start" ? "index"
      : target === "fn:" ? "functions"
      : kind === "group" ? `topic/${slug(arg)}`
      : `${{ guide: "guide", tut: "tutorial", fn: "fn" }[kind]}/${arg}`;
    const n = (used.get(path.toLowerCase()) || 0) + 1;
    used.set(path.toLowerCase(), n);
    if (n > 1) path += `-${n}`;
    at.set(target, `${path}.html`);
  }
  return at;
}

export function helpPages({ ui, functions, version }) {
  const pages = loadHelp(ui).staticPages(functions);
  const at = addresses(pages);
  const files = new Map();
  const suffix = { guide: "Numera help", tut: "Numera tutorial", group: "Numera functions", fn: "Numera function reference" };

  for (const p of pages) {
    const path = at.get(p.target);
    const up = path.includes("/") ? "../" : "";
    const url = BASE + (path === "index.html" ? "" : path);
    const href = (target) => {
      const to = at.get(unesc(target));
      if (!to) throw new Error(`${p.target} links to "${target}", which is no page of the help`);
      return up + to;
    };
    const link = (html) => html
      .replace(/<a\b[^>]*\bdata-goto="([^"]*)"[^>]*>/g, (tag, target) =>
        tag.replace(/\s+data-goto="[^"]*"/, "").replace('href="#"', `href="${href(target)}"${unesc(target) === p.target ? ' aria-current="page"' : ""}`))
      .replace(/\bsrc="help\//g, `src="${up}help/`);
    const kind = p.target.slice(0, p.target.indexOf(":"));
    const title = p.target === "guide:start" ? "Numera help: guides, tutorial and function reference"
      : p.target === "fn:" ? "Function reference - Numera help" : `${p.title} - ${suffix[kind]}`;
    const about = p.target === "guide:start"
      ? `Guides, tutorials and the function reference of Numera ${version}, a free, open-source math tool: notebooks, plots, symbolic math, control and simulation.`
      : cut(unesc(p.about), 160);
    files.set(path, `<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>${esc(title)}</title>
  <meta name="description" content="${esc(about)}">
  <link rel="canonical" href="${url}">
  <meta property="og:type" content="article">
  <meta property="og:site_name" content="Numera help">
  <meta property="og:title" content="${esc(title)}">
  <meta property="og:description" content="${esc(about)}">
  <meta property="og:url" content="${url}">
  <link rel="icon" href="${up}favicon.png">
  <link rel="stylesheet" href="${up}site.css">
  <link rel="stylesheet" href="${up}help.css">
  <script>
    // follow the system's light or dark theme, as the app does by default
    const dark = matchMedia("(prefers-color-scheme: dark)");
    const theme = () => (document.documentElement.dataset.theme = dark.matches ? "dark" : "light");
    theme(); dark.addEventListener("change", theme);
  </script>
  <script src="${up}site.js" data-root="${up}" defer></script>
  <noscript><style>#helpSearch, .run-ex { display: none !important; }</style></noscript>
</head>
<body>
<div class="help-window help-site"><div class="help-box">
  <header class="help-head">
    <a class="help-title" href="${up}index.html">Numera ${esc(version)} help</a>
    <input id="helpSearch" type="search" placeholder="Search functions and guides…" autocomplete="off" spellcheck="false" aria-label="Search help">
    <nav class="help-links" aria-label="Numera">${LINKS.map(([l, u]) => `<a href="${u}">${l}</a>`).join("")}</nav>
  </header>
  <div class="help-body">
    <nav class="help-nav" aria-label="Help contents">${link(p.nav)}</nav>
    <main class="help-page" tabindex="-1">${link(p.html).replace(/<h2>([\s\S]*?)<\/h2>/, "<h1>$1</h1>")}</main>
  </div>
</div></div>
</body>
</html>
`);
  }

  // what site.js searches; a script, not JSON, so it also loads from files opened from disk
  const index = pages.map((p) => ({ t: p.target, n: p.title, u: at.get(p.target), x: plain(p.search).toLowerCase() }));
  files.set("search.js", `window.NUMERA_SEARCH = ${JSON.stringify(index)};\n`);
  files.set("sitemap.xml", `<?xml version="1.0" encoding="UTF-8"?>
<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">
${pages.map((p) => `  <url><loc>${esc(BASE + (p.target === "guide:start" ? "" : at.get(p.target)))}</loc></url>`).join("\n")}
</urlset>
`);
  return files;
}
