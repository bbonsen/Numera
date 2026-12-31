// Interactive figures: hover readout, zoom, pan and reset on 2-D axes.
//
// Numera's renderer ends every cartesian plot area with an invisible
// <rect class="nm-axes" data-path data-time="xkind ykind" data-axes="x0 x1 y0 y1 xlog ylog yrev">,
// its data mapping in axis units (log10 on a log axis). From it the mouse maps to data
// values; on a datetime or duration axis (seconds) the readout shows dates or hh:mm:ss,
// on a map (kinds "lon" and "lat" or "mercator") latitude and longitude in degrees.
// Zooming and panning ask the kernel to draw the figure again with new limits
// (`figure_view`), so ticks, labels and clipping stay right; stacked panels such as a
// Bode diagram share their x axis there. The readout asks for the nearest data point
// (`figure_pick`).
//
//   hover            value under the cursor, snapped to the nearest data point
//   drag             zoom to the box drawn (the box-zoom button, on by default) or pan (off)
//   shift + drag     the other one: pan in box mode, a zoom box in pan mode
//   ctrl/⌘ + wheel   zoom at the cursor (trackpad pinch too); with alt only x, with shift only y
//   double-click     one step back: the limits before the last box or button zoom; with none
//                    left, the limits the plot was drawn with (the reset button goes there at once)
//   drag on 3-D      turn the view (azimuth, elevation); `view(az, el)` sets it in code. A 3-D
//                    plot has no zoom box: its x, y and z limits are set in the edit dialog
//
// The zoom-direction button cycles both axes → x only → y only (remembered); it applies to the
// zoom buttons, the wheel and the zoom box.
// An icon bar (on hover inline, always shown in a plot window) zooms in and out, resets the
// view, switches the grid, edits titles, labels, line styles, marker sizes and axis limits, copies the plot as an
// image and saves it (PNG, SVG, PDF) or its data (CSV).
//
// ginput and gtext: while the running code waits for clicks, `askClicks` shows its figure over the
// window and sends the points back (`figure_click`); Enter ends early, Esc stops the run.
"use strict";

