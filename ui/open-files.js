// Opening files that are not Numera documents: a Modelica model (.mo) or a Functional Mock-up
// Unit (.fmu), double-clicked in the system's file manager, chosen in Open With, or opened from
// the Files tab. app.js's openPath hands them here.
//
// .mo  is imported with `importmodelica` into a new block diagram next to it (`motor.nsim`, or
//      `motor-2.nsim` when that exists; nothing is overwritten), which then opens.
// .fmu shows what the FMU is (name, FMI version, inputs, outputs, parameters) and offers a new
//      block diagram next to it with an FMU block that uses it. An FMU is a component, not a
//      model of its own, so opening it as a diagram would hide what it needs (inputs to drive
//      it, somewhere for its outputs to go); the description lets the user decide.
// The plain helpers are exported for ui/tests/open-files.test.mjs.
(function (root) {
  "use strict";

  const KINDS = [
    [/\.mo$/i, "modelica"],
    [/\.fmu$/i, "fmu"],
  ];
  /** "modelica", "fmu" or null. */
  function kindOf(path) {
    return (KINDS.find(([re]) => re.test(path || "")) || [])[1] || null;
  }

  function split(path) {
    const at = Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"));
    const dir = path.slice(0, at + 1);
    const name = path.slice(at + 1);
    const dot = name.lastIndexOf(".");
    return { dir, stem: dot > 0 ? name.slice(0, dot) : name };
  }

  /** A model path next to `path` that is not taken (`taken`: the folder's file names). */
  function freeModelPath(path, taken) {
    const { dir, stem } = split(path);
    const lower = new Set([...taken].map((n) => n.toLowerCase()));
    for (let i = 1; ; i++) {
      const name = `${stem}${i === 1 ? "" : "-" + i}.nsim`;
      if (!lower.has(name.toLowerCase())) return dir + name;
    }
  }

  /** Numera code that imports `src` into `dst` (single quotes keep Windows backslashes). */
  function importCode(src, dst) {
    const q = (s) => `'${String(s).replace(/'/g, "''")}'`;
    return `importmodelica(${q(src)}, ${q(dst)});`;
  }

  /** A block diagram with one FMU block for `fmuName` (relative to the model's folder). */
  function fmuModel(fmuName, stem) {
    return { name: stem, dt: 0.001, t_end: 10, solver: "rk4", blocks: [{ id: "fmu", type: "fmu", file: fmuName, pos: [200, 100] }], connections: [] };
  }

  const api = { kindOf, freeModelPath, importCode, fmuModel };
  if (typeof module !== "undefined" && module.exports) {
    module.exports = api;
    return;
  }

  const esc = (s) => String(s ?? "").replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);
  const nameOf = (p) => p.split(/[\\/]/).pop();

  async function takenNames(path) {
    const r = await call("list_dir", { path: split(path).dir || "." });
    return (r.entries || []).map((e) => e.name);
  }

  async function openModelica(path) {
    try {
      const dst = freeModelPath(path, await takenNames(path));
      const r = await call("eval", { code: importCode(path, dst) });
      if (r?.error) throw r.error.message;
      toast(`Imported ${nameOf(path)} as ${nameOf(dst)}`);
      ModelView.open(dst);
    } catch (e) {
      toast(`Could not import ${nameOf(path)}: ${e}`, true);
    }
  }

  async function openFmu(path) {
    let info;
    try {
      info = await call("fmu_info", { file: path });
    } catch (e) {
      return toast(`Could not read ${nameOf(path)}: ${e}`, true);
    }
    const list = (xs) => (xs?.length ? xs.map((x) => `<code>${esc(x)}</code>`).join(", ") : "none");
    const kinds = [info.cs && "co-simulation", info.me && "model exchange"].filter(Boolean).join(" and ") || "neither co-simulation nor model exchange";
    const d = document.createElement("dialog");
    d.className = "nm-dialog fmu-dialog";
    d.innerHTML = `<form method="dialog"><h3>${esc(info.model_name || nameOf(path))}</h3>
      <p class="muted">${esc(nameOf(path))}: a Functional Mock-up Unit, FMI ${esc(info.fmi)}, ${esc(kinds)}${info.step_size ? `, step ${esc(info.step_size)} s` : ""}.</p>
      <p><b>Inputs:</b> ${list(info.inputs)}<br><b>Outputs:</b> ${list(info.outputs)}</p>
      ${info.params?.length ? `<div class="fmu-params"><b>Parameters</b><ul>${info.params.map((p) => `<li><code>${esc(p.name)}</code> = ${esc(p.start ?? "?")}${p.description ? ` <span class="muted">${esc(p.description)}</span>` : ""}</li>`).join("")}</ul></div>` : ""}
      <p class="muted">Numera runs an FMU as a block of a block diagram. A new diagram next to it, with an FMU block that uses it, is a place to start: connect its inputs and outputs.</p>
      <div class="nm-dialog-buttons"><button value="close">Close</button><button value="model" class="primary">New Block Diagram with It</button></div></form>`;
    d.addEventListener("close", async () => {
      d.remove();
      if (d.returnValue !== "model") return;
      try {
        const dst = freeModelPath(path, await takenNames(path));
        await call("save_model", { path: dst, model: fmuModel(nameOf(path), split(dst).stem) });
        ModelView.open(dst);
      } catch (e) {
        toast(`Could not make the block diagram: ${e}`, true);
      }
    });
    document.body.appendChild(d);
    d.showModal();
    d.querySelector("button.primary").focus();
  }

  root.NumeraOpenFiles = {
    handles: (path) => !!kindOf(path),
    open: (path) => (kindOf(path) === "fmu" ? openFmu(path) : openModelica(path)),
  };
})(typeof window !== "undefined" ? window : globalThis);
