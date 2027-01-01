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
  const DOMAIN_COLOR = { electrical: "#3b82f6", translational: "#16a34a", rotational: "#d97706", hydraulic: "#0891b2", pneumatic: "#64748b", thermal: "#dc2626", planar: "#7c3aed" };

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
  const fports = (w, h) => twoPort(w, h, "port_a", "port_b");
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
    // (60 high, so that a signal input at the middle is on the editor's grid with the pins)
    voltage_source: { w: 40, h: 60, ports: upright(40, 60), body: roundUpright(40, 60) + path(`M17,22 h6 M20,19 v6 M17,39 h6`) },
    signal_voltage: { w: 40, h: 60, ports: upright(40, 60), ins: [[0, 30, L]], body: path(`M0,30 H6`) + roundUpright(40, 60) + path(`M17,22 h6 M20,19 v6 M17,39 h6`) },
    current_source: { w: 40, h: 60, ports: upright(40, 60), body: roundUpright(40, 60) + path(`M20,20 V39 M15,34 L20,40 L25,34`) },
    // sources that follow time: a sine or a step in the circle, the polarity or the arrow beside it
    sine_voltage: { w: 40, h: 60, ports: upright(40, 60), body: roundUpright(40, 60) + path(`M12,30 q4,-9 8,0 t8,0 M31,14 h6 M34,11 v6`) },
    step_voltage: { w: 40, h: 60, ports: upright(40, 60), body: roundUpright(40, 60) + path(`M12,35 h8 v-10 h8 M31,14 h6 M34,11 v6`) },
    sine_current: { w: 40, h: 60, ports: upright(40, 60), body: roundUpright(40, 60) + path(`M12,30 q4,-9 8,0 t8,0 M36,8 V18 M33,15 L36,19 L39,15`) },
    step_current: { w: 40, h: 60, ports: upright(40, 60), body: roundUpright(40, 60) + path(`M12,35 h8 v-10 h8 M36,8 V18 M33,15 L36,19 L39,15`) },
    signal_current: { w: 40, h: 60, ports: upright(40, 60), ins: [[0, 30, L]], body: path(`M0,30 H6`) + roundUpright(40, 60) + path(`M20,20 V39 M15,34 L20,40 L25,34`) },
    voltmeter: { w: 40, h: 60, ports: upright(40, 60), outs: [[40, 30, R]], body: roundUpright(40, 60, 13) + path(`M33,30 H40`), texts: [[20, 30, "V"]] },
    ammeter: { w: 80, h: 40, ports: pins(80, 40), outs: [[40, 40, B]], body: roundOnLine(80, 40, 13) + path(`M40,33 V40`), texts: [[40, 20, "A"]] },
    potential_sensor: { w: 40, h: 60, ports: { p: [20, 0, T] }, outs: [[40, 30, R]], body: path(`M20,0 V17`) + circle(20, 30, 13, "fill") + path(`M33,30 H40`), texts: [[20, 30, "φ"]] },
    // the current path left to right, the voltage path to the pins above and below it
    power_sensor: {
      w: 80, h: 60, ports: { pc: [0, 30, L], nc: [80, 30, R], pv: [40, 0, T], nv: [40, 60, B] }, outs: [[80, 50, R]],
      body: path(`M0,30 H27 M53,30 H80 M40,0 V17 M40,43 V60 M50,39 L60,50 H80`) + circle(40, 30, 13, "fill"), texts: [[40, 30, "W"]],
    },
    diode: { w: 70, h: 30, ports: pins(70, 30), body: path(`M0,15 H25 M45,15 H70`) + `<path class="sym solid" d="M25,5 L45,15 L25,25 Z"/>` + path(`M45,4 V26`, "thick") },
    // a diode whose bar has the bent ends of a Zener
    zener: { w: 70, h: 30, ports: pins(70, 30), body: path(`M0,15 H25 M45,15 H70`) + `<path class="sym solid" d="M25,5 L45,15 L25,25 Z"/>` + path(`M39,0 L45,4 V26 L51,30`, "thick") },
    // the control signal comes in from above
    switch: {
      w: 80, h: 40, ports: { p: [0, 30, L], n: [80, 30, R] }, ins: [[40, 0, T]],
      body: path(`M0,30 H24 M56,30 H80`) + circle(26, 30, 2.5, "fill") + circle(54, 30, 2.5, "fill") + path(`M28,29 L52,16`) + path(`M40,0 V12 M37,12 H43`),
    },
    variable_resistor: {
      w: 80, h: 40, ports: { p: [0, 30, L], n: [80, 30, R] }, ins: [[40, 0, T]],
      body: path(`M0,30 H18`) + path(zigzag(18, 62, 30, 3, 8)) + path(`M62,30 H80 M40,0 V8`) + path(`M24,42 L56,16`, "thin") + `<path class="sym solid" d="M57,15 L50,16 L54,21 Z"/>`,
    },
    // a triangle: inputs on the left (− above +), the output at its tip
    opamp: {
      w: 80, h: 60, ports: { in_n: [0, 20, L], in_p: [0, 40, L], out: [80, 30, R] },
      body: path(`M0,20 H14 M0,40 H14 M66,30 H80`) + `<path class="sym fill" d="M14,4 L66,30 L14,56 Z"/>` + path(`M19,20 h7 M19,40 h7 M22.5,36.5 v7`),
    },
    // two windings on a core: the primary's pins on the left, the secondary's on the right
    transformer: {
      w: 80, h: 60, ports: { p1: [0, 10, L], n1: [0, 50, L], p2: [80, 10, R], n2: [80, 50, R] },
      body: path(`M0,10 H24 V14 a4,4 0 0 1 0,8 a4,4 0 0 1 0,8 a4,4 0 0 1 0,8 a4,4 0 0 1 0,8 V50 H0`) + path(`M80,10 H56 V14 a4,4 0 0 0 0,8 a4,4 0 0 0 0,8 a4,4 0 0 0 0,8 a4,4 0 0 0 0,8 V50 H80`) + path(`M37,8 V52 M43,8 V52`, "thick"),
    },
    emf: {
      w: 66, h: 60, ports: { p: [26, 0, T], n: [26, 60, B], flange: [66, 30, R] },
      body: path(`M26,0 V16 M26,44 V60`) + circle(26, 30, 14, "fill") + path(`M40,30 H66`, "thick"), texts: [[26, 30, "M"]],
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
    speed_source: { w: 60, h: 30, ports: { flange: [60, 15, R] }, ins: [[0, 15, L]], body: path(`M0,15 H14 M46,15 H60`) + `<rect class="sym fill" x="14" y="4" width="32" height="22" rx="2"/>` + path(`M20,21 H40 M36,17 L40,21 L36,25`), texts: [[30, 11, "v"]] },
    position_sensor: { w: 60, h: 30, ports: { flange: [0, 15, L] }, outs: [[60, 15, R]], body: sensorBody(60, 30), texts: [[30, 15, "s"]] },
    speed_sensor: { w: 60, h: 30, ports: { flange: [0, 15, L] }, outs: [[60, 15, R]], body: sensorBody(60, 30), texts: [[30, 15, "v"]] },
    force_sensor: { w: 60, h: 40, ports: flanges(60, 40), outs: [[30, 40, B]], body: sensorBody(60, 40) + path(`M30,31 V40`), texts: [[30, 20, "f"]] },
    // ---- rotational
    rotational_fixed: { w: 30, h: 50, ports: { flange: [30, 25, R] }, body: path(wall(16, 5, 45)) + path(`M16,25 H30`, "thick") },
    inertia: { w: 70, h: 50, ports: flanges(70, 50), body: path(`M0,25 H24 M46,25 H70`, "thick") + `<rect class="sym fill" x="24" y="4" width="22" height="42" rx="3"/>` },
    torsion_spring: { w: 80, h: 30, ports: flanges(80, 30), body: path(`M0,17 H16`, "thick") + path(coil(16, 64, 17)) + path(`M64,17 H80`, "thick") },
    rotational_damper: { w: 80, h: 30, ports: flanges(80, 30), body: path(dashpot(0, 80, 15)) },
    rotational_spring_damper: {
      w: 80, h: 56, ports: flanges(80, 56),
      body: path(`M0,28 H14 M66,28 H80`, "thick") + path(`M14,10 V46 M66,10 V46`) + path(`M14,14 H22`) + path(coil(22, 58, 14, 4, 6)) + path(`M58,14 H66`) + path(dashpot(14, 66, 42, 7)),
    },
    // two discs pressed together
    rotational_friction: {
      w: 80, h: 50, ports: flanges(80, 50),
      body: path(`M0,25 H30 M50,25 H80`, "thick") + `<rect class="sym fill" x="30" y="5" width="9" height="40"/><rect class="sym fill" x="41" y="5" width="9" height="40"/>`,
    },
    // a shaft through two pads held by the housing (hatched), pressed from the signal above
    brake: {
      w: 80, h: 60, ports: { flange_a: [0, 30, L], flange_b: [80, 30, R] }, ins: [[40, 0, T]],
      body: path(`M0,30 H80`, "thick") + `<rect class="sym fill" x="30" y="16" width="20" height="9"/><rect class="sym fill" x="30" y="35" width="20" height="9"/>` + path(`M40,0 V16 M26,52 H54 M30,52 l-4,4 M40,52 l-4,4 M50,52 l-4,4 M40,44 V52`),
    },
    // two friction plates, pressed together from the signal above
    clutch: {
      w: 80, h: 60, ports: { flange_a: [0, 30, L], flange_b: [80, 30, R] }, ins: [[40, 0, T]],
      body: path(`M0,30 H33 M47,30 H80`, "thick") + `<rect class="sym fill" x="33" y="12" width="6" height="36"/><rect class="sym fill" x="41" y="12" width="6" height="36"/>` + path(`M40,0 V6 M30,6 H50 M30,6 V10 M50,6 V10`),
    },
    angular_speed_source: {
      w: 60, h: 40, ports: { flange: [60, 20, R] }, ins: [[0, 20, L]],
      body: path(`M0,20 H14`) + `<rect class="sym fill" x="14" y="6" width="30" height="28" rx="2"/>` + path(`M44,20 H60`, "thick"), texts: [[29, 20, "ω"]],
    },
    torque: {
      w: 60, h: 40, ports: { flange: [60, 20, R] }, ins: [[0, 20, L]],
      body: path(`M0,20 H14`) + path(`M20,29 A11,11 0 1 1 40,29`) + `<path class="sym solid" d="M35,26 L43,33 L44,23 Z"/>` + path(`M46,20 H60`, "thick"),
    },
    sine_force: { w: 60, h: 30, ports: { flange: [60, 15, R] }, body: path(`M2,15 q4,-9 8,0 t8,0`) + path(`M20,15 H44`, "thick") + `<path class="sym solid" d="M40,7 L56,15 L40,23 Z"/>` + path(`M56,15 H60`) },
    step_force: { w: 60, h: 30, ports: { flange: [60, 15, R] }, body: path(`M2,20 h8 v-10 h8`) + path(`M20,15 H44`, "thick") + `<path class="sym solid" d="M40,7 L56,15 L40,23 Z"/>` + path(`M56,15 H60`) },
    sine_torque: {
      w: 60, h: 40, ports: { flange: [60, 20, R] },
      body: path(`M0,20 q3,-8 6,0 t6,0`) + path(`M20,29 A11,11 0 1 1 40,29`) + `<path class="sym solid" d="M35,26 L43,33 L44,23 Z"/>` + path(`M46,20 H60`, "thick"),
    },
    step_torque: {
      w: 60, h: 40, ports: { flange: [60, 20, R] },
      body: path(`M0,25 h6 v-10 h6`) + path(`M20,29 A11,11 0 1 1 40,29`) + `<path class="sym solid" d="M35,26 L43,33 L44,23 Z"/>` + path(`M46,20 H60`, "thick"),
    },
    // a torque that follows the speed: a fan's blades
    speed_torque: {
      w: 60, h: 40, ports: { flange: [60, 20, R] },
      body: path(`M14,20 L6,8 M14,20 L6,32 M14,20 H44`) + circle(14, 20, 3, "fill") + path(`M44,20 H60`, "thick"), texts: [[34, 10, "ω"]],
    },
    angle_sensor: { w: 60, h: 30, ports: { flange: [0, 15, L] }, outs: [[60, 15, R]], body: sensorBody(60, 30), texts: [[30, 15, "φ"]] },
    angular_speed_sensor: { w: 60, h: 30, ports: { flange: [0, 15, L] }, outs: [[60, 15, R]], body: sensorBody(60, 30), texts: [[30, 15, "ω"]] },
    torque_sensor: { w: 60, h: 40, ports: flanges(60, 40), outs: [[30, 40, B]], body: sensorBody(60, 40) + path(`M30,31 V40`), texts: [[30, 20, "τ"]] },
    // two meshing wheels, the larger one on flange_a's side
    gear: {
      w: 70, h: 50, ports: flanges(70, 50),
      body: path(`M0,25 H16 M52,25 H70`, "thick") + `<rect class="sym fill" x="16" y="3" width="14" height="44" rx="2"/><rect class="sym fill" x="38" y="15" width="14" height="20" rx="2"/>` + path(`M30,19 H38 M30,25 H38 M30,31 H38`),
    },
    // a pinion on the shaft (left) driving a toothed rack (right)
    rack_pinion: {
      w: 70, h: 44, ports: { flange_a: [0, 15, L], flange_b: [70, 35, R] },
      body: path(`M0,15 H17`, "thick") + circle(28, 15, 11, "fill") + path(`M12,35 H70 M18,35 v-5 M26,35 v-5 M34,35 v-5 M42,35 v-5 M50,35 v-5`),
    },
    // ---- hydraulic
    tank: { w: 50, h: 44, ports: { port: [25, 0, T] }, body: path(`M25,0 V24 M8,12 V40 H42 V12`) + path(`M12,24 H38`, "thin") },
    pressure_source: { w: 80, h: 40, ports: fports(80, 40), ins: [[40, 0, T]], body: roundOnLine(80, 40, 13) + path(`M40,0 V7`), texts: [[40, 20, "p"]] },
    flow_source: { w: 80, h: 40, ports: fports(80, 40), ins: [[40, 0, T]], body: roundOnLine(80, 40, 13) + path(`M40,0 V7 M31,20 H47`) + `<path class="sym solid" d="M45,16 L51,20 L45,24 Z"/>` },
    // the pump symbol: a circle with a triangle at its outlet, the shaft below
    pump: {
      w: 80, h: 55, ports: { port_a: [0, 25, L], port_b: [80, 25, R], flange: [40, 55, B] },
      body: path(`M0,25 H26 M54,25 H80`) + circle(40, 25, 14, "fill") + `<path class="sym solid" d="M43,17 L53,25 L43,33 Z"/>` + path(`M40,39 V55`, "thick"),
    },
    pipe: { w: 80, h: 24, ports: fports(80, 24), body: path(`M0,12 H12 M68,12 H80 M12,5 H68 M12,19 H68 M12,5 V19 M68,5 V19`) },
    orifice: { w: 60, h: 30, ports: fports(60, 30), body: path(`M0,15 H60`) + path(`M23,3 Q31,15 23,27 M37,3 Q29,15 37,27`) },
    valve: {
      w: 60, h: 44, ports: { port_a: [0, 30, L], port_b: [60, 30, R] }, ins: [[30, 0, T]],
      body: path(`M0,30 H14 M46,30 H60`) + `<path class="sym fill" d="M14,20 V40 L46,20 V40 Z"/>` + path(`M30,0 V30 M24,10 H36`),
    },
    // two cells of a spool: P to A on the left, A to T on the right; the signal moves it
    proportional_valve: {
      w: 80, h: 60, ports: { A: [40, 0, T], P: [20, 60, B], T: [60, 60, B] }, ins: [[0, 30, L]],
      body: path(`M0,30 H10`) + `<rect class="sym fill" x="10" y="14" width="60" height="32"/>` + path(`M40,0 V14 M40,14 V46 M20,46 V60 M60,46 V60`) +
        path(`M20,44 L37,17 M48,17 L60,44`) + `<path class="sym solid" d="M33,18 L38,15 L38,21 Z"/><path class="sym solid" d="M57,40 L60,45 L63,40 Z"/>`,
    },
    // a barrel with the piston and its rod; the oil comes in below
    cylinder: {
      w: 90, h: 40, ports: { port: [20, 40, B], flange: [90, 20, R] },
      body: `<rect class="sym fill" x="4" y="6" width="56" height="28"/>` + path(`M38,6 V34`, "thick") + path(`M38,20 H90`, "thick") + path(`M20,34 V40`),
    },
    // the barrel with two oil ports below, chamber A behind the piston and B on the rod side
    double_cylinder: {
      w: 90, h: 40, ports: { port_a: [20, 40, B], port_b: [50, 40, B], flange: [90, 20, R] },
      body: `<rect class="sym fill" x="4" y="6" width="56" height="28"/>` + path(`M35,6 V34`, "thick") + path(`M35,20 H90`, "thick") + path(`M20,34 V40 M50,34 V40`),
    },
    // three cells of a spool: crossed (u < 0), closed centre, parallel (u > 0); the signal moves it
    directional_valve: {
      w: 100, h: 60, ports: { A: [40, 0, T], B: [60, 0, T], P: [40, 60, B], T: [60, 60, B] }, ins: [[0, 30, L]],
      body: path(`M0,30 H8`) + `<rect class="sym fill" x="8" y="14" width="84" height="32"/>` + path(`M36,14 V46 M64,14 V46 M40,0 V14 M60,0 V14 M40,46 V60 M60,46 V60`) +
        path(`M14,44 L30,16 M30,44 L14,16 M70,44 V16 M86,16 V44 M44,22 H56 M44,38 H56`, "thin"),
    },
    accumulator: { w: 40, h: 60, ports: { port: [20, 60, B] }, body: `<rect class="sym fill" x="6" y="4" width="28" height="44" rx="14"/>` + path(`M6,26 H34 M20,48 V60`) },
    pressure_sensor: { w: 50, h: 50, ports: { port: [20, 50, B] }, outs: [[50, 20, R]], body: circle(20, 20, 12, "fill") + path(`M20,32 V50 M32,20 H50`), texts: [[20, 20, "p"]] },
    flow_sensor: { w: 60, h: 40, ports: fports(60, 40), outs: [[30, 40, B]], body: sensorBody(60, 40) + path(`M30,31 V40`), texts: [[30, 20, "q"]] },
    // ---- pneumatic (ISO 1219: an open triangle for air where oil has a solid one)
    gas_reservoir: { w: 40, h: 50, ports: { port: [20, 50, B] }, body: circle(20, 20, 14, "fill") + `<path class="sym" d="M20,9 L28,23 H12 Z"/>` + path(`M20,34 V50`) },
    gas_pressure_source: { w: 40, h: 50, ports: { port: [20, 50, B] }, ins: [[0, 20, L]], body: path(`M0,20 H6`) + circle(20, 20, 14, "fill") + `<path class="sym" d="M20,9 L28,23 H12 Z"/>` + path(`M20,34 V50`), texts: [[20, 29, "p"]] },
    gas_flow_source: { w: 40, h: 50, ports: { port: [20, 50, B] }, ins: [[0, 20, L]], body: path(`M0,20 H6`) + circle(20, 20, 14, "fill") + path(`M20,10 V27 M15,22 L20,28 L25,22`) + path(`M20,34 V50`) },
    gas_volume: {
      w: 60, h: 50, ports: { port: [30, 50, B], heat: [60, 20, R] },
      body: `<rect class="sym fill" x="8" y="4" width="44" height="36" rx="10"/>` + path(`M30,40 V50 M52,20 H60`), texts: [[30, 22, "V"]],
    },
    gas_orifice: { w: 60, h: 30, ports: fports(60, 30), body: path(`M0,15 H60`) + path(`M23,3 Q31,15 23,27 M37,3 Q29,15 37,27`) + `<path class="sym" d="M46,11 L54,15 L46,19"/>` },
    gas_valve: {
      w: 60, h: 44, ports: { port_a: [0, 30, L], port_b: [60, 30, R] }, ins: [[30, 0, T]],
      body: path(`M0,30 H14 M46,30 H60`) + `<path class="sym fill" d="M14,20 V40 L46,20 V40 Z"/>` + path(`M30,0 V30 M24,10 H36`),
    },
    // two cells of a spool: u = 0 (P to B, A to EA) on the right, u = 1 (P to A, B to EB) on the left
    valve52: {
      w: 100, h: 60, ports: { A: [40, 0, T], B: [60, 0, T], EA: [30, 60, B], P: [50, 60, B], EB: [70, 60, B] }, ins: [[0, 30, L]],
      body: path(`M0,30 H10`) + `<rect class="sym fill" x="10" y="14" width="80" height="32"/>` + path(`M50,14 V46 M40,0 V14 M60,0 V14 M30,46 V60 M50,46 V60 M70,46 V60`) +
        path(`M18,44 L26,16 M42,44 L34,16 M58,16 L82,44 M62,44 L86,16`, "thin"),
    },
    // the heat ports of the two chambers on top, the air ports below
    gas_cylinder: {
      w: 90, h: 40, ports: { port_a: [20, 40, B], port_b: [50, 40, B], flange: [90, 20, R], heat_a: [20, 0, T], heat_b: [50, 0, T] },
      body: `<rect class="sym fill" x="4" y="6" width="56" height="28"/>` + path(`M35,6 V34`, "thick") + path(`M35,20 H90`, "thick") + path(`M20,34 V40 M50,34 V40`) +
        path(`M20,0 V6 M50,0 V6`, "thin") + `<path class="sym" d="M12,12 L17,20 L12,28"/>`,
    },
    // three cells of a spool: crossed (u < 0), closed centre, parallel (u > 0), with open triangles for air
    valve43: {
      w: 100, h: 60, ports: { A: [40, 0, T], B: [60, 0, T], P: [40, 60, B], E: [60, 60, B] }, ins: [[0, 30, L]],
      body: path(`M0,30 H8`) + `<rect class="sym fill" x="8" y="14" width="84" height="32"/>` + path(`M36,14 V46 M64,14 V46 M40,0 V14 M60,0 V14 M40,46 V60 M60,46 V60`) +
        path(`M14,44 L30,16 M30,44 L14,16 M70,44 V16 M86,16 V44 M44,22 H56 M44,38 H56`, "thin"),
    },
    gas_pressure_sensor: { w: 50, h: 50, ports: { port: [20, 50, B] }, outs: [[50, 10, R], [50, 30, R]], body: circle(20, 20, 12, "fill") + path(`M20,32 V50 M30,13 L36,10 H50 M30,27 L36,30 H50`), texts: [[20, 20, "p"]] },
    gas_flow_sensor: { w: 60, h: 40, ports: fports(60, 40), outs: [[30, 40, B]], body: sensorBody(60, 40) + path(`M30,31 V40`), texts: [[30, 20, "ṁ"]] },
    // ---- thermal
    heat_capacitor: { w: 50, h: 50, ports: { port: [25, 50, B] }, body: `<rect class="sym fill" x="5" y="4" width="40" height="32" rx="3"/>` + path(`M25,36 V50`), texts: [[25, 20, "C"]] },
    thermal_conductor: {
      w: 80, h: 30, ports: fports(80, 30),
      body: path(`M0,15 H24 M56,15 H80`) + `<rect class="sym fill" x="24" y="4" width="32" height="22"/>` + path(`M24,22 l6,-12 M33,26 l10,-22 M45,26 l10,-22`, "thin"),
    },
    // a wall (port_a) giving heat to a moving fluid (port_b)
    convection: {
      w: 80, h: 40, ports: fports(80, 40),
      body: path(`M0,20 H22 M60,20 H80`) + path(`M22,6 V34`, "thick") + path(`M30,12 q5,-5 10,0 t10,0 M30,20 q5,-5 10,0 t10,0 M30,28 q5,-5 10,0 t10,0 M50,12 H60 M50,20 H60 M50,28 H60`),
    },
    radiation: {
      w: 80, h: 40, ports: fports(80, 40),
      body: path(`M0,20 H22 M58,20 H80`) + path(`M22,6 V34 M58,6 V34`, "thick") + path(`M28,13 l5,-4 l5,4 l5,-4 l5,4 M28,27 l5,-4 l5,4 l5,-4 l5,4`) + `<path class="sym solid" d="M48,8 L54,13 L48,15 Z"/><path class="sym solid" d="M48,22 L54,27 L48,29 Z"/>`,
    },
    fixed_temperature: { w: 50, h: 40, ports: { port: [50, 20, R] }, body: `<rect class="sym fill" x="4" y="6" width="30" height="28"/>` + path(`M34,20 H50`), texts: [[19, 20, "T"]] },
    prescribed_temperature: { w: 60, h: 40, ports: { port: [60, 20, R] }, ins: [[0, 20, L]], body: path(`M0,20 H12`) + `<rect class="sym fill" x="12" y="6" width="30" height="28"/>` + path(`M42,20 H60`), texts: [[27, 20, "T"]] },
    heater: { w: 60, h: 40, ports: { port: [60, 20, R] }, ins: [[0, 20, L]], body: path(`M0,20 H10`) + `<rect class="sym fill" x="10" y="6" width="32" height="28"/>` + path(zigzag(14, 38, 20, 3, 6)) + path(`M42,20 H60`) },
    fixed_heat_flow: { w: 60, h: 40, ports: { port: [60, 20, R] }, body: `<rect class="sym fill" x="6" y="6" width="36" height="28"/>` + path(`M42,20 H60`) + path(`M14,20 H34 M28,14 L34,20 L28,26`), texts: [[24, 12, "Q"]] },
    heating_resistor: {
      w: 80, h: 45, ports: { p: [0, 15, L], n: [80, 15, R], heat: [40, 45, B] },
      body: path(`M0,15 H18`) + path(zigzag(18, 62, 15, 3, 8)) + path(`M62,15 H80`) + path(`M40,27 V45 M34,30 q3,3 0,6 M46,30 q3,3 0,6`),
    },
    temperature_sensor: { w: 60, h: 30, ports: { port: [0, 15, L] }, outs: [[60, 15, R]], body: sensorBody(60, 30), texts: [[30, 15, "T"]] },
    relative_temperature_sensor: { w: 60, h: 40, ports: fports(60, 40), outs: [[30, 40, B]], body: sensorBody(60, 40) + path(`M30,31 V40`), texts: [[30, 20, "ΔT"]] },
    heat_flow_sensor: { w: 60, h: 40, ports: fports(60, 40), outs: [[30, 40, B]], body: sensorBody(60, 40) + path(`M30,31 V40`), texts: [[30, 20, "Q"]] },
    // ---- planar mechanics: frames are small circles on the links
    planar_fixed: { w: 34, h: 50, ports: { frame: [34, 25, R] }, body: path(wall(16, 5, 45)) + path(`M16,25 H30`, "thick") + circle(30, 25, 3, "fill") },
    // a body: a plate with its centre of mass (the frame) marked
    body: {
      w: 70, h: 50, ports: { frame: [0, 25, L] },
      body: path(`M0,25 H14`, "thick") + `<rect class="sym fill" x="14" y="5" width="50" height="40" rx="6"/>` + circle(39, 25, 7) + `<path class="sym solid" d="M39,18 A7,7 0 0 1 46,25 L39,25 Z M39,32 A7,7 0 0 1 32,25 L39,25 Z"/>`,
    },
    // a rigid bar between two frames
    bar: { w: 80, h: 24, ports: twoPort(80, 24, "frame_a", "frame_b"), body: path(`M0,12 H6 M74,12 H80`) + `<rect class="sym fill" x="6" y="7" width="68" height="10" rx="5"/>` + circle(13, 12, 2.5) + circle(67, 12, 2.5) },
    // two links turning about a pin
    revolute: {
      w: 70, h: 44, ports: twoPort(70, 44, "frame_a", "frame_b"),
      body: path(`M0,22 H24`, "thick") + path(`M46,22 L70,22`, "thick") + circle(35, 22, 11, "fill") + circle(35, 22, 4) + path(`M28,9 A15,15 0 0 1 49,14`, "thin") + `<path class="sym solid" d="M47,9 L52,16 L45,16 Z"/>`,
    },
    // a rod sliding in a sleeve
    prismatic: {
      w: 80, h: 40, ports: twoPort(80, 40, "frame_a", "frame_b"),
      body: path(`M0,20 H12`, "thick") + `<rect class="sym fill" x="12" y="8" width="34" height="24"/>` + path(`M24,20 H80`, "thick") + path(`M16,36 H42 M38,33 L42,36 L38,39`, "thin"),
    },
    planar_spring: {
      w: 80, h: 56, ports: twoPort(80, 56, "frame_a", "frame_b"),
      body: circle(3, 28, 3, "fill") + circle(77, 28, 3, "fill") + path(`M6,28 H14 M66,28 H74 M14,10 V46 M66,10 V46`) + path(`M14,14 H22`) + path(coil(22, 58, 14, 4, 6)) + path(`M58,14 H66`) + path(dashpot(14, 66, 42, 7)),
    },
    planar_damper: {
      w: 80, h: 40, ports: twoPort(80, 40, "frame_a", "frame_b"),
      body: circle(3, 20, 3, "fill") + circle(77, 20, 3, "fill") + path(`M6,20 H14`) + path(dashpot(14, 66, 20, 9)) + path(`M66,20 H74`),
    },
    // a wheel on a strip of ground, its centre the frame
    rolling_wheel: {
      w: 60, h: 60, ports: { frame: [0, 30, L] },
      body: path(`M0,30 H30`, "thick") + circle(34, 30, 20, "fill") + circle(34, 30, 4) + path(`M34,30 L48,16`, "thin") + path(`M8,54 H60`, "thick") + path(`M14,54 l-6,6 M26,54 l-6,6 M38,54 l-6,6 M50,54 l-6,6`, "thin"),
    },
    world_force: {
      w: 80, h: 60, ports: { frame: [80, 30, R] }, ins: [[0, 10, L], [0, 30, L], [0, 50, L]],
      body: path(`M0,10 H10 M0,30 H10 M0,50 H10`) + `<rect class="sym fill" x="10" y="4" width="22" height="52" rx="2"/>` + path(`M32,30 H66`, "thick") + `<path class="sym solid" d="M62,22 L78,30 L62,38 Z"/>`,
      texts: [[21, 30, "F"]],
    },
    frame_sensor: {
      w: 60, h: 60, ports: { frame: [0, 30, L] }, outs: [[60, 10, R], [60, 30, R], [60, 50, R]],
      body: path(`M0,30 H16`) + circle(29, 30, 13, "fill") + path(`M42,30 H60 M40,22 L48,10 H60 M40,38 L48,50 H60`), texts: [[29, 30, "r"]],
    },
    frame_speed_sensor: {
      w: 60, h: 60, ports: { frame: [0, 30, L] }, outs: [[60, 10, R], [60, 30, R], [60, 50, R]],
      body: path(`M0,30 H16`) + circle(29, 30, 13, "fill") + path(`M42,30 H60 M40,22 L48,10 H60 M40,38 L48,50 H60`), texts: [[29, 30, "v"]],
    },
  };
  /** A component whose symbol is unknown (a user component, later): a box with its ports. */
  function boxSymbol(c) {
    const left = c.ports.filter((_, k) => k % 2 === 0), right = c.ports.filter((_, k) => k % 2 === 1);
    // ports 20 apart, centred, so that they sit on the editor's grid
    const h = Math.max(40, 20 * Math.max(left.length, right.length) + 20), w = Math.max(80, 20 * Math.max(c.inputs.length, c.outputs.length) + 20);
    const at = (len, n, k) => (len - 20 * (n - 1)) / 2 + 20 * k;
    const ports = {};
    left.forEach((p, k) => { ports[p.name] = [0, at(h, left.length, k), L]; });
    right.forEach((p, k) => { ports[p.name] = [w, at(h, right.length, k), R]; });
    const ins = c.inputs.map((_, k) => [at(w, c.inputs.length, k), 0, T]);
    const outs = c.outputs.map((_, k) => [at(w, c.outputs.length, k), h, B]);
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
  /** The editor's grid: block sizes and port spacings are multiples of it. */
  const GRID = 10;
  /** All the ports of a symbol, physical and signal, [x, y, side] in its own frame. */
  const symbolPorts = (s) => [...Object.values(s.ports), ...(s.ins || []), ...(s.outs || [])];
  /**
   * Where a turned symbol's ports sit off the grid, [dx, dy] in 0 … GRID: a block placed at a
   * grid point minus this has all its ports on grid points (every symbol keeps its ports a
   * whole number of grid steps apart, which the tests check).
   */
  function gridOffset(s, r) {
    const p = symbolPorts(s)[0];
    if (!p) return [0, 0];
    const [x, y] = turnPoint(s, r, p[0], p[1]);
    const m = (v) => ((v % GRID) + GRID) % GRID;
    return [m(x), m(y)];
  }

  /** The SVG transform that draws the symbol's frame turned by r into the block's frame. */
  function transform(s, r) {
    if (!r) return "";
    const [w, h] = turnedSize(s, r);
    return `translate(${w / 2} ${h / 2}) rotate(${r}) translate(${-s.w / 2} ${-s.h / 2})`;
  }

  // ------------------------------------------------------------ values
  const UNIT_SHOWN = { Ohm: "Ω", "N.m": "N·m", "kg.m2": "kg·m²", "N.s/m": "N·s/m", "N.m/rad": "N·m/rad", "N.m.s/rad": "N·m·s/rad", "N.m/A": "N·m/A",
    m2: "m²", m3: "m³", "m3/s": "m³/s", "m3/rad": "m³/rad", "m3/Pa": "m³/Pa", "Pa.s/m3": "Pa·s/m³", "W/(m2.K)": "W/(m²·K)", "kg/m3": "kg/m³" };
  const showUnit = (u) => UNIT_SHOWN[u] ?? (u || "").replace(/\./g, "·");
  // SI prefixes go in front of simple units only (1 µF, 4.7 kΩ), not of N/m
  const PREFIXABLE = new Set(["V", "A", "F", "H", "Ohm", "W", "s", "Pa", "J/K"]);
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

  // ------------------------------------------------------------ output times
  /**
   * The model's output times from what was typed: numbers (separated by spaces, commas or
   * semicolons) and `logspace(a, b, n)` (n times from 10^a to 10^b) or `linspace(a, b, n)`,
   * sorted, each once. Empty: none. Throws on anything else.
   */
  function parseOutputTimes(text) {
    const out = [];
    const rest = String(text).replace(/\b(log|lin)space\s*\(([^)]*)\)/g, (_, kind, args) => {
      const [a, b, n] = args.split(",").map((x) => Number(x.trim()));
      if (![a, b, n].every(Number.isFinite) || !(n >= 2) || n > 100000 || n % 1) throw new Error(`${kind}space(a, b, n): numbers, n ≥ 2`);
      for (let k = 0; k < n; k++) {
        const v = a + ((b - a) * k) / (n - 1);
        out.push(kind === "log" ? 10 ** v : v);
      }
      return " ";
    });
    for (const w of rest.split(/[\s,;]+/).filter(Boolean)) {
      const v = Number(w);
      if (!Number.isFinite(v)) throw new Error(`\`${w}\` is not a time`);
      out.push(v);
    }
    if (out.some((v) => v < 0)) throw new Error("times must be ≥ 0");
    return [...new Set(out)].sort((x, y) => x - y);
  }
  /** Output times as text: a short list in full, a long one by its count and range. */
  const outputTimesText = (ts) => (!ts?.length ? "" : ts.length <= 8 ? ts.join(" ") : `${ts.length} times, ${ts[0]} … ${ts[ts.length - 1]}`);

  /** A small palette icon (24 × 24) of a symbol. */
  function iconSvg(c) {
    const s = symbolOf(c);
    const k = Math.min(22 / s.w, 22 / s.h), w = s.w * k, h = s.h * k;
    return `<svg class="me-icon phys-icon" viewBox="0 0 24 24" aria-hidden="true"><g transform="translate(${f((24 - w) / 2)} ${f((24 - h) / 2)}) scale(${f(k * 1000) / 1000})">${s.body}${(s.texts || []).map(([x, y, t]) => `<text class="sym-text" x="${x}" y="${y}" text-anchor="middle" dominant-baseline="central">${t}</text>`).join("")}</g></svg>`;
  }

  const api = { DOMAIN_COLOR, SYMBOLS, GRID, symbolPorts, gridOffset, symbolOf, rotOf, turnedSize, turnPoint, turnPort, turnSide, transform, valueText, blockValue, showUnit, linkEnd, renameLinks, nodes, iconSvg, parseOutputTimes, outputTimesText };
  if (typeof module !== "undefined" && module.exports) module.exports = api;
  else root.NumeraPhysical = api;
})(typeof window !== "undefined" ? window : globalThis);