const Figures = (() => {
  // line icons in the style of the main toolbar (24 × 24, stroked)
  const ICONS = {
    zoomin: '<circle cx="10.5" cy="10.5" r="6.5"/><path d="M15.5 15.5 20.5 20.5M10.5 7.5v6M7.5 10.5h6"/>',
    zoomout: '<circle cx="10.5" cy="10.5" r="6.5"/><path d="M15.5 15.5 20.5 20.5M7.5 10.5h6"/>',
    zoomxy: '<path d="M12 3.5v17M3.5 12h17M9 6.5l3-3 3 3M9 17.5l3 3 3-3M6.5 9l-3 3 3 3M17.5 9l3 3-3 3"/>',
    zoomx: '<path d="M3.5 12h17M6.5 9l-3 3 3 3M17.5 9l3 3-3 3M3.5 5v14M20.5 5v14" />',
    zoomy: '<path d="M12 3.5v17M9 6.5l3-3 3 3M9 17.5l3 3 3-3M5 3.5h14M5 20.5h14" />',
    box: '<path d="M4 9V4h5M15 4h5v5M20 15v5h-5M9 20H4v-5"/><path d="M9 9h6v6H9z" stroke-dasharray="2 2"/>',
    reset: '<path d="M3.5 12a8.5 8.5 0 1 0 2.6-6.1L3.5 8.5"/><path d="M3.5 3.5v5h5"/>',
    grid: '<rect x="3.5" y="3.5" width="17" height="17" rx="2"/><path d="M3.5 9.2h17M3.5 14.8h17M9.2 3.5v17M14.8 3.5v17"/>',
    edit: '<path d="M4 20h4L19 9a2.1 2.1 0 0 0-4-4L4 16z"/><path d="M13.5 6.5l4 4"/>',
    copy: '<rect x="8.5" y="8.5" width="12" height="12" rx="2"/><path d="M15.5 8.5v-3a2 2 0 0 0-2-2h-8a2 2 0 0 0-2 2v8a2 2 0 0 0 2 2h3"/>',
    save: '<path d="M19 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h11l5 5v11a2 2 0 0 1-2 2z"/><path d="M17 21v-7H7v7M7 3v4h8"/>',
    data: '<rect x="3.5" y="4.5" width="17" height="15" rx="2"/><path d="M3.5 9.5h17M3.5 14.5h17M9.5 9.5v10"/>',
    help: '<circle cx="12" cy="12" r="9"/><path d="M9.2 9.3a2.9 2.9 0 0 1 5.6.9c0 1.9-2.8 2.6-2.8 4"/><path d="M12 17.3h.01" stroke-width="2.6"/>',
  };
  const AXIS_NAME = { xy: "Zoom both axes", x: "Zoom the x axis only", y: "Zoom the y axis only" };
  const NEXT_AXIS = { xy: "x", x: "y", y: "xy" };
  let zoomAxis = "xy";
  // what a plain drag on 2-D axes does: draw a zoom box (true) or pan; shared and remembered
  let boxDrag = true;
  try { boxDrag = localStorage.getItem("numera.plotDrag") !== "pan"; } catch {}
  try { zoomAxis = AXIS_NAME[localStorage.getItem("numera.plotZoomAxis")] ? localStorage.getItem("numera.plotZoomAxis") : "xy"; } catch {}
  const icon = (name) => `<svg class="icon" viewBox="0 0 24 24" aria-hidden="true">${ICONS[name]}</svg>`;

  const say = (msg, isError = false) => {
    if (typeof window.toast === "function") return window.toast(msg, isError);
    const t = document.createElement("div");
    t.className = "toast" + (isError ? " error" : "");
    t.textContent = msg;
    document.body.appendChild(t);
    setTimeout(() => t.remove(), isError ? 5000 : 2200);
  };
  async function pickPath(name, filters) {
    const T = window.__TAURI__;
    if (T?.dialog) return T.dialog.save({ defaultPath: name, filters });
    return prompt("Save to path:", name);
  }
  const fileStem = (s) => (s || "figure").replace(/[\\/:*?"<>|]+/g, "").replace(/\s+/g, " ").trim() || "figure";
  const fmt = (v) => {
    if (!isFinite(v)) return String(v);
    const a = Math.abs(v);
    if (a !== 0 && (a >= 1e5 || a < 1e-3)) return v.toExponential(3);
    return String(Number(v.toPrecision(5)));
  };

  function readAxes(rect) {
    const [x0, x1, y0, y1, xlog, ylog, yrev] = rect.dataset.axes.split(" ").map(Number);
    const [xtime, ytime] = (rect.dataset.time || "- -").split(" ");
    return { path: rect.dataset.path, x0, x1, y0, y1, xlog: !!xlog, ylog: !!ylog, yrev: !!yrev, xtime, ytime, box: rect.getBoundingClientRect() };
  }

  // a value on an axis of the given kind: seconds as a date or hh:mm:ss, else a number
  const pad = (n, w = 2) => String(n).padStart(w, "0");
  // maps: x is the longitude, y the latitude or its Mercator projection (degrees)
  const degrees = (v, hemis) => `${Math.abs(v).toFixed(3).replace(/\.?0+$/, "")}°${v > 0 ? hemis[0] : v < 0 ? hemis[1] : ""}`;
  const fmtAs = (kind, v) => {
    if (!isFinite(v) || kind === "-" || !kind) return fmt(v);
    if (kind === "lon") return degrees(v, "EW");
    if (kind === "lat") return degrees(v, "NS");
    if (kind === "mercator") return degrees((Math.atan(Math.sinh((v * Math.PI) / 180)) * 180) / Math.PI, "NS");
    if (kind === "datetime") {
      const d = new Date(Math.round(v * 1000));
      const date = `${d.getUTCFullYear()}-${pad(d.getUTCMonth() + 1)}-${pad(d.getUTCDate())}`;
      const secs = d.getUTCSeconds() + d.getUTCMilliseconds() / 1000;
      return `${date} ${pad(d.getUTCHours())}:${pad(d.getUTCMinutes())}` + (secs ? `:${pad(Math.floor(secs))}` : "");
    }
    const s = Math.abs(v);
    const h = Math.floor(s / 3600), m = Math.floor((s % 3600) / 60), r = s % 60;
    return `${v < 0 ? "-" : ""}${pad(h)}:${pad(m)}:${r % 1 ? r.toFixed(1).padStart(4, "0") : pad(r)}`;
  };

  // "x = …   y = …", or "lat, lon" on a map; a category's name in place of its position
  const readout = (ax, x, y, xname, yname) =>
    ax.xtime === "lon"
      ? `${fmtAs(ax.ytime, y)}, ${fmtAs("lon", x)}`
      : `${xname ?? `x = ${fmtAs(ax.xtime, x)}`}   ${yname ?? `y = ${fmtAs(ax.ytime, y)}`}`;

  // the axes under a client point, if any
  function axesAt(root, cx, cy) {
    for (const r of root.querySelectorAll("rect.nm-axes")) {
      const b = r.getBoundingClientRect();
      if (cx >= b.left && cx <= b.right && cy >= b.top && cy <= b.bottom) return readAxes(r);
    }
    return null;
  }

  // the 3-D plot under a client point, if any
  function rotorAt(root, cx, cy) {
    for (const r of root.querySelectorAll("rect.nm-3d")) {
      const b = r.getBoundingClientRect();
      if (cx >= b.left && cx <= b.right && cy >= b.top && cy <= b.bottom) {
        const [az, el] = r.dataset.view.split(" ").map(Number);
        return { path: r.dataset.path, az, el };
      }
    }
    return null;
  }

  // client point -> axis units, and back
  function toAxis(ax, cx, cy) {
    const fx = (cx - ax.box.left) / ax.box.width;
    const fy = (cy - ax.box.top) / ax.box.height;
    return { X: ax.x0 + fx * (ax.x1 - ax.x0), Y: ax.yrev ? ax.y0 + fy * (ax.y1 - ax.y0) : ax.y1 - fy * (ax.y1 - ax.y0) };
  }
  function toClient(ax, X, Y) {
    const fx = (X - ax.x0) / (ax.x1 - ax.x0);
    const fy = (Y - ax.y0) / (ax.y1 - ax.y0);
    return { cx: ax.box.left + fx * ax.box.width, cy: ax.yrev ? ax.box.top + fy * ax.box.height : ax.box.bottom - fy * ax.box.height };
  }
  const dataX = (ax, X) => (ax.xlog ? 10 ** X : X);
  const dataY = (ax, Y) => (ax.ylog ? 10 ** Y : Y);
  const axisX = (ax, x) => (ax.xlog ? Math.log10(x) : x);
  const axisY = (ax, y) => (ax.ylog ? Math.log10(y) : y);

  // Make `host` (an element whose innerHTML is the figure's SVG) interactive.
  // `onSvg(svg)` hears about every redraw, so the cell can keep the zoomed figure.
  // `opts.inWindow`: the plot has a window of its own, so the icon bar is always shown;
  // `opts.name`: the file name the save dialogs offer.
  function attach(host, id, call, onSvg, opts = {}) {
    if (!id) return;
    const axes2d = !!host.querySelector("rect.nm-axes");
    const axes3d = !!host.querySelector("rect.nm-3d");
    const plot = axes2d || axes3d;
    host.classList.add("nm-figure");
    if (opts.inWindow) host.classList.add("in-window");
    host.title = "";
    const svgHost = document.createElement("div");
    svgHost.className = "nm-figure-svg";
    svgHost.innerHTML = host.innerHTML;
    host.innerHTML = "";
    host.appendChild(svgHost);
    const tip = el("div", "nm-tip");
    const dot = el("div", "nm-dot");
    const band = el("div", "nm-band");
    const tools = el("div", "nm-tools");
    tools.setAttribute("role", "toolbar");
    tools.setAttribute("aria-label", "Plot tools");
    const button = (name, title, fn, cls = "") => {
      const b = el("button", `nm-tool ${cls}`.trim());
      b.type = "button";
      b.title = title;
      b.setAttribute("aria-label", title.replace(/ \(.*\)$/, ""));
      b.dataset.tool = name;
      b.innerHTML = icon(name);
      b.addEventListener("click", (e) => { e.stopPropagation(); fn(b); });
      tools.appendChild(b);
      return b;
    };
    const gap = () => tools.appendChild(el("span", "nm-sep"));
    let showZoomAxis = () => {}; // set when the zoom-direction button exists
    let showBoxDrag = () => {}; // set when the box-zoom button exists
    if (axes2d) {
      button("zoomin", "Zoom in", () => zoomBy(0.6));
      button("zoomout", "Zoom out", () => zoomBy(1 / 0.6));
      const ab = button("zoomxy", "", () => setZoomAxis(NEXT_AXIS[zoomAxis]));
      showZoomAxis = () => {
        ab.innerHTML = icon(`zoom${zoomAxis}`);
        ab.title = `${AXIS_NAME[zoomAxis]} (click to change)`;
        ab.setAttribute("aria-label", AXIS_NAME[zoomAxis]);
        ab.classList.toggle("on", zoomAxis !== "xy");
      };
      showZoomAxis();
      const bb = button("box", "", () => setBoxDrag(!boxDrag));
      showBoxDrag = () => {
        bb.title = boxDrag ? "Drag zooms to a box; Shift+drag pans (click to drag to pan instead)" : "Drag pans; Shift+drag zooms to a box (click to drag to zoom instead)";
        bb.setAttribute("aria-label", "Drag to zoom to a box");
        bb.setAttribute("aria-pressed", String(boxDrag));
        bb.classList.toggle("on", boxDrag);
        host.classList.toggle("box-drag", boxDrag);
      };
      showBoxDrag();
    }
    if (plot) button("reset", "Reset the view to the limits the plot was drawn with (double-click steps back one zoom)", () => doReset(), "nm-reset");
    if (plot) gap();
    if (axes2d) button("grid", "Grid on or off", () => toggleGrid());
    if (plot) button("edit", "Edit title, labels, lines, marker sizes, limits, ticks and grid", () => editDialog());
    if (plot) gap();
    button("copy", "Copy the plot as an image", () => copyImage());
    button("save", "Save the plot as PNG, SVG or PDF", () => saveImage());
    if (axes2d) button("data", "Export the plotted data as CSV", () => saveData());
    if (plot) {
      const help = el("span", "nm-help");
      help.innerHTML = icon("help");
      help.title = axes2d
        ? "Drag to zoom to a box, or to pan with the box-zoom button off (Shift+drag does the other) · Ctrl/⌘+scroll or pinch to zoom (add Alt for x only, Shift for y only) · double-click to step back one zoom · reset button to go back to the start"
        : "Drag to turn the 3-D view · double-click to reset · set x, y and z limits with the pencil";
      tools.appendChild(help);
    }
    host.append(tip, dot, band, tools);
    let lastPath = null; // the axes the pointer was on last: the zoom buttons zoom those

    const redraw = (svg) => {
      svgHost.innerHTML = svg;
      onSvg && onSvg(svg);
    };

    // the app's theme changed: the kernel draws the plot again in it (as zoomed). A plot the
    // kernel no longer has keeps its colours and is shown inverted (style.css).
    window.addEventListener("numera-theme", function retheme(e) {
      if (!host.isConnected) return window.removeEventListener("numera-theme", retheme);
      call("figure_svg", { id, theme: e.detail }).then((r) => host.isConnected && redraw(r.svg)).catch(() => {});
    });

    // which axes zooming changes: "xy", "x" or "y" (shared by every plot, remembered)
    function setZoomAxis(a) {
      zoomAxis = a;
      try { localStorage.setItem("numera.plotZoomAxis", a); } catch {}
      document.dispatchEvent(new CustomEvent("numera-zoom-axis"));
    }
    document.addEventListener("numera-zoom-axis", function update() {
      if (!host.isConnected) return document.removeEventListener("numera-zoom-axis", update);
      showZoomAxis();
      showBoxDrag();
    });
    function setBoxDrag(on) {
      boxDrag = on;
      try { localStorage.setItem("numera.plotDrag", on ? "box" : "pan"); } catch {}
      document.dispatchEvent(new CustomEvent("numera-zoom-axis"));
    }

    // one step back per zoom: the limits each box or button zoom started from
    const history = zoomHistory();
    const limitsOf = (ax) => ({
      path: ax.path,
      xlim: [dataX(ax, ax.x0), dataX(ax, ax.x1)],
      ylim: [dataY(ax, Math.min(ax.y0, ax.y1)), dataY(ax, Math.max(ax.y0, ax.y1))],
    });
    function stepBack() {
      const last = history.pop();
      if (!last) return doReset();
      view(last);
    }

    // zoom by `k` around (X, Y) in axis units, on the axes `along` allows
    function zoomAt(ax, k, X, Y, along) {
      const kx = along === "y" ? 1 : k, ky = along === "x" ? 1 : k;
      const [ya, yb] = [Math.min(ax.y0, ax.y1), Math.max(ax.y0, ax.y1)];
      setView(ax, X + (ax.x0 - X) * kx, X + (ax.x1 - X) * kx, Y + (ya - Y) * ky, Y + (yb - Y) * ky);
    }

    function zoomBy(k) {
      const rects = [...svgHost.querySelectorAll("rect.nm-axes")];
      const r = rects.find((x) => x.dataset.path === lastPath) || rects[0];
      if (!r) return;
      const ax = readAxes(r);
      history.push(limitsOf(ax));
      zoomAt(ax, k, (ax.x0 + ax.x1) / 2, (ax.y0 + ax.y1) / 2, zoomAxis);
    }

    async function toggleGrid() {
      try {
        const p = await call("figure_props", { id });
        const on = !p.panels.every((q) => q.grid);
        redraw((await call("figure_edit", { id, panels: p.panels.map((q) => ({ path: q.path, grid: on })) })).svg);
      } catch (e) {
        say(String(e), true);
      }
    }

    function imageBlob() {
      return call("figure_image", { id, format: "png", scale: 2 }).then((r) => {
        const bin = atob(r.base64);
        const bytes = new Uint8Array(bin.length);
        for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
        return new Blob([bytes], { type: "image/png" });
      });
    }
    async function copyImage() {
      try {
        if (!navigator.clipboard?.write || typeof ClipboardItem === "undefined") throw "this browser cannot copy images; use Save instead";
        // the promise keeps the click's permission while the kernel draws the PNG
        await navigator.clipboard.write([new ClipboardItem({ "image/png": imageBlob() })]);
        say("Plot copied to the clipboard");
      } catch (e) {
        say(`Cannot copy the plot: ${e}`, true);
      }
    }
    async function saveImage() {
      const filters = [
        { name: "PNG image", extensions: ["png"] },
        { name: "SVG drawing", extensions: ["svg"] },
        { name: "PDF document", extensions: ["pdf"] },
      ];
      let path = await pickPath(`${fileStem(opts.name)}.png`, filters);
      if (!path) return;
      if (!/\.(png|svg|pdf)$/i.test(path)) path += ".png";
      try {
        await call("figure_save", { id, path });
        say(`Saved ${path.split(/[\\/]/).pop()}`);
      } catch (e) {
        say(String(e), true);
      }
    }
    async function saveData() {
      let path = await pickPath(`${fileStem(opts.name)}.csv`, [{ name: "CSV table", extensions: ["csv"] }]);
      if (!path) return;
      if (!/\.(csv|txt)$/i.test(path)) path += ".csv";
      try {
        await call("figure_data", { id, path });
        say(`Saved ${path.split(/[\\/]/).pop()}`);
      } catch (e) {
        say(String(e), true);
      }
    }

    // the limits of one panel of the edit dialog, as figure_edit takes them
    function readLimits(q, f) {
      const out = {};
      for (const a of limitAxes(q)) {
        const l = limitsFrom(axisName(a, q), f.querySelector(`[name="${a}min"]`).value, f.querySelector(`[name="${a}max"]`).value);
        // only limits that were changed: an untouched zoom stays a zoom the reset undoes
        const lim = axisField(q, a, "lim");
        const shown = lim ? limitsFrom(a, limitText(lim, 0), limitText(lim, 1)) : null;
        if (JSON.stringify(l) !== JSON.stringify(shown)) out[a + "lim"] = l;
      }
      // ticks, only those changed
      for (const a of tickAxes(q)) {
        const input = f.querySelector(`[name="${a}ticks"]`);
        const t = ticksFrom(axisName(a, q), input.value);
        if (JSON.stringify(t) !== JSON.stringify(ticksFrom(a, ticksText(axisField(q, a, "ticks"))))) out[a + "ticks"] = t;
      }
      return out;
    }
    // the axes whose ticks the dialog edits (not date and time axes)
    const tickAxes = (q) => (q.ticks ? ["x", ...(q.yy ? ySides(q) : ["y"])].filter((a) => !axisField(q, a, "time")) : []);

    async function editDialog() {
      let p;
      try {
        p = await call("figure_props", { id });
      } catch (e) {
        return say(String(e), true);
      }
      if (!p.panels.length) return say("This figure has nothing to edit", true);
      const d = el("dialog", "nm-dialog");
      const escAttr = (s) => String(s).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);
      const DASHES = [["solid", "Solid"], ["dashed", "Dashed"], ["dotted", "Dotted"], ["dashdot", "Dash-dot"], ["none", "No line"]];
      const MARKERS = [["", "None"], ["o", "Circle"], ["s", "Square"], ["d", "Diamond"], ["^", "Triangle"], ["v", "Triangle down"], ["+", "Plus"], ["x", "Cross"], ["*", "Star"], [".", "Point"]];
      const opt = (list, cur) => list.map(([v, l]) => `<option value="${v}"${v === cur ? " selected" : ""}>${l}</option>`).join("");
      // the y labels: one, or the left side's and the right side's of a two-axis plot
      const yLabels = (q) => (q.yy ? (q.yy.right ? [["y2", "y left"], ["y", "y right"]] : [["y", "y left"], ["y2", "y right"]]) : [["y", "y"]]);
      const panelHtml = (q, i) => `
        <fieldset data-panel="${i}"${i ? " hidden" : ""}>
          <label>Title <input name="title" value="${escAttr(q.title)}"></label>
          <label>x label <input name="xlabel" value="${escAttr(q.xlabel)}"></label>
          ${yLabels(q).map(([a, name]) => `<label>${name} label <input name="${a}label" value="${escAttr(axisField(q, a, "label"))}"></label>`).join("")}
          <label class="check"><input type="checkbox" name="grid"${q.grid ? " checked" : ""}> Grid</label>
          ${limitAxes(q).length ? `<div class="nm-limits" role="group" aria-label="Axis limits">
            <span>Limits</span><span>min</span><span>max</span><span></span>
            ${limitAxes(q).map((a, k) => `
              <span${a === "c" ? ' title="The range the colormap spans (clim)"' : ""}>${axisName(a, q)}</span>
              <input type="number" step="any" name="${a}min" placeholder="auto" aria-label="${axisName(a, q)} minimum" value="${limitText(axisField(q, a, "lim"), 0)}">
              <input type="number" step="any" name="${a}max" placeholder="auto" aria-label="${axisName(a, q)} maximum" value="${limitText(axisField(q, a, "lim"), 1)}">
              ${k === 0 ? `<button type="button" data-act="auto" title="Clear the limits: the axes follow the data">Auto</button>` : "<span></span>"}`).join("")}
          </div>` : ""}
          ${tickAxes(q).map((a) => `<label title="Tick values, such as 0, 5, 10; empty: automatic; none: no ticks">${axisName(a, q)} ticks <input name="${a}ticks" placeholder="auto" value="${escAttr(ticksText(axisField(q, a, "ticks")))}"></label>`).join("")}
          ${q.series.length ? `<label>Marker size <input type="number" name="msize-all" min="0.5" max="100" step="any" placeholder="all lines" title="Sets the marker size of every line of this plot"></label>
          <table class="nm-lines"><thead><tr><th>Line</th><th>Colour</th><th>Width</th><th>Style</th><th>Marker</th><th>Size</th></tr></thead><tbody>
            ${q.series.map((s) => `<tr>
              <td class="name" title="${escAttr(s.label)}">${escAttr(s.label)}</td>
              <td><input type="color" name="color" value="${escAttr(s.color)}"></td>
              <td><input type="number" name="width" min="0.25" max="20" step="any" value="${s.width}"></td>
              <td><select name="dash">${opt(DASHES, s.dash)}</select></td>
              <td><select name="marker">${opt(MARKERS, s.marker)}</select></td>
              <td><input type="number" name="msize" min="0.5" max="100" step="any" value="${s.msize}" title="Marker size in points (6 is the default)"></td></tr>`).join("")}
          </tbody></table>` : ""}
        </fieldset>`;
      d.innerHTML = `
        <form method="dialog">
          <h3>Edit plot</h3>
          ${p.stacked ? `<label>Figure title <input name="figtitle" value="${escAttr(p.title)}"></label>` : ""}
          ${p.panels.length > 1 ? `<label>Panel <select name="panel">${p.panels.map((q, i) => `<option value="${i}">${i + 1}${q.title ? `: ${escAttr(q.title)}` : ""}</option>`).join("")}</select></label>` : ""}
          ${p.panels.map(panelHtml).join("")}
          <p class="nm-dialog-error" role="alert" hidden></p>
          <div class="nm-dialog-buttons"><button value="cancel" type="button" data-act="cancel">Cancel</button><button value="ok" class="primary">Apply</button></div>
        </form>`;
      document.body.appendChild(d);
      const form = d.querySelector("form");
      form.elements.panel?.addEventListener("change", (e) => d.querySelectorAll("fieldset[data-panel]").forEach((f) => (f.hidden = f.dataset.panel !== e.target.value)));
      d.querySelector('[data-act="cancel"]').addEventListener("click", () => d.close());
      d.querySelectorAll('[data-act="auto"]').forEach((b) =>
        b.addEventListener("click", () => b.closest("fieldset").querySelectorAll(".nm-limits input").forEach((i) => (i.value = ""))),
      );
      d.querySelectorAll('[name="msize-all"]').forEach((all) =>
        all.addEventListener("input", () => {
          if (Number(all.value) > 0) all.closest("fieldset").querySelectorAll('[name="msize"]').forEach((i) => (i.value = all.value));
        }),
      );
      // limits are checked before the dialog closes, so a mistake can be fixed in place
      form.addEventListener("submit", (ev) => {
        try {
          p.panels.forEach((q, i) => {
            try {
              readLimits(q, d.querySelector(`fieldset[data-panel="${i}"]`));
            } catch (e) {
              throw new Error(p.panels.length > 1 ? `Panel ${i + 1}: ${e.message}` : e.message);
            }
          });
        } catch (e) {
          // a toast would sit under the modal dialog: say it inside
          ev.preventDefault();
          const msg = d.querySelector(".nm-dialog-error");
          msg.textContent = e.message;
          msg.hidden = false;
        }
      });
      d.addEventListener("close", async () => {
        const ok = d.returnValue === "ok";
        if (ok) {
          const panels = p.panels.map((q, i) => {
            const f = d.querySelector(`fieldset[data-panel="${i}"]`);
            const v = (n) => f.querySelector(`[name="${n}"]`).value;
            const { y2lim, y2ticks, ...own } = readLimits(q, f);
            const yy = q.yy ? { ylabel: v("y2label"), ...(y2lim !== undefined && { ylim: y2lim }), ...(y2ticks !== undefined && { yticks: y2ticks }) } : undefined;
            return {
              path: q.path,
              ...own,
              ...(yy && { yy }),
              title: v("title"),
              xlabel: v("xlabel"),
              ylabel: v("ylabel"),
              grid: f.querySelector('[name="grid"]').checked,
              series: [...f.querySelectorAll("tbody tr")].map((tr) => ({
                color: tr.querySelector('[name="color"]').value,
                width: Number(tr.querySelector('[name="width"]').value) || 1.8,
                dash: tr.querySelector('[name="dash"]').value,
                marker: tr.querySelector('[name="marker"]').value,
                msize: Number(tr.querySelector('[name="msize"]').value) || 6,
              })),
            };
          });
          try {
            const args = { id, panels };
            if (p.stacked) args.title = form.elements.figtitle.value;
            redraw((await call("figure_edit", args)).svg);
            // limits set here are the new starting point: earlier zoom steps no longer apply
            if (panels.some((q) => "xlim" in q || "ylim" in q || "zlim" in q || (q.yy && "ylim" in q.yy))) history.clear();
          } catch (e) {
            say(String(e), true);
          }
        }
        d.remove();
      });
      d.showModal();
      d.querySelector("input")?.focus();
    }

    let zoomed = false;
    let busy = false;
    let pending = null; // latest view request while one is in flight
    let pickBusy = false;
    let drag = null;

    function setZoomed(z) {
      zoomed = z;
      host.classList.toggle("zoomed", z);
    }

    async function view(req) {
      if (busy) {
        pending = req;
        return;
      }
      busy = true;
      try {
        const r = await call("figure_view", { id, ...req });
        redraw(r.svg);
      } catch (e) {
        showTip(String(e), null, null);
      } finally {
        busy = false;
        if (pending) {
          const p = pending;
          pending = null;
          view(p);
        }
      }
    }

    // a view in axis units -> limits in data units
    function setView(ax, X0, X1, Y0, Y1) {
      if (!(X1 > X0 && Y1 > Y0)) return;
      setZoomed(true);
      view({ path: ax.path, xlim: [dataX(ax, X0), dataX(ax, X1)], ylim: [dataY(ax, Y0), dataY(ax, Y1)] });
    }

    function doReset() {
      history.clear();
      setZoomed(false);
      hideTip();
      view({ reset: true });
    }

    function showTip(text, cx, cy, color) {
      tip.textContent = text;
      tip.style.display = "block";
      const hb = host.getBoundingClientRect();
      if (cx == null) {
        tip.style.left = "8px";
        tip.style.top = "8px";
        dot.style.display = "none";
        return;
      }
      const left = Math.min(cx - hb.left + 12, hb.width - tip.offsetWidth - 4);
      tip.style.left = `${Math.max(4, left)}px`;
      tip.style.top = `${Math.max(4, cy - hb.top - tip.offsetHeight - 10)}px`;
      if (color) {
        dot.style.display = "block";
        dot.style.left = `${cx - hb.left}px`;
        dot.style.top = `${cy - hb.top}px`;
        dot.style.borderColor = color;
      } else {
        dot.style.display = "none";
      }
    }
    function hideTip() {
      tip.style.display = "none";
      dot.style.display = "none";
    }

    async function hover(ev) {
      if (ev.target.closest(".nm-tools")) return hideTip();
      const ax = axesAt(svgHost, ev.clientX, ev.clientY);
      if (!ax) return hideTip();
      lastPath = ax.path;
      const { X, Y } = toAxis(ax, ev.clientX, ev.clientY);
      showTip(readout(ax, dataX(ax, X), dataY(ax, Y)), ev.clientX, ev.clientY);
      tip.classList.add("free");
      if (pickBusy) return;
      pickBusy = true;
      try {
        const p = await call("figure_pick", { id, path: ax.path, x: dataX(ax, X), y: dataY(ax, Y), xspan: ax.x1 - ax.x0, yspan: ax.y1 - ax.y0 });
        if (p && !drag && host.matches(":hover")) {
          // a point on a right y axis (yyaxis) comes with its height on the left one
          const at = toClient(ax, axisX(ax, p.x), axisY(ax, p.at_y ?? p.y));
          showTip(`${p.label ? p.label + ":  " : ""}${readout(ax, p.x, p.y, p.xname, p.yname)}`, at.cx, at.cy, p.color);
          tip.classList.remove("free");
        }
      } catch (_) {
        // the figure may have gone (kernel reset); the free readout still works
      } finally {
        pickBusy = false;
      }
    }

    host.addEventListener("mousemove", (ev) => {
      if (drag) return dragMove(ev);
      hover(ev);
    });
    host.addEventListener("mouseleave", () => {
      if (!drag) hideTip();
    });

    host.addEventListener("mousedown", (ev) => {
      if (ev.button !== 0 || ev.target.closest(".nm-tools")) return;
      const rot = rotorAt(svgHost, ev.clientX, ev.clientY);
      if (rot) return startRotate(ev, rot);
      const ax = axesAt(svgHost, ev.clientX, ev.clientY);
      if (!ax) return;
      ev.preventDefault();
      hideTip();
      drag = { ax, box: ev.shiftKey !== boxDrag, start: toAxis(ax, ev.clientX, ev.clientY), cx: ev.clientX, cy: ev.clientY, moved: false };
      host.classList.add(drag.box ? "boxing" : "panning");
      window.addEventListener("mouseup", dragEnd, { once: true });
      window.addEventListener("mousemove", dragMove);
    });

    // 3-D: half a degree per pixel; dragging right turns the plot to the right
    function startRotate(ev, rot) {
      ev.preventDefault();
      hideTip();
      const start = { x: ev.clientX, y: ev.clientY };
      host.classList.add("rotating");
      const move = (e) => {
        const az = rot.az - (e.clientX - start.x) * 0.5;
        const el = Math.max(-90, Math.min(90, rot.el + (e.clientY - start.y) * 0.5));
        setZoomed(true);
        showTip(`az = ${az.toFixed(0)}°   el = ${el.toFixed(0)}°`, null, null);
        view({ path: rot.path, view: [az, el] });
      };
      window.addEventListener("mousemove", move);
      window.addEventListener(
        "mouseup",
        () => {
          window.removeEventListener("mousemove", move);
          host.classList.remove("rotating");
          hideTip();
        },
        { once: true },
      );
    }

    function dragMove(ev) {
      if (!drag) return;
      const { ax } = drag;
      if (Math.abs(ev.clientX - drag.cx) + Math.abs(ev.clientY - drag.cy) > 3) drag.moved = true;
      if (!drag.moved) return;
      if (drag.box) {
        const hb = host.getBoundingClientRect();
        const x = Math.max(ax.box.left, Math.min(ev.clientX, ax.box.right));
        const y = Math.max(ax.box.top, Math.min(ev.clientY, ax.box.bottom));
        // x only: the box spans the full height; y only: the full width
        const [l, r] = zoomAxis === "y" ? [ax.box.left, ax.box.right] : [Math.min(x, drag.cx), Math.max(x, drag.cx)];
        const [t, b] = zoomAxis === "x" ? [ax.box.top, ax.box.bottom] : [Math.min(y, drag.cy), Math.max(y, drag.cy)];
        Object.assign(band.style, {
          display: "block",
          left: `${l - hb.left}px`,
          top: `${t - hb.top}px`,
          width: `${r - l}px`,
          height: `${b - t}px`,
        });
        return;
      }
      // pan: shift the drawn ranges by the mouse movement (in axis units)
      const now = toAxis(ax, ev.clientX, ev.clientY);
      const dX = drag.start.X - now.X;
      const dY = drag.start.Y - now.Y;
      setView(ax, ax.x0 + dX, ax.x1 + dX, ax.y0 + dY, ax.y1 + dY);
    }

    function dragEnd(ev) {
      window.removeEventListener("mousemove", dragMove);
      host.classList.remove("panning", "boxing");
      const d = drag;
      drag = null;
      band.style.display = "none";
      if (!d || !d.moved || !d.box) return;
      const end = toAxis(d.ax, ev.clientX, ev.clientY);
      const clampX = (X) => Math.max(d.ax.x0, Math.min(X, d.ax.x1));
      const clampY = (Y) => Math.max(Math.min(d.ax.y0, d.ax.y1), Math.min(Y, Math.max(d.ax.y0, d.ax.y1)));
      const [X0, X1] = [clampX(d.start.X), clampX(end.X)].sort((a, b) => a - b);
      const [Y0, Y1] = [clampY(d.start.Y), clampY(end.Y)].sort((a, b) => a - b);
      // a thin box zooms one axis only
      const wide = zoomAxis !== "y" && Math.abs(ev.clientX - d.cx) > 8;
      const tall = zoomAxis !== "x" && Math.abs(ev.clientY - d.cy) > 8;
      if (!wide && !tall) return;
      history.push(limitsOf(d.ax));
      setView(d.ax, wide ? X0 : d.ax.x0, wide ? X1 : d.ax.x1, tall ? Y0 : Math.min(d.ax.y0, d.ax.y1), tall ? Y1 : Math.max(d.ax.y0, d.ax.y1));
    }

    host.addEventListener(
      "wheel",
      (ev) => {
        if (!(ev.ctrlKey || ev.metaKey)) return; // plain scrolling scrolls the notebook
        const ax = axesAt(svgHost, ev.clientX, ev.clientY);
        if (!ax) return;
        ev.preventDefault();
        // shift turns a mouse wheel into horizontal scrolling on some systems: use either delta
        const delta = ev.deltaY || ev.deltaX;
        const k = Math.exp(Math.max(-1, Math.min(1, delta * 0.01)));
        const { X, Y } = toAxis(ax, ev.clientX, ev.clientY);
        zoomAt(ax, k, X, Y, ev.altKey ? "x" : ev.shiftKey ? "y" : zoomAxis);
      },
      { passive: false },
    );

    host.addEventListener("dblclick", (ev) => {
      if (ev.target.closest(".nm-tools")) return;
      if (axesAt(svgHost, ev.clientX, ev.clientY) && (history.size() || zoomed)) stepBack();
      else if (rotorAt(svgHost, ev.clientX, ev.clientY) && zoomed) doReset();
    });
  }

  // a limit as the dialog shows it: 6 significant digits (a zoom gives long fractions)
  const limitText = (lim, i) => (lim ? String(Number(lim[i].toPrecision(6))) : "");

  // the limits before each zoom, newest last, for one step back per double-click (the oldest
  // are dropped past `max`; the reset button still goes back to the start)
  function zoomHistory(max = 50) {
    let steps = [];
    return {
      push(v) {
        steps.push(v);
        if (steps.length > max) steps = steps.slice(-max);
      },
      pop: () => steps.pop(),
      clear() {
        steps = [];
      },
      size: () => steps.length,
    };
  }

  // the limits typed in the edit dialog: both empty is automatic (null), else [lo, hi]
  // the rows of limits a panel of the edit dialog has: x and y (z in 3-D) on plain axes,
  // and c, the colour limits, when it shows a colour scale
  // y2: the y axis of the other side of a two-axis (yyaxis) plot
  const limitAxes = (q) => [...(q.limits ? (q.is3d ? ["x", "y", "z"] : q.yy ? ["x", ...ySides(q)] : ["x", "y"]) : []), ...(q.colour ? ["c"] : [])];
  // the two y axes, the left one first (y is the active side's)
  const ySides = (q) => (q.yy?.right ? ["y2", "y"] : ["y", "y2"]);
  const axisName = (a, q) => (a === "c" ? "colour" : q?.yy && (a === "y" || a === "y2") ? `y ${(a === "y2") === q.yy.right ? "left" : "right"}` : a);
  // the limits, label and ticks of an axis of a panel (y2: the other side's)
  const axisField = (q, a, k) => (a === "y2" ? q.yy?.[`y${k}`] : q[`${a}${k}`]);

  // ticks as the dialog shows them: empty is automatic, "none" no ticks, else the values
  const ticksText = (t) => (t == null ? "" : t.length ? t.map((v) => String(Number(v.toPrecision(6)))).join(", ") : "none");
  function ticksFrom(axis, text) {
    const s = String(text ?? "").trim();
    if (!s) return null;
    if (/^none$/i.test(s)) return [];
    const t = s.split(/[\s,;]+/).map(Number);
    if (t.some((v) => !Number.isFinite(v))) throw new Error(`the ${axis} ticks must be numbers, such as 0, 5, 10 (empty: automatic, none: no ticks)`);
    return t;
  }

  function limitsFrom(axis, lo, hi) {
    const a = String(lo ?? "").trim();
    const b = String(hi ?? "").trim();
    if (!a && !b) return null;
    if (!a || !b) throw new Error(`give both the ${axis} minimum and maximum, or neither for automatic limits`);
    const x = Number(a);
    const y = Number(b);
    if (!Number.isFinite(x) || !Number.isFinite(y)) throw new Error(`the ${axis} limits must be numbers`);
    if (!(x < y)) throw new Error(`the ${axis} minimum must be below the maximum`);
    return [x, y];
  }

  // ------------------------------------------------------------ clicks for ginput and gtext
  // While code waits in ginput or gtext, the kernel's `eval_progress` carries
  // `click: { seq, svg, n, prompt }`. The figure is shown over the window; each click inside
  // its axes is a point in data units (a key pressed over the axes counts too, with its
  // character code as the button). After n points, or at Enter, they go back with
  // `figure_click`. Esc and the Stop button stop the run.
  let clickView = null;
  // the request last answered: a poll sent before the answer may still bring it back
  let answered = null;
  function clickStyles() {
    if (document.getElementById("nm-click-style")) return;
    const st = document.createElement("style");
    st.id = "nm-click-style";
    st.textContent = `
.nm-click-view{position:fixed;inset:0;z-index:1000;display:flex;align-items:center;justify-content:center;background:rgba(0,0,0,.35)}
.nm-click-box{background:var(--panel,#fff);color:var(--text,#111);border-radius:10px;box-shadow:0 10px 40px rgba(0,0,0,.35);padding:12px;max-width:94vw;max-height:94vh;display:flex;flex-direction:column;gap:8px}
.nm-click-head{display:flex;gap:12px;align-items:baseline;font-size:13px}
.nm-click-head b{font-weight:600}
.nm-click-head .nm-click-at{margin-left:auto;font-variant-numeric:tabular-nums;opacity:.75}
.nm-click-plot{position:relative;cursor:crosshair;overflow:auto;line-height:0}
.nm-click-plot svg{max-width:88vw;max-height:76vh;height:auto}
.nm-click-mark{position:absolute;width:11px;height:11px;margin:-6px 0 0 -6px;border:2px solid #dc2626;border-radius:50%;pointer-events:none}
.nm-click-foot{display:flex;gap:8px;justify-content:flex-end;font-size:12px;align-items:center}
.nm-click-foot span{margin-right:auto;opacity:.75}`;
    document.head.appendChild(st);
  }
  // `runOver`: the run ended, so request numbers may start again (a restarted kernel)
  function endClicks(runOver = false) {
    if (runOver) answered = null;
    if (!clickView) return;
    document.removeEventListener("keydown", clickView.onKey, true);
    clickView.el.remove();
    clickView = null;
  }
  function askClicks(req, call, stop) {
    if ((clickView && clickView.seq === req.seq) || req.seq === answered) return;
    endClicks();
    clickStyles();
    const wrap = el("div", "nm-click-view");
    const box = el("div", "nm-click-box");
    const head = el("div", "nm-click-head");
    const title = el("b", "");
    title.textContent = req.prompt || "Click in the figure";
    const at = el("span", "nm-click-at");
    head.append(title, at);
    const plot = el("div", "nm-click-plot");
    plot.innerHTML = req.svg;
    const foot = el("div", "nm-click-foot");
    const count = el("span", "");
    const done = el("button", "");
    done.textContent = "Done (Enter)";
    const stopBtn = el("button", "");
    stopBtn.textContent = "Stop (Esc)";
    foot.append(count, done, stopBtn);
    box.append(head, plot, foot);
    wrap.append(box);
    document.body.append(wrap);
    const points = [];
    let mouse = null;
    const view = { seq: req.seq, el: wrap, onKey: null };
    const showCount = () => {
      count.textContent = req.n ? `${points.length} of ${req.n} point${req.n === 1 ? "" : "s"}` : `${points.length} point${points.length === 1 ? "" : "s"}`;
    };
    showCount();
    const finish = () => {
      if (clickView !== view) return;
      answered = req.seq;
      endClicks();
      call("figure_click", { seq: req.seq, points }).catch((e) => say(`The clicks did not reach the code: ${e}`, true));
    };
    const add = (cx, cy, button) => {
      const ax = axesAt(plot, cx, cy);
      if (!ax) return say("Click inside the axes of the plot");
      const { X, Y } = toAxis(ax, cx, cy);
      points.push({ x: dataX(ax, X), y: dataY(ax, Y), path: ax.path, button });
      const r = plot.getBoundingClientRect();
      const m = el("div", "nm-click-mark");
      m.style.left = `${cx - r.left + plot.scrollLeft}px`;
      m.style.top = `${cy - r.top + plot.scrollTop}px`;
      plot.append(m);
      showCount();
      if (req.n && points.length >= req.n) finish();
    };
    plot.addEventListener("mousedown", (ev) => {
      ev.preventDefault();
      add(ev.clientX, ev.clientY, ev.button === 1 ? 2 : ev.button === 2 ? 3 : 1);
    });
    plot.addEventListener("contextmenu", (ev) => ev.preventDefault());
    plot.addEventListener("mousemove", (ev) => {
      mouse = { cx: ev.clientX, cy: ev.clientY };
      const ax = axesAt(plot, ev.clientX, ev.clientY);
      if (!ax) return (at.textContent = "");
      const { X, Y } = toAxis(ax, ev.clientX, ev.clientY);
      at.textContent = readout(ax, dataX(ax, X), dataY(ax, Y));
    });
    plot.addEventListener("mouseleave", () => { mouse = null; at.textContent = ""; });
    done.addEventListener("click", finish);
    stopBtn.addEventListener("click", () => stop && stop());
    view.onKey = (e) => {
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        if (stop) stop();
      } else if (e.key === "Enter") {
        e.preventDefault();
        e.stopPropagation();
        finish();
      } else if (e.key.length === 1 && !e.metaKey && !e.ctrlKey && mouse) {
        // a key over the axes: a point with the key's character code as its button
        e.preventDefault();
        e.stopPropagation();
        add(mouse.cx, mouse.cy, e.key.codePointAt(0));
      }
    };
    document.addEventListener("keydown", view.onKey, true);
    clickView = view;
    done.focus();
  }

  function el(tag, cls) {
    const e = document.createElement(tag);
    e.className = cls;
    return e;
  }

  return { attach, askClicks, endClicks, limitsFrom, zoomHistory, limitText, limitAxes, axisName, ticksText, ticksFrom };
})();

if (typeof module !== "undefined" && module.exports) {
  module.exports = { limitsFrom: Figures.limitsFrom, zoomHistory: Figures.zoomHistory, limitText: Figures.limitText, limitAxes: Figures.limitAxes, axisName: Figures.axisName, ticksText: Figures.ticksText, ticksFrom: Figures.ticksFrom };
}
