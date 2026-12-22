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
