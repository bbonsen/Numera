// The web help's extras (the pages are plain HTML and work without this): search, copy buttons,
// pictures at full size, and the addresses the help had before its pages were files.
(function () {
  "use strict";
  const root = document.currentScript.dataset.root;
  const $ = (s) => document.querySelector(s);
  const esc = (s) => s.replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);
  const nav = $(".help-nav"), search = $("#helpSearch"), contents = nav.innerHTML;

  let loading;
  const index = () => (loading ||= new Promise((ok, fail) => {
    const s = document.createElement("script");
    s.src = root + "search.js";
    s.onload = () => ok(window.NUMERA_SEARCH);
    s.onerror = () => { loading = null; fail(new Error("The search index did not load")); };
    document.head.appendChild(s);
  }));

  // the first web help was one page with addresses such as #fn:bode
  if (/^#(guide|tut|group|fn):/.test(location.hash)) {
    const old = decodeURIComponent(location.hash.slice(1));
    index().then((all) => {
      const p = all.find((p) => p.t === old);
      if (p) location.replace(root + p.u);
    }).catch(() => {});
  }

  nav.querySelector('[aria-current="page"]')?.scrollIntoView({ block: "nearest" });

  const rank = (p, q) => {
    const n = p.n.toLowerCase();
    return n === q ? 0 : n.startsWith(q) ? 1 : n.includes(q) ? 2 : 3;
  };
  async function find() {
    const q = search.value.trim().toLowerCase();
    if (!q) { nav.innerHTML = contents; return; }
    let all;
    try { all = await index(); } catch (e) { nav.innerHTML = `<p class="help-none">${esc(e.message)}.</p>`; return; }
    if (search.value.trim().toLowerCase() !== q) return; // typed on while loading
    const hits = all.filter((p) => p.n.toLowerCase().includes(q) || p.x.includes(q)).sort((a, b) => rank(a, q) - rank(b, q) || a.n.localeCompare(b.n));
    const list = (title, items, cls) => items.length
      ? `<div class="help-group">${title}</div>` + items.map((p) => `<a href="${esc(root + p.u)}"${cls}>${esc(p.n)}</a>`).join("") : "";
    const isFn = (p) => p.t.startsWith("fn:") && p.t !== "fn:";
    nav.innerHTML = list("Functions", hits.filter(isFn), ' class="fn"') + list("Guides", hits.filter((p) => !isFn(p)), "") ||
      `<p class="help-none">Nothing matches “${esc(q)}”.</p>`;
    nav.scrollTop = 0;
  }
  search.addEventListener("focus", () => index().catch(() => {}), { once: true });
  search.addEventListener("input", find);
  search.addEventListener("keydown", async (e) => {
    if (e.key === "Enter") {
      await find();
      if (search.value.trim()) nav.querySelector("a")?.click();
    } else if (e.key === "ArrowDown") {
      e.preventDefault();
      nav.querySelector("a")?.focus();
    } else if (e.key === "Escape") {
      search.value = "";
      find();
    }
  });
  nav.addEventListener("keydown", (e) => {
    if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
    const links = [...nav.querySelectorAll("a")];
    const i = links.indexOf(document.activeElement);
    if (i < 0) return;
    e.preventDefault();
    const j = i + (e.key === "ArrowDown" ? 1 : -1);
    (j < 0 ? search : links[Math.min(j, links.length - 1)]).focus();
  });

  const zoomed = () => $(".help-zoom");
  document.addEventListener("click", (e) => {
    if (zoomed()) return zoomed().remove();
    const copy = e.target.closest("[data-copy]");
    if (copy) {
      navigator.clipboard?.writeText(copy.closest(".ex-wrap").querySelector("pre").textContent).then(() => {
        copy.textContent = "Copied";
        setTimeout(() => (copy.textContent = "Copy"), 1500);
      });
      return;
    }
    const pic = e.target.closest(".help-fig img, .help-shot img");
    if (pic) {
      const z = document.createElement("div");
      z.className = "help-zoom" + (pic.closest(".help-fig") ? " plot" : "");
      z.title = "Click to close";
      z.innerHTML = `<img src="${esc(pic.getAttribute("src"))}" alt="${esc(pic.alt)}">`;
      $(".help-box").appendChild(z);
    }
  });
  document.addEventListener("keydown", (e) => { if (e.key === "Escape") zoomed()?.remove(); });
})();
