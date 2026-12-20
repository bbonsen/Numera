// Interactive figures: hover readout, zoom, pan and reset on 2-D axes.
//
// Numera's renderer ends every cartesian plot area with an invisible
// <rect class="nm-axes" data-path data-time="xkind ykind" data-axes="x0 x1 y0 y1 xlog ylog yrev">,
// its data mapping in axis units (log10 on a log axis). From it the mouse maps to data
// values; on a datetime or duration axis (seconds) the readout shows dates or hh:mm:ss.
// Zooming and panning ask the kernel to draw the figure again with new limits
// (`figure_view`), so ticks, labels and clipping stay right; stacked panels such as a
// Bode diagram share their x axis there. The readout asks for the nearest data point
// (`figure_pick`).
//
//   hover            value under the cursor, snapped to the nearest data point
//   drag             pan
//   shift + drag     zoom to a box
//   ctrl/⌘ + wheel   zoom at the cursor (trackpad pinch too)
//   double-click     reset (also the ⟲ button)
//   drag on 3-D      turn the view (azimuth, elevation); `view(az, el)` sets it in code
"use strict";

const Figures = (() => {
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
  const fmtAs = (kind, v) => {
    if (!isFinite(v) || kind === "-" || !kind) return fmt(v);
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
  function attach(host, id, call, onSvg) {
    if (!id || !host.querySelector("rect.nm-axes, rect.nm-3d")) return;
    host.classList.add("nm-figure");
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
    const reset = el("button", "nm-reset");
    reset.textContent = "⟲";
    reset.title = "Reset the view (or double-click the plot)";
    const help = el("span", "nm-help");
    help.textContent = "?";
    help.title = host.querySelector("rect.nm-axes")
      ? "Drag to pan · Shift+drag to zoom to a box · Ctrl/⌘+scroll or pinch to zoom · double-click to reset"
      : "Drag to turn the 3-D view · double-click to reset";
    tools.append(help, reset);
    host.append(tip, dot, band, tools);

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
        svgHost.innerHTML = r.svg;
        onSvg && onSvg(r.svg);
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
      const ax = axesAt(svgHost, ev.clientX, ev.clientY);
      if (!ax) return hideTip();
      const { X, Y } = toAxis(ax, ev.clientX, ev.clientY);
      showTip(`x = ${fmtAs(ax.xtime, dataX(ax, X))}   y = ${fmtAs(ax.ytime, dataY(ax, Y))}`, ev.clientX, ev.clientY);
      tip.classList.add("free");
      if (pickBusy) return;
      pickBusy = true;
      try {
        const p = await call("figure_pick", { id, path: ax.path, x: dataX(ax, X), y: dataY(ax, Y), xspan: ax.x1 - ax.x0, yspan: ax.y1 - ax.y0 });
        if (p && !drag && host.matches(":hover")) {
          const at = toClient(ax, axisX(ax, p.x), axisY(ax, p.y));
          showTip(`${p.label ? p.label + ":  " : ""}x = ${fmtAs(ax.xtime, p.x)}   y = ${fmtAs(ax.ytime, p.y)}`, at.cx, at.cy, p.color);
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
      drag = { ax, box: ev.shiftKey, start: toAxis(ax, ev.clientX, ev.clientY), cx: ev.clientX, cy: ev.clientY, moved: false };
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
        Object.assign(band.style, {
          display: "block",
          left: `${Math.min(x, drag.cx) - hb.left}px`,
          top: `${Math.min(y, drag.cy) - hb.top}px`,
          width: `${Math.abs(x - drag.cx)}px`,
          height: `${Math.abs(y - drag.cy)}px`,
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
      const wide = Math.abs(ev.clientX - d.cx) > 8;
      const tall = Math.abs(ev.clientY - d.cy) > 8;
      setView(d.ax, wide ? X0 : d.ax.x0, wide ? X1 : d.ax.x1, tall ? Y0 : Math.min(d.ax.y0, d.ax.y1), tall ? Y1 : Math.max(d.ax.y0, d.ax.y1));
    }

    host.addEventListener(
      "wheel",
      (ev) => {
        if (!(ev.ctrlKey || ev.metaKey)) return; // plain scrolling scrolls the notebook
        const ax = axesAt(svgHost, ev.clientX, ev.clientY);
        if (!ax) return;
        ev.preventDefault();
        const k = Math.exp(Math.max(-1, Math.min(1, ev.deltaY * 0.01)));
        const { X, Y } = toAxis(ax, ev.clientX, ev.clientY);
        const [ya, yb] = [Math.min(ax.y0, ax.y1), Math.max(ax.y0, ax.y1)];
        setView(ax, X + (ax.x0 - X) * k, X + (ax.x1 - X) * k, Y + (ya - Y) * k, Y + (yb - Y) * k);
      },
      { passive: false },
    );

    host.addEventListener("dblclick", (ev) => {
      if ((axesAt(svgHost, ev.clientX, ev.clientY) || rotorAt(svgHost, ev.clientX, ev.clientY)) && zoomed) doReset();
    });
    reset.addEventListener("click", doReset);
  }

  function el(tag, cls) {
    const e = document.createElement(tag);
    e.className = cls;
    return e;
  }

  return { attach };
})();
