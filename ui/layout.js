// The window layout, remembered per screen: the sidebar's width and tab, the chat panel's
// width, the console's height and the divider between the notebook and the diagram.
//
// A laptop screen and a large monitor want different sizes, so each screen size
// (`1512x982`) keeps its own layout in localStorage ("numera.layout"). A screen seen for the
// first time starts from the layout used last, fitted to the window. When the window moves
// to another screen, that screen's layout is applied and a "numera-layout" event is sent.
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
    if (own) return { ...own };
    const last = all && all.screens && all.last && all.screens[all.last];
    return last ? { ...last } : {};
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

  const api = { screenKey, pick, store, fit, VARS };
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
    all = store(all, key, name, value);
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

  apply();
  root.NumeraLayout = { get, set, keep, apply, screen: () => key, ...api };
})(typeof window !== "undefined" ? window : globalThis);
