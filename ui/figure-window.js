// A plot in its own window (figure.html?id=<figure id>&number=<figure number>). The kernel keeps
// the figure, so this page only needs its id; zoom, pan and hover work as in the notebook
// (figures.js). While code runs, the window shows what drawnow draws of its figure and takes the
// clicks ginput and gtext wait for, relayed by the main window (figure-relay.js); id 0 is a window
// opened for a figure that so far exists only in the running code. Its heartbeat tells the main
// window that this figure has a window of its own.
"use strict";

(() => {
  const TAURI = window.__TAURI__;
  const params = new URLSearchParams(location.search);

  async function call(cmd, args) {
    if (TAURI) return TAURI.core.invoke("kernel", { cmd, args });
    const r = await fetch(`/api/${cmd}`, {
      method: "POST",
      headers: { "Content-Type": "application/json", "X-Numera-Token": params.get("token") || "" },
      body: JSON.stringify(args),
    });
    const j = await r.json();
    if (!r.ok) throw j.error || `request failed (${r.status})`;
    return j;
  }

  async function show(id) {
    params.set("id", id); // so a reload shows this figure again
    if (!id) {
      history.replaceState(null, "", `?${params}`);
      const host = Object.assign(document.createElement("div"), { id: "figure", className: "figure-wait", textContent: "The plot appears as the code draws it…" });
      document.getElementById("figure").replaceWith(host);
      return;
    }
    history.replaceState(null, "", `?${params}`);
    // a fresh host, so nothing of the previous figure's handlers stays behind
    const host = document.createElement("div");
    host.id = "figure";
    try {
      host.innerHTML = (await call("figure_svg", { id, theme: document.documentElement.dataset.theme })).svg; // produced by Numera's own SVG renderer
      document.getElementById("figure").replaceWith(host);
      Figures.attach(host, id, call, null, { inWindow: true, name: (params.get("title") || "figure").split(" — ").pop() });
    } catch (e) {
      host.className = "figure-error";
      host.textContent = String(e);
      document.getElementById("figure").replaceWith(host);
    }
  }

  // ------------------------------------------------------------ while code runs
  // the figure this window shows (the same window may later show another figure's plot); the
  // main window relays what the running code draws of it and the clicks it waits for
  const Relay = window.NumeraFigureRelay;
  let number = Number(params.get("number")) || 0;
  function drawLive(svg) {
    // a picture of the figure as the code draws it; zoom and hover come back with the run's result
    const host = Object.assign(document.createElement("div"), { id: "figure", className: "figure-live" });
    host.innerHTML = svg; // produced by Numera's own SVG renderer
    document.getElementById("figure").replaceWith(host);
  }
  const relay = Relay.open((m) => {
    if (!m) return;
    if (m.type === "end") return Figures.endClicks(true);
    if (!number || m.number !== number) return;
    if (m.type === "figure") drawLive(m.svg);
    else if (m.type === "click") Figures.askClicks(m.req, call, () => call("interrupt", {}).catch(() => {}));
  });
  Relay.beat(number);
  setInterval(() => Relay.beat(number), 1000);
  window.addEventListener("pagehide", () => Relay.forget(number));
  // the main window sends this figure again, and a click request it waits for
  relay.send({ type: "hello", number });

  document.title = params.get("title") || "Figure";
  // a plot window moved or resized is where the next ones open, on this screen
  window.NumeraLayout?.trackWindow("figure");
  show(Number(params.get("id")));
  // the cell was run again: the same window shows its new plot
  // (listening on this window only: `event.listen` also hears what is sent to other plot windows)
  TAURI?.webviewWindow.getCurrentWebviewWindow().listen("show-figure", (e) => {
    const p = typeof e.payload === "object" && e.payload ? e.payload : { id: e.payload };
    if (p.number != null && p.number !== number) {
      Relay.forget(number);
      number = Number(p.number) || 0;
      params.set("number", number);
      Relay.beat(number);
    }
    show(Number(p.id));
  });
})();
