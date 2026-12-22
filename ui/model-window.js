// The block diagram in a window of its own (model.html). It gets the diagram from the main
// window and gives it back when it is docked or closed; see model-view.js.
"use strict";

const bus = modelBus("model", new URLSearchParams(location.search).get("session") || "");
// where this window is, and how large, is where it opens next time on this screen
window.NumeraLayout?.trackWindow("model");
const ed = window.NumeraModelEditor;

// model-editor.js reports opened and saved files; the main window keeps the list
const addRecent = (path) => bus.send("recent", { add: path });
const removeRecent = (path) => bus.send("recent", { remove: path });

// The main window always has a copy, in case this window disappears without giving it back.
const state = () => ({ ...ed.info(), copy: ed.copy() });

let mainGone = false; // the main page was closed (only possible in a browser)
let leaving = false; // the diagram went back, so this window has nothing to lose
let docked = null; // resolves when the main window has the diagram

async function dock(show) {
  if (mainGone) return toast("The main Numera page is closed, so the diagram stays here. Save it before closing.", true);
  const done = new Promise((r) => (docked = r));
  bus.send("dock", { state: await ed.exportState(), show });
  const ok = await Promise.race([done.then(() => true), new Promise((r) => setTimeout(() => r(false), 2000))]);
  if (!ok) {
    ed.resume();
    return toast("The main Numera window does not answer, so the diagram stays here.", true);
  }
  leaving = true;
  ed.drop();
  if (TAURI) TAURI.window.getCurrentWindow().destroy();
  else window.close();
}
window.ModelView = { dock: () => dock(true) };

bus.on(async (type, data) => {
  if (type === "load") {
    if (ed.hasModel()) return;
    ed.importState(data);
    ed.reveal();
    bus.send("loaded", state());
  } else if (type === "docked") docked?.();
  else if (type === "please-dock") dock(true);
  else if (type === "open") ed.open(data);
  else if (type === "create") ed.create();
  else if (type === "ping") ed.hasModel() && !leaving && bus.send("pong");
  else if (type === "bye") mainGone = true;
  else if (type === "hello") {
    mainGone = false;
    if (ed.hasModel()) bus.send("state", state());
  }
}).then(() => bus.send("ready"));

document.addEventListener("model-changed", () => ed.hasModel() && !leaving && bus.send("state", state()));

// Closing the window keeps the diagram: it goes back to the main window.
if (TAURI) {
  TAURI.window.getCurrentWindow().onCloseRequested(async (e) => {
    if (leaving || !ed.hasModel()) return;
    e.preventDefault();
    dock(false);
  });
} else {
  window.addEventListener("beforeunload", (e) => { if (mainGone && ed.info()?.dirty) e.preventDefault(); });
  window.addEventListener("pagehide", () => {
    if (!leaving && ed.hasModel()) bus.send("dock", { state: ed.stateNow(), show: false });
  });
}

// Save works on the diagram here. A key press can also arrive as a menu command.
let lastSave = 0;
async function save(as) {
  if (performance.now() - lastSave < 300) return;
  lastSave = performance.now();
  await ed.save(as);
  lastSave = performance.now();
}
onAppEvent("file-command", (cmd) => (cmd === "save" || cmd === "save-as") && save(cmd === "save-as"));
window.addEventListener("keydown", (e) => {
  const k = e.key.toLowerCase();
  if (!mod(e) || (k !== "s" && k !== "e")) return;
  e.preventDefault();
  if (k === "s") save(e.shiftKey);
  else bus.send("toggle");
});
