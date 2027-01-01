// What the main window passes to plot windows while code runs (app.js, figure-window.js): the
// figure drawnow draws and the clicks ginput waits for, for the window of that figure. The main
// window reads them from the kernel's eval_progress, which hands each drawn figure out once, so it
// relays them: Tauri events in the app, a BroadcastChannel in a browser. Messages:
//   { type: "figure", number, svg }     the figure as the code draws it
//   { type: "click", number, req }      eval_progress's click request (answered with figure_click)
//   { type: "end" }                     the run ended
//   { type: "hello", number }           a plot window opened: the main window sends its figure again
// A plot window's heartbeat in localStorage says it is open (alive); a window that stopped
// beating is taken as closed after 2.5 s, and the main window then draws inline again.
(function (root) {
  "use strict";
  const NAME = "numera-figures";
  const KEY = (n) => `numera-figure-window-${n}`;

  /** The relay: { send(message), close() }; onMessage(message) hears what others send. */
  function open(onMessage) {
    const T = root.__TAURI__;
    if (T?.event) {
      let unlisten = null;
      if (onMessage) T.event.listen(NAME, (e) => onMessage(e.payload)).then((f) => { unlisten = f; });
      return { send: (m) => { T.event.emit(NAME, m).catch(() => {}); }, close: () => unlisten?.() };
    }
    if (typeof BroadcastChannel === "undefined") return { send() {}, close() {} };
    const bc = new BroadcastChannel(NAME);
    if (onMessage) bc.onmessage = (e) => onMessage(e.data);
    return { send: (m) => bc.postMessage(m), close: () => bc.close() };
  }
  function beat(n) {
    if (!n) return;
    try { localStorage.setItem(KEY(n), String(Date.now())); } catch { /* private mode: drawn inline */ }
  }
  function forget(n) {
    try { localStorage.removeItem(KEY(n)); } catch { /* */ }
  }
  function alive(n, now = Date.now()) {
    try { return now - Number(localStorage.getItem(KEY(n)) || 0) < 2500; } catch { return false; }
  }

  root.NumeraFigureRelay = { open, beat, forget, alive };
})(typeof window !== "undefined" ? window : globalThis);
