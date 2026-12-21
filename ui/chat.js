// The AI assistant: a chat panel on the right that talks to a model of the user's choice.
//
// Two kinds of provider: OpenAI-compatible servers (Ollama, LM Studio, llama.cpp, vLLM, OpenAI
// and many others: POST {base}/chat/completions) and Anthropic (POST {base}/v1/messages).
// The settings, the API key among them, are kept by the kernel in Numera's own settings file
// in the user's configuration folder (readable by the user only): never in notebooks,
// diagrams, exports or the browser's storage.
//
// https services are called by the page itself. Servers on this computer (http://localhost…)
// go through the kernel (ai_request / ai_poll), which needs no CORS set-up on their side.
// The open notebook or diagram is sent along only while "Share" is ticked.
(function () {
  "use strict";

  const PROVIDERS = {
    openai: { label: "OpenAI-compatible (Ollama, LM Studio, OpenAI, …)", base: "http://localhost:11434/v1", model: "" },
    anthropic: { label: "Anthropic (Claude)", base: "https://api.anthropic.com", model: "claude-opus-5-5" },
  };
  // Anthropic models that take server-side fallbacks after a refusal
  const FALLBACK_MODELS = /^claude-(fable-5-[12]|opus-5(-5)?|sonnet-5-5)$/;
  const MAX_CONTEXT = 60000; // characters of notebook or diagram sent along

  const $ = (s, el = document) => el.querySelector(s);
  const esc = (s) => String(s).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);
  const icon = (id) => `<svg class="icon" aria-hidden="true"><use href="#${id}"/></svg>`;

  let settings = null; // what the kernel keeps, without the key
  const messages = []; // { role: "user" | "assistant", content }
  let busy = null; // { stop() } while an answer arrives
  let root = null;

  async function loadSettings() {
    try {
      settings = await call("ai_settings", {});
    } catch {
      settings = { provider: "", base_url: "", model: "", has_key: false };
    }
    return settings;
  }
  const provider = () => (settings && PROVIDERS[settings.provider] ? settings.provider : "openai");
  const baseUrl = () => (settings?.base_url || PROVIDERS[provider()].base).replace(/\/+$/, "");
  const modelName = () => settings?.model || PROVIDERS[provider()].model;
  const isLocal = (url) => /^http:\/\/(localhost|127\.\d+\.\d+\.\d+|\[::1\])(:\d+)?(\/|$)/i.test(url);

  // ------------------------------------------------------------ what the model sees
  function systemPrompt(context) {
    let s =
      "You are the assistant inside Numera, an open-source numerical computing app. Numera runs a " +
      "MATLAB/Octave-compatible language in notebooks (.nmd: Markdown text cells and code cells), " +
      "scripts (.nm, sections start with %%) and a console, and simulates block diagrams " +
      "(.nmodel.json). Answer briefly and concretely. Put Numera code in fenced blocks marked " +
      "```numera, each one runnable on its own; the user can insert a block as a cell or run it " +
      "in the console with one click. Use only functions you are confident Numera has; if unsure, " +
      "say so and suggest `doc name` to check.";
    if (context) s += `\n\nThe user shares their open ${context.kind} "${context.name}":\n\n${context.text}`;
    if (context?.kind === "block diagram") s += "\n\n" + diagramEditPrompt();
    return s;
  }

  // How the model proposes a change to the shared diagram: JSON in a ```numera-diagram block.
  // The chat shows it as a list of changes with Apply and Reject (renderEdit); nothing in the
  // diagram changes until the user clicks Apply.
  function diagramEditPrompt() {
    const cat = window.NumeraModelEditor?.catalog?.() || {};
    const types = Object.entries(cat).map(([t, c]) => `${t} (${c.label}; in ${c.inputs ?? "?"}, out ${c.outputs ?? "?"}): ${JSON.stringify(c.params)}`).join("\n");
    return (
      "You can propose a change to this block diagram when the user asks for one. Write it as one " +
      "fenced block marked ```numera-diagram holding JSON: " +
      '{"summary": "one sentence", "changes": [operations]}. Operations, applied in order: ' +
      '{"op":"add","type":"gain","id":"k2","params":{"k":3},"near":"sum1"} (params override the ' +
      "defaults; near is optional, positions are chosen automatically); " +
      '{"op":"remove","id":"k2"} (its wires go too); {"op":"set","id":"k2","params":{"k":"2*Kp"}} ' +
      "(null restores the default); " +
      '{"op":"connect","from":"sum1","to":"k2:1"} (ports are "id:n", counted from 1, the first ' +
      "when left out; a wire into an input that has one replaces it); " +
      '{"op":"disconnect","from":"sum1","to":"k2:1"}; {"op":"rename","id":"k2","to":"gain2"}. ' +
      'Add "in":"sub1/inner" to work inside a subsystem. Parameters may be numbers or Numera ' +
      "expressions in strings. The user sees every change and accepts or rejects it with one " +
      "click, so explain briefly what it does and why. Block types (inputs, outputs, default " +
      "parameters):\n" + types
    );
  }

  function sharedContext() {
    const app = window.NumeraApp;
    const c = app?.chatContext?.();
    if (!c) return null;
    if (c.text.length > MAX_CONTEXT) c.text = c.text.slice(0, MAX_CONTEXT) + "\n… (cut off here)";
    return c;
  }

  // ------------------------------------------------------------ streaming
  // Feeds Server-Sent Events, piece by piece, to onEvent(data) for each `data:` line.
  function sseParser(onEvent) {
    let buf = "";
    return (text, end) => {
      buf += text;
      const lines = buf.split(/\r?\n/);
      buf = end ? "" : lines.pop();
      for (const l of lines) if (l.startsWith("data:")) onEvent(l.slice(5).trim());
    };
  }

  function buildRequest(key, context) {
    const p = provider();
    const sys = systemPrompt(context);
    const history = messages.map((m) => ({ role: m.role, content: m.content }));
    if (p === "anthropic") {
      const base = baseUrl().replace(/\/v1$/, "");
      const body = { model: modelName(), max_tokens: 16000, system: sys, messages: history, stream: true };
      const headers = {
        "content-type": "application/json",
        "anthropic-version": "2026-10-21",
        // the key belongs to the user and stays on their computer: no server in between
        "anthropic-dangerous-direct-browser-access": "true",
      };
      if (key) headers["x-api-key"] = key;
      // after a refusal by the safety classifiers, the API itself retries on a fallback model
      if (/^https:\/\/api\.anthropic\.com$/.test(base) && FALLBACK_MODELS.test(body.model)) {
        headers["anthropic-beta"] = "server-side-fallback-2026-07-01";
        body.fallbacks = "default";
      }
      return { url: `${base}/v1/messages`, headers, body: JSON.stringify(body) };
    }
    const headers = { "content-type": "application/json" };
    if (key) headers.authorization = `Bearer ${key}`;
    const body = { model: modelName(), stream: true, messages: [{ role: "system", content: sys }, ...history] };
    return { url: `${baseUrl()}/chat/completions`, headers, body: JSON.stringify(body) };
  }

  // Understands both providers' events; returns text to add, or throws on an error event.
  function eventText(data, note) {
    if (!data || data === "[DONE]") return "";
    let e;
    try { e = JSON.parse(data); } catch { return ""; }
    if (e.error) throw new Error(e.error.message || JSON.stringify(e.error));
    if (e.type === "content_block_delta" && e.delta?.type === "text_delta") return e.delta.text;
    if (e.type === "message_delta" && e.delta?.stop_reason === "refusal") note("The model declined to answer this.");
    if (e.type === "message_delta" && e.delta?.stop_reason === "max_tokens") note("The answer was cut off at the length limit.");
    const c = e.choices?.[0];
    if (c?.delta?.content) return c.delta.content;
    if (c?.finish_reason === "length") note("The answer was cut off at the length limit.");
    return "";
  }

  function errorText(status, text) {
    let msg = text.trim();
    try {
      const j = JSON.parse(text);
      msg = j.error?.message || j.message || j.error || msg;
    } catch {}
    if (status === 401 || status === 403) return `The provider refused the API key (${status}): ${msg}`;
    if (status === 404) return `Not found (404): check the base URL and the model name. ${msg}`;
    return `The provider answered ${status}: ${msg}`;
  }

  // Sends one request and streams the text to onText. Returns { stop }; resolves `done`.
  function send(req, onText, onNote) {
    let stopped = false;
    let job = null;
    const ctrl = new AbortController();
    const parse = sseParser((d) => {
      const t = eventText(d, onNote);
      if (t) onText(t);
    });
    const done = (async () => {
      if (isLocal(req.url)) {
        // through the kernel, polling for what has arrived
        ({ job } = await call("ai_request", { url: req.url, headers: req.headers, body: req.body }));
        let status = null;
        let raw = "";
        for (;;) {
          if (stopped) return;
          const r = await call("ai_poll", { job });
          if (r.error) throw new Error(r.error);
          status = r.status ?? status;
          if (status && status >= 400) raw += r.text;
          else parse(r.text, r.done);
          if (r.done) {
            if (status >= 400) throw new Error(errorText(status, raw));
            return;
          }
          await new Promise((res) => setTimeout(res, r.text ? 30 : 120));
        }
      }
      let res;
      try {
        res = await fetch(req.url, { method: "POST", headers: req.headers, body: req.body, signal: ctrl.signal });
      } catch (e) {
        if (stopped) return;
        throw new Error(`Cannot reach ${new URL(req.url).host}: ${e.message}. Check the base URL and your connection.`);
      }
      if (!res.ok) throw new Error(errorText(res.status, await res.text()));
      const reader = res.body.getReader();
      const dec = new TextDecoder();
      for (;;) {
        const { value, done: end } = await reader.read();
        parse(end ? dec.decode() : dec.decode(value, { stream: true }), end);
        if (end) return;
      }
    })();
    return {
      done,
      stop() {
        stopped = true;
        ctrl.abort();
        if (job) call("ai_cancel", { job }).catch(() => {});
      },
    };
  }

  // ------------------------------------------------------------ rendering answers
  // A small Markdown subset, escaped first: model output never becomes markup of its own.
  function inline(s) {
    return esc(s)
      .replace(/`([^`\n]+)`/g, "<code>$1</code>")
      .replace(/\*\*([^*\n]+)\*\*/g, "<strong>$1</strong>")
      .replace(/(^|[\s(])\*([^*\n]+)\*(?=[\s).,;:!?]|$)/g, "$1<em>$2</em>");
  }
  function renderMarkdown(text, edits) {
    const out = [];
    const parts = text.split(/^```/m);
    parts.forEach((part, i) => {
      if (i % 2 === 1) {
        const nl = part.indexOf("\n");
        const lang = (nl < 0 ? part : part.slice(0, nl)).trim().toLowerCase();
        const code = (nl < 0 ? "" : part.slice(nl + 1)).replace(/\n$/, "");
        if (lang === "numera-diagram" && edits) {
          edits.push({ code, closed: i < parts.length - 1 });
          out.push(`<div class="chat-edit" data-i="${edits.length - 1}"><p class="chat-wait">Proposed change to the diagram…</p></div>`);
          return;
        }
        const runnable = !lang || /^(numera|matlab|octave|m|nm)$/.test(lang);
        out.push(
          `<div class="chat-code"><pre><code>${esc(code)}</code></pre><div class="chat-code-tools">` +
            (runnable
              ? `<button type="button" data-act="insert" title="Insert as a new cell below the selected one">${icon("i-plus")}Insert as cell</button>` +
                `<button type="button" data-act="run" title="Run in the console">${icon("i-play")}Run in console</button>`
              : "") +
            `<button type="button" data-act="copy" title="Copy to the clipboard">${icon("i-copy")}Copy</button></div></div>`,
        );
        return;
      }
      let list = null;
      const flush = () => { if (list) out.push(`</${list}>`); list = null; };
      for (const para of part.split(/\n{2,}/)) {
        const lines = para.split("\n").filter((l) => l.trim());
        if (!lines.length) continue;
        for (const l of lines) {
          const h = l.match(/^(#{1,4})\s+(.*)/);
          const ul = l.match(/^\s*[-*]\s+(.*)/);
          const ol = l.match(/^\s*\d+[.)]\s+(.*)/);
          if (h) { flush(); out.push(`<h4>${inline(h[2])}</h4>`); }
          else if (ul || ol) {
            const kind = ul ? "ul" : "ol";
            if (list !== kind) { flush(); out.push(`<${kind}>`); list = kind; }
            out.push(`<li>${inline((ul || ol)[1])}</li>`);
          } else { flush(); out.push(`<p>${inline(l)}</p>`); }
        }
        flush();
      }
    });
    return out.join("");
  }

  // ------------------------------------------------------------ the panel
  function build() {
    root = document.createElement("aside");
    root.className = "chat";
    root.setAttribute("aria-label", "AI assistant");
    root.innerHTML = `
      <div class="chat-grip" title="Drag to resize"></div>
      <div class="chat-head">
        <span class="chat-title">Assistant</span>
        <span class="chat-model" id="chatModel"></span>
        <button type="button" class="icon-btn" data-act="new" title="New conversation" aria-label="New conversation">${icon("i-new")}</button>
        <button type="button" class="icon-btn" data-act="settings" title="Provider and model" aria-label="Provider and model">${icon("i-settings")}</button>
        <button type="button" class="icon-btn" data-act="close" title="Hide the assistant (Ctrl/⌘ Shift L)" aria-label="Hide the assistant">${icon("i-close")}</button>
      </div>
      <div class="chat-log" id="chatLog" aria-live="polite"></div>
      <form class="chat-form">
        <label class="chat-share" title="Send the open notebook or block diagram with each question"><input type="checkbox" id="chatShare" autocomplete="off"> Share the open <span id="chatShareWhat">notebook</span></label>
        <div class="chat-input">
          <textarea id="chatInput" rows="2" placeholder="Ask about your code, a plot or a model…  (Enter sends, Shift+Enter: new line)"></textarea>
          <button type="submit" class="chat-send" id="chatSend" title="Send (Enter)" aria-label="Send">${icon("i-send")}</button>
        </div>
      </form>`;
    document.body.appendChild(root);
    const input = $("#chatInput", root);
    $(".chat-form", root).addEventListener("submit", (e) => {
      e.preventDefault();
      busy ? stop() : ask(input.value);
    });
    input.addEventListener("keydown", (e) => {
      if (e.key === "Enter" && !e.shiftKey && !e.isComposing) {
        e.preventDefault();
        if (!busy) ask(input.value);
      }
    });
    input.addEventListener("input", () => {
      input.style.height = "auto";
      input.style.height = Math.min(input.scrollHeight, 200) + "px";
    });
    root.addEventListener("click", onClick);
    // the panel's width, dragged from its left edge
    const grip = $(".chat-grip", root);
    grip.addEventListener("pointerdown", (e) => {
      grip.setPointerCapture(e.pointerId);
      const move = (ev) => {
        const w = Math.round(Math.max(260, Math.min(window.innerWidth - ev.clientX, window.innerWidth - 480, 760)));
        document.documentElement.style.setProperty("--chat-w", w + "px");
      };
      const up = () => {
        grip.removeEventListener("pointermove", move);
        try { localStorage.setItem("numera.chatWidth", getComputedStyle(document.documentElement).getPropertyValue("--chat-w").trim()); } catch {}
        window.dispatchEvent(new Event("resize"));
      };
      grip.addEventListener("pointermove", move);
      grip.addEventListener("pointerup", up, { once: true });
    });
    showEmpty();
  }

  function showEmpty() {
    const log = $("#chatLog", root);
    if (messages.length) return;
    const configured = settings && (settings.model || settings.provider);
    log.innerHTML = `<div class="chat-empty">
      <p>Ask questions about Numera code, your results or a block diagram.</p>
      ${configured ? "" : `<p>First choose a provider and a model: a local server such as Ollama or LM Studio, or a cloud service. <button type="button" class="link" data-act="settings">Open the settings</button></p>`}
      <p class="hint">Tick <em>Share</em> to send the open notebook or diagram with your question. Nothing is shared otherwise.</p>
    </div>`;
  }

  function updateHead() {
    if (!root) return;
    $("#chatModel", root).textContent = modelName() || "no model chosen";
    const ctx = window.NumeraApp?.chatContext?.(true);
    $("#chatShareWhat", root).textContent = ctx?.kind || "notebook";
  }

  function addMessage(role, html) {
    const log = $("#chatLog", root);
    $(".chat-empty", log)?.remove();
    const el = document.createElement("div");
    el.className = `chat-msg ${role}`;
    el.innerHTML = html;
    log.appendChild(el);
    log.scrollTop = log.scrollHeight;
    return el;
  }

  async function ask(text) {
    text = text.trim();
    if (!text || busy) return;
    await loadSettings();
    updateHead();
    if (!modelName()) {
      addMessage("note", "Choose a model first: Settings → AI assistant.");
      openSettings();
      return;
    }
    const input = $("#chatInput", root);
    input.value = "";
    input.style.height = "";
    // what became of proposed changes, so the model knows
    const told = outcomes.splice(0).map((o) => `(${o})`).join(" ");
    messages.push({ role: "user", content: told ? `${told}\n\n${text}` : text });
    addMessage("user", `<p>${esc(text).replace(/\n/g, "<br>")}</p>`);
    const context = $("#chatShare", root).checked ? sharedContext() : null;
    if (context) addMessage("note", `Shared: ${esc(context.kind)} “${esc(context.name)}”`);
    const el = addMessage("assistant", `<p class="chat-wait">…</p>`);
    let answer = "";
    let frame = 0;
    const draw = () => {
      frame = 0;
      const log = $("#chatLog", root);
      const atEnd = log.scrollHeight - log.scrollTop - log.clientHeight < 40;
      const edits = [];
      el.innerHTML = renderMarkdown(answer, edits) || `<p class="chat-wait">…</p>`;
      // a proposal is shown once its block is complete
      edits.forEach((e, i) => e.closed && renderEdit(el.querySelector(`.chat-edit[data-i="${i}"]`), e.code, context?.target));
      if (atEnd) log.scrollTop = log.scrollHeight;
    };
    const notes = [];
    setBusy(true);
    try {
      const { api_key } = provider() === "openai" && isLocal(baseUrl()) && !settings.has_key ? {} : await call("ai_settings", { with_key: true });
      const req = buildRequest(api_key, context);
      const s = send(req, (t) => {
        answer += t;
        if (!frame) frame = requestAnimationFrame(draw);
      }, (n) => notes.push(n));
      busy = s;
      await s.done;
      if (frame) cancelAnimationFrame(frame);
      draw();
      if (!answer.trim() && !notes.length) notes.push("The model sent an empty answer.");
    } catch (e) {
      if (frame) cancelAnimationFrame(frame);
      draw();
      if (!answer) el.remove();
      addMessage("error", `<p>${esc(e.message || e)}</p>`);
    } finally {
      notes.forEach((n) => addMessage("note", esc(n)));
      if (answer.trim()) messages.push({ role: "assistant", content: answer });
      else messages.pop(); // nothing came back: the question can be asked again
      busy = null;
      setBusy(false);
      input.focus();
    }
  }

  function stop() {
    busy?.stop();
  }

  function setBusy(on) {
    const b = $("#chatSend", root);
    b.innerHTML = icon(on ? "i-stop" : "i-send");
    b.title = on ? "Stop" : "Send (Enter)";
    b.setAttribute("aria-label", on ? "Stop" : "Send");
    b.classList.toggle("stop", on);
  }

  // ------------------------------------------------------------ proposed diagram changes
  const proposals = new WeakMap(); // card → { edit, target }
  const outcomes = []; // told to the model with the next question
  function renderEdit(card, code, target) {
    if (!card) return;
    let edit;
    try { edit = JSON.parse(code); } catch (e) {
      card.innerHTML = `<p class="chat-edit-head">Proposed change</p><p class="chat-edit-err">The change could not be read (${esc(e.message)}). Ask the assistant to send it again.</p>`;
      return;
    }
    const ed = window.NumeraModelEditor;
    const check = target ? ed?.checkProposal?.(edit, target) : null;
    const lines = check?.lines || [];
    const blocked = !target ? "Tick Share with the diagram open and ask again to apply a change." : check?.error || null;
    card.innerHTML =
      `<p class="chat-edit-head">${icon("i-model")}Proposed change${target ? ` to “${esc(target.name)}”` : ""}</p>` +
      (edit.summary ? `<p>${esc(String(edit.summary))}</p>` : "") +
      (lines.length ? `<ul>${lines.map((l) => `<li class="${l.error ? "err" : l.warn ? "warn" : ""}">${esc(l.text)}${l.error ? `<span>${esc(l.error)}</span>` : l.warn ? `<span>${esc(l.warn)}</span>` : ""}</li>`).join("")}</ul>` : "") +
      (blocked ? `<p class="chat-edit-err">${esc(blocked)}</p>` : "") +
      `<div class="chat-edit-tools">` +
      `<button type="button" class="primary" data-act="apply-edit"${blocked ? " disabled" : ""} title="Change the diagram (one undo step)">${icon("i-check")}Apply</button>` +
      `<button type="button" data-act="reject-edit" title="Leave the diagram as it is">${icon("i-close")}Reject</button>` +
      `</div><details><summary>JSON</summary><pre><code>${esc(code)}</code></pre></details>`;
    proposals.set(card, { edit, target });
  }
  function decideEdit(card, apply) {
    const p = proposals.get(card);
    if (!p || card.classList.contains("decided")) return;
    const tools = card.querySelector(".chat-edit-tools");
    const status = (cls, text) => {
      card.querySelector(".chat-edit-status")?.remove();
      tools.insertAdjacentHTML("afterend", `<p class="chat-edit-status ${cls}">${esc(text)}</p>`);
    };
    if (!apply) {
      card.classList.add("decided", "rejected");
      tools.querySelectorAll("button").forEach((b) => (b.disabled = true));
      outcomes.push("The user rejected the proposed diagram change.");
      return status("", "Rejected: the diagram was not changed.");
    }
    const r = window.NumeraModelEditor?.applyProposal?.(p.edit, p.target) || { error: "the block editor is not available" };
    if (r.error) return status("err", `Not applied: ${r.error}.`);
    card.classList.add("decided", "applied");
    tools.querySelectorAll("button").forEach((b) => (b.disabled = true));
    outcomes.push("The user applied the proposed diagram change.");
    status("ok", "Applied. Ctrl/⌘ Z in the diagram takes it back.");
  }

  async function onClick(e) {
    const btn = e.target.closest("[data-act]");
    if (!btn) return;
    const act = btn.dataset.act;
    if (act === "apply-edit" || act === "reject-edit") return decideEdit(btn.closest(".chat-edit"), act === "apply-edit");
    if (act === "close") return toggle(false);
    if (act === "settings") return openSettings();
    if (act === "new") {
      stop();
      messages.length = 0;
      outcomes.length = 0;
      $("#chatLog", root).innerHTML = "";
      showEmpty();
      return $("#chatInput", root).focus();
    }
    const code = btn.closest(".chat-code")?.querySelector("code")?.textContent;
    if (code == null) return;
    if (act === "insert") window.NumeraApp?.insertCode?.(code);
    else if (act === "run") window.NumeraApp?.runInConsole?.(code);
    else if (act === "copy") {
      try {
        await navigator.clipboard.writeText(code);
        flash(btn, "Copied");
      } catch {
        flash(btn, "Cannot copy");
      }
    }
  }

  function flash(btn, text) {
    const old = btn.innerHTML;
    btn.textContent = text;
    setTimeout(() => (btn.innerHTML = old), 1200);
  }

  function openSettings() {
    window.NumeraApp?.openSettings?.("aiSettings");
  }

  function toggle(on) {
    const S = window.NumeraSettings;
    on = on ?? !S.get("showChat");
    S.set("showChat", on);
    if (on) {
      if (!root) build();
      loadSettings().then(() => { updateHead(); showEmpty(); });
      setTimeout(() => $("#chatInput", root)?.focus(), 0);
    }
    window.dispatchEvent(new Event("resize"));
  }

  // ------------------------------------------------------------ settings section
  async function renderSettings(fs) {
    if (!fs) return;
    await loadSettings();
    const p = provider();
    fs.innerHTML = `
      <legend>AI assistant</legend>
      <p class="hint">Any OpenAI-compatible server (Ollama, LM Studio, llama.cpp, OpenAI, …) or Anthropic. The API key stays in a settings file on this computer, readable by you only; it is never saved in notebooks, diagrams or exports.</p>
      <label class="row stacked">Provider <select name="aiProvider">${Object.entries(PROVIDERS).map(([v, d]) => `<option value="${v}"${v === p ? " selected" : ""}>${esc(d.label)}</option>`).join("")}</select></label>
      <label class="row stacked">Base URL <input name="aiBase" value="${esc(settings.base_url || "")}" placeholder="${esc(PROVIDERS[p].base)}" spellcheck="false" autocomplete="off"></label>
      <label class="row stacked">Model <span class="folder-row"><input name="aiModel" list="aiModels" value="${esc(settings.model || "")}" placeholder="${esc(PROVIDERS[p].model || "e.g. llama3.2, qwen2.5-coder")}" spellcheck="false" autocomplete="off"><button type="button" data-ai="models" title="Ask the server which models it has">List</button></span></label>
      <datalist id="aiModels"></datalist>
      <label class="row stacked">API key <input name="aiKey" type="password" value="" placeholder="${settings.has_key ? `saved ${esc(settings.key_hint || "")} · type to replace` : p === "openai" ? "not needed for local servers" : "required"}" autocomplete="off" spellcheck="false"></label>
      <div class="ai-actions">
        ${settings.has_key ? `<button type="button" class="link" data-ai="forget">Forget the key</button>` : ""}
        <span class="ai-status" role="status"></span>
      </div>`;
    const status = $(".ai-status", fs);
    const say = (t, bad) => {
      status.textContent = t;
      status.classList.toggle("bad", !!bad);
    };
    const save = async (fields) => {
      try {
        settings = await call("ai_settings_set", fields);
        say("Saved.");
        updateHead();
      } catch (e) {
        say(String(e.message || e), true);
      }
    };
    fs.addEventListener("change", async (e) => {
      const t = e.target;
      if (t.name === "aiProvider") {
        // another provider: its own defaults, the key forgotten (it belongs to the old one)
        await save({ provider: t.value, base_url: "", model: "", api_key: "" });
        renderSettings(fs);
      } else if (t.name === "aiBase") save({ provider: provider(), base_url: t.value.trim() });
      else if (t.name === "aiModel") save({ provider: provider(), model: t.value.trim() });
      else if (t.name === "aiKey" && t.value) {
        await save({ provider: provider(), api_key: t.value.trim() });
        renderSettings(fs);
      }
    });
    fs.addEventListener("click", async (e) => {
      const act = e.target.closest("[data-ai]")?.dataset.ai;
      if (act === "forget") {
        await save({ api_key: "" });
        renderSettings(fs);
      } else if (act === "models") {
        say("Asking the server…");
        try {
          const list = await listModels();
          $("#aiModels", fs).innerHTML = list.map((m) => `<option value="${esc(m)}">`).join("");
          say(list.length ? `${list.length} models: click the Model field to choose.` : "The server lists no models.");
        } catch (err) {
          say(String(err.message || err), true);
        }
      }
    });
  }

  async function listModels() {
    const { api_key: key } = await call("ai_settings", { with_key: true });
    const anthropic = provider() === "anthropic";
    const url = anthropic ? `${baseUrl().replace(/\/v1$/, "")}/v1/models?limit=100` : `${baseUrl()}/models`;
    const headers = anthropic
      ? { "anthropic-version": "2026-10-21", "anthropic-dangerous-direct-browser-access": "true", ...(key ? { "x-api-key": key } : {}) }
      : key ? { authorization: `Bearer ${key}` } : {};
    let status, text;
    if (isLocal(url)) {
      const { job } = await call("ai_request", { url, method: "GET", headers });
      text = "";
      for (;;) {
        const r = await call("ai_poll", { job });
        if (r.error) throw new Error(r.error);
        text += r.text;
        status = r.status;
        if (r.done) break;
        await new Promise((res) => setTimeout(res, 60));
      }
    } else {
      let res;
      try { res = await fetch(url, { headers }); } catch (e) { throw new Error(`Cannot reach ${new URL(url).host}: ${e.message}`); }
      status = res.status;
      text = await res.text();
    }
    if (status >= 400) throw new Error(errorText(status, text));
    const j = JSON.parse(text);
    return (j.data || j.models || []).map((m) => m.id || m.name).filter(Boolean).sort();
  }

  // ------------------------------------------------------------ start
  document.addEventListener("DOMContentLoaded", () => {
    if (document.body.classList.contains("model-window") || document.body.classList.contains("figure-window")) return;
    window.NumeraSettings?.on("showChat", (on) => { if (on && !root) build(); });
    if (window.NumeraSettings?.get("showChat")) {
      build();
      loadSettings().then(() => { updateHead(); showEmpty(); });
    }
    document.getElementById("btnChat")?.addEventListener("click", () => toggle());
    window.addEventListener("keydown", (e) => {
      if ((e.ctrlKey || e.metaKey) && e.shiftKey && !e.altKey && e.key.toLowerCase() === "l") {
        e.preventDefault();
        toggle();
      }
    });
    // the share label follows what is open
    document.addEventListener("pointerup", () => root && updateHead(), true);
  });

  window.NumeraChat = { toggle, renderSettings, _test: { renderMarkdown, eventText, sseParser, buildRequest } };
})();
