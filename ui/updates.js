// Automatic updates in the desktop app (crates/numera-app/src/updates.rs does the work through
// Tauri's updater plugin). A few seconds after start, unless Settings ▸ Updates turns it off,
// and from Help ▸ Check for Updates…, it asks for a newer version; if there is one it shows
// the release notes, and "Install and Restart" downloads it (the signature is checked), saves
// or discards open work as closing the window would, installs it and restarts.
// After an update, the first start shows "What's New": the release notes of every version
// since the one that ran last (Help ▸ What's New in Numera shows this version's). They come
// from GitHub's list of releases; offline, the notes the update dialog showed are used.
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
    if (r.disabled) {
      const where = r.page && !r.disabled.includes(r.page) ? ` Download new versions from ${r.page}.` : "";
      return `${r.newer ? `Numera ${r.newer} is available. ` : ""}${r.disabled}${where}`;
    }
    if (!r.available) return `Numera ${r.current} is the newest version.`;
    return null;
  }

  /**
   * Why an update was not installed, in plain words, from the error the download or install
   * gave (the updater plugin's own English text). A refused update leaves the installed version
   * as it was; only a failed install that could not put the old version back does not. `e`: the error, `version`: the update's version, `page`: the releases page.
   */
  function failureText(e, version, page) {
    const raw = String(e ?? "").trim();
    const t = raw.toLowerCase();
    let why;
    if (/signed for version|does not specify the version/.test(t))
      why = `The download is signed for another version than the ${version} that was announced, so it was not installed. The update information may have been tampered with.`;
    else if (/signature verification failed|different key|signature .*could not be decoded|invalid encoding in minisign|unexpected signature algorithm|unsupported signature/.test(t))
      why = "The download is not signed with Numera's update key, so it was not installed. It may have been changed on the way, or the release is faulty.";
    else if (/invalid updater binary format|binary for the current target not found/.test(t))
      why = "The download is not the kind of installer this copy of Numera needs, so it was not installed.";
    else if (/authentication failed or was cancelled/.test(t))
      why = "The administrator's password was not given, so the update was not installed.";
    else if (/restore the previous app/.test(t))
      why = "Installing the update failed, and the previous version could not be put back in its place (the details say where it is).";
    else if (/did not stop in time/.test(t))
      return raw; // says what to do: nothing was installed
    else if (/not been downloaded|no update to download/.test(t))
      why = "The update was not downloaded yet.";
    else why = "The update could not be downloaded or installed.";
    const detail = raw ? ` Details: ${raw.replace(/\.$/, "")}.` : "";
    const kept = /restore the previous app/.test(t) ? "You" : "Numera was not changed; you";
    return `${why} ${kept} can download Numera ${version} from ${page}.${detail}`;
  }

  /**
   * What a restart for an update would stop, from update_busy's `{ code, simulations, realtime }`:
   * `{ items, hint }` for the question, or null when nothing runs.
   */
  function runsToStop(b) {
    const items = [];
    if (b?.code) items.push("the code that is running");
    const n = b?.simulations || 0;
    if (n) items.push(n === 1 ? (b.realtime ? "the real-time simulation" : "the simulation") : `${n} simulations${b.realtime ? ` (${b.realtime} in real time)` : ""}`);
    if (!items.length) return null;
    const hint = b.realtime
      ? "Real-time runs stop as with their Stop button: live outputs, CAN and serial send their safe values, connections close and recordings are finished before Numera restarts."
      : n ? "The simulation results so far are not kept." : "The code stops as with the Stop button; the variables it set stay until Numera restarts.";
    return { items, hint };
  }

  /** Semantic version order: negative when a < b (`v` prefixes and `+build` are ignored). */
  function compareVersions(a, b) {
    const parse = (v) => {
      const [core, ...pre] = String(v).trim().replace(/^v/, "").split("+")[0].split("-");
      return { n: core.split(".").map((x) => parseInt(x, 10) || 0), pre: pre.join("-") ? pre.join("-").split(".") : [] };
    };
    const x = parse(a), y = parse(b);
    for (let i = 0; i < 3; i++) if (x.n[i] !== y.n[i]) return (x.n[i] || 0) - (y.n[i] || 0);
    if (!x.pre.length || !y.pre.length) return y.pre.length - x.pre.length; // 1.0.0 > 1.0.0-rc.1
    for (let i = 0; i < Math.min(x.pre.length, y.pre.length); i++) {
      const p = x.pre[i], q = y.pre[i];
      const np = /^\d+$/.test(p), nq = /^\d+$/.test(q);
      if (p === q) continue;
      if (np && nq) return Number(p) - Number(q);
      if (np !== nq) return np ? -1 : 1;
      return p < q ? -1 : 1;
    }
    return x.pre.length - y.pre.length;
  }

  /**
   * The releases whose notes "What's New" shows, newest first: published ones after `from` up
   * to and including `to` (`from` null: `to` alone). Pre-releases only when `to` is one.
   * `releases`: GitHub's list ({ tag_name, name, body, draft, prerelease, html_url }).
   */
  function releasesBetween(releases, from, to) {
    const pre = String(to).includes("-");
    return (releases || [])
      .filter((r) => r && !r.draft && r.tag_name && (pre || !r.prerelease))
      .filter((r) => {
        const v = r.tag_name.replace(/^v/, "");
        return compareVersions(v, to) <= 0 && (from ? compareVersions(v, from) > 0 : compareVersions(v, to) === 0);
      })
      .sort((a, b) => compareVersions(b.tag_name, a.tag_name));
  }

  /** Whether this start follows an update (`last`: the version that ran before, if known). */
  function updatedSince(last, current) {
    return !!last && compareVersions(current, last) > 0;
  }

  /**
   * Release notes (GitHub Markdown) as blocks to show: { kind: "h" | "li" | "p" | "hr", spans }
   * with spans { text, strong?, code? }. Only headings, bullets, paragraphs, rules, **bold**
   * and `code` are kept; links keep their text, images and HTML tags their text or nothing.
   * Tables are left out, and so is a "Download" section (up to the next heading of its level
   * or higher, or a rule): it lists the installers, which an installed app does not need.
   * The dialog builds elements from these, so the notes never become HTML.
   */
  function noteBlocks(md) {
    const spans = (line) => {
      const t = line
        .replace(/!\[([^\]]*)\]\([^)]*\)/g, "$1")
        .replace(/\[([^\]]+)\]\([^)]*\)/g, "$1")
        .replace(/<\/?[a-z][^>]*>/gi, "");
      const out = [];
      const re = /\*\*([^*]+)\*\*|__([^_]+)__|`([^`]+)`/g;
      let at = 0, m;
      while ((m = re.exec(t))) {
        if (m.index > at) out.push({ text: t.slice(at, m.index) });
        out.push(m[3] !== undefined ? { text: m[3], code: true } : { text: m[1] ?? m[2], strong: true });
        at = re.lastIndex;
      }
      if (at < t.length) out.push({ text: t.slice(at) });
      return out;
    };
    const blocks = [];
    let para = null;
    let skip = 0; // the level of the Download heading being left out, 0 when none
    for (const raw of String(md || "").replace(/\r/g, "").split("\n")) {
      const line = raw.trim();
      let m;
      const level = (/^(#{1,6})\s/.exec(line) || [, ""])[1].length;
      if (skip && ((level && level <= skip) || /^(-{3,}|\*{3,}|_{3,}|─+)$/.test(line))) skip = 0;
      if (level && /^#{1,6}\s+downloads?\s*#*$/i.test(line)) { skip = level; para = null; continue; }
      if (skip) continue;
      if (!line) para = null;
      else if (line.startsWith("|")) para = null;
      else if (/^(-{3,}|\*{3,}|_{3,}|─+)$/.test(line)) { blocks.push({ kind: "hr" }); para = null; }
      else if ((m = /^#{1,6}\s+(.*)$/.exec(line))) { blocks.push({ kind: "h", spans: spans(m[1].replace(/\s*#+$/, "")) }); para = null; }
      else if ((m = /^(?:[-*+]|\d+[.)])\s+(.*)$/.exec(line))) { para = { kind: "li", text: m[1] }; blocks.push(para); }
      else if (para) para.text += " " + line; // a wrapped line goes on with its paragraph or bullet
      else { para = { kind: "p", text: line }; blocks.push(para); }
    }
    return blocks.map((b) => (b.text !== undefined ? { kind: b.kind, spans: spans(b.text) } : b));
  }

  const api = { checkAtStart, progressText, resultText, failureText, runsToStop, compareVersions, releasesBetween, updatedSince, noteBlocks };
  if (typeof module !== "undefined" && module.exports) {
    module.exports = api;
    return;
  }

  const TAURI = root.__TAURI__;
  const invoke = (cmd, args) => TAURI.core.invoke(cmd, args);
  let open = null; // the dialog, while it is shown

  /** Fills `el` with release notes: elements built from noteBlocks, text only. */
  function showNotes(el, md) {
    el.textContent = "";
    let list = null;
    for (const b of noteBlocks(md)) {
      if (b.kind !== "li") list = null;
      if (b.kind === "hr") { el.appendChild(document.createElement("hr")); continue; }
      const e = document.createElement(b.kind === "h" ? "h4" : b.kind);
      for (const s of b.spans) {
        const t = document.createTextNode(s.text);
        if (s.strong || s.code) e.appendChild(document.createElement(s.code ? "code" : "strong")).appendChild(t);
        else e.appendChild(t);
      }
      if (b.kind === "li") (list ||= el.appendChild(document.createElement("ul"))).appendChild(e);
      else el.appendChild(e);
    }
  }

  function show(r) {
    if (open) return;
    const d = document.createElement("dialog");
    d.className = "nm-dialog update-dialog";
    d.innerHTML = `<form method="dialog"><h3></h3><p class="muted"></p><div class="update-notes"></div><p class="update-status" aria-live="polite"></p>
      <div class="nm-dialog-buttons"><button value="later">Later</button><button value="install" class="primary" type="button">Install and Restart</button></div></form>`;
    d.querySelector("h3").textContent = `Numera ${r.version} is available`;
    d.querySelector("p.muted").textContent = `You have ${r.current}. What is new:`;
    // the notes are shown as text, never as HTML
    showNotes(d.querySelector(".update-notes"), (r.notes || "").trim() || "No release notes.");
    if (r.note) d.querySelector(".update-status").insertAdjacentElement("beforebegin", Object.assign(document.createElement("p"), { className: "hint", textContent: r.note }));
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
        // for What's New after the restart, should GitHub be out of reach then
        try { localStorage.setItem(NOTES_KEY, JSON.stringify({ version: r.version, notes: r.notes || "" })); } catch {}
        await invoke("update_install");
      } catch (e) {
        root.NumeraApp?.restartFailed?.();
        status.textContent = failureText(e, r.version, r.page);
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
      else if (r.newer) root.toast?.(`Numera ${r.newer} is available: see Help ▸ Check for Updates…`);
    } catch (e) {
      if (manual) alert(`Could not check for updates: ${e}`);
      else console.warn("update check failed:", e);
    }
  }

  // ---- What's New
  const LAST_KEY = "numera.lastVersion";
  const NOTES_KEY = "numera.updateNotes";
  const RELEASES = "https://api.github.com/repos/bbonsen/Numera/releases?per_page=50";
  const RELEASES_PAGE = "https://github.com/bbonsen/Numera/releases";

  async function whatsNew(from, to) {
    let list = null;
    try {
      const r = await fetch(RELEASES, { headers: { Accept: "application/vnd.github+json" } });
      if (r.ok) list = releasesBetween(await r.json(), from, to);
    } catch {}
    if (!list || !list.length) {
      let kept = null;
      try { kept = JSON.parse(localStorage.getItem(NOTES_KEY) || "null"); } catch {}
      list = kept && kept.version === to ? [{ tag_name: `v${to}`, body: kept.notes }] : [];
    }
    const d = document.createElement("dialog");
    d.className = "nm-dialog update-dialog";
    d.innerHTML = `<form method="dialog"><h3></h3><p class="muted"></p><div class="update-notes"></div>
      <div class="nm-dialog-buttons"><button value="ok" class="primary">OK</button></div></form>`;
    d.querySelector("h3").textContent = from ? `Numera is now ${to}` : `What’s new in Numera ${to}`;
    d.querySelector("p.muted").textContent = from
      ? list.length > 1 ? `Updated from ${from}. What changed in the ${list.length} versions since:` : `Updated from ${from}. What is new:`
      : "";
    // newest version first, as text (showNotes)
    showNotes(d.querySelector(".update-notes"), list.length
      ? list.map((r) => `# ${r.name || "Numera " + r.tag_name.replace(/^v/, "")}\n\n${(r.body || "No release notes.").trim()}`).join("\n\n---\n\n")
      : `The release notes could not be loaded. They are at ${RELEASES_PAGE}.`);
    d.addEventListener("close", () => d.remove());
    document.body.appendChild(d);
    d.showModal();
  }

  async function afterStart() {
    let current;
    try { current = await TAURI.app.getVersion(); } catch { return; }
    let last = null;
    try {
      last = localStorage.getItem(LAST_KEY);
      localStorage.setItem(LAST_KEY, current);
    } catch {}
    if (updatedSince(last, current)) {
      await whatsNew(last, current);
      try { localStorage.removeItem(NOTES_KEY); } catch {}
    }
  }

  if (TAURI) {
    onAppEvent("whats-new", async () => whatsNew(null, await TAURI.app.getVersion()));
    afterStart();
    onAppEvent("check-updates", () => check(true));
    onAppEvent("update-progress", (p) => {
      const s = open?.querySelector(".update-status");
      if (s) s.textContent = progressText(p.received, p.total);
    });
    if (checkAtStart(root.NumeraSettings?.get("checkUpdates"), true)) setTimeout(() => check(false), 8000);
  }
  root.NumeraUpdates = { check, runsToStop, whatsNew: async () => TAURI && whatsNew(null, await TAURI.app.getVersion()) };
})(typeof window !== "undefined" ? window : globalThis);
