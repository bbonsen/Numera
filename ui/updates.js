// Automatic updates in the desktop app (crates/numera-app/src/updates.rs does the work through
// Tauri's updater plugin). A few seconds after start, unless Settings ▸ Updates turns it off,
// and from Help ▸ Check for Updates…, it asks for a newer version; if there is one it shows
// the release notes, and "Install and Restart" downloads it (the signature is checked), saves
// or discards open work as closing the window would, installs it and restarts.
// Nothing happens in `numera web`. The plain functions at the top are tested in ui/tests.
(function (root) {
  "use strict";

  /** Whether to look for an update when the app starts. */
  function checkAtStart(enabled, desktop) {
    return !!desktop && enabled !== false;
  }

  function mb(n) {
    return (n / 1048576).toFixed(1) + " MB";
  }
  /** "3.2 MB of 41.0 MB" while downloading. */
  function progressText(received, total) {
    if (total) return `Downloading… ${mb(received)} of ${mb(total)} (${Math.min(100, Math.round((100 * received) / total))} %)`;
    return `Downloading… ${mb(received)}`;
  }

  /** What a check found, as one sentence (null: there is an update to show). */
  function resultText(r) {
    if (r.disabled) return `${r.disabled} Download new versions from ${r.page}.`;
    if (!r.available) return `Numera ${r.current} is the newest version.`;
    return null;
  }

  const api = { checkAtStart, progressText, resultText };
  if (typeof module !== "undefined" && module.exports) {
    module.exports = api;
    return;
  }

  const TAURI = root.__TAURI__;
  const invoke = (cmd, args) => TAURI.core.invoke(cmd, args);
  let open = null; // the dialog, while it is shown

  function show(r) {
    if (open) return;
    const d = document.createElement("dialog");
    d.className = "nm-dialog update-dialog";
    d.innerHTML = `<form method="dialog"><h3></h3><p class="muted"></p><div class="update-notes"></div><p class="update-status" aria-live="polite"></p>
      <div class="nm-dialog-buttons"><button value="later">Later</button><button value="install" class="primary" type="button">Install and Restart</button></div></form>`;
    d.querySelector("h3").textContent = `Numera ${r.version} is available`;
    d.querySelector("p.muted").textContent = `You have ${r.current}. What is new:`;
    // the notes are shown as text, never as HTML
    d.querySelector(".update-notes").textContent = (r.notes || "").trim() || "No release notes.";
    const status = d.querySelector(".update-status");
    const install = d.querySelector("button.primary");
    const later = d.querySelector('button[value="later"]');
    install.addEventListener("click", async () => {
      install.disabled = later.disabled = true;
      try {
        status.textContent = progressText(0, 0);
        await invoke("update_download");
        status.textContent = "Downloaded and verified.";
        if (!(await root.NumeraApp?.prepareForRestart?.())) {
          status.textContent = "Downloaded. Install it when your work is saved.";
          install.disabled = later.disabled = false;
          return;
        }
        status.textContent = "Installing… Numera restarts in a moment.";
        await invoke("update_install");
      } catch (e) {
        status.textContent = `The update failed: ${e}. You can download it from ${r.page}.`;
        install.disabled = later.disabled = false;
      }
    });
    d.addEventListener("close", () => {
      d.remove();
      open = null;
    });
    document.body.appendChild(d);
    open = d;
    d.showModal();
    install.focus();
  }

  /** `manual`: asked for from the menu or Settings, so every outcome is reported. */
  async function check(manual) {
    if (!TAURI) return;
    try {
      const r = await invoke("update_check");
      const text = resultText(r);
      if (text === null) show(r);
      else if (manual) alert(text);
    } catch (e) {
      if (manual) alert(`Could not check for updates: ${e}`);
      else console.warn("update check failed:", e);
    }
  }

  if (TAURI) {
    onAppEvent("check-updates", () => check(true));
    onAppEvent("update-progress", (p) => {
      const s = open?.querySelector(".update-status");
      if (s) s.textContent = progressText(p.received, p.total);
    });
    if (checkAtStart(root.NumeraSettings?.get("checkUpdates"), true)) setTimeout(() => check(false), 8000);
  }
  root.NumeraUpdates = { check };
})(typeof window !== "undefined" ? window : globalThis);
