// Connections for live data (help "Connections"): MQTT brokers, HTTP servers, serial ports,
// UDP and CAN. They are stored on this computer by the kernel (connections.rs, in
// connections.json in Numera's configuration folder); a model names a connection and holds
// nothing else of it. Passwords and tokens go to the kernel and never come back: the dialog
// only learns whether one is stored.
//
//   NumeraConnections.open()                 the list, to add, change, test and remove
//   NumeraConnections.open({ pick: true })   …and resolves to the name chosen (or null)
//   NumeraConnections.confirmLive(plan)      before a run: what it reads and writes;
//                                            resolves to { read, write } or null
// The plain functions at the top are tested in ui/tests/connections.test.mjs.
(function (root) {
  "use strict";

  const KINDS = [
    ["mqtt", "MQTT broker"],
    ["http", "HTTP server"],
    ["serial", "Serial port"],
    ["udp", "UDP"],
    ["can", "CAN bus"],
  ];

  // The settings of each kind: [key, label, type, placeholder or default, hint]
  const FIELDS = {
    mqtt: [
      ["url", "Address", "text", "mqtt://192.168.1.10:1883"],
      ["username", "User name", "text", ""],
      ["password", "Password", "secret", ""],
      ["client_id", "Client id", "text", "automatic"],
      ["keep_alive", "Keep-alive (s)", "number", 30],
      ["clean_session", "Clean session", "check", true],
      ["ca_file", "CA file", "text", "system certificates", "mqtts:// and https:// only: a PEM file with the server's own CA, trusted instead of this computer's"],
      ["client_cert", "Client cert.", "text", "", "a PEM file, for servers that want a client certificate (with its key)"],
      ["client_key", "Client key", "text", "", "the path of its PEM key file; only the path is stored"],
    ],
    http: [
      ["url", "Address", "text", "http://192.168.1.10:8080/api"],
      ["username", "User name", "text", ""],
      ["password", "Password", "secret", ""],
      ["token", "Token", "secret", "", "sent as “Authorization: Bearer …”"],
      ["timeout", "Timeout (s)", "number", 5],
      ["ca_file", "CA file", "text", "system certificates", "mqtts:// and https:// only: a PEM file with the server's own CA, trusted instead of this computer's"],
      ["client_cert", "Client cert.", "text", "", "a PEM file, for servers that want a client certificate (with its key)"],
      ["client_key", "Client key", "text", "", "the path of its PEM key file; only the path is stored"],
    ],
    serial: [
      ["port", "Port", "port", ""],
      ["baud", "Baud rate", "number", 115200],
    ],
    udp: [
      ["host", "Host", "text", "192.168.1.20"],
      ["port", "Port", "number", 5005],
      ["local_port", "Local port", "number", "automatic"],
    ],
    can: [
      ["interface", "Interface", "text", "can0"],
      ["bitrate", "Bit rate", "number", 500000],
    ],
  };
  const SECRETS = ["password", "token"];

  function kindLabel(kind) {
    return (KINDS.find((k) => k[0] === kind) || [kind, kind])[1];
  }

  /** The host of an mqtt:// or http:// address, or "" if there is none. */
  function hostOf(url) {
    const m = /^\s*[a-z]+:\/\/(\[[^\]]*\]|[^/:?#\s]*)/i.exec(url || "");
    return m ? m[1].replace(/^\[|\]$/g, "") : "";
  }

  /** Whether the host is this computer (by name or loopback number, as the kernel decides). */
  function hostIsLocal(host) {
    const h = (host || "").toLowerCase();
    return h === "localhost" || h.endsWith(".localhost") || h === "::1" || /^127\.\d+\.\d+\.\d+$/.test(h);
  }

  /** Problems with an address being typed, before the kernel sees it. */
  function addressNote(kind, url) {
    const u = (url || "").trim();
    if (!u || !(kind === "mqtt" || kind === "http")) return null;
    const scheme = (/^([a-z]+):\/\//i.exec(u) || [])[1]?.toLowerCase();
    if (!scheme) return { error: `Write the address as ${kind}://host:port, or ${kind}s:// for an encrypted connection.` };
    const ok = kind === "mqtt" ? ["mqtt", "tcp", "mqtts", "ssl", "tls"] : ["http", "https"];
    if (!ok.includes(scheme)) return { error: `An ${kind.toUpperCase()} connection needs a ${kind}:// or ${kind}s:// address.` };
    return null;
  }

  /** Whether the address is encrypted (TLS). */
  function isEncrypted(url) {
    return /^\s*(mqtts|ssl|tls|https):\/\//i.test(url || "");
  }

  /** The warning shown when a password or token would go unencrypted to another computer. */
  function plainSecretWarning(kind, url, secrets) {
    if (!(kind === "mqtt" || kind === "http")) return "";
    const host = hostOf(url);
    if (!host || hostIsLocal(host) || addressNote(kind, url) || isEncrypted(url)) return "";
    const which = SECRETS.filter((k) => secrets[k]);
    if (!which.length) return "";
    return `The ${which.join(" and the ")} would go unencrypted to ${host}: anyone on the network between can read ${which.length > 1 ? "them" : "it"}.`;
  }

  /** The arguments of `connection_add` / `connection_set` from the form's values.
   *  `values` holds strings (checkboxes: booleans); `stored` the secrets the kernel has;
   *  `clear` the secrets to remove. A secret left empty is not sent (the stored one is kept). */
  function formToSettings(kind, values, stored = {}, clear = {}) {
    const s = {};
    for (const [key, , type] of FIELDS[kind] || []) {
      const v = values[key];
      if (type === "check") s[key] = !!v;
      else if (type === "secret") {
        if (clear[key]) s[key] = "";
        else if (v) s[key] = v;
      } else if (type === "number") {
        const t = String(v ?? "").trim();
        s[key] = t === "" ? null : Number(t);
      } else {
        const t = String(v ?? "").trim();
        s[key] = t === "" ? null : t;
      }
    }
    return s;
  }

  /** A run's plan (kernel `live_plan`) as lines of text. */
  function planLines(plan) {
    const out = [];
    for (const l of plan?.links || []) {
      const where = `${l.connection}${l.address ? ` (${l.address})` : ""}`;
      if (l.exists === false) out.push({ error: true, text: `“${l.connection}” is not a connection on this computer.` });
      if ((l.reads || []).length) out.push({ dir: "read", text: `Reads ${l.reads.join(", ")} from ${where}` });
      if ((l.writes || []).length) out.push({ dir: "write", text: `Writes ${l.writes.join(", ")} to ${where}` });
      for (const w of l.warnings || []) out.push({ warning: true, text: w });
    }
    return out;
  }

  const api = { KINDS, FIELDS, kindLabel, hostOf, hostIsLocal, addressNote, isEncrypted, plainSecretWarning, formToSettings, planLines };
  if (typeof module !== "undefined" && module.exports) {
    module.exports = api;
    return;
  }

  // ---------------------------------------------------------------- the dialog
  const call = (cmd, args) => root.call(cmd, args);
  const el = (tag, props = {}, ...kids) => {
    const e = Object.assign(document.createElement(tag), props);
    for (const k of kids) if (k != null) e.append(k);
    return e;
  };

  function open(opts = {}) {
    return new Promise((resolve) => {
      const d = el("dialog", { className: "nm-dialog connections-dialog" });
      d.setAttribute("aria-label", "Connections");
      let chosen = null;
      let list = [];
      let file = "";
      const body = el("div", { className: "conn-body" });
      const form = el("form", { method: "dialog" }, el("h3", { textContent: opts.pick ? "Choose a connection" : "Connections" }), body);
      d.append(form);

      async function load() {
        try {
          const r = await call("connections", {});
          list = r.connections || [];
          file = r.file || "";
        } catch (e) {
          list = [];
          body.replaceChildren(el("p", { className: "nm-dialog-error", textContent: String(e) }));
          return;
        }
        showList();
      }

      function showList() {
        const rows = list.filter((c) => !opts.kind || c.kind === opts.kind);
        const table = el("div", { className: "conn-list", role: "list" });
        if (!rows.length) table.append(el("p", { className: "muted", textContent: opts.kind ? `There is no ${kindLabel(opts.kind)} connection yet.` : "There are no connections yet." }));
        for (const c of rows) {
          const row = el("div", { className: "conn-row", role: "listitem" },
            el("span", { className: "conn-name", textContent: c.name }),
            el("span", { className: "conn-kind muted", textContent: kindLabel(c.kind) }),
            el("span", { className: "conn-address", textContent: c.address || "" }));
          if ((c.warnings || []).length) row.append(el("span", { className: "conn-warn", title: c.warnings.join("\n"), textContent: "⚠" }));
          const status = el("span", { className: "conn-status muted" });
          const buttons = el("span", { className: "conn-buttons" });
          const btn = (text, fn, cls = "") => buttons.append(el("button", { type: "button", textContent: text, className: cls, onclick: fn }));
          btn("Test", async () => {
            status.textContent = "Trying…";
            try {
              const r = await call("connection_test", { name: c.name });
              status.textContent = r.ok ? `✓ ${r.message}` : `✗ ${r.message}`;
              status.className = "conn-status " + (r.ok ? "ok" : "nm-dialog-error");
            } catch (e) {
              status.textContent = `✗ ${e}`;
              status.className = "conn-status nm-dialog-error";
            }
          });
          btn("Edit…", () => showForm(c));
          btn("Remove", async () => {
            if (!confirm(`Remove the connection “${c.name}”? Models that use it will not connect until you add one with this name again.`)) return;
            try {
              await call("connection_remove", { name: c.name });
              await load();
            } catch (e) {
              status.textContent = String(e);
            }
          });
          if (opts.pick) btn("Use", () => { chosen = c.name; d.close("use"); }, "primary");
          row.append(buttons, status);
          table.append(row);
        }
        const foot = el("p", { className: "hint", textContent: file ? `Stored on this computer only, in ${file}. Models hold only the name.` : "" });
        const buttons = el("div", { className: "nm-dialog-buttons" },
          el("button", { type: "button", textContent: "Add…", onclick: () => showForm(null) }),
          el("button", { value: "close", className: opts.pick ? "" : "primary", textContent: opts.pick ? "Cancel" : "Close" }));
        body.replaceChildren(table, foot, buttons);
      }

      function showForm(c) {
        const editing = !!c;
        let kind = c?.kind || opts.kind || "mqtt";
        const name = el("input", { value: c?.name || "", required: true, maxLength: 64, autocomplete: "off" });
        const kindSel = el("select", { disabled: editing });
        for (const [k, label] of KINDS) kindSel.append(el("option", { value: k, textContent: label, selected: k === kind }));
        const fields = el("fieldset");
        const note = el("p", { className: "nm-dialog-error", hidden: true });
        const warn = el("p", { className: "conn-warning", hidden: true });
        const result = el("p", { className: "conn-status", "aria-live": "polite" });
        const inputs = {};
        const clear = {};

        function values() {
          const v = {};
          for (const [k, inp] of Object.entries(inputs)) v[k] = inp.type === "checkbox" ? inp.checked : inp.value;
          return v;
        }
        function secretsNow() {
          const v = values();
          const s = {};
          for (const k of SECRETS) s[k] = !clear[k] && (!!v[k] || !!(editing && c.kind === kind && c.secrets?.[k]));
          return s;
        }
        function refresh() {
          const url = inputs.url?.value || "";
          const n = addressNote(kind, url);
          note.hidden = !n;
          note.textContent = n?.error || "";
          const w = plainSecretWarning(kind, url, secretsNow());
          warn.hidden = !w;
          warn.textContent = w ? `⚠ ${w}` : "";
        }
        function build() {
          fields.replaceChildren();
          for (const k of Object.keys(inputs)) delete inputs[k];
          for (const [key, label, type, ph, hint] of FIELDS[kind] || []) {
            const cur = c && c.kind === kind ? c.settings?.[key] : undefined;
            let inp;
            if (type === "check") {
              inp = el("input", { type: "checkbox", checked: cur ?? ph });
              fields.append(el("label", { className: "check" }, inp, " " + label));
            } else {
              inp = el("input", { autocomplete: "off", spellcheck: false });
              if (type === "number") inp.type = "number";
              if (type === "secret") {
                inp.type = "password";
                const stored = editing && c.kind === kind && c.secrets?.[key];
                inp.placeholder = stored ? "stored (leave empty to keep)" : "";
                const lab = el("label", {}, label, inp);
                fields.append(lab);
                if (stored) {
                  const rm = el("input", { type: "checkbox" });
                  rm.addEventListener("change", () => { clear[key] = rm.checked; inp.disabled = rm.checked; refresh(); });
                  fields.append(el("label", { className: "check conn-sub" }, rm, ` Remove the stored ${label.toLowerCase()}`));
                }
              } else {
                inp.value = cur ?? (type === "number" && typeof ph === "number" && !editing ? ph : "");
                if (typeof ph === "string" || type === "number") inp.placeholder = String(ph ?? "");
                if (type === "port") {
                  const dl = el("datalist", { id: "connPorts" });
                  inp.setAttribute("list", "connPorts");
                  call("serial_ports", {}).then((ports) => (ports || []).forEach((p) => dl.append(el("option", { value: p.name || p })))).catch(() => {});
                  fields.append(dl);
                }
                fields.append(el("label", {}, label, inp));
              }
              if (hint) fields.append(el("p", { className: "hint conn-sub", textContent: hint }));
            }
            inp.addEventListener("input", refresh);
            inputs[key] = inp;
          }
          refresh();
        }
        kindSel.addEventListener("change", () => { kind = kindSel.value; build(); });
        build();

        const save = el("button", { type: "button", className: "primary", textContent: editing ? "Save" : "Add" });
        const test = el("button", { type: "button", textContent: "Test" });
        test.addEventListener("click", async () => {
          result.textContent = "Trying…";
          result.className = "conn-status muted";
          try {
            const settings = formToSettings(kind, values(), {}, clear);
            for (const k of Object.keys(settings)) if (settings[k] === null) delete settings[k];
            const r = await call("connection_test", { kind, settings, name: editing ? c.name : undefined });
            result.textContent = (r.ok ? "✓ " : "✗ ") + r.message;
            result.className = "conn-status " + (r.ok ? "ok" : "nm-dialog-error");
          } catch (e) {
            result.textContent = `✗ ${e}`;
            result.className = "conn-status nm-dialog-error";
          }
        });
        save.addEventListener("click", async () => {
          const settings = formToSettings(kind, values(), {}, clear);
          try {
            if (editing) {
              const args = { name: c.name, settings };
              if (name.value.trim() !== c.name) args.new_name = name.value.trim();
              await call("connection_set", args);
            } else {
              for (const k of Object.keys(settings)) if (settings[k] === null) delete settings[k];
              await call("connection_add", { name: name.value.trim(), kind, settings });
            }
            await load();
          } catch (e) {
            result.textContent = String(e);
            result.className = "conn-status nm-dialog-error";
          }
        });
        body.replaceChildren(
          el("label", {}, "Name", name),
          el("label", {}, "Kind", kindSel),
          fields, note, warn, result,
          el("div", { className: "nm-dialog-buttons" }, test, el("button", { type: "button", textContent: "Back", onclick: showList }), save));
        name.focus();
      }

      d.addEventListener("close", () => { d.remove(); resolve(chosen); });
      document.body.append(d);
      d.showModal();
      load();
    });
  }

  /** Before a run that uses connections: what it reads and writes, with reading and writing
   *  allowed separately. Resolves to { read, write }, or null when the user cancels. */
  function confirmLive(plan) {
    return new Promise((resolve) => {
      const lines = planLines(plan);
      const reads = lines.some((l) => l.dir === "read");
      const writes = lines.some((l) => l.dir === "write");
      const missing = lines.some((l) => l.error);
      const d = el("dialog", { className: "nm-dialog connections-dialog" });
      const list = el("ul", { className: "conn-plan" });
      for (const l of lines) list.append(el("li", { className: l.error ? "nm-dialog-error" : l.warning ? "conn-warning" : "", textContent: (l.warning ? "⚠ " : "") + l.text }));
      const read = el("input", { type: "checkbox", checked: reads, disabled: !reads });
      const write = el("input", { type: "checkbox", checked: false, disabled: !writes });
      const go = el("button", { value: "run", className: "primary", textContent: "Run", disabled: missing || plan?.trusted === false });
      const form = el("form", { method: "dialog" },
        el("h3", { textContent: "Connect for this run?" }),
        el("p", { textContent: "The model uses live data:" }),
        list,
        plan?.trusted === false ? el("p", { className: "nm-dialog-error", textContent: `This model connects to nothing until you trust it: ${plan.reason || "it comes from elsewhere"}.` }) : null,
        el("label", { className: "check" }, read, " Allow reading"),
        el("label", { className: "check" }, write, " Allow writing (sends values to these devices and servers)"),
        el("div", { className: "nm-dialog-buttons" },
          missing ? el("button", { type: "button", textContent: "Connections…", onclick: () => open() }) : null,
          el("button", { value: "cancel", textContent: "Cancel" }), go));
      d.append(form);
      d.addEventListener("close", () => {
        d.remove();
        resolve(d.returnValue === "run" ? { read: read.checked, write: write.checked } : null);
      });
      document.body.append(d);
      d.showModal();
      form.querySelector('button[value="cancel"]').focus();
    });
  }

  root.NumeraConnections = { open, confirmLive, ...api };
})(typeof window !== "undefined" ? window : globalThis);
