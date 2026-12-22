// Numera settings: stored in localStorage, applied at once, shown in the Settings dialog (File ▸ Settings…).
//
// Loaded without `defer` in <head>, so the theme and font sizes are set before the page is
// drawn (no flash of the wrong theme). The panel itself is built once the DOM is ready.
(function () {
  "use strict";

  const KEY = "numera.settings";
  const DEFAULTS = {
    theme: "system", // system | light | dark
    uiSize: 14, // px
    codeSize: 13.5, // px
    startFolder: "", // "" = the folder used last time
    rememberConsole: true, // keep the console height between launches
    modelIn: "main", // main | window: where block diagrams open
    plotsIn: "window", // window | console (notebook plots stay in the notebook) | inline
    lineNumbers: true, // line numbers in code cells and scripts
    showEditor: true, // the notebook/script editor (also in the desktop app's View menu)
    showConsole: true, // the console (likewise)
    showSidebar: true, // Variables, Files and Settings (Ctrl/⌘ B)
    showChat: false, // the AI assistant (Ctrl/⌘ Shift L)
    aiRun: "ask", // ask | auto: may the assistant run code and simulations without asking
    checkUpdates: true, // look for a new version when the desktop app starts (updates.js)
  };
  const listeners = {};
  let values = { ...DEFAULTS };
  try {
    values = { ...DEFAULTS, ...JSON.parse(localStorage.getItem(KEY) || "{}") };
  } catch {}

  const media = window.matchMedia ? window.matchMedia("(prefers-color-scheme: dark)") : null;
  function applyTheme() {
    const dark = values.theme === "dark" || (values.theme === "system" && media && media.matches);
    const theme = dark ? "dark" : "light";
    if (document.documentElement.dataset.theme === theme) return;
    document.documentElement.dataset.theme = theme;
    // plots are drawn in this theme by the kernel (figures.js, app.js)
    window.dispatchEvent(new CustomEvent("numera-theme", { detail: theme }));
  }
  function applySizes() {
    const r = document.documentElement.style;
    r.setProperty("--ui-size", values.uiSize + "px");
    r.setProperty("--code-size", values.codeSize + "px");
  }
  // style.css lays the window out from these two attributes
  function applyPanes() {
    const d = document.documentElement.dataset;
    d.editor = values.showEditor ? "on" : "off";
    d.console = values.showConsole ? "on" : "off";
    d.sidebar = values.showSidebar ? "on" : "off";
    d.chat = values.showChat ? "on" : "off";
    d.lineNumbers = values.lineNumbers ? "on" : "off";
  }
  media?.addEventListener?.("change", () => values.theme === "system" && applyTheme());
  applyTheme();
  applySizes();
  applyPanes();
  // the sidebar, chat and console sizes: layout.js, per screen

  function save() {
    try {
      localStorage.setItem(KEY, JSON.stringify(values));
    } catch {}
  }
  // follow changes made in another window
  window.addEventListener("storage", (e) => {
    if (e.key !== KEY || !e.newValue) return;
    values = { ...DEFAULTS, ...JSON.parse(e.newValue) };
    applyTheme();
    applySizes();
    applyPanes();
  });
  function get(k) {
    return values[k];
  }
  function set(k, v) {
    values[k] = v;
    save();
    if (k === "theme") applyTheme();
    if (k === "uiSize" || k === "codeSize") applySizes();
    if (k === "showEditor" || k === "showConsole" || k === "showSidebar" || k === "showChat" || k === "lineNumbers") applyPanes();
    (listeners[k] || []).forEach((fn) => fn(v));
  }
  function on(k, fn) {
    (listeners[k] = listeners[k] || []).push(fn);
  }

  // ------------------------------------------------------------ panel
  const SIZES_UI = [[13, "Small"], [14, "Normal"], [15, "Large"], [16, "Larger"]];
  const SIZES_CODE = [[12.5, "Small"], [13.5, "Normal"], [14.5, "Large"], [16, "Larger"]];

  const MODEL_IN = [["main", "In the main window"], ["window", "In a separate window"]];
  const PLOTS_IN = [["window", "In a separate window"], ["inline", "Inline"], ["console", "Inline in notebooks only"]];

  function option(list, cur) {
    return list.map(([v, l]) => `<option value="${v}"${v === cur ? " selected" : ""}>${l}</option>`).join("");
  }
  const esc = (s) => String(s).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);

  function render(panel) {
    const app = window.NumeraApp || {};
    panel.innerHTML = `
      <form class="settings">
        <fieldset>
          <legend>Appearance</legend>
          <div class="seg" role="radiogroup" aria-label="Theme">
            ${["system", "light", "dark"].map((t) => `<label><input type="radio" name="theme" value="${t}"${values.theme === t ? " checked" : ""}><span>${t[0].toUpperCase() + t.slice(1)}</span></label>`).join("")}
          </div>
          <label class="row">Text size <select name="uiSize">${option(SIZES_UI, values.uiSize)}</select></label>
          <label class="row">Code size <select name="codeSize">${option(SIZES_CODE, values.codeSize)}</select></label>
          <label class="check"><input type="checkbox" name="lineNumbers"${values.lineNumbers ? " checked" : ""}> Line numbers in code</label>
        </fieldset>
        <fieldset>
          <legend>Window</legend>
          <label class="check"><input type="checkbox" name="showEditor"${values.showEditor ? " checked" : ""}> Show the editor</label>
          <label class="check"><input type="checkbox" name="showConsole"${values.showConsole ? " checked" : ""}> Show the console</label>
          <label class="check"><input type="checkbox" name="showSidebar"${values.showSidebar ? " checked" : ""}> Show the sidebar (Ctrl/⌘ B)</label>
          <label class="row stacked">Open block diagrams <select name="modelIn">${option(MODEL_IN, values.modelIn)}</select></label>
        </fieldset>
        <fieldset>
          <legend>Start folder</legend>
          <p class="hint">The folder Numera opens in. Relative paths in your code start there.</p>
          <label class="check"><input type="radio" name="startMode" value="last"${values.startFolder ? "" : " checked"}> The folder I used last</label>
          <label class="check"><input type="radio" name="startMode" value="fixed"${values.startFolder ? " checked" : ""}> Always this folder:</label>
          <div class="folder-row">
            <input name="startFolder" value="${esc(values.startFolder)}" placeholder="/path/to/projects" spellcheck="false" autocomplete="off"${values.startFolder ? "" : " disabled"}>
            ${app.pickFolder ? `<button type="button" data-act="browse" title="Choose a folder">Browse…</button>` : ""}
          </div>
          <button type="button" class="link" data-act="current">Use the current folder</button>
        </fieldset>
        <fieldset>
          <legend>Notebooks &amp; console</legend>
          <label class="row stacked">Show plots <select name="plotsIn">${option(PLOTS_IN, values.plotsIn)}</select></label>
          <label class="check"><input type="checkbox" name="rememberConsole"${values.rememberConsole ? " checked" : ""}> Remember the console height</label>
        </fieldset>
        ${window.__TAURI__ ? `<fieldset>
          <legend>Updates</legend>
          <label class="check"><input type="checkbox" name="checkUpdates"${values.checkUpdates ? " checked" : ""}> Check for updates when Numera starts</label>
          <p class="hint">Numera asks GitHub for a newer version and shows what is new before anything is installed. Updates are signed; Numera checks the signature before installing.</p>
          <p class="hint update-support" hidden></p>
          <div class="folder-row"><button type="button" data-act="check-updates">Check Now</button><button type="button" data-act="whats-new">What’s New</button></div>
        </fieldset>` : ""}
        <fieldset class="path-settings" id="pathSettings"></fieldset>
        <fieldset class="lib-settings" id="libSettings"></fieldset>
        <fieldset class="ai-settings" id="aiSettings"></fieldset>
        <div class="settings-foot">
          <button type="button" data-act="reset">Reset to defaults</button>
        </div>
      </form>`;
    const form = panel.querySelector("form");
    // Enter in a field does not submit (no inline handler: the content security policy forbids it)
    form.addEventListener("submit", (e) => e.preventDefault());
    const folder = form.elements.startFolder;
    form.addEventListener("change", (e) => {
      const t = e.target;
      if (t.name === "theme" || t.name === "plotsIn" || t.name === "modelIn") set(t.name, t.value);
      else if (t.name === "uiSize" || t.name === "codeSize") set(t.name, Number(t.value));
      else if (["rememberConsole", "lineNumbers", "showEditor", "showConsole", "showSidebar", "checkUpdates"].includes(t.name)) set(t.name, t.checked);
      else if (t.name === "startMode") {
        folder.disabled = t.value !== "fixed";
        if (t.value === "fixed") {
          (async () => {
            if (!folder.value && app.currentFolder) folder.value = (await app.currentFolder()) || "";
            set("startFolder", folder.value.trim());
            folder.focus();
          })();
        } else set("startFolder", "");
      } else if (t.name === "startFolder") set("startFolder", t.value.trim());
    });
    form.addEventListener("click", async (e) => {
      const act = e.target.closest("[data-act]")?.dataset.act;
      if (!act) return;
      if (act === "check-updates") window.NumeraUpdates?.check(true);
      else if (act === "whats-new") window.NumeraUpdates?.whatsNew();
      else if (act === "current" || act === "browse") {
        const p = act === "current" ? await app.currentFolder?.() : await app.pickFolder();
        if (!p) return;
        form.elements.startMode.value = "fixed";
        folder.disabled = false;
        folder.value = p;
        set("startFolder", p);
      } else if (act === "reset") {
        Object.keys(DEFAULTS).forEach((k) => set(k, DEFAULTS[k]));
        try { localStorage.removeItem("numera.consoleHeight"); } catch {}
        document.documentElement.style.setProperty("--console-h", "220px");
        render(panel);
      }
    });
    // how this copy updates: a .deb or .rpm needs a password, a development build cannot (updates.rs)
    const support = form.querySelector(".update-support");
    window.__TAURI__?.core.invoke("update_support").then((s) => {
      if (s.note) Object.assign(support, { textContent: s.note, hidden: false });
    }, () => {});
    renderPath(form.querySelector("#pathSettings"));
    // the AI assistant fills its own part: its settings live in a file, not here (chat.js)
    window.NumeraChat?.renderSettings(form.querySelector("#aiSettings"));
    renderLibraries(form.querySelector("#libSettings"));
  }

  // Block libraries: kept by the kernel in libraries.json (the simulator and the command line
  // read them too), not in localStorage.
  async function renderLibraries(box) {
    if (!box || typeof call !== "function") return;
    let cfg;
    try { cfg = await call("library_settings"); } catch { box.remove(); return; }
    const app = window.NumeraApp || {};
    box.innerHTML = `
      <legend>Block libraries</legend>
      <p class="hint">Each library is a folder of blocks (or a .nlib file); it shows as a section of the block editor's palette. Libraries in a <code>blocks</code> folder next to a model are found too.</p>
      <label class="row stacked">User library folder
        <div class="folder-row">
          <input name="libUser" value="${esc(cfg.user_folder || "")}" placeholder="${esc(cfg.default_user_folder || "~/Numera/blocks")}" spellcheck="false" autocomplete="off">
          ${app.pickFolder ? `<button type="button" data-lib="browse" title="Choose a folder">Browse…</button>` : ""}
        </div>
      </label>
      <label class="row stacked">More library folders (one per line)
        <textarea name="libFolders" rows="2" spellcheck="false" placeholder="/path/to/shared/blocks">${esc((cfg.folders || []).join("\n"))}</textarea>
      </label>`;
    const user = box.querySelector("[name=libUser]"), more = box.querySelector("[name=libFolders]");
    const save = async () => {
      try {
        await call("library_settings_set", { user_folder: user.value.trim(), folders: more.value.split("\n").map((x) => x.trim()).filter(Boolean) });
        window.NumeraModelEditor?.reloadLibraries?.();
      } catch (e) {
        window.toast?.(String(e), true);
      }
    };
    // the form's own change handler ignores these names
    user.addEventListener("change", save);
    more.addEventListener("change", save);
    box.querySelector("[data-lib=browse]")?.addEventListener("click", async (e) => {
      e.stopPropagation();
      const p = await app.pickFolder();
      if (!p) return;
      user.value = p;
      save();
    });
  }

  // ------------------------------------------------------------ function search path
  // Kept by the kernel in ~/Numera/pathdef.txt (the file `savepath` writes), not in
  // localStorage, so the CLI and the MCP server use the same folders.
  async function renderPath(fs) {
    if (!fs || typeof call !== "function") return;
    let p;
    try {
      p = await call("path_settings", {});
    } catch {
      fs.remove();
      return;
    }
    const app = window.NumeraApp || {};
    const pkgs = p.packages.length
      ? `<ul class="path-list">${p.packages
          .map((k) => `<li title="${esc(k.description || "")}"><span class="path-name">${esc(k.name)}${k.version ? ` <span class="muted">${esc(k.version)}</span>` : ""}</span><span class="muted">${k.loaded ? "loaded" : "not loaded"}</span></li>`)
          .join("")}</ul>`
      : `<p class="hint">None installed. Run <code>pkg install folder</code> (or a .zip), or drop a package folder into <code>${esc(p.packages_dir)}</code>.</p>`;
    fs.innerHTML = `
      <legend>Function search path</legend>
      <p class="hint">Calling a name that is not a variable looks for <code>name.nm</code> in the current folder, then in these folders from the top, then in your library folder and packages. Changes apply at once and to the console, scripts, the CLI and the MCP server.</p>
      <ul class="path-list" aria-label="Folders on the search path">${p.folders
        .map((f, i) => `<li><code class="path-name" title="${esc(f)}">${esc(f)}</code>
          <button type="button" class="icon-btn" data-path="up" data-i="${i}" title="Search it earlier"${i ? "" : " disabled"}>↑</button>
          <button type="button" class="icon-btn" data-path="remove" data-i="${i}" title="Remove from the path">✕</button></li>`)
        .join("") || `<li class="muted">No folders of your own yet.</li>`}</ul>
      <div class="folder-row">
        <input name="pathAdd" placeholder="/path/to/functions" spellcheck="false" autocomplete="off" aria-label="Folder to add">
        ${app.pickFolder ? `<button type="button" data-path="browse" title="Choose a folder">Browse…</button>` : ""}
        <button type="button" data-path="add">Add</button>
      </div>
      <label class="row stacked">Your library folder (always searched)
        <div class="folder-row"><input value="${esc(p.library)}" readonly spellcheck="false" aria-label="Library folder"></div>
      </label>
      <button type="button" class="link" data-path="open-lib">Show the library folder in Files</button>
      <div class="row stacked">Packages ${pkgs}</div>`;
    const save = async (folders) => {
      try {
        await call("path_settings_set", { folders });
        app.refreshFunctions?.();
      } catch (e) {
        alert(String(e));
      }
      renderPath(fs);
    };
    const add = async (path) => {
      path = (path || "").trim();
      if (path && !p.folders.includes(path)) await save([...p.folders, path]);
    };
    fs.onkeydown = (e) => {
      if (e.key === "Enter" && e.target.name === "pathAdd") {
        e.preventDefault();
        add(e.target.value);
      }
    };
    fs.onclick = async (e) => {
      const b = e.target.closest("[data-path]");
      if (!b) return;
      const i = Number(b.dataset.i);
      const f = [...p.folders];
      if (b.dataset.path === "remove") save(f.filter((_, j) => j !== i));
      else if (b.dataset.path === "up" && i > 0) {
        [f[i - 1], f[i]] = [f[i], f[i - 1]];
        save(f);
      } else if (b.dataset.path === "add") add(fs.querySelector('[name="pathAdd"]').value);
      else if (b.dataset.path === "browse") add(await app.pickFolder());
      else if (b.dataset.path === "open-lib") {
        document.getElementById("settingsDialog")?.close();
        app.openLibrary?.();
      }
    };
  }

  document.addEventListener("DOMContentLoaded", () => {
    const panel = document.getElementById("panel-settings");
    if (!panel) return;
    render(panel);
    // changed from the View menu, or shown because something needed them
    for (const k of ["showEditor", "showConsole", "showSidebar"]) {
      on(k, (v) => (panel.querySelector(`[name="${k}"]`).checked = v));
    }
  });

  window.NumeraSettings = { get, set, on, defaults: DEFAULTS };
})();
