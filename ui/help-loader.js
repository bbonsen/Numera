// The help loads the first time it is needed. Its scripts (help.js with the function examples,
// the tutorial parts and the figure list before it) are listed in index.html as
// <script src="…" type="numera/help">, which the page skips; they are a third of the page's code
// and about 10 MB of its memory, and many sessions never open the help. Until they are loaded,
// window.NumeraHelp is this stand-in: open() (and F1) loads them in their order and then opens
// the help; the function list and the console hook given before are handed on.
(function (root) {
  "use strict";
  const kept = { functions: null, onRun: null };
  let loading = null;

  /** Loads the help's scripts once; resolves to the real window.NumeraHelp. */
  function load() {
    if (loading) return loading;
    const doc = root.document;
    loading = new Promise((resolve, reject) => {
      let last = null;
      for (const tag of doc.querySelectorAll('script[type="numera/help"]')) {
        const s = doc.createElement("script");
        s.src = tag.getAttribute("src");
        s.async = false; // run in the order listed: help.js comes last and reads the others
        doc.head.appendChild(s);
        last = s;
      }
      if (!last) return reject(new Error("index.html lists no help scripts"));
      last.addEventListener("load", () => resolve());
      last.addEventListener("error", () => reject(new Error(`the help could not be loaded (${last.src})`)));
    }).then(() => {
      const help = root.NumeraHelp;
      if (!help || help === stub) throw new Error("the help could not be loaded");
      if (kept.functions) help.setFunctions(kept.functions);
      if (kept.onRun) help.onRun(kept.onRun);
      return help;
    });
    loading.catch(() => (loading = null)); // the next open tries again
    return loading;
  }

  const stub = {
    open: (topic) => load().then((h) => h.open(topic), (e) => root.toast?.(String(e.message || e), true)),
    close: () => {},
    isOpen: () => false,
    setFunctions: (list) => { kept.functions = list; },
    onRun: (fn) => { kept.onRun = fn; },
    load,
  };

  if (typeof module !== "undefined" && module.exports) module.exports = { stub };
  if (!root.document) return;
  root.NumeraHelp = stub;
  // help.js has its own F1 key once it is loaded
  root.addEventListener("keydown", (e) => {
    if (e.key === "F1" && root.NumeraHelp === stub) {
      e.preventDefault();
      stub.open();
    }
  });
})(typeof window !== "undefined" ? window : globalThis);
