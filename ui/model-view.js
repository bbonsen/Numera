// Main window: switches between the notebook and the simulation (the block editor in
// model-editor.js), and moves the block diagram to a window of its own and back.
//
// The diagram lives in one place at a time. Moving it out: the new window says "ready", gets
// the editor's whole state ("load") and confirms ("loaded"); only then is it dropped here. The
// way back ("dock") is the same, also when the window is simply closed. This window also keeps
// the latest copy, for when the other one disappears without a word.
"use strict";

const ModelView = (() => {
  const ed = window.NumeraModelEditor;
  let away = null; // { name, dirty, copy } while the diagram is in its own window
  let menuChecked = false;

  let session = "";
  if (!TAURI) {
    session = sessionStorage.getItem("numera.session") || Math.random().toString(36).slice(2);
    sessionStorage.setItem("numera.session", session);
  }
  const bus = modelBus("main", session);

  // "both": the notebook and the diagram side by side in this window
  let split = false;
  function setSplit(on) {
    if (split === on) return;
    split = on;
    document.body.dataset.split = on ? "on" : "off";
    window.dispatchEvent(new Event("resize")); // the diagram fits its new width
  }

  function update() {
    if (split && !ed.isOpen()) setSplit(false); // closed or moved away
    const model = ed.isOpen() && !split;
    const view = split ? "both" : model ? "model" : "notebook";
    document.body.dataset.view = view;
    const info = away || (ed.hasModel() ? ed.info() : null);
    for (const b of document.querySelectorAll(".view-switch button")) {
      const sim = b.dataset.view === "model";
      b.setAttribute("aria-pressed", String(b.dataset.view === view));
      if (!sim) continue;
      b.classList.toggle("dirty", !!info?.dirty);
      b.classList.toggle("away", !!away);
      b.title = `${away ? "Show the window with" : "Block diagram:"} ${info ? info.name : "start a new one"} (${isMac ? "⌘" : "Ctrl+"}E)`;
    }
    // these act on the notebook
    for (const id of ["btnRunAll", "btnExport"]) document.getElementById(id).disabled = model;
    if (menuChecked !== !!away) syncMenu();
  }
  // the check mark of View › Simulation in Separate Window
  function syncMenu() {
    menuChecked = !!away;
    TAURI?.core.invoke("set_model_menu", { separate: !!away }).catch(() => {});
  }

  function show(view) {
    if (view === "both") {
      // in its own window it is beside the notebook already
      if (away) return windowLives().then((there) => (there ? showWindow() : show("both")));
      if (!ed.hasModel()) ed.blank();
      setSplit(true);
      ed.reveal();
      update();
      return;
    }
    // showing the notebook keeps the diagram beside it
    if (view === "notebook" && split) return;
    setSplit(false);
    if (view === "model") {
      if (away) return windowLives().then((there) => (there ? showWindow() : show("model")));
      if (!ed.hasModel()) ed.blank();
      ed.reveal();
    } else if (ed.isOpen()) {
      ed.hide();
      markDirty(nb.dirty); // the window title
    }
    update();
  }
  // The view-switch buttons: "notebook" also leaves the side-by-side view.
  function choose(view) {
    if (view === "notebook" && split) {
      setSplit(false);
      ed.hide();
      markDirty(nb.dirty);
      return update();
    }
    show(view);
  }

  // Is the diagram's window still there? If not, the diagram comes back here.
  let pong = null;
  async function windowLives() {
    if (!away) return false;
    const answer = new Promise((r) => (pong = () => r(true)));
    bus.send("ping");
    if (await Promise.race([answer, new Promise((r) => setTimeout(() => r(false), 800))])) return true;
    if (away) {
      ed.importState(away.copy);
      away = null;
      update();
    }
    return false;
  }

  // Opens the diagram's window, or brings it to the front.
  async function showWindow() {
    // where the diagram's window was on this screen, if it was
    const at = window.NumeraLayout.windowFor("model");
    if (TAURI) return TAURI.core.invoke("show_model_window", { bounds: at?.x != null ? at : null }).catch((e) => toast(String(e), true));
    const url = `model.html?${new URLSearchParams({ token: TOKEN, session })}`;
    const place = at ? `,width=${at.w},height=${at.h}${at.x != null ? `,left=${at.x},top=${at.y}` : ""}` : ",width=1180,height=800";
    const w = window.open("", `numera-model-${session}`, `popup${place}`);
    if (!w) return toast("The browser blocked the window: allow pop-ups for this page", true);
    if (w.location.href === "about:blank") w.location.href = url;
    w.focus();
  }

  function popOut() {
    if (!away && !ed.hasModel()) ed.blank();
    return showWindow();
  }

  // `load` puts a diagram in the editor and says whether it did
  async function start(load, message, data) {
    if (await windowLives()) {
      bus.send(message, data);
      return showWindow();
    }
    if (!(await load())) return;
    if (window.NumeraSettings.get("modelIn") === "window") popOut();
  }

  bus.on(async (type, data) => {
    if (type === "ready") {
      if (!ed.hasModel()) ed.blank();
      bus.send("load", await ed.exportState());
    } else if (type === "loaded") {
      away = data;
      ed.drop();
      markDirty(nb.dirty);
    } else if (type === "state") {
      away = data;
    } else if (type === "pong") {
      return pong?.();
    } else if (type === "dock") {
      away = null;
      ed.importState(data.state);
      bus.send("docked");
      if (data.show) {
        show("model");
        TAURI?.window.getCurrentWindow().setFocus().catch(() => {});
      }
    } else if (type === "recent") {
      data.add ? addRecent(data.add) : removeRecent(data.remove);
    } else if (type === "toggle") {
      fileCommand("toggle-view:model");
    }
    update();
  }).then(() => bus.send("hello")); // this page was reloaded: is the window still there?
  window.addEventListener("pagehide", () => bus.send("bye"));
  window.addEventListener("beforeunload", (e) => { if ((ed.info()?.dirty || away?.dirty) && !TAURI) e.preventDefault(); });

  document.addEventListener("model-changed", update);
  document.querySelectorAll(".view-switch button").forEach((b) => b.addEventListener("click", () => choose(b.dataset.view)));

  // The divider between the notebook and the diagram.
  document.getElementById("vsplit")?.addEventListener("mousedown", (e) => {
    e.preventDefault();
    const side = document.querySelector(".sidebar").getBoundingClientRect().right;
    const move = (ev) => {
      const w = Math.min(Math.max(ev.clientX - side, 280), window.innerWidth - side - 420);
      document.documentElement.style.setProperty("--nb-w", w + "px");
      window.dispatchEvent(new Event("resize"));
    };
    const up = () => {
      window.removeEventListener("mousemove", move);
      window.removeEventListener("mouseup", up);
      window.NumeraLayout?.keep("split");
    };
    window.addEventListener("mousemove", move);
    window.addEventListener("mouseup", up);
  });
  onAppEvent("model-window", () => {
    syncMenu(); // choosing the item flips its check mark, also if the window does not open
    const wasAway = !!away;
    windowLives().then((there) => (there ? bus.send("please-dock") : wasAway ? show("model") : popOut()));
  });

  return {
    show,
    choose,
    popOut,
    update,
    isSplit: () => split,
    /** The diagram's name while it is in a window of its own, else null. */
    awayName: () => (away ? away.name || "the block diagram" : null),
    /** Whether the diagram in its own window has unsaved changes. */
    awayDirty: () => !!away?.dirty,
    /** The latest copy of the diagram in its own window (for recovery copies). */
    awayCopy: () => away?.copy || null,
    open: (path) => start(() => ed.open(path), "open", path),
    create: () => start(() => ed.create(), "create"),
    // `from` is the window where the key was pressed
    toggle(from) {
      if (from === "model") {
        if (TAURI) TAURI.window.getCurrentWindow().setFocus().catch(() => {});
        else window.focus();
      } else if (split) {
        // side by side: the focus goes to the other side
        const inModel = document.activeElement?.closest(".me");
        if (inModel) (nb.selected ? document.querySelector(".cell.selected .source") : document.querySelector("#notebook .source"))?.focus();
        else document.querySelector(".me .me-canvas")?.focus();
      } else show(ed.isOpen() ? "notebook" : "model");
    },
  };
})();
window.ModelView = ModelView;
ModelView.update();
