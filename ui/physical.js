// Physical components in the block editor: their schematic symbols, where their ports sit,
// and how their values read. Pure functions, no DOM: model-editor.js draws with them, and
// the tests load this file in Node.
//
// A component block is `{ "id": "C1", "type": "Capacitor", "C": 1e-6, "pos": […] }`; its
// physical ports are joined by the model's `links`, `[["R1.n", "C1.p"], …]`, its signal
// ports (a driven source's input, a sensor's output) by ordinary connections. The kernel's
// `physical_components` command lists the components (ports, parameters, symbol name).
//
// A symbol is drawn in its own frame, w × h, unturned: physical ports by name, signal inputs
// and outputs in order, each as [x, y, side]. `rotation` (90, 180, 270, clockwise) turns
// the symbol with its ports; the texts on it stay upright.
(function (root) {
  "use strict";

  /** The colour of a domain's ports and links. */
  const DOMAIN_COLOR = { electrical: "#3b82f6", translational: "#16a34a", rotational: "#d97706" };

  // ------------------------------------------------------------ drawing pieces
  const f = (x) => Math.round(x * 10) / 10;
  /** A zigzag from x0 to x1 at height y: `n` peaks of height `a`. */
  function zigzag(x0, x1, y, n = 3, a = 8) {
    const step = (x1 - x0) / (2 * n);
    let d = `M${x0},${y}`;
    for (let k = 0; k < 2 * n; k++) d += ` L${f(x0 + step * (k + 0.5))},${y + (k % 2 ? a : -a)}`;
    return d + ` L${x1},${y}`;
  }
  /** A coil spring seen from the side, from x0 to x1 at height y. */
  function coil(x0, x1, y, loops = 5, a = 9) {
    const back = 5, fwd = (x1 - x0 + back * (loops - 1)) / loops;
    let d = `M${x0},${y}`;
    for (let k = 0; k < loops; k++) {
      d += ` c0,${-a * 1.4} ${f(fwd)},${-a * 1.4} ${f(fwd)},0`;
      if (k < loops - 1) d += ` c0,${a * 0.8} ${-back},${a * 0.8} ${-back},0`;
    }
    return d;
  }
  /** A dashpot from x0 to x1 at height y: a rod with a piston in an open cylinder. */
  function dashpot(x0, x1, y, a = 9) {
    const m = (x0 + x1) / 2;
    return `M${x0},${y} H${m - 4} M${m - 4},${y - a + 3} V${y + a - 3} M${m - 10},${y - a} H${m + 12} V${y + a} H${m - 10} M${m + 12},${y} H${x1}`;
  }
  /** A wall with hatching on its left, its face at x, from y0 to y1. */
  const wall = (x, y0, y1) => {
    let d = `M${x},${y0} V${y1}`;
    for (let y = y0 + 4; y <= y1; y += 7) d += ` M${x},${y} l-7,7`;
    return d;
  };
  const line = (x0, y0, x1, y1) => `M${x0},${y0} L${x1},${y1}`;
  const path = (d, cls = "") => `<path class="sym${cls ? " " + cls : ""}" d="${d}"/>`;
  const circle = (cx, cy, r, cls = "") => `<circle class="sym${cls ? " " + cls : ""}" cx="${cx}" cy="${cy}" r="${r}"/>`;

  // ------------------------------------------------------------ the symbols
  const L = "left", R = "right", T = "top", B = "bottom";
  /** A two-port symbol across w × h with its ports at the middle of the left and right edges. */
  const twoPort = (w, h, a, b) => ({ [a]: [0, h / 2, L], [b]: [w, h / 2, R] });
  const pins = (w, h) => twoPort(w, h, "p", "n");
  const flanges = (w, h) => twoPort(w, h, "flange_a", "flange_b");
  /** A round source or meter on a two-pin line. */
  const roundOnLine = (w, h, r = 14) => path(`M0,${h / 2} H${w / 2 - r} M${w / 2 + r},${h / 2} H${w}`) + circle(w / 2, h / 2, r, "fill");
  const upright = (w, h) => ({ p: [w / 2, 0, T], n: [w / 2, h, B] });
  const roundUpright = (w, h, r = 14) => path(`M${w / 2},0 V${h / 2 - r} M${w / 2},${h / 2 + r} V${h}`) + circle(w / 2, h / 2, r, "fill");
  const sensorBody = (w, h, r = 11) => path(`M0,${h / 2} H${w / 2 - r}`) + circle(w / 2, h / 2, r, "fill") + path(`M${w / 2 + r},${h / 2} H${w}`);

  const SYMBOLS = {
    // ---- electrical
    ground: { w: 40, h: 34, ports: { p: [20, 0, T] }, body: path(`M20,0 V14 M6,14 H34 M11,21 H29 M16,28 H24`) },
    resistor: { w: 80, h: 30, ports: pins(80, 30), body: path(`M0,15 H18`) + path(zigzag(18, 62, 15, 3, 8)) + path(`M62,15 H80`) },
    capacitor: { w: 60, h: 34, ports: pins(60, 34), body: path(`M0,17 H26 M34,17 H60`) + path(`M26,4 V30 M34,4 V30`, "thick") },
    inductor: { w: 80, h: 30, ports: pins(80, 30), body: path(`M0,18 H16 a6,6 0 0 1 12,0 a6,6 0 0 1 12,0 a6,6 0 0 1 12,0 a6,6 0 0 1 12,0 H80`) },
    // sources and the voltmeter stand upright, as on a schematic: p on top, n below
    voltage_source: { w: 40, h: 70, ports: upright(40, 70), body: roundUpright(40, 70) + path(`M17,27 h6 M20,24 v6 M17,44 h6`) },
    signal_voltage: { w: 44, h: 70, ports: upright(44, 70), ins: [[0, 35, L]], body: path(`M0,35 H8`) + roundUpright(44, 70) + path(`M19,27 h6 M22,24 v6 M19,44 h6`) },
    current_source: { w: 40, h: 70, ports: upright(40, 70), body: roundUpright(40, 70) + path(`M20,25 V44 M15,39 L20,45 L25,39`) },
    signal_current: { w: 44, h: 70, ports: upright(44, 70), ins: [[0, 35, L]], body: path(`M0,35 H8`) + roundUpright(44, 70) + path(`M22,25 V44 M17,39 L22,45 L27,39`) },
    voltmeter: { w: 44, h: 70, ports: upright(44, 70), outs: [[44, 35, R]], body: roundUpright(44, 70, 13) + path(`M35,35 H44`), texts: [[22, 35, "V"]] },
    ammeter: { w: 70, h: 44, ports: pins(70, 44), outs: [[35, 44, B]], body: roundOnLine(70, 44, 13) + path(`M35,35 V44`), texts: [[35, 22, "A"]] },
    diode: { w: 70, h: 30, ports: pins(70, 30), body: path(`M0,15 H25 M45,15 H70`) + `<path class="sym solid" d="M25,5 L45,15 L25,25 Z"/>` + path(`M45,4 V26`, "thick") },
    // the control signal comes in from above
    switch: {
      w: 80, h: 40, ports: { p: [0, 30, L], n: [80, 30, R] }, ins: [[40, 0, T]],
      body: path(`M0,30 H24 M56,30 H80`) + circle(26, 30, 2.5, "fill") + circle(54, 30, 2.5, "fill") + path(`M28,29 L52,16`) + path(`M40,0 V12 M37,12 H43`),
    },
    emf: {
      w: 64, h: 60, ports: { p: [26, 0, T], n: [26, 60, B], flange: [64, 30, R] },
      body: path(`M26,0 V16 M26,44 V60`) + circle(26, 30, 14, "fill") + path(`M40,30 H64`, "thick"), texts: [[26, 30, "M"]],
    },
    // ---- translational
    fixed: { w: 30, h: 50, ports: { flange: [30, 25, R] }, body: path(wall(16, 5, 45)) + path(`M16,25 H30`) },
    mass: { w: 70, h: 40, ports: flanges(70, 40), body: path(`M0,20 H12 M58,20 H70`) + `<rect class="sym fill" x="12" y="5" width="46" height="30" rx="2"/>` },
    spring: { w: 80, h: 30, ports: flanges(80, 30), body: path(`M0,17 H16`) + path(coil(16, 64, 17)) + path(`M64,17 H80`) },
    damper: { w: 80, h: 30, ports: flanges(80, 30), body: path(dashpot(0, 80, 15)) },
    spring_damper: {
      w: 80, h: 56, ports: flanges(80, 56),
      body: path(`M0,28 H14 M66,28 H80 M14,10 V46 M66,10 V46`) + path(`M14,14 H22`) + path(coil(22, 58, 14, 4, 6)) + path(`M58,14 H66`) + path(dashpot(14, 66, 42, 7)),
    },
    force: { w: 60, h: 30, ports: { flange: [60, 15, R] }, ins: [[0, 15, L]], body: path(`M0,15 H44`, "thick") + `<path class="sym solid" d="M40,7 L56,15 L40,23 Z"/>` + path(`M56,15 H60`) },
    // a rod that stops against a wall
    hard_stop: { w: 50, h: 50, ports: { flange: [0, 25, L] }, body: path(`M0,25 H22`) + path(`M22,13 V37`, "thick") + path(`M36,5 V45 M36,9 l7,7 M36,16 l7,7 M36,23 l7,7 M36,30 l7,7 M36,37 l7,7`) },
    // a block that slides on a surface
    friction: {
      w: 80, h: 40, ports: flanges(80, 40),
      body: path(`M0,16 H22 M58,16 H80`) + `<rect class="sym fill" x="22" y="4" width="36" height="24" rx="2"/>` + path(`M12,30 H68`) + path(`M18,30 l-6,8 M30,30 l-6,8 M42,30 l-6,8 M54,30 l-6,8 M66,30 l-6,8`),
    },
    position_source: { w: 60, h: 30, ports: { flange: [60, 15, R] }, ins: [[0, 15, L]], body: path(`M0,15 H14 M46,15 H60`) + `<rect class="sym fill" x="14" y="4" width="32" height="22" rx="2"/>` + path(`M20,21 H40 M36,17 L40,21 L36,25`), texts: [[30, 11, "s"]] },
    position_sensor: { w: 60, h: 30, ports: { flange: [0, 15, L] }, outs: [[60, 15, R]], body: sensorBody(60, 30), texts: [[30, 15, "s"]] },
    speed_sensor: { w: 60, h: 30, ports: { flange: [0, 15, L] }, outs: [[60, 15, R]], body: sensorBody(60, 30), texts: [[30, 15, "v"]] },
    force_sensor: { w: 60, h: 40, ports: flanges(60, 40), outs: [[30, 40, B]], body: sensorBody(60, 40) + path(`M30,31 V40`), texts: [[30, 20, "f"]] },
    // ---- rotational
    rotational_fixed: { w: 30, h: 50, ports: { flange: [30, 25, R] }, body: path(wall(16, 5, 45)) + path(`M16,25 H30`, "thick") },
    inertia: { w: 70, h: 50, ports: flanges(70, 50), body: path(`M0,25 H24 M46,25 H70`, "thick") + `<rect class="sym fill" x="24" y="4" width="22" height="42" rx="3"/>` },
    torsion_spring: { w: 80, h: 30, ports: flanges(80, 30), body: path(`M0,17 H16`, "thick") + path(coil(16, 64, 17)) + path(`M64,17 H80`, "thick") },
    rotational_damper: { w: 80, h: 30, ports: flanges(80, 30), body: path(dashpot(0, 80, 15)) },
    torque: {
      w: 60, h: 40, ports: { flange: [60, 20, R] }, ins: [[0, 20, L]],
      body: path(`M0,20 H14`) + path(`M20,29 A11,11 0 1 1 40,29`) + `<path class="sym solid" d="M35,26 L43,33 L44,23 Z"/>` + path(`M46,20 H60`, "thick"),
    },
    angle_sensor: { w: 60, h: 30, ports: { flange: [0, 15, L] }, outs: [[60, 15, R]], body: sensorBody(60, 30), texts: [[30, 15, "φ"]] },
    angular_speed_sensor: { w: 60, h: 30, ports: { flange: [0, 15, L] }, outs: [[60, 15, R]], body: sensorBody(60, 30), texts: [[30, 15, "ω"]] },
    torque_sensor: { w: 60, h: 40, ports: flanges(60, 40), outs: [[30, 40, B]], body: sensorBody(60, 40) + path(`M30,31 V40`), texts: [[30, 20, "τ"]] },
  };
  /** A component whose symbol is unknown (a user component, later): a box with its ports. */
  function boxSymbol(c) {
    const left = c.ports.filter((_, k) => k % 2 === 0), right = c.ports.filter((_, k) => k % 2 === 1);
    const h = Math.max(40, 24 * Math.max(left.length, right.length, c.inputs.length, c.outputs.length) + 12), w = 80;
    const ports = {};
    left.forEach((p, k) => { ports[p.name] = [0, (h * (k + 0.5)) / left.length, L]; });
    right.forEach((p, k) => { ports[p.name] = [w, (h * (k + 0.5)) / right.length, R]; });
    const ins = c.inputs.map((_, k) => [(w * (k + 1)) / (c.inputs.length + 1), 0, T]);
    const outs = c.outputs.map((_, k) => [(w * (k + 1)) / (c.outputs.length + 1), h, B]);
    return { w, h, ports, ins, outs, body: `<rect class="sym fill" x="6" y="6" width="${w - 12}" height="${h - 12}" rx="3"/>`, texts: [[w / 2, h / 2, c.name.slice(0, 10)]] };
  }
  /** The symbol of a component (its catalog entry). */
  const symbolOf = (c) => (c && SYMBOLS[c.icon]) || boxSymbol(c || { ports: [], inputs: [], outputs: [], name: "?" });

  // ------------------------------------------------------------ turning
  const rotOf = (b) => ((((b.rotation || 0) % 360) + 360) % 360) - ((((b.rotation || 0) % 360) + 360) % 90);
  const SIDES = [T, R, B, L]; // clockwise
  const turnSide = (side, r) => SIDES[(SIDES.indexOf(side) + r / 90) % 4];
  /** The size of a turned symbol. */
  const turnedSize = (s, r) => (r % 180 ? [s.h, s.w] : [s.w, s.h]);
  /** A point of the symbol's own frame in the turned block's frame. */
  function turnPoint(s, r, x, y) {
    if (r === 90) return [s.h - y, x];
    if (r === 180) return [s.w - x, s.h - y];
    if (r === 270) return [y, s.w - x];
    return [x, y];
  }
  const turnPort = (s, r, [x, y, side]) => [...turnPoint(s, r, x, y), turnSide(side, r)];

  /** The SVG transform that draws the symbol's frame turned by r into the block's frame. */
  function transform(s, r) {
    if (!r) return "";
    const [w, h] = turnedSize(s, r);
    return `translate(${w / 2} ${h / 2}) rotate(${r}) translate(${-s.w / 2} ${-s.h / 2})`;
  }

  // ------------------------------------------------------------ values
  const UNIT_SHOWN = { Ohm: "Ω", "N.m": "N·m", "kg.m2": "kg·m²", "N.s/m": "N·s/m", "N.m/rad": "N·m/rad", "N.m.s/rad": "N·m·s/rad", "N.m/A": "N·m/A" };
  const showUnit = (u) => UNIT_SHOWN[u] ?? (u || "").replace(/\./g, "·");
  // SI prefixes go in front of simple units only (1 µF, 4.7 kΩ), not of N/m
  const PREFIXABLE = new Set(["V", "A", "F", "H", "Ohm", "W", "s"]);
  const PREFIX = [[1e9, "G"], [1e6, "M"], [1e3, "k"], [1, ""], [1e-3, "m"], [1e-6, "µ"], [1e-9, "n"], [1e-12, "p"]];
  const num = (x) => String(Number(x.toPrecision(4)));
  /** A parameter's value for the symbol: `10 µF`, `c = 2000 N/m`, `C = Cbig`. */
  function valueText(name, v, unit) {
    if (v === undefined || v === null || v === "") return "";
    if (typeof v !== "number") return `${name} = ${Array.isArray(v) ? v.join(" ") : v}`;
    if (PREFIXABLE.has(unit) && v !== 0 && Math.abs(v) < 1e12 && Math.abs(v) >= 1e-13) {
      const [m, p] = PREFIX.find(([m]) => Math.abs(v) >= m * 0.9995) || PREFIX[PREFIX.length - 1];
      return `${num(v / m)} ${p}${showUnit(unit)}`;
    }
    return `${name} = ${num(v)}${unit ? " " + showUnit(unit) : ""}`;
  }
  /** The value shown next to a component block (its label parameter, or its default). */
  function blockValue(c, b) {
    if (!c?.label) return "";
    const p = c.params.find((x) => x.name === c.label);
    return valueText(c.label, b[c.label] ?? p?.default, p?.unit);
  }

  // ------------------------------------------------------------ links
  /** `"R1.p"` as { id, port }. */
  function linkEnd(s) {
    const k = String(s).lastIndexOf(".");
    return k < 0 ? { id: String(s), port: "" } : { id: s.slice(0, k), port: s.slice(k + 1) };
  }
  /** The links of a diagram with a block renamed. */
  const renameLinks = (links, oldId, newId) =>
    (links || []).map(([a, b, ...m]) => [a, b].map((e) => (linkEnd(e).id === oldId ? `${newId}.${linkEnd(e).port}` : e)).concat(m));
  /** Each physical port's node: ports joined by links, directly or through other ports, share one. */
  function nodes(links) {
    const parent = new Map();
    const find = (a) => { while (parent.get(a) !== a) { parent.set(a, parent.get(parent.get(a))); a = parent.get(a); } return a; };
    const add = (a) => { if (!parent.has(a)) parent.set(a, a); };
    for (const [a, b] of links || []) { add(a); add(b); const ra = find(a), rb = find(b); if (ra !== rb) parent.set(rb, ra); }
    const out = new Map();
    for (const a of parent.keys()) out.set(a, find(a));
    return out;
  }

  /** A small palette icon (24 × 24) of a symbol. */
  function iconSvg(c) {
    const s = symbolOf(c);
    const k = Math.min(22 / s.w, 22 / s.h), w = s.w * k, h = s.h * k;
    return `<svg class="me-icon phys-icon" viewBox="0 0 24 24" aria-hidden="true"><g transform="translate(${f((24 - w) / 2)} ${f((24 - h) / 2)}) scale(${f(k * 1000) / 1000})">${s.body}${(s.texts || []).map(([x, y, t]) => `<text class="sym-text" x="${x}" y="${y}" text-anchor="middle" dominant-baseline="central">${t}</text>`).join("")}</g></svg>`;
  }

  const api = { DOMAIN_COLOR, SYMBOLS, symbolOf, rotOf, turnedSize, turnPoint, turnPort, turnSide, transform, valueText, blockValue, showUnit, linkEnd, renameLinks, nodes, iconSvg };
  if (typeof module !== "undefined" && module.exports) module.exports = api;
  else root.NumeraPhysical = api;
})(typeof window !== "undefined" ? window : globalThis);
