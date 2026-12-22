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
// The open notebook or diagram is sent along only while "Share" is ticked. Then the model also
// gets tools (chat-tools.js) to read, change and run the open files: changes are shown as a
// diff or a list with Apply and Reject, runs ask first (Settings › AI assistant), and the
// answer goes on once the user has decided.
(function () {
  "use strict";

  const PROVIDERS = {
    openai: { label: "OpenAI-compatible (Ollama, LM Studio, OpenAI, …)", base: "http://localhost:11434/v1", model: "" },
    anthropic: { label: "Anthropic (Claude)", base: "https://api.anthropic.com", model: "claude-opus-5-5" },
  };
  // Anthropic models that take server-side fallbacks after a refusal
  const FALLBACK_MODELS = /^claude-(fable-5-[12]|opus-5(-5)?|sonnet-5-5)$/;
  const MAX_CONTEXT = 60000; // characters of notebook or diagram sent along
  const MAX_ROUNDS = 16; // tool calls and answers per question
  const T = () => window.NumeraChatTools;

  const $ = (s, el = document) => el.querySelector(s);
  const esc = (s) => String(s).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);
  const icon = (id) => `<svg class="icon" aria-hidden="true"><use href="#${id}"/></svg>`;

  let settings = null; // what the kernel keeps, without the key
  // { role: "user", content } | { role: "assistant", content, calls?: [{ id, name, input }] }
  // | { role: "tool", results: [{ id, content, error? }] }: turned into each provider's format
  const messages = [];
  let noTools = false; // the model answered that it cannot use tools: ask without them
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
  function systemPrompt(context, tools) {
    let s =
      "You are the assistant inside Numera, an open-source numerical computing app. Numera runs a " +
      "MATLAB/Octave-compatible language in notebooks (.nmd: Markdown text cells and code cells), " +
      "scripts (.nm, sections start with %%) and a console, and simulates block diagrams " +
      "(.nsim). Answer briefly and concretely. Put Numera code in fenced blocks marked " +
      "```numera, each one runnable on its own; the user can insert a block as a cell or run it " +
      "in the console with one click. Use only functions you are confident Numera has; if unsure, " +
      "say so and suggest `doc name` to check.";
    if (tools) s += "\n\n" + T().PROMPT;
    if (context) s += `\n\nThe user shares their open ${context.kind} "${context.name}"${tools ? " (in view now; read_file gives the current version)" : ""}:\n\n${context.text}`;
    if (tools && window.NumeraModelEditor?.assistant?.list().length) s += "\n\nBlock types for edit_diagram (inputs, outputs, default parameters):\n" + blockTypes();
    else if (!tools && context?.kind === "block diagram") s += "\n\n" + diagramEditPrompt();
    return s;
  }

  // How the model proposes a change to the shared diagram: JSON in a ```numera-diagram block.
  // The chat shows it as a list of changes with Apply and Reject (renderEdit); nothing in the
  // diagram changes until the user clicks Apply.
  function blockTypes() {
    const cat = window.NumeraModelEditor?.catalog?.() || {};
    return Object.entries(cat).map(([t, c]) => `${t} (${c.label}; in ${c.inputs ?? "?"}, out ${c.outputs ?? "?"}${c.ports ? `; physical ports ${c.ports.join(", ")}` : ""}): ${JSON.stringify(c.params)}`).join("\n");
  }
  function diagramEditPrompt() {
    const types = blockTypes();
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
      '{"op":"disconnect","from":"sum1","to":"k2:1"}; {"op":"rename","id":"k2","to":"gain2"}; ' +
      'physical components (types with physical ports: Resistor, Capacitor, Mass, …) are joined port to port, ' +
      'undirected: {"op":"link","a":"R1.n","b":"C1.p"}, {"op":"unlink","a":"R1.n","b":"C1.p"}; every electrical ' +
      "circuit needs a Ground, mechanics a Fixed or RotationalFixed. " +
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

  // The conversation in Anthropic's format: tool calls are tool_use blocks, their results
  // tool_result blocks in a user turn; turns of the same role are merged.
  function anthropicHistory() {
    const out = [];
    const push = (role, blocks) => {
      if (!blocks.length) return;
      const last = out[out.length - 1];
      if (last?.role === role) last.content.push(...blocks);
      else out.push({ role, content: blocks });
    };
    for (const m of messages) {
      if (m.role === "user") push("user", [{ type: "text", text: m.content }]);
      else if (m.role === "assistant") push("assistant", [...(m.content.trim() ? [{ type: "text", text: m.content }] : []), ...(m.calls || []).map((c) => ({ type: "tool_use", id: c.id, name: c.name, input: c.input }))]);
      else if (m.role === "tool") push("user", m.results.map((r) => ({ type: "tool_result", tool_use_id: r.id, content: r.content, ...(r.error ? { is_error: true } : {}) })));
    }
    return out;
  }
  // …and in the OpenAI format: tool_calls on the assistant's message, one "tool" message each.
  function openaiHistory() {
    const out = [];
    for (const m of messages) {
      if (m.role === "user") out.push({ role: "user", content: m.content });
      else if (m.role === "assistant") {
        const calls = (m.calls || []).map((c) => ({ id: c.id, type: "function", function: { name: c.name, arguments: JSON.stringify(c.input) } }));
        out.push(calls.length ? { role: "assistant", content: m.content || null, tool_calls: calls } : { role: "assistant", content: m.content });
      } else if (m.role === "tool") for (const r of m.results) out.push({ role: "tool", tool_call_id: r.id, content: r.content });
    }
    return out;
  }

  function buildRequest(key, context, tools) {
    const p = provider();
    const sys = systemPrompt(context, tools);
    if (p === "anthropic") {
      const base = baseUrl().replace(/\/v1$/, "");
      const body = { model: modelName(), max_tokens: 16000, system: sys, messages: anthropicHistory(), stream: true };
      if (tools) body.tools = T().toolsFor("anthropic");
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
    const body = { model: modelName(), stream: true, messages: [{ role: "system", content: sys }, ...openaiHistory()] };
    if (tools) body.tools = T().toolsFor("openai");
    return { url: `${baseUrl()}/chat/completions`, headers, body: JSON.stringify(body) };
  }

  // Understands both providers' events; returns text to add, or throws on an error event.
  // Tool calls are collected in `calls` (by block or call index) as they stream in.
  function eventText(data, note, calls) {
    if (!data || data === "[DONE]") return "";
    let e;
    try { e = JSON.parse(data); } catch { return ""; }
    if (e.error) throw new Error(e.error.message || JSON.stringify(e.error));
    if (calls && e.type === "content_block_start" && e.content_block?.type === "tool_use") calls[`a${e.index}`] = { id: e.content_block.id, name: e.content_block.name, json: "" };
    if (calls && e.type === "content_block_delta" && e.delta?.type === "input_json_delta" && calls[`a${e.index}`]) calls[`a${e.index}`].json += e.delta.partial_json || "";
    if (calls) {
      for (const tc of e.choices?.[0]?.delta?.tool_calls || []) {
        const t = (calls[`o${tc.index ?? 0}`] ||= { id: "", name: "", json: "" });
        if (tc.id) t.id = tc.id;
        if (tc.function?.name && !t.name) t.name = tc.function.name;
        const a = tc.function?.arguments;
        if (a != null) t.json += typeof a === "string" ? a : JSON.stringify(a);
      }
    }
    if (e.type === "content_block_delta" && e.delta?.type === "text_delta") return e.delta.text;
    if (e.type === "message_delta" && e.delta?.stop_reason === "refusal") note("The model declined to answer this.");
    if (e.type === "message_delta" && e.delta?.stop_reason === "max_tokens") note("The answer was cut off at the length limit.");
    const c = e.choices?.[0];
    if (c?.delta?.content) return c.delta.content;
    if (c?.finish_reason === "length") note("The answer was cut off at the length limit.");
    return "";
  }

  /** The tool calls collected by eventText: [{ id, name, input, bad? }]. */
  function finishCalls(calls) {
    return Object.values(calls).filter((t) => t.name).map((t, i) => {
      let input = {};
      let bad = null;
      try { input = t.json.trim() ? JSON.parse(t.json) : {}; } catch (e) { bad = e.message; }
      if (!input || typeof input !== "object" || Array.isArray(input)) input = {};
      return { id: t.id || `call_${Date.now().toString(36)}_${i}`, name: t.name, input, ...(bad ? { bad } : {}) };
    });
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
  function send(req, onText, onNote, calls) {
    // an API key and notebook text never go over plain http to another computer (review SE-4)
    if (/^http:/i.test(req.url) && !isLocal(req.url)) {
      const msg = `Not sending to ${req.url}: plain http is only for servers on this computer. Use an https address in Settings › AI assistant.`;
      return { stop() {}, done: Promise.reject(new Error(msg)) };
    }
    let stopped = false;
    let job = null;
    const ctrl = new AbortController();
    const parse = sseParser((d) => {
      const t = eventText(d, onNote, calls);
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
        <label class="chat-share" title="Send the open notebook or block diagram with each question, and let the assistant read, change (after your OK) and run your open files"><input type="checkbox" id="chatShare" autocomplete="off"> Share the open <span id="chatShareWhat">notebook</span></label>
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
        window.NumeraLayout?.keep("chat");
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
      <p class="hint">Tick <em>Share</em> to send the open notebook or diagram with your question. Then the assistant can also read your open scripts, notebooks and block diagrams, propose changes that you apply or reject, and run code or a simulation to check its work. Nothing is shared otherwise.</p>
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
    const asked = messages.length;
    addMessage("user", `<p>${esc(text).replace(/\n/g, "<br>")}</p>`);
    const share = $("#chatShare", root).checked;
    let context = share ? sharedContext() : null;
    const target = context?.target;
    if (context) addMessage("note", `Shared: ${esc(context.kind)} “${esc(context.name)}”${T() && !noTools ? " · the assistant may read, change and run open files" : ""}`);
    let stopped = false;
    let current = null; // the request streaming now
    busy = {
      stop() {
        stopped = true;
        current?.stop();
        for (const f of [...waiting]) f(null); // cards waiting for a decision
      },
    };
    setBusy(true);
    try {
      const { api_key } = provider() === "openai" && isLocal(baseUrl()) && !settings.has_key ? {} : await call("ai_settings", { with_key: true });
      for (let round = 0; !stopped; round++) {
        if (round >= MAX_ROUNDS) {
          addMessage("note", `The assistant stopped after ${MAX_ROUNDS} steps. Ask it to go on if there is more to do.`);
          break;
        }
        const tools = share && !noTools && !!T();
        if (round > 0 && share) context = sharedContext() || context; // with the changes made so far
        let r;
        try {
          r = await streamAnswer(api_key, context, tools, target, (s) => (current = s));
        } catch (e) {
          // a model or server without tools: ask again without them
          if (tools && /tool|function/i.test(String(e.message || e)) && /support|unknown|invalid|not allowed|unrecognized|extra/i.test(String(e.message || e))) {
            noTools = true;
            addMessage("note", "This model cannot use tools here: it answers without reading or changing your files.");
            round--;
            continue;
          }
          throw e;
        }
        const calls = stopped ? [] : r.calls;
        if (r.answer.trim() || calls.length) messages.push({ role: "assistant", content: r.answer, ...(calls.length ? { calls } : {}) });
        if (!calls.length) break;
        const results = [];
        for (const c of calls) results.push(stopped ? { id: c.id, content: "Not done: the user stopped the assistant.", error: true } : await runTool(c));
        messages.push({ role: "tool", results });
      }
    } catch (e) {
      addMessage("error", `<p>${esc(e.message || e)}</p>`);
    } finally {
      // nothing came back at all: the question can be asked again
      if (messages.length === asked) messages.pop();
      busy = null;
      setBusy(false);
      input.focus();
    }
  }

  // One answer of the model, streamed into a message of its own: { answer, calls }.
  async function streamAnswer(key, context, tools, target, started) {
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
      edits.forEach((e, i) => e.closed && renderEdit(el.querySelector(`.chat-edit[data-i="${i}"]`), e.code, target));
      if (atEnd) log.scrollTop = log.scrollHeight;
    };
    const notes = [];
    const acc = {};
    try {
      const s = send(buildRequest(key, context, tools), (t) => {
        answer += t;
        if (!frame) frame = requestAnimationFrame(draw);
      }, (n) => notes.push(n), acc);
      started(s);
      await s.done;
      if (frame) cancelAnimationFrame(frame);
      const calls = finishCalls(acc);
      if (answer.trim()) draw();
      else el.remove();
      if (!answer.trim() && !calls.length && !notes.length) notes.push("The model sent an empty answer.");
      return { answer, calls };
    } catch (e) {
      if (frame) cancelAnimationFrame(frame);
      if (answer.trim()) draw();
      else el.remove();
      throw e;
    } finally {
      notes.forEach((n) => addMessage("note", esc(n)));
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

  // ------------------------------------------------------------ tools
  // Each call gets a card in the conversation. Reading shows a line; a change shows its diff
  // or list with Apply and Reject; a run shows what runs, asks first unless Settings say
  // otherwise, and then its outcome. The model gets the result as text (JSON).
  const waiting = new Set(); // resolvers of cards waiting for the user (Stop resolves them)
  const app = () => window.NumeraApp?.assistant;
  const diagrams = () => window.NumeraModelEditor?.assistant;
  // "Always run" on a card holds for this conversation only (review SE-4): a new chat asks
  // again. Running without asking everywhere is a choice in Settings › AI assistant.
  let runThisChat = false;
  const askBeforeRun = () => !runThisChat && window.NumeraSettings?.get("aiRun") !== "auto";

  function toolCard(cls, html) {
    const el = addMessage(`tool ${cls}`, html);
    return el;
  }
  function toolLine(iconId, text) {
    toolCard("line", `<p>${icon(iconId)}${text}</p>`);
  }
  /** Show buttons on a card and wait for one: resolves to its `data-tool` value, or null (Stop). */
  function decide(card, buttons) {
    const bar = document.createElement("div");
    bar.className = "chat-edit-tools";
    bar.innerHTML = buttons.map((b) => `<button type="button" data-tool="${b.act}"${b.primary ? ' class="primary"' : ""}${b.title ? ` title="${esc(b.title)}"` : ""}>${b.icon ? icon(b.icon) : ""}${esc(b.label)}</button>`).join("");
    card.querySelector(".chat-edit").appendChild(bar);
    const log = $("#chatLog", root);
    log.scrollTop = log.scrollHeight;
    return new Promise((resolve) => {
      const done = (v) => {
        waiting.delete(done);
        bar.querySelectorAll("button").forEach((b) => (b.disabled = true));
        card.querySelector(".chat-edit").classList.add("decided");
        resolve(v);
      };
      waiting.add(done);
      bar.addEventListener("click", (e) => {
        const b = e.target.closest("[data-tool]");
        if (b && !b.disabled) done(b.dataset.tool);
      });
    });
  }
  function cardStatus(card, cls, html) {
    const box = card.querySelector(".chat-edit");
    box.querySelector(".chat-edit-status")?.remove();
    box.insertAdjacentHTML("beforeend", `<p class="chat-edit-status ${cls}">${html}</p>`);
    return box.lastElementChild;
  }
  const ok = (c, value) => ({ id: c.id, content: typeof value === "string" ? value : JSON.stringify(value) });
  const fail = (c, msg) => ({ id: c.id, content: `Error: ${msg}`, error: true });

  /** The file a tool means: { kind: "doc", doc } or { kind: "diagram", target }. */
  function resolveFile(ref, want) {
    const a = app();
    const ds = diagrams();
    const given = ref != null && String(ref).trim() !== "";
    const inView = window.NumeraApp?.chatContext?.(true)?.kind === "block diagram" ? "diagram" : "doc";
    const tryDoc = () => { const d = a?.find(given ? ref : null); return d ? { kind: "doc", doc: d } : null; };
    const tryDiagram = () => { const t = ds?.target(given ? ref : null); return t ? { kind: "diagram", target: t } : null; };
    const order = want === "diagram" ? [tryDiagram] : want === "doc" ? [tryDoc] : given || inView === "doc" ? [tryDoc, tryDiagram] : [tryDiagram, tryDoc];
    for (const f of order) { const r = f(); if (r) return r; }
    const away = window.ModelView?.awayName?.();
    if (want === "diagram" || (given && /\.nsim$/i.test(ref))) {
      throw new Error(away ? `the block diagram “${away}” is in a window of its own: ask the user to bring it back (View › Simulation in Separate Window) so you can work on it` : given ? `no open block diagram is called “${ref}”` : "no block diagram is open");
    }
    throw new Error(given ? `no open file is called “${ref}”: list_open_files names them` : "no file is open");
  }

  async function runTool(c) {
    if (c.bad) return fail(c, `the arguments are not valid JSON (${c.bad}); send them again`);
    const a = c.input;
    try {
      switch (c.name) {
        case "list_open_files": {
          toolLine("i-open", "Looked at the open files");
          const away = window.ModelView?.awayName?.();
          return ok(c, { notebooks_and_scripts: app()?.list() || [], block_diagrams: diagrams()?.list() || [], ...(away ? { note: `the block diagram “${away}” is in a window of its own, out of reach of the tools` } : {}) });
        }
        case "read_file": return ok(c, readFile(a.file));
        case "edit_file": return await editFile(c);
        case "edit_diagram": return await editDiagram(c);
        case "run_code":
        case "run_cells":
        case "simulate": return await runSomething(c);
        default: return fail(c, `there is no tool “${c.name}”`);
      }
    } catch (e) {
      toolLine("i-close", `${esc(c.name)}: ${esc(e.message || e)}`);
      return fail(c, e.message || String(e));
    }
  }

  function readFile(ref) {
    const f = resolveFile(ref);
    if (f.kind === "diagram") {
      toolLine("i-model", `Read the block diagram “${esc(f.target.name)}”`);
      return { file: { name: f.target.name, path: f.target.path, kind: "block diagram" }, model: diagrams().read(f.target) };
    }
    const info = app().describe(f.doc);
    const cells = app().cells(info.id);
    toolLine(info.script ? "i-script" : "i-notebook", `Read ${esc(info.kind)} “${esc(info.name)}”`);
    const clip = T().clip;
    const out = {
      file: { id: info.id, name: info.name, kind: info.kind },
      cells: cells.map((x, i) => ({ cell: i + 1, ...x, ...(x.output ? { output: clip(x.output, 2000) } : {}) })),
    };
    if (info.script) out.text = T().joinScript(cells);
    return out;
  }

  // the diff of a planned change, cell by cell
  function diffHtml(blocks) {
    return blocks.map((b) =>
      `<div class="chat-diff"><div class="chat-diff-head">${esc(b.title)}</div><pre>` +
      b.diff.map((l) => (l.t === "…" ? `<span class="gap">⋯ ${l.n} unchanged line${l.n > 1 ? "s" : ""}</span>` : `<span class="${l.t === "+" ? "add" : l.t === "-" ? "del" : ""}">${esc(l.t === " " ? "  " : l.t + " ")}${esc(l.s)}</span>`)).join("") +
      `</pre></div>`).join("");
  }

  async function editFile(c) {
    const a = c.input;
    const f = resolveFile(a.file, "doc");
    const info = app().describe(f.doc);
    if (info.lang) throw new Error("C source files are not changed by the assistant");
    const before = app().cells(info.id).map((x) => ({ kind: x.kind, source: x.source }));
    const plan = T().planCells(before, a, info.script);
    const card = toolCard("change",
      `<div class="chat-edit"><p class="chat-edit-head">${icon(info.script ? "i-script" : "i-notebook")}Change to “${esc(info.name)}”</p>` +
      (a.summary ? `<p>${esc(String(a.summary))}</p>` : "") +
      (plan.lines.some((l) => l.error) ? `<ul>${plan.lines.map((l) => `<li class="${l.error ? "err" : ""}">${esc(l.text)}${l.error ? `<span>${esc(l.error)}</span>` : ""}</li>`).join("")}</ul>` : "") +
      (plan.error ? `<p class="chat-edit-err">${esc(plan.error)}</p>` : diffHtml(T().previewCells(before, plan))) +
      `</div>`);
    if (plan.error) {
      card.querySelector(".chat-edit").classList.add("decided");
      return fail(c, `not applied: ${plan.error}`);
    }
    if (!plan.cells.some((p, i) => p.orig !== i || p.source !== before[p.orig]?.source || p.kind !== before[p.orig]?.kind) && plan.cells.length === before.length) {
      card.querySelector(".chat-edit").classList.add("decided");
      cardStatus(card, "", "Nothing to change.");
      return ok(c, "Nothing changed: the file already reads like this.");
    }
    const choice = await decide(card, [
      { act: "apply", label: "Apply", icon: "i-check", primary: true, title: "Change the file (it is marked as unsaved; Undo takes it back)" },
      { act: "reject", label: "Reject", icon: "i-close", title: "Leave the file as it is" },
    ]);
    if (choice !== "apply") {
      card.querySelector(".chat-edit").classList.add("rejected");
      cardStatus(card, "", choice ? "Rejected: the file was not changed." : "Stopped: the file was not changed.");
      return ok(c, choice ? "The user rejected this change: the file was not changed. Ask what they would like instead, or try another way." : "The user stopped the assistant: the file was not changed.");
    }
    // the file may have changed while the card waited
    const now = app().cells(info.id).map((x) => ({ kind: x.kind, source: x.source }));
    const plan2 = JSON.stringify(now) === JSON.stringify(before) ? plan : T().planCells(now, a, info.script);
    if (plan2.error) {
      cardStatus(card, "err", `Not applied: the file has changed since (${esc(plan2.error)}).`);
      return fail(c, `not applied: the file changed while the user looked (${plan2.error}); read it again`);
    }
    const old = app().apply(info.id, plan2.cells);
    card.querySelector(".chat-edit").classList.add("applied");
    const st = cardStatus(card, "ok", `Applied. <button type="button" class="link" data-tool="undo">Undo</button> <span class="hint">(or Ctrl/⌘ Z in a changed cell)</span>`);
    st.querySelector("button").addEventListener("click", (e) => {
      app().restore(info.id, old);
      e.target.closest("p").innerHTML = "Undone: the file is as it was before this change.";
      outcomes.push(`The user undid your change to ${info.name}.`);
    }, { once: true });
    const structural = plan2.cells.length !== before.length || plan2.cells.some((p, i) => p.orig !== i);
    return ok(c, `The user applied the change to ${info.name} (not saved yet). It has ${plan2.cells.length} cells now${structural ? "; cell numbers have changed, read the file again before changing cells by number" : ""}.`);
  }

  async function editDiagram(c) {
    const a = c.input;
    const f = resolveFile(a.file, "diagram");
    const ed = window.NumeraModelEditor;
    const edit = { summary: a.summary, changes: Array.isArray(a.changes) ? a.changes : [] };
    if (!edit.changes.length) throw new Error("give `changes`");
    const check = ed.checkProposal(edit, f.target);
    const lines = check.lines || [];
    const card = toolCard("change",
      `<div class="chat-edit"><p class="chat-edit-head">${icon("i-model")}Change to “${esc(f.target.name)}”</p>` +
      (edit.summary ? `<p>${esc(String(edit.summary))}</p>` : "") +
      (lines.length ? `<ul>${lines.map((l) => `<li class="${l.error ? "err" : l.warn ? "warn" : ""}">${esc(l.text)}${l.error ? `<span>${esc(l.error)}</span>` : l.warn ? `<span>${esc(l.warn)}</span>` : ""}</li>`).join("")}</ul>` : "") +
      (check.error ? `<p class="chat-edit-err">${esc(check.error)}</p>` : "") +
      `<details><summary>JSON</summary><pre><code>${esc(JSON.stringify(edit.changes, null, 1))}</code></pre></details></div>`);
    if (check.error) {
      card.querySelector(".chat-edit").classList.add("decided");
      const errs = lines.filter((l) => l.error).map((l) => `${l.text}: ${l.error}`);
      return fail(c, `not applied: ${errs.length ? errs.join("; ") : check.error}`);
    }
    const choice = await decide(card, [
      { act: "apply", label: "Apply", icon: "i-check", primary: true, title: "Change the diagram (one undo step)" },
      { act: "reject", label: "Reject", icon: "i-close", title: "Leave the diagram as it is" },
    ]);
    if (choice !== "apply") {
      card.querySelector(".chat-edit").classList.add("rejected");
      cardStatus(card, "", choice ? "Rejected: the diagram was not changed." : "Stopped: the diagram was not changed.");
      return ok(c, choice ? "The user rejected this change: the diagram was not changed." : "The user stopped the assistant: the diagram was not changed.");
    }
    showDiagram();
    const r = ed.applyProposal(edit, f.target);
    if (r.error) {
      cardStatus(card, "err", `Not applied: ${esc(r.error)}.`);
      return fail(c, `not applied: ${r.error}`);
    }
    card.querySelector(".chat-edit").classList.add("applied");
    cardStatus(card, "ok", "Applied. Ctrl/⌘ Z in the diagram takes it back.");
    return ok(c, `The user applied the change to ${f.target.name} (not saved yet).`);
  }
  // the diagram in view, beside the notebook if they are side by side
  function showDiagram() {
    const mv = window.ModelView;
    if (mv && document.body.dataset.view === "notebook") mv.show("model");
  }

  async function runSomething(c) {
    const a = c.input;
    let what;
    let f = null;
    if (c.name === "run_code") {
      if (!String(a.code || "").trim()) throw new Error("`code` is empty");
      what = `<p class="chat-edit-head">${icon("i-play")}Run in the console</p><pre class="chat-run-code"><code>${esc(String(a.code).trim())}</code></pre>`;
    } else if (c.name === "run_cells") {
      f = resolveFile(a.file, "doc");
      const info = app().describe(f.doc);
      const cells = Array.isArray(a.cells) && a.cells.length ? a.cells : null;
      what = `<p class="chat-edit-head">${icon("i-play")}Run ${cells ? `cell${cells.length > 1 ? "s" : ""} ${esc(cells.join(", "))} of` : "all cells of"} “${esc(info.name)}”</p>`;
      f.info = info;
      f.cells = cells;
      // what will run, cell by cell (review SE-4)
      const all = app().cells(info.id);
      const shown = (cells || all.map((_, i) => i + 1)).map((n) => [n, all[n - 1]]).filter(([, x]) => x && x.kind === "code" && x.source.trim());
      what += shown.map(([n, x]) => `<p class="chat-run-label">Cell ${n}</p><pre class="chat-run-code"><code>${esc(x.source.trim())}</code></pre>`).join("");
    } else {
      f = resolveFile(a.file, "diagram");
      what = `<p class="chat-edit-head">${icon("i-play")}Simulate “${esc(f.target.name)}”</p>`;
      // the code a simulation runs: the diagram's init code
      const init = String(diagrams().read(f.target)?.init || "").trim();
      if (init) what += `<p class="chat-run-label">Init code</p><pre class="chat-run-code"><code>${esc(init)}</code></pre>`;
    }
    const card = toolCard("run", `<div class="chat-edit">${what}</div>`);
    if (askBeforeRun()) {
      const choice = await decide(card, [
        { act: "run", label: c.name === "simulate" ? "Simulate" : "Run", icon: "i-play", primary: true },
        { act: "skip", label: "Don't run", icon: "i-close" },
        { act: "always", label: "Run all in this chat", title: "Run what the assistant asks in this conversation without asking first; a new chat asks again" },
      ]);
      if (choice === "always") runThisChat = true;
      if (choice !== "run" && choice !== "always") {
        card.querySelector(".chat-edit").classList.add("rejected");
        cardStatus(card, "", choice ? "Not run." : "Stopped: not run.");
        return ok(c, choice ? "The user chose not to run this." : "The user stopped the assistant: nothing ran.");
      }
    }
    card.querySelector(".chat-edit").classList.add("decided");
    const st = cardStatus(card, "", "Running…");
    const show = (ok2, text, detail) => {
      st.className = `chat-edit-status ${ok2 ? "ok" : "err"}`;
      st.innerHTML = esc(text) + (detail ? `<details><summary>Output</summary><pre>${esc(detail)}</pre></details>` : "");
    };
    const clip = T().clip;
    if (c.name === "run_code") {
      const r = await app().console(a.code);
      const out = { output: clip(r.output || "") };
      if (r.error) out.error = r.error.message || String(r.error);
      if (r.figures?.length) out.plots = r.figures.length;
      show(!r.error, r.error ? `Error: ${out.error}` : `Done${out.plots ? `, ${out.plots} plot${out.plots > 1 ? "s" : ""}` : ""}.`, r.output?.trim() ? r.output : "");
      return ok(c, out);
    }
    if (c.name === "run_cells") {
      const res = await app().run(f.info.id, f.cells);
      const err = res.find((x) => x.error);
      const text = res.map((x) => [x.output, x.error].filter(Boolean).join("\n")).filter(Boolean).join("\n");
      show(!err, err ? `Error in cell ${err.cell}: ${err.error}` : `Ran ${res.length} cell${res.length === 1 ? "" : "s"}.`, text);
      return ok(c, { cells: res.map((x) => ({ ...x, ...(x.output ? { output: clip(x.output, 2000) } : {}) })) });
    }
    showDiagram();
    const r = await diagrams().simulate(f.target);
    if (r.error) {
      show(false, `Error: ${r.error}`);
      return ok(c, { error: r.error });
    }
    const sum = T().summarizeSim(r.result);
    show(true, `Simulated to t = ${sum.t_end} (${sum.points} points${sum.plots ? `, ${sum.plots} plot${sum.plots > 1 ? "s" : ""}` : ""}).`);
    return ok(c, sum);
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
      noTools = false;
      runThisChat = false;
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
      <label class="row stacked">Running code and simulations the assistant asks for <select name="aiRun">
        <option value="ask"${window.NumeraSettings?.get("aiRun") !== "auto" ? " selected" : ""}>Ask me each time</option>
        <option value="auto"${window.NumeraSettings?.get("aiRun") === "auto" ? " selected" : ""}>Run without asking</option>
      </select></label>
      <p class="hint">Changes to your files are always shown first, for you to apply or reject.</p>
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
      if (t.name === "aiRun") return window.NumeraSettings?.set("aiRun", t.value);
      if (t.name === "aiProvider") {
        // another provider: its own defaults, the key forgotten (it belongs to the old one)
        await save({ provider: t.value, base_url: "", model: "", api_key: "" });
        renderSettings(fs);
      } else if (t.name === "aiBase") {
        // the key belongs to the old address: never send it to a new one (review SE-4)
        const url = t.value.trim();
        if (/^http:\/\//i.test(url) && !isLocal(url)) say("Plain http is only for servers on this computer: use https for other addresses.", true);
        await save({ provider: provider(), base_url: url, ...(settings?.has_key ? { api_key: "" } : {}) });
        renderSettings(fs);
      }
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
    if (/^http:/i.test(url) && !isLocal(url)) throw new Error("Plain http is only for servers on this computer: use an https address.");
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

  window.NumeraChat = { toggle, renderSettings, _test: { renderMarkdown, eventText, sseParser, buildRequest, finishCalls, messages } };
})();
