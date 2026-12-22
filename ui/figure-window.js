// A plot in its own window (figure.html?id=<figure id>). The kernel keeps the figure, so this
// page only needs its id; zoom, pan and hover work as in the notebook (figures.js).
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

  document.title = params.get("title") || "Figure";
  // a plot window moved or resized is where the next ones open, on this screen
  window.NumeraLayout?.trackWindow("figure");
  show(Number(params.get("id")));
  // the cell was run again: the same window shows its new plot
  // (listening on this window only: `event.listen` also hears what is sent to other plot windows)
  TAURI?.webviewWindow.getCurrentWebviewWindow().listen("show-figure", (e) => show(e.payload));
})();
