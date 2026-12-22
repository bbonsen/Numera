// The window layout, remembered per screen: the sidebar's width and tab, the chat panel's
// width, the console's height and the divider between the notebook and the diagram, and
// where the diagram's window and the plot windows were, and how large.
//
// A laptop screen and a large monitor want different sizes, so each screen size
// (`1512x982`) keeps its own layout in localStorage ("numera.layout"). A screen seen for the
// first time starts from the layout used last, fitted to the window. When the window moves
// to another screen, that screen's layout is applied and a "numera-layout" event is sent.
//
// The windows' places (`windows: { model: {x, y, w, h}, figure: … }`, logical px) are kept
// by the windows themselves (`trackWindow`) for the screen they are on; the main window opens
// them there (`windowFor`), fitted to its screen.
//
// Loaded without `defer` in <head> after settings.js, so the sizes are set before the page is
// drawn. The pure helpers are exported for the tests (ui/tests/layout.test.mjs).
(function (root) {
  "use strict";

  const KEY = "numera.layout";
  // layout entry → CSS variable on <html>
  const VARS = { side: "--side-w", chat: "--chat-w", console: "--console-h", split: "--nb-w" };
  // the smallest and largest sizes, and the room the rest of the window needs (px)
  const LIMITS = {
    side: { min: 180, max: 560, rest: 400, along: "w" },
    chat: { min: 260, max: 760, rest: 480, along: "w" },
    console: { min: 80, max: Infinity, rest: 220, along: "h" },
    split: { min: 280, max: Infinity, rest: 420, along: "w" },
  };

  /** The name a screen is remembered by. */
  function screenKey(s) {
    return s && s.width && s.height ? `${Math.round(s.width)}x${Math.round(s.height)}` : "default";
  }

  /** The layout of screen `key`: its own, else the one used last, else an empty one. */
  function pick(all, key) {
    const own = all && all.screens && all.screens[key];
    const last = all && all.screens && all.last && all.screens[all.last];
    const l = own ? { ...own } : last ? { ...last } : {};
    // Settings was a sidebar tab in older versions and is a dialog now: a layout saved then
    // would open the dialog each time the window changed screen
    if (l.tab === "settings") delete l.tab;
    return l;
  }

  /** `all` with `name` set to `value` for screen `key` (which becomes the one used last). */
  function store(all, key, name, value) {
    const screens = { ...((all && all.screens) || {}) };
    const base = screens[key] || pick(all, key);
    screens[key] = { ...base, [name]: value };
    return { screens, last: key };
  }

  /** The sizes of `layout` that fit a window of `w` × `h` px (others are left out). */
  function fit(layout, w, h) {
    const out = {};
    for (const [name, v] of Object.entries(layout)) {
      const lim = LIMITS[name];
      if (!lim) {
        out[name] = v;
        continue;
      }
      const n = parseFloat(v);
      if (!Number.isFinite(n)) continue;
      const room = (lim.along === "w" ? w : h) - lim.rest;
      out[name] = Math.round(Math.max(lim.min, Math.min(n, lim.max, room)));
    }
    return out;
  }

  /**
   * Window bounds `b` ({x, y, w, h}; x and y may be missing) fitted to the screen area `area`
   * ({x, y, w, h}): no larger than it, no smaller than `min`, and inside it. Null without a size.
   */
  function placeWindow(b, area, min = { w: 240, h: 180 }) {
    if (!b || !Number.isFinite(b.w) || !Number.isFinite(b.h)) return null;
    const w = Math.round(Math.max(min.w, area ? Math.min(b.w, area.w) : b.w));
    const h = Math.round(Math.max(min.h, area ? Math.min(b.h, area.h) : b.h));
    if (!Number.isFinite(b.x) || !Number.isFinite(b.y)) return { w, h };
    let x = b.x, y = b.y;
    if (area) {
      x = Math.max(area.x, Math.min(x, area.x + area.w - w));
      y = Math.max(area.y, Math.min(y, area.y + area.h - h));
    }
    return { x: Math.round(x), y: Math.round(y), w, h };
  }

  const api = { screenKey, pick, store, fit, placeWindow, VARS };
  if (typeof module !== "undefined" && module.exports) {
    module.exports = api;
    return;
  }

  // ------------------------------------------------------------ in the page
  const read = () => {
    try {
      const all = JSON.parse(localStorage.getItem(KEY) || "null");
      if (all && all.screens) return all;
    } catch {}
    // the single sizes kept before there was a layout per screen
    const old = {};
    try {
      const px = (k) => parseFloat(localStorage.getItem(k));
      if (px("numera.sidebarWidth")) old.side = px("numera.sidebarWidth");
      if (px("numera.chatWidth")) old.chat = px("numera.chatWidth");
      if (px("numera.consoleHeight")) old.console = px("numera.consoleHeight");
      const tab = localStorage.getItem("numera.tab");
      if (tab) old.tab = tab;
    } catch {}
    return Object.keys(old).length ? { screens: { old }, last: "old" } : { screens: {} };
  };
  let all = read();
  let key = screenKey(root.screen);

  /** The current screen's layout, fitted to the window. */
  function current() {
    return fit(pick(all, key), root.innerWidth || 1200, root.innerHeight || 800);
  }

  function apply() {
    const l = current();
    const style = document.documentElement.style;
    const keepConsole = root.NumeraSettings ? root.NumeraSettings.get("rememberConsole") !== false : true;
    for (const [name, prop] of Object.entries(VARS)) {
      if (name === "console" && !keepConsole) continue;
      if (l[name] != null) style.setProperty(prop, l[name] + "px");
      else style.removeProperty(prop);
    }
  }

  /** Remember `value` (a number of px, or a tab name) as `name` for the current screen. */
  function set(name, value) {
    if (VARS[name]) value = parseFloat(value);
    all = store(read(), key, name, value); // read again: other windows write here too
    try {
      localStorage.setItem(KEY, JSON.stringify(all));
    } catch {}
  }

  /** The current screen's `name` (px for sizes), or undefined. */
  function get(name) {
    return current()[name];
  }

  /** Remember the size a CSS variable has now (after dragging a divider). */
  function keep(name) {
    const v = getComputedStyle(document.documentElement).getPropertyValue(VARS[name]).trim();
    if (v) set(name, v);
  }

  // the window moved to another screen (a resize or move event, or coming back into view)
  function check() {
    const k = screenKey(root.screen);
    if (k === key) return;
    key = k;
    apply();
    root.dispatchEvent(new CustomEvent("numera-layout", { detail: { screen: k } }));
    root.dispatchEvent(new Event("resize"));
  }
  root.addEventListener("resize", check);
  root.addEventListener("focus", check);
  try {
    const tauriWin = root.__TAURI__ && root.__TAURI__.window && root.__TAURI__.window.getCurrentWindow();
    tauriWin && tauriWin.onMoved && tauriWin.onMoved(() => setTimeout(check, 50));
  } catch {}

  // ------------------------------------------------------------ other windows
  /** The part of this window's screen that windows may use, in logical px. */
  function area() {
    const s = root.screen;
    if (!s || !s.availWidth) return null;
    return { x: s.availLeft || 0, y: s.availTop || 0, w: s.availWidth, h: s.availHeight };
  }

  /** Where a window of `kind` ("model", "figure") was on this screen, fitted to it, or null. */
  function windowFor(kind) {
    const l = pick(read(), screenKey(root.screen));
    return placeWindow(l.windows && l.windows[kind], area());
  }

  /** Remember this window as the place of windows of `kind`, for the screen it is on. */
  function keepWindow(kind, b) {
    const k = screenKey(root.screen);
    const now = read();
    const windows = { ...(pick(now, k).windows || {}), [kind]: b };
    all = store(now, k, "windows", windows);
    try {
      localStorage.setItem(KEY, JSON.stringify(all));
    } catch {}
  }

  /** Keep this window's place and size as `kind` whenever it is moved or resized. */
  function trackWindow(kind) {
    let timer = 0;
    const save = async () => {
      try {
        const w = root.__TAURI__ && root.__TAURI__.window && root.__TAURI__.window.getCurrentWindow();
        if (w) {
          const scale = await w.scaleFactor();
          const at = (await w.outerPosition()).toLogical(scale), size = (await w.innerSize()).toLogical(scale);
          if (await w.isMinimized()) return;
          keepWindow(kind, { x: Math.round(at.x), y: Math.round(at.y), w: Math.round(size.width), h: Math.round(size.height) });
        } else {
          keepWindow(kind, { x: root.screenX, y: root.screenY, w: root.innerWidth, h: root.innerHeight });
        }
      } catch {}
    };
    const later = () => {
      clearTimeout(timer);
      timer = setTimeout(save, 400);
    };
    try {
      const w = root.__TAURI__ && root.__TAURI__.window && root.__TAURI__.window.getCurrentWindow();
      if (w) {
        w.onMoved(later);
        w.onResized(later);
        return;
      }
    } catch {}
    // a browser tells of a resize but not of a move: the place is taken then and on leaving
    root.addEventListener("resize", later);
    root.addEventListener("pagehide", save);
  }

  apply();
  root.NumeraLayout = { get, set, keep, apply, screen: () => key, windowFor, keepWindow, trackWindow, ...api };
})(typeof window !== "undefined" ? window : globalThis);
