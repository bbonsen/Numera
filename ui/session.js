// What the desktop app reopens after a restart, besides the notebook and script tabs (app.js,
// "numera.tabs") and the places of the diagram and plot windows (layout.js):
// - the main window's place and size on this screen, and whether it was maximized;
// - the block diagrams that were open (each in its tab, the one in front last), and whether
//   the simulation view was showing.
// It is kept every few seconds while it changes, since a Dock quit, a logout or a crash ends
// the app without closing the window; app.js also calls `remember()` when the window closes
// or an update restarts the app, and `restore()` once the notebooks are open. Unsaved diagrams come back through the recovery
// copies instead. The plain helpers are exported for ui/tests/session.test.mjs.
(function (root) {
  "use strict";

  const KEY = "numera.session";

  /** The saved paths of the open diagrams from a model editor copy, the one in front last. */
  function modelPaths(copy) {
    if (!copy) return [];
    const front = copy.model && copy.path ? [copy.path] : [];
    const others = (copy.others || []).map((o) => o && o.path).filter(Boolean);
    return [...new Set([...others.filter((p) => !front.includes(p)), ...front])];
  }

  /** What to keep: the diagrams and the view. */
  function snapshot(copy, view) {
    return { models: modelPaths(copy), view: view === "model" ? "model" : "notebook" };
  }

  /** The main window's saved place fitted to the screen, or null (layout.js's placeWindow). */
  function mainBounds(saved, area, placeWindow) {
    const b = placeWindow(saved, area, { w: 800, h: 500 });
    return b && Number.isFinite(b.x) ? b : null;
  }

  const api = { modelPaths, snapshot, mainBounds };
  if (typeof module !== "undefined" && module.exports) {
    module.exports = api;
    return;
  }

  const TAURI = root.__TAURI__;
  const read = () => {
    try {
      return JSON.parse(localStorage.getItem(KEY) || "{}") || {};
    } catch {
      return {};
    }
  };
  const write = (s) => {
    try {
      localStorage.setItem(KEY, JSON.stringify({ ...read(), ...s }));
    } catch {}
  };

  let restored = false; // nothing to keep before restore() has reopened the last session
  let last = "";
  function remember() {
    if (!restored) return;
    const copy = root.ModelView?.awayCopy?.() || root.NumeraModelEditor?.copy?.();
    const s = JSON.stringify(snapshot(copy, document.body.dataset.view));
    if (s === last) return;
    last = s;
    write(JSON.parse(s));
  }

  async function restore() {
    const s = read();
    for (const p of s.models || []) {
      try {
        await root.ModelView.open(p);
      } catch {} // moved or deleted since: nothing to reopen
    }
    if ((s.models || []).length && s.view !== "model") root.ModelView.show("notebook");
    restored = true;
    if (TAURI) setInterval(remember, 3000);
  }

  // ---- the main window
  async function placeMain() {
    const w = TAURI.window.getCurrentWindow();
    const s = read();
    const scr = root.screen;
    const area = scr && scr.availWidth ? { x: scr.availLeft || 0, y: scr.availTop || 0, w: scr.availWidth, h: scr.availHeight } : null;
    const saved = root.NumeraLayout && root.NumeraLayout.windowFor("main");
    const b = saved && mainBounds(saved, area, root.NumeraLayout.placeWindow);
    const dpi = TAURI.dpi || TAURI.window;
    try {
      if (b) {
        await w.setSize(new dpi.LogicalSize(b.w, b.h));
        await w.setPosition(new dpi.LogicalPosition(b.x, b.y));
      }
      if (s.maximized) await w.maximize();
    } catch (e) {
      console.warn("could not restore the window's place:", e);
    }
    // from now on, keep it whenever it moves or changes size
    let timer = 0;
    const keep = async () => {
      try {
        if (await w.isMinimized()) return;
        const maximized = await w.isMaximized();
        write({ maximized });
        if (maximized) return; // keep the size to come back to
        const scale = await w.scaleFactor();
        const at = (await w.outerPosition()).toLogical(scale), size = (await w.innerSize()).toLogical(scale);
        root.NumeraLayout.keepWindow("main", { x: Math.round(at.x), y: Math.round(at.y), w: Math.round(size.width), h: Math.round(size.height) });
      } catch {}
    };
    const later = () => {
      clearTimeout(timer);
      timer = setTimeout(keep, 400);
    };
    w.onMoved(later);
    w.onResized(later);
  }
  if (TAURI) placeMain();

  root.NumeraSession = { remember, restore };
})(typeof window !== "undefined" ? window : globalThis);
