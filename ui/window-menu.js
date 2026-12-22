// The desktop app's Window menu lists what is open (crates/numera-app/src/window_menu.rs): the
// notebooks and scripts, the block diagrams and the plot windows. This sends the first two to
// the app when they change (checked every second) and shows the one chosen. `tabsFor` is
// tested in ui/tests/window-menu.test.mjs.
(function (root) {
  "use strict";

  /**
   * The list for the menu: `docs` (NumeraApp.docTabs), `models` (NumeraModelEditor.tabList)
   * and `away` (the name of the diagram in its own window, or null).
   */
  function tabsFor(docs, models, away) {
    const out = (docs || []).map((d) => ({ kind: "doc", ...d }));
    if (away) out.push({ kind: "away", id: "0", title: away, current: false, dirty: false });
    else out.push(...(models || []).map((m) => ({ kind: "model", ...m })));
    return out;
  }

  const api = { tabsFor };
  if (typeof module !== "undefined" && module.exports) {
    module.exports = api;
    return;
  }

  const TAURI = root.__TAURI__;
  if (!TAURI) return;

  let sent = "";
  function update() {
    const app = root.NumeraApp, ed = root.NumeraModelEditor, view = root.ModelView;
    if (!app?.docTabs) return;
    const away = view?.awayName?.() || null;
    const tabs = tabsFor(app.docTabs(), ed?.tabList?.() || [], away);
    const text = JSON.stringify(tabs);
    if (text === sent) return;
    TAURI.core.invoke("set_window_menu", { tabs }).then(() => (sent = text), () => {});
  }
  setInterval(update, 1000);

  onAppEvent("window-menu", (payload) => {
    const { kind, id } = payload || {};
    if (kind === "doc") root.NumeraApp?.showDoc(id);
    else if (kind === "model") {
      if (document.body.dataset.view === "notebook") root.ModelView?.show("model");
      root.NumeraModelEditor?.showTab(id);
    }
    sent = ""; // the menu marks the one chosen: draw it again with the real one
    setTimeout(update, 50);
  });
})(typeof window !== "undefined" ? window : globalThis);
