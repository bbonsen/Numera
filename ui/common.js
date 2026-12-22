// Shared by the main window (app.js) and the block diagram's own window (model-window.js).
// Talks to the kernel through `call(cmd, args)`: Tauri's invoke in the desktop app,
// or HTTP in browser mode (`numera web`).
"use strict";

// ---------------------------------------------------------------- backend
const TAURI = window.__TAURI__;
const TOKEN = new URLSearchParams(location.search).get("token") || "";

async function call(cmd, args = {}) {
  if (TAURI) return TAURI.core.invoke("kernel", { cmd, args });
  const r = await fetch(`/api/${cmd}`, {
    method: "POST",
    headers: { "Content-Type": "application/json", "X-Numera-Token": TOKEN },
    body: JSON.stringify(args),
  });
  const j = await r.json();
  if (!r.ok) throw j.error || `request failed (${r.status})`;
  return j;
}

// Plots are drawn by the kernel in the app's light or dark theme (files stay light).
function syncPlotTheme() {
  call("set_theme", { theme: document.documentElement.dataset.theme === "dark" ? "dark" : "light" }).catch(() => {});
}
syncPlotTheme();
window.addEventListener("numera-theme", syncPlotTheme);

// An event the desktop app sends to this window. (The global `TAURI.event.listen` also hears
// events meant for other windows.)
function onAppEvent(name, fn) {
  TAURI?.webviewWindow.getCurrentWebviewWindow().listen(name, (e) => fn(e.payload));
}

// Links to other sites open in the system browser (desktop) or a new tab (numera web), never
// in place of the app; other kinds of links in a notebook were removed by the kernel.
document.addEventListener("click", (e) => {
  const a = e.target.closest?.("a[href]");
  if (!a || e.defaultPrevented || !/^(https?:|mailto:)/i.test(a.getAttribute("href"))) return;
  e.preventDefault();
  if (TAURI) TAURI.core.invoke("open_external", { url: a.href }).catch((err) => console.error(err));
  else window.open(a.href, "_blank", "noopener,noreferrer");
});

// Files from outside the user's own folders (Downloads, a temporary folder, another disk) run
// nothing until the user trusts them once (kernel trust.rs). `doc` has the `path` and the
// `trust` the kernel gave when it was opened; true when it may run.
// The question is a dialog in the page, not `confirm()`: a browser may block or answer
// `confirm()` for the page (some embedded browsers answer Cancel without showing it).
async function allowRun(doc) {
  if (!doc?.path || doc.trust?.trusted !== false) return true;
  const name = doc.path.split(/[\\/]/).pop();
  if (!(await askTrust(name, doc.trust.reason || "it was not made here"))) return false;
  try { await call("trust_file", { path: doc.path }); } catch (e) { /* trusted for this session only */ }
  doc.trust = { trusted: true };
  return true;
}

/** Asks whether to trust and run the file `name`; resolves true only for "Trust and run"
 *  (Escape and "Don’t run" answer no, which has the focus). */
function askTrust(name, reason) {
  return new Promise((resolve) => {
    const d = document.createElement("dialog");
    d.className = "nm-dialog trust-dialog";
    d.setAttribute("aria-labelledby", "trustTitle");
    d.innerHTML = `<form method="dialog"><h3 id="trustTitle">Trust this file?</h3><p class="trust-what"></p>
      <p>Running it can read and write files on this computer. Run files only from people you trust.</p>
      <div class="nm-dialog-buttons"><button value="no">Don’t run</button><button value="trust" class="primary">Trust and run</button></div></form>`;
    d.querySelector(".trust-what").textContent = `${name} comes from outside your own folders: ${reason}.`;
    d.addEventListener("close", () => { d.remove(); resolve(d.returnValue === "trust"); });
    document.body.appendChild(d);
    d.showModal();
    d.querySelector('button[value="no"]').focus();
  });
}

async function pickSavePath(defaultPath, filters) {
  if (TAURI) return TAURI.dialog.save({ defaultPath, filters });
  return prompt("Save to path:", defaultPath);
}
function setWindowTitle(t) {
  document.title = t;
  if (TAURI?.window) TAURI.window.getCurrentWindow().setTitle(t).catch(() => {});
}

// ---------------------------------------------------------------- helpers
const isMac = navigator.platform.toUpperCase().includes("MAC");
const mod = (e) => (isMac ? e.metaKey : e.ctrlKey);

function toast(msg, isError = false) {
  const t = document.createElement("div");
  t.className = "toast" + (isError ? " error" : "");
  t.textContent = msg;
  document.body.appendChild(t);
  setTimeout(() => t.remove(), isError ? 5000 : 2200);
}

// ---------------------------------------------------------------- messages between the windows
// The main window ("main") and the block diagram's window ("model") pass the model to each
// other. In a browser each main page has its own channel, so that two tabs do not mix.
function modelBus(me, session) {
  const channel = TAURI ? null : new BroadcastChannel(`numera-model-${session}`);
  return {
    send(type, data = null) {
      const m = { to: me === "main" ? "model" : "main", type, data };
      if (channel) channel.postMessage(m);
      else TAURI.event.emit("model-bus", m);
    },
    on(fn) {
      const hear = (m) => m.to === me && fn(m.type, m.data);
      if (channel) {
        channel.onmessage = (e) => hear(e.data);
        return Promise.resolve();
      }
      return TAURI.event.listen("model-bus", (e) => hear(e.payload));
    },
  };
}
