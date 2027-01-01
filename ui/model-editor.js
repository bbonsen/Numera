// Numera graphical block-diagram editor for .nsim model files (JSON inside; older
// .nmodel.json files open too and are saved under .nsim).
// Plain JavaScript, no build step. Uses `call`, `toast`, `pickSavePath` and
// `setWindowTitle` from app.js, and the kernel commands open_model, save_model,
// check_model, simulate_model_start/_poll/_stop (live plots) and codegen_model.
//
// Public API: window.NumeraModelEditor (at the end of this file). The editor runs in the main
// window, next to the notebook, or in a window of its own (model-view.js, model-window.js).
// It fires "model-changed" on the document when it is shown, hidden, changed or saved.
"use strict";

(function () {
  // Model files: `.nsim`; the older `.nmodel.json` name still opens.
  const MODEL_EXT = ".nsim";
  const OLD_MODEL_EXT = /\.nmodel\.json$/i;

  // ------------------------------------------------------------ block catalog
  /** A conditional subsystem's defaults: `control` enabled | triggered | enabled_triggered | action. */
  function condSub(control, extra = {}) {
    return {
      control, ...extra,
      blocks: [
        { id: "in1", pos: [40, 60], type: "inport", value: 0 },
        { id: "out1", pos: [260, 60], type: "outport" },
      ],
      connections: [["in1", "out1"]],
    };
  }
  // palette entries that add a block of another type (conditional subsystems)
  const PALETTE_TYPE = {
    enabled_subsystem: "subsystem", triggered_subsystem: "subsystem", enabled_triggered_subsystem: "subsystem",
    function_call_subsystem: "subsystem", if_action_subsystem: "subsystem", switch_case_action_subsystem: "subsystem",
  };
  const PALETTE_ID = {
    enabled_subsystem: "enabled", triggered_subsystem: "triggered", enabled_triggered_subsystem: "enabled_triggered",
    function_call_subsystem: "function", if_action_subsystem: "action", switch_case_action_subsystem: "case_action",
    bus_creator: "bus", bus_selector: "select",
  };
  // Defaults for new blocks, grouped as in the palette. Optional parameters (ts, reset)
  // are edited in the properties panel but not created by default.
  const CATALOG = [
    ["Sources", {
      constant: { value: 1 },
      step: { time: 1, before: 0, after: 1 },
      ramp: { slope: 1, start: 0 },
      sine: { amplitude: 1, frequency: 1, phase: 0, bias: 0 },
      pulse: { amplitude: 1, period: 1, duty: 0.5, delay: 0 },
      from_workspace: { data: [[0, 0], [1, 1], [2, 0]], interp: "linear", extrap: "clip" },
      from_file: { file: "data.csv", interp: "linear", extrap: "clip" },
      signal_builder: { time: [0, 1, 1, 3, 4], values: [0, 0, 1, 1, 0], interp: "linear" },
      random_number: { distribution: "normal", mean: 0, variance: 1, min: -1, max: 1, seed: 0 },
    }],
    ["Scopes & ports", {
      scope: {},
      xy_scope: {},
      display: { digits: 4 },
      led: { style: "onoff", threshold: 0.5, colors: ["#3a3f4b", "#2fd15a"] },
      inport: { value: 0 },
      outport: {},
      connection_port: { side: "left" },
      probe: { signal: "" },
      to_workspace: { name: "" },
      to_file: { file: "" },
      terminator: {},
      subsystem: {
        blocks: [
          { id: "in1", pos: [40, 60], type: "inport", value: 0 },
          { id: "out1", pos: [260, 60], type: "outport" },
        ],
        connections: [["in1", "out1"]],
      },
    }],
    ["Conditional & buses", {
      enabled_subsystem: condSub("enabled"),
      triggered_subsystem: condSub("triggered", { trigger: "rising" }),
      enabled_triggered_subsystem: condSub("enabled_triggered", { trigger: "rising" }),
      function_call_subsystem: condSub("triggered", { trigger: "function_call" }),
      if: { inputs: 1, conditions: ["u1 > 0"], else: true },
      if_action_subsystem: condSub("action"),
      switch_case: { cases: [1, 2], default: true },
      switch_case_action_subsystem: condSub("action"),
      merge: { inputs: 2, y0: 0 },
      bus_creator: { inputs: 2, names: [] },
      bus_selector: { select: ["signal1"] },
    }],
    ["Math", {
      gain: { k: 1 },
      sum: { signs: "+-" },
      product: {},
      abs: {},
      sign: {},
      min_max: { function: "min", inputs: 2 },
    }],
    ["Logic & routing", {
      relational: { op: "<" },
      logic: { op: "and", inputs: 2 },
      switch: { threshold: 0 },
      multiport_switch: { inputs: 3 },
      mux: { inputs: 2 },
      demux: { outputs: 2 },
    }],
    ["Continuous", {
      integrator: { x0: 0 },
      limited_integrator: { x0: 0, lower: -1, upper: 1, reset: "rising" },
      derivative: {},
      transfer_fn: { num: [1], den: [1, 1] },
      state_space: { a: [[-1]], b: [1], c: [1], d: 0 },
      pid: { kp: 1, ki: 0, kd: 0, n: 100 },
      transport_delay: { delay: 0.1, initial: 0 },
      variable_delay: { max_delay: 1, initial: 0 },
      heat1d: { length: 1, nodes: 11, k: 1, rho: 1, cp: 1, left: "temperature", right: "temperature", source: false, t0: 0, points: [] },
      pde2d: { pde: "", value_inputs: [], flux_inputs: [], source_inputs: [], output_points: [], output_edges: [], output_faces: [], output_cells: [], input_equations: 1, output_equations: 1, modes: 20, static_correction: true, x0: 0 },
    }],
    ["Discrete", {
      unit_delay: { x0: 0 },
      discrete_integrator: { k: 1, x0: 0 },
      discrete_tf: { num: [1], den: [1, -0.5] },
      zoh: {},
    }],
    ["Nonlinear", {
      saturation: { lower: -1, upper: 1 },
      dead_zone: { start: -0.5, end: 0.5 },
      rate_limiter: { rising: 1, falling: -1 },
      relay: { on_point: 0.5, off_point: -0.5, on_value: 1, off_value: 0 },
      quantizer: { interval: 0.5 },
      backlash: { width: 1, x0: 0 },
    }],
    ["Lookup tables", {
      lookup1d: { breakpoints: [0, 1, 2], table: [0, 1, 4], interp: "linear", extrap: "clip" },
      lookup2d: { row_breakpoints: [0, 1], col_breakpoints: [0, 1], table: [[0, 1], [1, 2]], interp: "linear", extrap: "clip" },
    }],
    ["Custom", {
      script: { inputs: ["u"], outputs: ["y"], code: "y = 2 * u;" },
      fmu: { file: "model.fmu" },
      chart: {
        inputs: ["u"], outputs: ["y"],
        states: [{ name: "Off", entry: "y = 0;", pos: [40, 60] }, { name: "On", entry: "y = 1;", pos: [320, 60] }],
        transitions: [{ from: "Off", to: "On", guard: "u > 0.5" }, { from: "On", to: "Off", guard: "u < 0.5" }],
      },
      truth_table: {
        inputs: ["u"], outputs: ["y"], conditions: ["u > 0"], actions: ["y = 1;", "y = 0;"],
        decisions: [{ values: ["T"], actions: [1] }, { values: ["-"], actions: [2] }],
      },
      state_table: {
        inputs: ["u"], outputs: ["y"],
        states: [{ name: "Off", entry: "y = 0;" }, { name: "On", entry: "y = 1;" }],
        transitions: [{ from: "Off", guard: "u > 0.5", to: "On" }, { from: "On", guard: "u < 0.4", to: "Off" }],
      },
    }],
    ["Hardware", {
      digital_in: { pin: "", pull: "none", invert: false, value: 0, sim_input: false },
      digital_out: { pin: "", invert: false, safe: 0 },
      analog_in: { pin: "", scale: 1, offset: 0, value: 0, sim_input: false, adc: false },
      pwm_out: { pin: "", frequency: 20000, invert: false, safe: 0 },
      can_receive: { message: 256, extended: false, signals: [{ name: "x", start: 0, length: 16 }], status: false, timeout: 1, sim_input: false },
      can_transmit: { message: 257, extended: false, signals: [{ name: "x", start: 0, length: 16 }] },
      encoder: { pin: "", pin_b: "", counts: 2048, pull: "up", invert: false, sim_input: false },
      serial_receive: { signals: [{ name: "x" }], status: false, timeout: 1, sim_input: false },
      serial_transmit: { signals: [{ name: "x" }], period: 0.05 },
      i2c_read: { address: 0x48, register: 0, signals: [{ name: "x", start: 7, length: 16, order: "big", signed: true }], status: false, timeout: 1, sim_input: false },
      i2c_write: { address: 0x60, signals: [{ name: "x", start: 3, length: 12, order: "big" }] },
      spi_read: { cs: "", mode: 0, frequency: 1000000, command: [], signals: [{ name: "x", start: 7, length: 16, order: "big" }], status: false, timeout: 1, sim_input: false },
      spi_write: { cs: "", mode: 0, frequency: 1000000, command: [0x30, 0], signals: [{ name: "x", start: 3, length: 12, order: "big" }] },
    }],
    // controls are set from the diagram or the dashboard while a model runs in real time;
    // live blocks read and write a stored connection (MQTT, HTTP, …) by its name
    ["Live data & controls", {
      knob: { value: 0, min: 0, max: 1, step: 0 },
      slider: { value: 0, min: 0, max: 1, step: 0 },
      toggle: { value: false, on: 1, off: 0 },
      push_button: { on: 1, off: 0 },
      live_in: { connection: "", topic: "", value: 0, status: false, sim_input: false },
      live_out: { connection: "", topic: "" },
    }],
  ];
  const DEFAULTS = Object.assign({}, ...CATALOG.map(([, g]) => g));
  const LABEL = {
    constant: "Constant", step: "Step", sine: "Sine", ramp: "Ramp", inport: "Inport",
    gain: "Gain", sum: "Sum", product: "Product", abs: "Abs", sign: "Sign",
    saturation: "Saturation", switch: "Switch", relay: "Relay",
    integrator: "Integrator", limited_integrator: "Limited integrator", derivative: "Derivative", variable_delay: "Variable delay",
    signal_builder: "Signal builder", random_number: "Random number", xy_scope: "XY scope", terminator: "Terminator",
    to_workspace: "To workspace", to_file: "To file", transfer_fn: "Transfer fn", state_space: "State space", heat1d: "Heat 1-D", pde2d: "PDE 2-D", pid: "PID", transport_delay: "Transport delay",
    unit_delay: "Unit delay", discrete_integrator: "Discrete integrator", zoh: "Zero-order hold", discrete_tf: "Discrete tf",
    scope: "Scope", outport: "Outport", connection_port: "Connection port", probe: "Probe", subsystem: "Subsystem", library_block: "Library block", display: "Display", led: "LED",
    multiport_switch: "Multiport switch",
    pulse: "Pulse", min_max: "MinMax", relational: "Relational", logic: "Logic", mux: "Mux", demux: "Demux",
    lookup1d: "1-D lookup", lookup2d: "2-D lookup", dead_zone: "Dead zone", quantizer: "Quantizer",
    backlash: "Backlash", rate_limiter: "Rate limiter",
    from_workspace: "From workspace", from_file: "From file", script: "Script", fmu: "FMU", chart: "State machine", truth_table: "Truth table", state_table: "State table",
    digital_in: "Digital in", digital_out: "Digital out", analog_in: "Analog in", pwm_out: "PWM out",
    can_receive: "CAN receive", can_transmit: "CAN transmit",
    encoder: "Encoder", serial_receive: "Serial receive", serial_transmit: "Serial transmit",
    i2c_read: "I²C read", i2c_write: "I²C write", spi_read: "SPI read", spi_write: "SPI write",
    enabled_subsystem: "Enabled subsystem", triggered_subsystem: "Triggered subsystem", enabled_triggered_subsystem: "Enabled & triggered",
    function_call_subsystem: "Function-call subsystem", if: "If", if_action_subsystem: "If action subsystem",
    switch_case: "Switch case", switch_case_action_subsystem: "Switch case action", merge: "Merge",
    bus_creator: "Bus creator", bus_selector: "Bus selector",
    knob: "Knob", slider: "Slider", toggle: "Toggle", push_button: "Push button", live_in: "Live in", live_out: "Live out",
  };
  // One line per block, for the palette's tooltips and search.
  const ABOUT = {
    constant: "a fixed value or vector",
    step: "jumps from one value to another",
    ramp: "rises at a fixed slope",
    sine: "sine wave",
    pulse: "repeating rectangular pulse, square wave, PWM",
    from_workspace: "signal from a variable or table",
    from_file: "signal from a CSV file",
    signal_builder: "a signal drawn as points: ramps and jumps, test input, profile",
    random_number: "new random value every sample: noise, normal or uniform, seed",
    xy_scope: "plots one input against the other, phase plane, Lissajous",
    to_workspace: "puts its input into a workspace variable after the run, log",
    to_file: "writes its input to a CSV file after the run, log",
    terminator: "ends a signal that is not used",
    limited_integrator: "1/s held between limits, anti-windup, with reset",
    derivative: "du/dt, rate of change",
    transport_delay: "the input some time ago, dead time",
    variable_delay: "the input some time ago, the time set by a second input",
    scope: "plots its input",
    probe: "a variable of a physical component as a signal: a current, a voltage, a speed",
    display: "shows the value of its input, number readout",
    led: "a lamp: on/off, or a colour per value, indicator",
    multiport_switch: "passes one of several signals, chosen by number, selector",
    inport: "input of the model or subsystem, port",
    outport: "output of the model or subsystem, port",
    connection_port: "a physical port of a subsystem: what is linked to it inside and outside is one node",
    subsystem: "a diagram inside a block",
    library_block: "a block from a block library (a masked subsystem)",
    gain: "multiplies by a constant",
    sum: "adds and subtracts",
    product: "multiplies two signals",
    abs: "absolute value",
    sign: "−1, 0 or 1",
    min_max: "smallest or largest input",
    relational: "compares two signals: < <= > >= == !=",
    logic: "and, or, xor, not, nand, nor",
    switch: "passes one of two signals, chosen by a third",
    mux: "joins signals into a vector",
    demux: "splits a vector",
    integrator: "1/s, with optional reset",
    transfer_fn: "ratio of polynomials in s",
    state_space: "matrices A, B, C and D",
    heat1d: "heat conduction in a rod (1-D PDE): temperatures or heat fluxes at its ends in, temperatures out",
    pde2d: "a 2-D or 3-D PDE model from the init code, reduced to its lowest modes: values, fluxes or sources on edges and faces in (one vector), values at points or means over edges, faces and cells out",
    pid: "controller with a filtered derivative",
    unit_delay: "1/z: the previous sample, memory",
    discrete_integrator: "sums its samples, accumulator",
    discrete_tf: "ratio of polynomials in z, digital filter",
    zoh: "zero-order hold: samples and holds its input",
    saturation: "limits to a range, clamp",
    dead_zone: "no output for small inputs",
    rate_limiter: "limits how fast a signal changes",
    relay: "on/off with hysteresis",
    quantizer: "rounds to steps, ADC",
    backlash: "play, as between gears",
    lookup1d: "interpolates in a table, curve",
    lookup2d: "interpolates in a table of two inputs, map",
    script: "your own Numera code",
    fmu: "a model from another tool (Functional Mock-up Unit, FMI 2.0 or 3.0), co-simulation",
    chart: "states and transitions, statechart",
    truth_table: "conditions, decisions and actions in a grid, decision table",
    state_table: "state transition table: states as rows, each with its transitions (condition, action, next state), state machine",
    digital_in: "reads a pin: button, switch, GPIO",
    digital_out: "sets a pin: LED, relay, GPIO",
    analog_in: "measures a voltage: sensor, ADC",
    pwm_out: "pulse-width modulation on a pin: motor, dimmer",
    can_receive: "signals from a CAN message, DBC",
    can_transmit: "sends signals in a CAN message, DBC",
    encoder: "angle and speed of a motor or wheel, quadrature",
    serial_receive: "lines of numbers from a computer, UART, USB",
    serial_transmit: "sends numbers as lines of text, UART, USB, plotter",
    i2c_read: "reads a sensor or converter on the I²C bus, ADC, IMU",
    i2c_write: "writes to a device on the I²C bus, DAC, display",
    spi_read: "reads a sensor or converter on the SPI bus, ADC",
    spi_write: "writes to a device on the SPI bus, DAC",
    enabled_subsystem: "a subsystem that runs while its enable input is > 0; holds or resets its states and outputs otherwise",
    triggered_subsystem: "a subsystem that runs once at each rising, falling or either edge of its trigger input, sample and hold",
    enabled_triggered_subsystem: "runs at trigger edges while the enable input is > 0",
    function_call_subsystem: "runs once each time a state machine sends its output event, function call",
    if: "if / elseif / else on expressions of its inputs, picks an action subsystem",
    if_action_subsystem: "runs while its if block's branch is chosen, then / else",
    switch_case: "picks an action subsystem by the value of its input, case / default",
    switch_case_action_subsystem: "runs while its switch case block's case is chosen",
    merge: "passes on the output of the conditional subsystem that ran last",
    bus_creator: "bundles signals into one bus with named elements, struct",
    bus_selector: "picks named elements out of a bus",
    knob: "a value you turn while the model runs, rotary control, dial, setpoint",
    slider: "a value you slide while the model runs, fader, setpoint",
    toggle: "on or off while the model runs, switch",
    push_button: "on while you hold it, momentary button",
    live_in: "a live value from a connection: MQTT, HTTP, sensor, IoT",
    live_out: "sends a value to a connection: MQTT, HTTP, actuator, IoT",
  };

  // Block icons on a 24 × 24 grid; class "ax" is for axes and other faint lines.
  const AXES = '<path class="ax" d="M4 4v16h16"/>', CROSS = '<path class="ax" d="M3 12h18M12 4v16"/>';
  const path = (d) => `<path d="${d}"/>`;
  const label = (t, y, size) => `<text x="12" y="${y}" font-size="${size}">${t}</text>`;
  const ratio = (num, den) => label(num, 9.5, 10) + path("M3 12h18") + label(den, 21.5, 10);
  const ICONS = {
    constant: AXES + path("M4 10h16"),
    step: AXES + path("M4 17h7V8h9"),
    ramp: AXES + path("M4 17h4L19 6"),
    sine: '<path class="ax" d="M3 12h18"/>' + path("M3 12c3-11 6-11 9 0s6 11 9 0"),
    pulse: AXES + path("M4 17h3V8h4v9h4V8h4v9"),
    from_workspace: path("M3 5h12v14H3zM3 9.5h12M3 14.5h12M8 5v14M15 12h6M18.5 9.5 21 12l-2.5 2.5"),
    from_file: path("M14 8.5V8l-4-4H4v16h10v-4.5M10 4v4h4M9 12h12M18 9l3 3-3 3"),
    scope: '<rect x="3" y="4" width="18" height="16" rx="2.5"/>' + path("M6 12.5c2-6.5 4-6.5 6 0s4 6 6 0"),
    probe: '<circle cx="9" cy="12" r="6.5"/>' + path("M6 14.5l5-5M9.5 9.5H11v1.5M15.5 12H22M19 9l3 3-3 3"),
    inport: path("M11 5h9v14h-9M3 12h11M10.5 8.5 14 12l-3.5 3.5"),
    outport: path("M13 5H4v14h9M10 12h11M17.5 8.5 21 12l-3.5 3.5"),
    connection_port: '<rect x="13" y="8" width="8" height="8" rx="1"/>' + path("M11 5H3v14h8M7 12h6"),
    subsystem: '<rect x="2.5" y="4" width="19" height="16" rx="1.5"/><rect x="5.5" y="9" width="4.5" height="6"/><rect x="14" y="9" width="4.5" height="6"/>' + path("M10 12h4"),
    gain: path("M5 4l15 8-15 8z"),
    sum: '<circle cx="12" cy="12" r="8.5"/>' + path("M12 8v8M8 12h8"),
    product: '<circle cx="12" cy="12" r="8.5"/>' + path("M9 9l6 6M15 9l-6 6"),
    abs: '<path class="ax" d="M3 18h18M12 4v14"/>' + path("M4 7l8 11 8-11"),
    sign: CROSS + path("M4 18h8V6h8"),
    min_max: path("M7.5 19V5M4 8.5 7.5 5 11 8.5M16.5 5v14M13 15.5l3.5 3.5 3.5-3.5"),
    relational: path("M18 4 6 9.5 18 15M6 20h12"),
    logic: path("M6 5h6a7 7 0 0 1 0 14H6zM2 9h4M2 15h4M19 12h3"),
    switch: path("M2 6h4M2 18h4M18 12h4M7.8 7l8.4 4.2") + '<circle cx="7" cy="6" r="1.3"/><circle cx="7" cy="18" r="1.3"/><circle cx="17" cy="12" r="1.3"/>',
    display: '<rect x="2.5" y="6" width="19" height="12" rx="2"/>' + label("1.25", 15.5, 8),
    led: '<circle cx="12" cy="13" r="5"/>' + path("M12 3.5v2M5.3 6.3l1.4 1.4M18.7 6.3l-1.4 1.4M3 13h2M19 13h2"),
    multiport_switch: path("M2 4.5h4M2 12h4M2 19.5h4M18 12h4M8 12.4l8.2-.4M12 21v-4") + '<circle cx="7" cy="4.5" r="1.2"/><circle cx="7" cy="12" r="1.2"/><circle cx="7" cy="19.5" r="1.2"/><circle cx="17" cy="12" r="1.2"/>',
    mux: path("M3 6h9M3 12h9M3 18h9M14 12h7") + '<rect class="solid" x="11.5" y="3" width="2.5" height="18"/>',
    demux: path("M12 6h9M12 12h9M12 18h9M3 12h7") + '<rect class="solid" x="10" y="3" width="2.5" height="18"/>',
    integrator: path("M16.5 4.5c-2.5-1.5-4 0-4.3 3l-.9 9c-.3 3-1.8 4.5-4.3 3"),
    limited_integrator: '<path class="ax" d="M3 3.5h18M3 20.5h18"/>' + path("M16.5 6c-2.5-1.3-4 0-4.3 2.6l-.8 7c-.3 2.6-1.8 3.9-4.3 2.6"),
    derivative: label("d/dt", 15.5, 9),
    transport_delay: AXES + path("M4 17h7V8h9") + '<path class="ax" d="M4 8h4"/>',
    variable_delay: AXES + path("M4 17h7V8h9") + path("M5 21h6M9 19.5 11 21l-2 1.5"),
    signal_builder: AXES + path("M4 16h4l3-8h3v5h6") + '<circle class="solid" cx="8" cy="16" r="1.2"/><circle class="solid" cx="11" cy="8" r="1.2"/><circle class="solid" cx="14" cy="8" r="1.2"/><circle class="solid" cx="14" cy="13" r="1.2"/>',
    random_number: AXES + path("M4 13l2-4 2 7 2-9 2 6 2-3 2 5 2-8 2 4"),
    xy_scope: '<rect x="3" y="4" width="18" height="16" rx="2.5"/>' + path("M12 7c4 0 6 2.2 6 5s-2 5-6 5-6-2.2-6-5 2-5 6-5z"),
    terminator: path("M3 12h9M12 6v12M15.5 8.5v7M19 10.5v3"),
    to_workspace: path("M2 12h7M6.5 9.5 9 12l-2.5 2.5M10 5h11v14H10zM10 9.5h11M10 14.5h11M15.5 5v14"),
    to_file: path("M10 4h6l4 4v12H10zM16 4v4h4M2 12h7M6.5 9.5 9 12l-2.5 2.5"),
    transfer_fn: ratio("1", "s+1"),
    state_space: path("M7 4H4v16h3M17 4h3v16h-3") + '<circle class="solid" cx="9" cy="9" r="1"/><circle class="solid" cx="15" cy="9" r="1"/><circle class="solid" cx="9" cy="15" r="1"/><circle class="solid" cx="15" cy="15" r="1"/>',
    pid: '<rect x="1.5" y="5" width="21" height="14" rx="2.5"/>' + label("PID", 15.5, 9.5),
    unit_delay: ratio("1", "z"),
    discrete_integrator: AXES + path("M4 17h4v-4h4V9h4V5h4"),
    discrete_tf: ratio("1", "z+a"),
    zoh: '<path class="ax" d="M3 19C10 18 11 7 21 5"/>' + path("M3 19h6v-6h6V7h6"),
    saturation: CROSS + path("M3 18h5l8-12h5"),
    dead_zone: CROSS + path("M4 18l4-6h8l4-6"),
    rate_limiter: '<path class="ax" d="M8 18V6h8"/>' + path("M3 18h5l8-12h5"),
    relay: path("M3 18h12V6M21 6H9v12M13 13l2-2.5 2 2.5M7 11l2 2.5 2-2.5"),
    quantizer: '<path class="ax" d="M4 20 20 4"/>' + path("M3 18h5v-4h4v-4h4V6h5"),
    backlash: path("M3 19h8L21 5h-8z"),
    lookup1d: AXES + path("M6 16l4-6 4 2.5L19 6") + '<circle class="solid" cx="6" cy="16" r="1.3"/><circle class="solid" cx="10" cy="10" r="1.3"/><circle class="solid" cx="14" cy="12.5" r="1.3"/><circle class="solid" cx="19" cy="6" r="1.3"/>',
    lookup2d: path("M4 4h16v16H4zM4 9.3h16M4 14.7h16M9.3 4v16M14.7 4v16"),
    script: path("M7 7l-5 5 5 5M17 7l5 5-5 5M14 5l-4 14"),
    fmu: path("M4 7l8-4 8 4v10l-8 4-8-4zM4 7l8 4 8-4M12 11v10"),
    chart: '<rect x="2.5" y="4" width="8" height="6" rx="2"/><rect x="13.5" y="14" width="8" height="6" rx="2"/>' + path("M10.5 7h5a2 2 0 0 1 2 2v5M13.5 17h-5a2 2 0 0 1-2-2v-5"),
    truth_table: path("M3 4h18v16H3zM3 9h18M3 14h18M9 4v16M15 4v16"),
    state_table: path("M3 4h18v16H3zM3 9h18M3 14h18M8 4v16") + path("M12 11.5h6M16 10l2 1.5-2 1.5"),
    digital_in: path("M3 16h3V8h5v8h3M14 12h7M18 9l3 3-3 3"),
    digital_out: path("M3 12h7M7 9l3 3-3 3M10 16h3V8h5v8h3"),
    analog_in: path("M2.5 13c2-7 4-7 6 0s3.5 4 4.5 0M14 12h7M18 9l3 3-3 3"),
    pwm_out: path("M2 17h2V7h6v10h3V7h3v10h3.5V7H21v10h1"),
    can_receive: '<rect x="2.5" y="5" width="11" height="14" rx="2"/>' + path("M5.5 9h5M5.5 12h5M5.5 15h3M22 12h-6M19 9l-3 3 3 3"),
    can_transmit: '<rect x="2.5" y="5" width="11" height="14" rx="2"/>' + path("M5.5 9h5M5.5 12h5M5.5 15h3M16 12h6M19 9l3 3-3 3"),
    encoder: '<circle cx="12" cy="12" r="9"/><circle class="solid" cx="12" cy="12" r="1.5"/>' + path("M12 3v4M12 17v4M3 12h4M17 12h4M5.6 5.6l2.9 2.9M15.5 15.5l2.9 2.9M18.4 5.6l-2.9 2.9M8.5 15.5l-2.9 2.9"),
    serial_receive: path("M3 5h11M3 9.5h8M3 14h11M3 18.5h6M22 12h-6M19 9l-3 3 3 3"),
    serial_transmit: path("M3 5h11M3 9.5h8M3 14h11M3 18.5h6M16 12h6M19 9l3 3-3 3"),
    state: '<rect x="3" y="6" width="18" height="12" rx="4"/>',
    junction: '<circle class="solid" cx="12" cy="12" r="3.5"/>' + path("M2 12h6M15 10l6-5M15 14l6 5"),
    gfunction: '<rect x="2.5" y="5" width="19" height="14" rx="1.5"/>' + label("f()", 15.5, 9),
    i2c_read: label("I²C", 9.5, 8) + path("M3 14h18M3 18.5h18M12 21.5v-2"),
    i2c_write: label("I²C", 9.5, 8) + path("M3 14h18M3 18.5h18M12 21.5v-2"),
    spi_read: label("SPI", 9.5, 8) + path("M3 13h18M3 16.5h18M3 20h18"),
    spi_write: label("SPI", 9.5, 8) + path("M3 13h18M3 16.5h18M3 20h18"),
    enabled_subsystem: '<rect x="2.5" y="7" width="19" height="14" rx="1.5"/>' + path("M8 5.5h2.5V1.5h3v4H16"),
    triggered_subsystem: '<rect x="2.5" y="7" width="19" height="14" rx="1.5"/>' + path("M7 5.5h5V1.5h5M10 3.5l2-2 2 2"),
    enabled_triggered_subsystem: '<rect x="2.5" y="7" width="19" height="14" rx="1.5"/>' + path("M3.5 5.5h2V2h2.5v3.5h2M13 5.5h4V2h4M17 3.7l2-1.7 1.8 1.7"),
    function_call_subsystem: '<rect x="2.5" y="7" width="19" height="14" rx="1.5"/>' + label("f()", 18, 9) + path("M12 1.5v4M10 3.5l2 2 2-2"),
    if: path("M12 2.5 21.5 12 12 21.5 2.5 12z") + label("if", 15, 8.5),
    if_action_subsystem: '<rect x="2.5" y="7" width="19" height="14" rx="1.5"/>' + label("if", 17.5, 8) + path("M12 1.5v4"),
    switch_case: path("M2 12h5M7 12l5-7h9M7 12h14M7 12l5 7h9"),
    switch_case_action_subsystem: '<rect x="2.5" y="7" width="19" height="14" rx="1.5"/>' + label("case", 17.5, 7) + path("M12 1.5v4"),
    merge: path("M2 5h6l5 7M2 19h6l5-7M2 12h19M17.5 9 21 12l-3.5 3"),
    bus_creator: path("M2 5h6l5 6M2 12h10M2 19h6l5-6") + '<path class="bus" d="M13 12h8"/>' + path("M18 9l3 3-3 3"),
    bus_selector: '<path class="bus" d="M2 12h8"/>' + path("M10 12l5-6h7M10 12h12M10 12l5 6h7"),
    knob: '<circle cx="12" cy="13" r="7"/>' + path("M12 13l-3.5-4M5 19.5l-1.5 1.5M19 19.5l1.5 1.5M12 3v1.5"),
    slider: path("M3 12h18") + '<rect x="9" y="7" width="5" height="10" rx="1.5"/>',
    toggle: '<rect x="2.5" y="7" width="19" height="10" rx="5"/><circle class="solid" cx="16.5" cy="12" r="3"/>',
    push_button: '<circle cx="12" cy="12" r="8.5"/><circle class="solid" cx="12" cy="12" r="4.5"/>',
    live_in: path("M4 9a11 11 0 0 1 0 6M7.5 7a14 14 0 0 1 0 10M11 5a17 17 0 0 1 0 14M14 12h7M18 9l3 3-3 3"),
    live_out: path("M3 12h7M7 9l3 3-3 3M14 5a17 17 0 0 1 0 14M17.5 7a14 14 0 0 1 0 10M21 9a11 11 0 0 1 0 6")
  };
  // the palette's icon for each kind of conditional subsystem
  const condKey = (b) => {
    if (b.type !== "subsystem" || !b.control) return null;
    if (b.control === "triggered") return b.trigger === "function_call" ? "function_call_subsystem" : "triggered_subsystem";
    return b.control === "action" ? "if_action_subsystem" : `${b.control}_subsystem`;
  };
  /** The icon drawn inside a rectangular block, if it has one (the LED and the display show their value). */
  const blockIcon = (b) => (b.type === "led" || b.type === "display" ? "" : CONTROLS.has(b.type) ? controlIcon(b) : ICONS[condKey(b) || b.type] || "");
  // the controls show their setting in the diagram, where they can be turned, slid and pressed
  const CONTROLS = new Set(["knob", "slider", "toggle", "push_button"]);
  function controlIcon(b) {
    const lo = Number(b.min ?? 0), hi = Number(b.max ?? 1), v = Number(b.value ?? 0);
    const f = hi > lo && Number.isFinite(v) ? Math.min(1, Math.max(0, (v - lo) / (hi - lo))) : 0;
    if (b.type === "knob") {
      const a = ((-135 + 270 * f) * Math.PI) / 180;
      const arc = (t) => [12 + 8.5 * Math.sin(t), 13 - 8.5 * Math.cos(t)].map((n) => n.toFixed(2)).join(" ");
      const t0 = (-135 * Math.PI) / 180;
      const fill = f > 0.001 ? `<path class="ctl-fill" d="M${arc(t0)}A8.5 8.5 0 ${270 * f > 180 ? 1 : 0} 1 ${arc(a)}"/>` : "";
      return `<path class="ax" d="M${arc(t0)}A8.5 8.5 0 1 1 ${arc(-t0)}"/>${fill}<circle cx="12" cy="13" r="5.5"/><path d="M12 13L${(12 + 5.5 * Math.sin(a)).toFixed(2)} ${(13 - 5.5 * Math.cos(a)).toFixed(2)}"/>`;
    }
    if (b.type === "slider") return `<path class="ax" d="M3 12h18"/><path class="ctl-fill" d="M3 12h${(18 * f).toFixed(2)}"/><rect x="${(1 + 18 * f).toFixed(2)}" y="7" width="4" height="10" rx="1.5"/>`;
    if (b.type === "toggle") return `<rect x="2.5" y="7" width="19" height="10" rx="5"/><circle class="solid" cx="${b.value ? 16.5 : 7.5}" cy="12" r="3"/>`;
    const held = st.held?.has([...st.stack, b.id].join("__"));
    return `<circle cx="12" cy="12" r="8.5"/><circle class="solid" cx="12" cy="12" r="${held ? 6 : 4.5}"/>`;
  }
  const iconSvg = (type) => `<svg class="me-icon" viewBox="0 0 24 24" aria-hidden="true">${ICONS[type] || ICONS.subsystem}</svg>`;
  // blocks without a value worth reading show their icon in the diagram instead
  const ICON_ONLY = new Set(["scope", "xy_scope", "terminator", "derivative", "inport", "outport", "connection_port", "product", "abs", "sign", "mux", "demux", "zoh", "state_space", "merge"]);
  const DISCRETE = new Set(["unit_delay", "discrete_integrator", "zoh", "discrete_tf", "rate_limiter", "chart", "random_number"]);
  const isIntegrator = (b) => b.type === "integrator" || b.type === "limited_integrator";
  // parameters chosen from a list
  const OPTIONS = {
    "connection_port.side": [["left", "left"], ["right", "right"]],
    function: [["min", "min"], ["max", "max"]],
    interp: [["linear", "linear"], ["nearest", "nearest"], ["previous", "previous (staircase)"]],
    extrap: [["clip", "clip (hold the end values)"], ["linear", "linear (linear interpolation only)"]],
    pull: [["none", "none"], ["up", "pull-up"], ["down", "pull-down"]],
    index_mode: [["reset", "angle 0 at every pulse"], ["first", "angle 0 at the first pulse (homing)"], ["latch", "latch the angle at each pulse (at_index)"]],
    "relational.op": ["<", "<=", ">", ">=", "==", "!="].map((o) => [o, o]),
    "logic.op": ["and", "or", "xor", "not", "nand", "nor"].map((o) => [o, o]),
    "led.style": [["onoff", "on/off"], ["levels", "a colour per value"]],
    distribution: [["normal", "normal (Gaussian)"], ["uniform", "uniform"]],
    "heat1d.left": [["temperature", "temperature (input TL)"], ["flux", "heat flux in (input qL)"]],
    "heat1d.right": [["temperature", "temperature (input TR)"], ["flux", "heat flux in (input qR)"]],
  };
  // control ports of a conditional subsystem, on its top edge (after the data inputs)
  const CTL_PORTS = { enabled: ["en"], triggered: ["trig"], enabled_triggered: ["en", "trig"], action: ["act"] };
  const ctlPorts = (b) => (b.type === "subsystem" && b.control ? CTL_PORTS[b.control] || [] : []);
  const TRIGGER_MARK = { rising: "↑", falling: "↓", either: "↕", function_call: "f()" };
  // blocks whose output names are conditions or element names: as long as the block is wide
  const ROUTE_LABELS = new Set(["if", "switch_case", "bus_selector"]);
  const ifOuts = (b) => [...(b.conditions || []), ...(b.else !== false ? ["else"] : [])];
  const caseOuts = (b) => [...(b.cases || []).map((c) => (Array.isArray(c) ? c.join(",") : String(c))), ...(b.default !== false ? ["default"] : [])];
  // a number or a vector (one value per element of a vector signal)
  const isVals = (b, k) => (k === "value" && !b.type.endsWith("_in")) || (k === "y0" && b.type === "merge") || (k === "x0" && b.type !== "rate_limiter" && b.type !== "state_space") || (k === "k" && b.type === "gain") || (k === "t0" && b.type === "heat1d");
  const PARAM_HINT = {
    "connection_port.side": "The side of the subsystem's block where this port sits. Link to it here; outside, link to the port on the subsystem.",
    signs: "one + or − per input, e.g. +-+",
    num: "coefficients, highest power first: 1 2",
    den: "coefficients, highest power first: 0.1 1",
    a: "rows separated by ;  e.g. 0 1; -2 -3",
    ts: "sample time in s (empty: the model's dt)",
    "heat1d.length": "length L of the rod in m (x from 0 to L)",
    "heat1d.nodes": "points of the grid, evenly spaced (at least 3); more is finer and stiffer",
    "heat1d.k": "thermal conductivity in W/(m·K)",
    "heat1d.rho": "density in kg/m³",
    "heat1d.cp": "specific heat capacity in J/(kg·K)",
    "heat1d.left": "the left end (x = 0): its temperature, or the heat flux into the rod in W/m² (0: insulated)",
    "heat1d.right": "the right end (x = L): its temperature, or the heat flux into the rod in W/m² (0: insulated)",
    "heat1d.source": "a third input q: heat generated in the rod, W/m³",
    "heat1d.t0": "initial temperature: one value, or one per node",
    "heat1d.points": "positions (m) to put out temperatures at, e.g. 0 0.5 1; empty: every node",
    "pde2d.pde": "the PDE model, a workspace variable the init code builds (createpde, geometry, mesh, coefficients)",
    "pde2d.value_inputs": "edges whose value is an input, one input per set: 4; 1 3 is two inputs, edge 4 and edges 1 and 3 together",
    "pde2d.flux_inputs": "edges with a flux in as an input, one input per set (4; 1 3)",
    "pde2d.source_inputs": "faces with a source as an input, one input per set (1; 2 3)",
    "pde2d.output_points": "points to put out the value at, one per row: x y in 2-D (0.5 0.5; 0.2 0.8), x y z in 3-D",
    "pde2d.output_edges": "2-D: edges to put out the mean value over, one output per set (2; 1 3)",
    "pde2d.output_faces": "faces to put out the mean value over, one output per set: regions in 2-D, boundary faces in 3-D",
    "pde2d.output_cells": "3-D: cells to put out the mean value over, one output per set",
    "pde2d.input_equations": "for a system of equations: the equation each input acts on, one number for all or one per input (value, flux, source inputs in that order)",
    "pde2d.output_equations": "for a system of equations: the equation each output reads, one number for all or one per output (points, edges, faces, cells in that order)",
    "pde2d.modes": "how many of the lowest modes the reduced model keeps",
    "pde2d.static_correction": "keep the steady-state (DC) response exact, with the modes left out",
    "pde2d.x0": "initial state of the reduced model: one value, or one per state",
    n: "derivative filter coefficient",
    threshold: "pass input 1 when input 2 ≥ threshold, else input 3",
    "led.threshold": "on at or above this value (on/off style)",
    "led.style": "on/off: two colours, off and on; levels: one colour for each whole value 0, 1, 2 …",
    "display.digits": "significant digits shown",
    "multiport_switch.inputs": "data inputs; the first input (sel) picks one: 1, 2, … (rounded, held to the range)",
    reset: "adds a reset trigger input and a reset value input",
    value: "a number, or a vector such as 1 2 3",
    x0: "a number, or a vector for a vector signal",
    breakpoints: "strictly increasing, e.g. 0 1 2",
    table: "one value per breakpoint",
    row_breakpoints: "for input 1 (rows of the table)",
    col_breakpoints: "for input 2 (columns of the table)",
    duty: "fraction of the period that the pulse is high",
    rising: "largest rate of increase per second",
    falling: "largest rate of decrease per second (negative)",
    width: "total play: the output moves once the input is width/2 away",
    inputs: "number of inputs",
    "merge.y0": "the output before any of its subsystems has run",
    "if.else": "add an else output, chosen when no condition is true",
    "switch_case.default": "add a default output, chosen when no case matches",
    outputs: "number of equal parts the input vector is split into",
    data: "rows t u1 u2 …, e.g. 0 0; 1 2 — or a workspace variable (matrix or table)",
    file: "CSV file: time in the first column, a header line is allowed; relative to the model file",
    code: "Numera code that sets the outputs from the inputs, the parameters and the time t",
    params: "one per line: name = value (a number, a vector or a workspace expression)",
    state: "one per line: name = initial value; kept from one sample to the next (needs ts)",
    variables: "one per line: name = initial value",
    events: "comma-separated: name (an input, rising edge), name:falling / name:either / name:count (events counted, from another chart's output event); name:local (sent with send(name) to the chart's own states); name:output (sent with send(name), an output port)",
    invert: "active low: the pin is low when the signal is 1",
    "encoder.invert": "count the other way",
    "encoder.sim_input": "adds an input that stands for the angle in rad in simulation, for example from a model of the motor; that part is left out of the firmware",
    safe: "at start-up and after a fault",
    "analog_in.adc": "with a simulation input: measure as the board does, the voltage clipped to 0 to its analog supply (3.3 V on most boards) and rounded to 12-bit steps",
    sim_input: "adds an input that stands for the pin or the message in simulation, for example from a model of the plant; that part is left out of the firmware",
    scale: "y = volts × scale + offset",
    frequency: "in Hz; the input is the duty cycle, 0 to 1",
    message: "identifier, such as 0x100",
    extended: "29-bit identifier",
    status: "adds the outputs new and timed_out",
    timeout: "in s, for the timed_out output",
    counts: "counts per turn: 4 × the encoder's lines. Outputs: angle in rad, 0 at start-up, and speed in rad/s",
    period: "in s; empty: every step",
    address: "the device's 7-bit address, such as 0x48",
    register: "written before each transfer; empty: none",
    command: "bytes sent, such as 0x01 0x80 0x00; the signals are packed into them (write) or zeros follow (read)",
    setup: "written once at start-up: one transfer per line, bytes such as 0x01 0x42 0xE3",
    cs: "chip select pin, low during each transfer",
    "spi_read.mode": "clock polarity and phase: 0, 1, 2 or 3, as in the device's data sheet",
    "spi_write.mode": "clock polarity and phase: 0, 1, 2 or 3, as in the device's data sheet",
    "spi_read.frequency": "SPI clock in Hz; the board takes the nearest it can make below",
    "spi_write.frequency": "SPI clock in Hz; the board takes the nearest it can make below",
    signals: "one per line as in a DBC file: name : start|length@order sign (scale,offset) — @1 Intel, @0 Motorola; + unsigned, - signed",
    script_ts: "sample time in s; empty: evaluated continuously (no state)",
    expr: "a number, or an expression of workspace variables such as 2*Kp",
    "signal_builder.time": "the times of the points, increasing; write a time twice for a jump: 0 1 1 3",
    "signal_builder.values": "one value per time; rows separated by ; for several signals (a vector output)",
    "signal_builder.interp": "linear joins the points with straight lines, previous holds each value",
    seed: "the same seed gives the same numbers in every run",
    variance: "the spread: the square of the standard deviation",
    "random_number.ts": "a new number every ts seconds (empty: the model's dt)",
    lower: "the state stops here while the input pushes it further down",
    upper: "the state stops here while the input pushes it further up",
    "derivative.c": "for Linearize: the derivative becomes s/(c·s + 1); empty: zero",
    max_delay: "longest delay in s; the delay input is held between one step and this",
    "variable_delay.initial": "the output until the input of that long ago is known",
    "to_workspace.name": "the variable, a matrix [t u1 u2 …]; empty: the block's name",
    "to_file.file": "CSV with a header line, relative to the model file; empty: the block's name .csv",
  };
  const isName = (s) => /^[A-Za-z][A-Za-z0-9_]*$/.test(s) && !s.includes("__");
  const SS_MATS = new Set(["a", "b", "c", "d"]);

  // ------------------------------------------------------------ physical components
  // A component's type is its name, capitalized (`Resistor`); the built-in block types are
  // lower case. The kernel's catalog (physical_components) gives its ports and parameters;
  // physical.js its symbol. Its physical ports are joined by the diagram's `links`.
  const PH = window.NumeraPhysical;
  const SUBS = window.NumeraSubsystems;
  const TT = window.NumeraSimTables;
  const CL = window.NumeraChartLayout;
  let phys = null; // name -> catalog entry, once loaded
  const isComp = (b) => /^[A-Z]/.test(b?.type || "");
  const comp = (b) => phys?.get(b.type);
  const symOf = (b) => PH.symbolOf(comp(b));
  const LINK_RULE = { electrical: "voltages are equal and the currents add up to zero", translational: "positions are equal and the forces add up to zero",
    rotational: "angles are equal and the torques add up to zero", hydraulic: "pressures are equal and the flows add up to zero",
    pneumatic: "pressures and temperatures are equal and the mass and enthalpy flows add up to zero", thermal: "temperatures are equal and the heat flows add up to zero",
    planar: "positions and angles are equal and the forces and torques add up to zero" };
  const PHYS_GROUPS = [["electrical", "Electrical"], ["translational", "Translational (mechanics)"], ["rotational", "Rotational (mechanics)"], ["hydraulic", "Hydraulic"], ["pneumatic", "Pneumatic"], ["thermal", "Thermal"], ["planar", "Planar mechanics"]];
  // the first letters of new components' names, as on a schematic
  const PHYS_ID = { Ground: "GND", Resistor: "R", Capacitor: "C", Inductor: "L", ConstantVoltage: "V", SignalVoltage: "V", ConstantCurrent: "I", SignalCurrent: "I",
    VoltageSensor: "Vm", CurrentSensor: "Am", EMF: "EMF", Fixed: "fixed", Mass: "mass", Spring: "spring", Damper: "damper", SpringDamper: "suspension",
    Force: "force", Position: "shaker", PositionSensor: "pos", SpeedSensor: "speed", ForceSensor: "fsensor", RotationalFixed: "fixed", Inertia: "J", TorsionSpring: "shaft",
    RotationalDamper: "friction", Torque: "torque", AngleSensor: "angle", AngularSpeedSensor: "speed", TorqueSensor: "tsensor",
    Diode: "D", ZDiode: "Dz", SineVoltage: "V", StepVoltage: "V", SineCurrent: "I", StepCurrent: "I", SineForce: "F", StepForce: "F", SineTorque: "tau", StepTorque: "tau", Conductor: "G", PotentialSensor: "phi", PowerSensor: "power", RotationalSpringDamper: "coupling", RotationalFriction: "bearing", Brake: "brake", Clutch: "clutch", LinearSpeedDependentTorque: "load", QuadraticSpeedDependentTorque: "fan", ThermalResistor: "wall", FixedHeatFlow: "heat", RelativeTemperatureSensor: "dT", IdealSwitch: "S", VariableResistor: "Rv", IdealOpAmp: "op", IdealTransformer: "T", SpeedSource: "drive", AngularSpeedSource: "drive", HardStop: "stop", Friction: "friction", IdealGear: "gear", RackPinion: "rack",
    Tank: "tank", SignalPressure: "supply", GasReservoir: "air", GasPressureSource: "supply", GasMassFlowSource: "flow", GasVolume: "tank", GasOrifice: "orifice",
    GasValve: "valve", GasValve52: "valve", GasValve43: "valve", GasCylinder: "cylinder", GasPressureSensor: "p", GasFlowSensor: "mflow", SignalFlow: "flow", Pump: "pump", Pipe: "pipe", Orifice: "orifice", Valve: "valve", ProportionalValve: "valve",
    Cylinder: "cylinder", DoubleActingCylinder: "cylinder", DirectionalValve: "valve", Accumulator: "acc", PressureSensor: "pressure", FlowSensor: "flow", HeatCapacitor: "mass", ThermalConductor: "wall",
    Convection: "conv", Radiation: "rad", FixedTemperature: "outside", PrescribedTemperature: "temp", Heater: "heater", HeatingResistor: "Rh",
    TemperatureSensor: "T", HeatFlowSensor: "heatflow", PlanarFixed: "world", Body: "body", FixedTranslation: "bar", Revolute: "joint", Prismatic: "slide",
    PlanarSpringDamper: "spring", PlanarDamper: "damper", RollingWheel: "wheel", WorldForce: "force", FrameSensor: "frame", FrameSpeedSensor: "velocity" };
  async function loadPhysical() {
    if (phys) return;
    try {
      const r = await call("physical_components", {});
      phys = new Map(r.components.map((c) => [c.name, c]));
    } catch (e) {
      console.warn("physical components:", e);
      return;
    }
    if (!st.root) return;
    renderPhysPalette();
    if (st.model && isOpen() && !st.chart) { renderDiagram(); renderProps(); }
  }
  /** Where a physical port of a component sits in its block: [x, y, side]. */
  function pportAt(b, name) {
    if (isCport(b)) {
      if (name !== "p") return null;
      // the port faces into the diagram: away from the subsystem's edge it stands for
      const w = blockW(b), h = blockH(b), side = ROT_SIDE[cportSide(b) === "right" ? "left" : "right"][rotOf(b) / 90];
      return [side === "left" ? 0 : side === "right" ? w : w / 2, side === "top" ? 0 : side === "bottom" ? h : h / 2, side];
    }
    if (hasCports(b)) {
      for (const side of ["left", "right"]) {
        const k = cportsOn(b, side).findIndex((x) => x.id === name);
        if (k >= 0) return portAt(b, side === "left" ? "in" : "out", k, true);
      }
      return null;
    }
    if (!isComp(b)) return null;
    const s = symOf(b), p = s.ports[name];
    return p ? PH.turnPort(s, PH.rotOf(b), p) : null;
  }
  const pportXY = (b, name) => { const p = b && pportAt(b, name); return p && [b.pos[0] + p[0], b.pos[1] + p[1], p[2]]; };
  const linksOf = (d) => d.links || (d.links = []);
  // A connection port block in a subsystem is a physical port of the subsystem: linked as
  // `P1.p` inside, as `sub.P1` outside. `side` puts it on the subsystem's left or right.
  const isCport = (b) => b?.type === "connection_port";
  const cportSide = (b) => (b.side === "right" ? "right" : "left");
  /** A subsystem's connection ports on one side ("left" or "right"), in block order. */
  /** The diagram whose connection ports a block shows: a subsystem's own, a library block's copy of its definition. */
  const portDiagram = (b) => (b?.type === "subsystem" ? b : b?.type === "library_block" ? b.copy : null);
  const hasCports = (b) => !!portDiagram(b);
  const cportsOn = (b, side) => (portDiagram(b)?.blocks || []).filter((x) => isCport(x) && cportSide(x) === side);
  /** The domain of connection port `id` of diagram `d`: that of what it is linked to inside. */
  function cportDomain(d, id, seen = new Map()) {
    const done = seen.get(d) || new Set();
    if (done.has(id)) return undefined;
    seen.set(d, done.add(id));
    for (const l of d.links || []) {
      const k = l.indexOf(`${id}.p`);
      if (k < 0 || k > 1) continue;
      const { id: oid, port } = PH.linkEnd(l[1 - k]), o = (d.blocks || []).find((x) => x.id === oid);
      const dom = !o ? undefined : isComp(o) ? comp(o)?.ports.find((p) => p.name === port)?.domain
        : hasCports(o) ? cportDomain(portDiagram(o), port, seen) : isCport(o) ? cportDomain(d, oid, seen) : undefined;
      if (dom) return dom;
    }
    return undefined;
  }
  /** A block's physical ports, [{ name, domain }]: a component's, a connection port's own, a subsystem's connection ports. `d` holds the block. */
  function pportsOf(b, d) {
    if (isComp(b)) return comp(b)?.ports || [];
    if (isCport(b)) return [{ name: "p", domain: cportDomain(d, b.id) }];
    if (hasCports(b)) return [...cportsOn(b, "left"), ...cportsOn(b, "right")].map((x) => ({ name: x.id, domain: cportDomain(portDiagram(b), x.id) }));
    return [];
  }
  /** Whether there are physical components anywhere in these blocks. */
  const anyComp = (blocks) => (blocks || []).some((b) => isComp(b) || (hasCports(b) && anyComp(portDiagram(b).blocks)));

  const nInputs = (b) => {
    if (isComp(b)) return comp(b)?.inputs.length ?? 0;
    switch (b.type) {
      case "constant": case "step": case "sine": case "ramp": case "pulse": case "inport": case "probe": case "connection_port": return 0;
      case "knob": case "slider": case "toggle": case "push_button": return 0;
      case "live_in": return b.sim_input ? 1 : 0;
      case "sum": return (String(b.signs || "").match(/[+-]/g) || []).length;
      case "product": case "relational": case "lookup2d": return 2;
      case "min_max": return b.inputs ?? 1;
      case "mux": return b.inputs ?? 2;
      case "multiport_switch": return (b.inputs ?? 2) + 1;
      case "logic": return b.op === "not" ? 1 : b.inputs ?? 2;
      case "switch": return 3;
      case "integrator": case "limited_integrator": return b.reset ? 3 : 1;
      case "variable_delay": case "xy_scope": return 2;
      case "signal_builder": case "random_number": return 0;
      case "subsystem": return (b.blocks || []).filter((x) => x.type === "inport").length + ctlPorts(b).length;
      case "if": return b.inputs ?? 1;
      case "merge": case "bus_creator": return b.inputs ?? 2;
      case "library_block": return libPorts(b, "inport").length;
      case "from_workspace": case "from_file": return 0;
      case "digital_in": case "analog_in": case "encoder": return b.sim_input ? 1 : 0;
      case "can_receive": case "serial_receive": case "i2c_read": case "spi_read": return b.sim_input ? (b.signals || []).length : 0;
      case "can_transmit": case "serial_transmit": case "i2c_write": case "spi_write": return (b.signals || []).length;
      case "script": return (b.inputs || []).length;
      case "fmu": return fmuOf(b)?.inputs?.length ?? 1;
      case "chart": case "state_table": return (b.inputs || []).length + inEvents(b).length;
      case "truth_table": return (b.inputs || []).length;
      case "heat1d": return 2 + (b.source ? 1 : 0);
      default: return 1;
    }
  };
  // chart events: input events are input ports, output events output ports
  const inEvents = (b) => (b.events || []).filter((e) => !e.scope || e.scope === "input");
  const outEvents = (b) => (b.events || []).filter((e) => e.scope === "output");
  const nOutputs = (b) => {
    if (isComp(b)) return comp(b)?.outputs.length ?? 0;
    if (["scope", "xy_scope", "terminator", "to_workspace", "to_file", "display", "led", "outport", "connection_port", "digital_out", "pwm_out", "can_transmit", "serial_transmit", "i2c_write", "spi_write", "live_out"].includes(b.type)) return 0;
    if (b.type === "live_in") return b.status ? 3 : 1;
    if (["can_receive", "serial_receive", "i2c_read", "spi_read"].includes(b.type)) return (b.signals || []).length + (b.status ? 2 : 0);
    if (b.type === "encoder") return b.index ? (b.index_mode === "latch" ? 4 : 3) : 2;
    if (b.type === "subsystem") return (b.blocks || []).filter((x) => x.type === "outport").length;
    if (b.type === "library_block") return libPorts(b, "outport").length;
    if (b.type === "demux") return b.outputs ?? 2;
    if (b.type === "if") return ifOuts(b).length;
    if (b.type === "switch_case") return caseOuts(b).length;
    if (b.type === "bus_selector") return (b.select || []).length;
    if (b.type === "script" || b.type === "truth_table") return (b.outputs || []).length;
    if (b.type === "fmu") return fmuOf(b)?.outputs?.length ?? 1;
    if (b.type === "chart" || b.type === "state_table") return (b.outputs || []).length + outEvents(b).length + (b.state_output ? 1 : 0);
    return 1;
  };
  const inLabels = (b) => {
    if (isComp(b)) return (comp(b)?.inputs || []).map((x) => x.name);
    if (b.type === "switch") return ["u1", "ctl", "u3"];
    if (b.type === "multiport_switch") return ["sel", ...Array.from({ length: b.inputs ?? 2 }, (_, i) => String(i + 1))];
    if (isIntegrator(b) && b.reset) return ["u", "rst", "x0"];
    if (b.type === "variable_delay") return ["u", "d"];
    if (b.type === "xy_scope") return ["x", "y"];
    if (b.type === "lookup2d") return ["row", "col"];
    if (b.type === "heat1d") return [b.left === "flux" ? "qL" : "TL", b.right === "flux" ? "qR" : "TR", ...(b.source ? ["q"] : [])];
    if (b.type === "script" || b.type === "truth_table") return b.inputs || [];
    if (b.type === "fmu") return fmuOf(b)?.inputs || [];
    if (b.type === "chart" || b.type === "state_table") return [...(b.inputs || []), ...inEvents(b).map((e) => "⚡" + e.name)];
    if (b.type.endsWith("_transmit") || (b.type.endsWith("_receive") && b.sim_input)) return (b.signals || []).map((x) => x.name);
    if (b.type === "sum") return (String(b.signs).match(/[+-]/g) || []);
    if (b.type === "subsystem") return [...b.blocks.filter((x) => x.type === "inport").map((x) => x.id), ...ctlPorts(b).map((p) => (p === "trig" ? TRIGGER_MARK[b.trigger || "rising"] : p))];
    if (b.type === "library_block") return libPorts(b, "inport");
    if (b.type === "if") return Array.from({ length: b.inputs ?? 1 }, (_, i) => `u${i + 1}`);
    if (b.type === "bus_creator") return Array.from({ length: b.inputs ?? 2 }, (_, i) => b.names?.[i] || "");
    return [];
  };
  const outLabels = (b) => {
    if (isComp(b)) return (comp(b)?.outputs || []).map((x) => x.name);
    if (b.type === "subsystem") return b.blocks.filter((x) => x.type === "outport").map((x) => x.id);
    if (b.type === "library_block") return libPorts(b, "outport");
    if (b.type === "encoder") return ["angle", "speed", "homed", "at_index"].slice(0, nOutputs(b));
    if (b.type.endsWith("_receive")) return [...(b.signals || []).map((x) => x.name), ...(b.status ? ["new", "late"] : [])];
    if (b.type === "live_in" && b.status) return ["value", "new", "late"];
    if (b.type === "script" || b.type === "truth_table") return b.outputs || [];
    if (b.type === "fmu") return fmuOf(b)?.outputs || [];
    if (b.type === "chart" || b.type === "state_table") return [...(b.outputs || []), ...outEvents(b).map((e) => "⚡" + e.name), ...(b.state_output ? ["state"] : [])];
    if (b.type === "if") return ifOuts(b);
    if (b.type === "switch_case") return caseOuts(b);
    if (b.type === "bus_selector") return b.select || [];
    return [];
  };
  const vfmt = (v) => (Array.isArray(v) ? `[${v.map(fmt).join(" ")}]` : fmt(v));

  // ------------------------------------------------------------ formatting
  const fmt = (v) => {
    if (typeof v !== "number") return String(v);
    if (v === 0) return "0";
    const a = Math.abs(v);
    return a >= 1e4 || a < 1e-3 ? v.toExponential(2).replace("e+", "e") : String(+v.toPrecision(4));
  };
  function poly(c, x) {
    if (!Array.isArray(c)) return typeof c === "number" ? fmt(c) : String(c); // an expression of workspace variables
    const n = c.length - 1;
    const terms = [];
    c.forEach((v, i) => {
      if (v === 0) return;
      const p = n - i;
      const coef = p === 0 ? fmt(Math.abs(v)) : Math.abs(v) === 1 ? "" : fmt(Math.abs(v));
      const pow = p === 0 ? "" : p === 1 ? x : `${x}^${p}`;
      terms.push((v < 0 ? "−" : "+") + coef + pow);
    });
    if (!terms.length) return "0";
    const s = terms.join(" ").replace(/^\+/, "").replace(/ ([+−])/g, " $1 ");
    return s;
  }
  function summary(b) {
    switch (b.type) {
      case "constant": return vfmt(b.value);
      case "step": return `${fmt(b.before ?? 0)}→${fmt(b.after ?? 1)} @${fmt(b.time ?? 0)}`;
      case "sine": return `${fmt(b.amplitude ?? 1)}·sin ${fmt(b.frequency ?? 1)}Hz`;
      case "ramp": return `slope ${fmt(b.slope ?? 1)}`;
      case "inport": case "outport": return b.bus_type || "";
      case "connection_port": return "";
      case "probe": return b.signal || "?";
      case "gain": return `× ${vfmt(b.k)}`;
      case "sum": return "Σ " + String(b.signs);
      case "product": return "×";
      case "abs": return "|u|";
      case "sign": return "sgn u";
      case "saturation": return `[${fmt(b.lower)}, ${fmt(b.upper)}]`;
      case "switch": return `ctl ≥ ${fmt(b.threshold ?? 0)}`;
      case "relay": return `on ≥${fmt(b.on_point ?? 0)} off ≤${fmt(b.off_point ?? 0)}`;
      case "integrator": return b.reset ? "1/s ↺" : "1/s";
      case "limited_integrator": return `1/s [${fmt(b.lower ?? -1)}, ${fmt(b.upper ?? 1)}]${b.reset ? " ↺" : ""}`;
      case "derivative": return "du/dt";
      case "variable_delay": return `delay ≤ ${fmt(b.max_delay ?? 1)} s`;
      case "signal_builder": return Array.isArray(b.time) ? `${b.time.length} points` : String(b.time ?? "");
      case "random_number": return b.distribution === "uniform" ? `U[${fmt(b.min ?? -1)}, ${fmt(b.max ?? 1)}]` : `N(${fmt(b.mean ?? 0)}, ${fmt(b.variance ?? 1)})`;
      case "to_workspace": return `→ ${b.name || b.id}`;
      case "to_file": return `→ ${String(b.file || b.id + ".csv").split(/[\\/]/).pop()}`;
      case "transfer_fn": return `${poly(b.num, "s")} / ${poly(b.den, "s")}`;
      case "discrete_tf": return `${poly(b.num, "z")} / ${poly(b.den, "z")}`;
      case "state_space": return `ẋ = Ax + Bu`;
      case "heat1d": return `ρc·Tₜ = (kTₓ)ₓ, ${b.points?.length ? `${b.points.length} points` : `${b.nodes ?? 11} nodes`}`;
      case "pde2d": return `${b.pde || "no model"}, ${b.modes ?? 20} modes`;
      case "pid": return `P${fmt(b.kp ?? 0)} I${fmt(b.ki ?? 0)} D${fmt(b.kd ?? 0)}`;
      case "unit_delay": return "1/z";
      case "discrete_integrator": return "K·T/(z−1)";
      case "zoh": return "ZOH";
      case "scope": return "⎍ scope";
      case "transport_delay": return `e^(−${fmt(b.delay ?? 0)} s)`;
      case "from_workspace": return typeof b.data === "string" ? b.data : `${(b.data || []).length} rows`;
      case "from_file": return String(b.file || "").split(/[\\/]/).pop();
      case "script": return String(b.code || "").split("\n")[0];
      case "fmu": return fmuOf(b)?.error ? "⚠ " + String(b.file || "").split(/[\\/]/).pop() : String(b.file || "").split(/[\\/]/).pop();
      case "chart": return `${(b.states || []).length} states`;
      case "truth_table": return `${(b.conditions || []).length} × ${(b.decisions || []).length}`;
      case "state_table": return `${(b.states || []).length} states`;
      case "pulse": return `⊓ ${fmt(b.period ?? 1)}s ${Math.round(100 * (b.duty ?? 0.5))}%`;
      case "min_max": return b.function === "max" ? "max" : "min";
      case "relational": return `a ${b.op} b`;
      case "logic": return String(b.op).toUpperCase();
      case "mux": return "▕ mux";
      case "multiport_switch": return `sel → 1…${b.inputs ?? 2}`;
      case "display": return displayText(b);
      case "led": return "";
      case "demux": return "demux ▏";
      case "lookup1d": return `table ${b.breakpoints?.length ?? 0} pts`;
      case "lookup2d": return `table ${b.row_breakpoints?.length ?? 0}×${b.col_breakpoints?.length ?? 0}`;
      case "dead_zone": return `0 in [${fmt(b.start)}, ${fmt(b.end)}]`;
      case "quantizer": return `q = ${fmt(b.interval)}`;
      case "backlash": return `play ${fmt(b.width)}`;
      case "rate_limiter": return `+${fmt(b.rising ?? 1)}/${fmt(b.falling ?? -1)} /s`;
      case "subsystem": return b.control ? `${b.control === "triggered" && b.trigger === "function_call" ? "function call" : b.control.replace("_", " & ")}${b.control.includes("trig") && b.trigger !== "function_call" ? " " + TRIGGER_MARK[b.trigger || "rising"] : ""}` : `${b.blocks.length} blocks`;
      case "if": return "";
      case "switch_case": return "";
      case "merge": return "";
      case "bus_creator": return b.bus_type ? `→ ${b.bus_type}${b.nonvirtual ? " ▣" : ""}` : "→ bus";
      case "bus_selector": return "bus →";
      case "library_block": return libSummary(b);
      case "digital_in": case "digital_out": case "analog_in": return b.pin || "no pin";
      case "pwm_out": return `${b.pin || "no pin"} ${b.frequency >= 1000 ? fmt(b.frequency / 1000) + "k" : fmt(b.frequency ?? 20000)}Hz`;
      case "encoder": return b.pin && b.pin_b ? [b.pin, b.pin_b, b.index].filter(Boolean).join(" ") : "no pins";
      case "serial_receive": case "serial_transmit": return (b.signals || []).map((x) => x.name).join(",");
      case "can_receive": case "can_transmit": return "0x" + Number(b.message).toString(16).toUpperCase();
      case "i2c_read": case "i2c_write": return "0x" + Number(b.address).toString(16).toUpperCase().padStart(2, "0") + (b.register != null ? ` reg ${b.register}` : "");
      case "spi_read": case "spi_write": return b.cs ? `CS ${b.cs}` : "no CS";
      case "knob": case "slider": return fmt(b.value ?? 0);
      case "toggle": return b.value ? "on" : "off";
      case "push_button": return "";
      case "live_in": case "live_out": return b.connection ? `${b.connection}${b.topic ? " " + b.topic : ""}` : "no connection";
      default: return "";
    }
  }
  const clip = (s, n) => (s.length > n ? s.slice(0, n - 1) + "…" : s);

  // ------------------------------------------------------------ state
  const st = {
    root: null,      // the section element
    model: null,     // top-level model JSON
    path: null,
    dirty: false,
    stack: [],       // ids of the subsystems entered, outermost first
    sel: null,       // { kind: "block", id } | { kind: "wire", index }
    view: { x: 40, y: 30, s: 1 },
    undo: [],
    redo: [],
    drag: null,
    result: null,
    code: null,
    codeTab: 0,
    resultTab: "plots",
    error: null,
  };

  /** The diagram inside block `id` of `d`: a subsystem, or the own copy of a library block whose link is broken. */
  const kidOf = (d, id) => { const b = d?.blocks?.find((x) => x.id === id); return b?.type === "library_block" ? b.copy : b; };
  const diagram = () => {
    let d = st.model;
    for (const id of st.stack) d = kidOf(d, id);
    return d;
  };
  const blockById = (id) => diagram().blocks.find((b) => b.id === id);

  function snapshot() {
    st.undo.push(JSON.stringify({ model: st.model, stack: st.stack }));
    if (st.undo.length > 100) st.undo.shift();
    st.redo = [];
  }
  function restore(from, to) {
    if (!from.length) return;
    to.push(JSON.stringify({ model: st.model, stack: st.stack }));
    const s = JSON.parse(from.pop());
    st.model = s.model;
    st.stack = s.stack.filter((_, i) => { let d = st.model; for (const id of s.stack.slice(0, i + 1)) d = d && kidOf(d, id); return !!d; });
    st.sel = null;
    setDirty(true);
    render();
  }
  function setDirty(d) {
    st.dirty = d;
    const f = st.root && st.root.querySelector(".me-file");
    if (f) {
      f.textContent = st.path ? st.path.split(/[\\/]/).pop() : "unsaved model";
      f.classList.toggle("dirty", d);
    }
    if (isOpen()) setWindowTitle(`${d ? "● " : ""}${fileName()} — Numera`);
    renderTabs();
    changed();
  }
  const changed = () => document.dispatchEvent(new CustomEvent("model-changed"));
  // model documents: models, library block files and blocks of single-file libraries (x.nlib#block)
  // .mo (Modelica) and .fmu files open as a new, unsaved diagram (the kernel's import_model)
  const MODEL_PATH = /(\.nsim|\.nmodel\.json|\.nblock|\.nlib#[A-Za-z_][A-Za-z0-9_]*|\.mo|\.fmu)$/i;
  // an imported diagram (from .mo or .fmu) offers the .nsim beside its source
  const fileName = () => (st.path ? st.path.split(/[\\/]/).pop() : (st.suggested ? st.suggested.split(/[\\/]/).pop() : `${st.model?.name || "model"}.nsim`));

  // ------------------------------------------------------------ connections
  function parseEnd(s) {
    const i = s.lastIndexOf(":");
    return i < 0 ? { id: s, port: 1 } : { id: s.slice(0, i), port: parseInt(s.slice(i + 1), 10) || 1 };
  }
  function srcString(b, port) {
    return port !== 1 || nOutputs(b) > 1 ? `${b.id}:${port}` : b.id;
  }
  /** Drop connections whose blocks or ports no longer exist. */
  function prune(d) {
    const by = new Map(d.blocks.map((b) => [b.id, b]));
    d.connections = d.connections.filter(([s, t]) => {
      const a = parseEnd(s), b = parseEnd(t);
      const sb = by.get(a.id), tb = by.get(b.id);
      // a component's ports are known once the catalog is in
      if ((isComp(sb) && !comp(sb)) || (isComp(tb) && !comp(tb))) return sb && tb;
      // so are an FMU's, once its file is read (a missing FMU keeps its wires)
      const fmuUnknown = (x) => x?.type === "fmu" && (!fmuOf(x) || fmuOf(x).error);
      if (fmuUnknown(sb) || fmuUnknown(tb)) return sb && tb;
      return sb && tb && a.port >= 1 && a.port <= nOutputs(sb) && b.port >= 1 && b.port <= nInputs(tb);
    });
    if (!d.links) return;
    d.links = d.links.filter((l) => l.slice(0, 2).every((e) => {
      const { id, port } = PH.linkEnd(e), b = by.get(id);
      return b && ((isComp(b) && !comp(b)) || !!pportAt(b, port));
    }));
    if (!d.links.length) delete d.links;
  }
  /** The diagram that holds the open subsystem, and the subsystem's id (null on the top level). */
  function parentOf() {
    if (!st.stack.length) return null;
    let p = st.model;
    for (const id of st.stack.slice(0, -1)) p = kidOf(p, id);
    return { d: p, id: st.stack[st.stack.length - 1] };
  }
  /** Links outside the open subsystem to its connection port `oldId`: renamed (or dropped without `newId`). */
  function relinkParent(oldId, newId) {
    const up = parentOf();
    if (!up?.d.links) return;
    const old = `${up.id}.${oldId}`;
    up.d.links = newId ? up.d.links.map(([a, b, ...m]) => [a === old ? `${up.id}.${newId}` : a, b === old ? `${up.id}.${newId}` : b, ...m])
      : up.d.links.filter(([a, b]) => a !== old && b !== old);
    if (!up.d.links.length) delete up.d.links;
  }
  function renameBlock(d, oldId, newId) {
    if (d === diagram() && isCport(d.blocks.find((b) => b.id === oldId))) relinkParent(oldId, newId);
    const ren = (s) => (parseEnd(s).id === oldId ? newId + s.slice(oldId.length) : s);
    d.connections = d.connections.map(([s, t, ...m]) => [ren(s), ren(t), ...m]);
    if (d.links) d.links = PH.renameLinks(d.links, oldId, newId);
    // linearization points name flattened signals: `sub__inner:port`
    const pre = linPrefix();
    window.NumeraDashboard?.renameRefs(st.model.dashboard, pre + oldId, pre + newId);
    for (const p of st.model.linearization || []) {
      if (p.signal.startsWith(pre + oldId) && /^(:|__|$)/.test(p.signal.slice((pre + oldId).length))) p.signal = pre + newId + p.signal.slice((pre + oldId).length);
    }
  }

  // ------------------------------------------------------------ the dashboard (dashboard.js)
  // Kept in the model as `dashboard: { widgets }` (one page) or `{ pages: [{ name, widgets }] }`,
  // so save, undo and copy take it along. The diagram or the dashboard is shown (`st.mode`);
  // the props panel shows the widget selected, or the page.
  const DB = () => window.NumeraDashboard;
  let dash = null;
  let dashSel = null; // the widget selected in the dashboard's edit mode
  const dashApi = {
    dashboard: () => st.model?.dashboard,
    edit(fn) {
      mutate(() => {
        const d = (st.model.dashboard ??= { widgets: [] });
        if (!Array.isArray(d.pages)) d.widgets ??= [];
        fn(d);
        DB().tidyPages(d);
        if (DB().isEmpty(d)) delete st.model.dashboard;
      });
    },
    page: () => st.dashPage || 0,
    setPage(i) { st.dashPage = i; dashSel = null; if (st.mode === "dash") renderProps(); },
    value: (w) => st.dashVals?.[w.id] ?? null,
    figure(id) {
      if (!id) return null;
      const r = st.live?.figures?.length ? st.live : st.result;
      const k = r?.figure_ids?.indexOf(id) ?? -1;
      return k >= 0 ? r.figures[k] ?? null : null;
    },
    control(w) {
      const b = w.block && DB().findBlock(st.model, w.block)?.block;
      if (b && CONTROLS.has(b.type)) {
        // a control block: what it puts out
        if (b.type === "toggle") return b.value ? b.on ?? 1 : b.off ?? 0;
        if (b.type === "push_button") return st.held?.has(w.block) ? b.on ?? 1 : b.off ?? 0;
        return Number(b.value ?? 0);
      }
      if (!b || !w.param) return null;
      const v = b[w.param] ?? DEFAULTS[b.type]?.[w.param];
      return typeof v === "number" ? v : Number.isFinite(Number(v)) && v !== "" ? Number(v) : null;
    },
    setControl(w, v, phase) {
      const f = w.block && DB().findBlock(st.model, w.block);
      if (f && CONTROLS.has(f.block.type) && Number.isFinite(v)) {
        const b = f.block;
        // a switch or button widget gives its own on/off values: the block's state is on or off
        const on = w.type === "switch" || w.type === "button" ? v === (Number.isFinite(w.on) ? w.on : 1) : v;
        return setControl(w.block, b, b.type === "toggle" || b.type === "push_button" ? (on === true || (on !== false && on !== 0)) ? 1 : 0 : v, phase);
      }
      if (!f || !w.param || !Number.isFinite(v)) return;
      // a drag is one undo step: the model before it is kept when it starts
      if (phase === "start") snapshot();
      if (f.block[w.param] !== v) {
        f.block[w.param] = v;
        st.fixed = null;
        rtSync();
        dash?.refresh();
      }
      if (phase === "end") { setDirty(true); if (st.mode !== "dash") render(); }
    },
    select(id) { dashSel = id; if (st.mode === "dash") renderProps(); },
    /** The unit of a widget's signal (or control block) in the model, from the last check. */
    unitOf(w) {
      if (!st.units) return null;
      if (w.signal) {
        const m = /^(.*?)(?::(\d+))?$/.exec(w.signal);
        return st.units[m[1]]?.[(Number(m[2]) || 1) - 1] || null;
      }
      return w.block && !w.param ? st.units[w.block]?.[0] || null : null;
    },
    name(w) {
      if (w.type === "scope") return w.scope ? (w.scope === "outports" ? "Outports" : w.scope.replaceAll("__", " › ")) : "";
      const ref = w.signal || (w.block && (w.param ? `${w.block}.${w.param}` : w.block));
      return ref ? ref.replaceAll("__", " › ") : "";
    },
  };
  function setMode(mode) {
    if (!st.model || st.mode === mode) return;
    st.mode = mode;
    if (mode === "diagram") dash?.setEditing(false);
    render();
    if (mode === "diagram") requestAnimationFrame(() => renderView());
  }
  function renderMode() {
    const on = st.mode === "dash";
    st.root.classList.toggle("dash-mode", on);
    st.root.querySelector(".me-dash").classList.toggle("hidden", !on);
    for (const b of st.root.querySelectorAll(".me-mode [data-mode]")) b.setAttribute("aria-pressed", String(b.dataset.mode === (on ? "dash" : "diagram")));
    if (on) dash?.render();
  }
  /** The model as simulated, with what the dashboard's signals need (see probeModel). */
  function dashProbe(model) {
    if (!DB() || !DB().allWidgets(model.dashboard).length) return { model, where: {} };
    return DB().probeModel(model, nOutputs);
  }
  /** The values of the dashboard's widgets from a poll or the final result. */
  function dashTake(p) {
    const where = st.dashWhere;
    if (!where || !Object.keys(where).length) return;
    const vals = {};
    for (const [id, spot] of Object.entries(where)) {
      const v = DB().valueOf(spot, p);
      vals[id] = v == null ? st.dashVals?.[id] ?? null : v;
    }
    st.dashVals = vals;
    dash?.refresh();
  }
  /** Every signal of the model, flattened (`sub__block`, `block:2`), with a readable name. */
  function allSignals(d = st.model, pre = "", out = []) {
    for (const b of d.blocks || []) {
      const n = isComp(b) ? 0 : nOutputs(b);
      if (b.type === "subsystem") allSignals(b, `${pre}${b.id}__`, out);
      if (b.type === "library_block" && b.copy) allSignals(b.copy, `${pre}${b.id}__`, out);
      if (b.type === "outport" && pre) continue; // the subsystem's own output has the signal
      for (let k = 1; k <= n; k++) {
        const id = `${pre}${b.id}${n > 1 ? `:${k}` : ""}`;
        out.push([id, id.replaceAll("__", " › ")]);
      }
    }
    return out;
  }
  /** Blocks of the model of `types`, flattened. */
  function allBlocks(test, d = st.model, pre = "", out = []) {
    for (const b of d.blocks || []) {
      if (test(b)) out.push([`${pre}${b.id}`, `${pre}${b.id}`.replaceAll("__", " › "), b]);
      if (b.type === "subsystem") allBlocks(test, b, `${pre}${b.id}__`, out);
    }
    return out;
  }
  const SKIP_PARAMS = ["blocks", "connections", "dashboard", "links", "params"];
  /** The parameters of a block that hold a number (which a knob or slider can set). */
  function numberParams(b) {
    const SKIP = new Set([...NOT_PARAMS, ...SKIP_PARAMS]);
    const keys = new Set([...Object.keys(DEFAULTS[b.type] || {}), ...Object.keys(b)]);
    return [...keys].filter((k) => {
      if (SKIP.has(k)) return false;
      const v = b[k] ?? DEFAULTS[b.type]?.[k];
      return typeof v === "number" || (typeof v === "string" && v.trim() !== "" && Number.isFinite(Number(v)));
    });
  }
  function renderDashProps(box) {
    const ws = DB().allWidgets(st.model.dashboard);
    const w = dashSel && ws.find((x) => x.id === dashSel);
    if (!w) {
      el("h3", {}, box, "Dashboard");
      if (dash?.editing()) pageProps(box);
      el("div", { class: "help" }, box, dash?.editing()
        ? "Add widgets with Add above the dashboard. Click a widget to set what it shows; drag it to move it and its corner to resize it. With the keyboard: Tab to a widget, arrows move it, Shift + arrows resize it, Delete removes it."
        : "Widgets show signals while the model runs (Simulate, or Real time for live control) and change its parameters. Press Edit layout to add, move and set them up. Full screen shows only the dashboard.");
      const np = DB().pagesOf(st.model.dashboard).length;
      el("div", { class: "hint" }, box, `${ws.length} widget${ws.length === 1 ? "" : "s"}${np > 1 ? ` on ${np} pages` : ""}.`);
      return;
    }
    const t = DB().TYPES[w.type];
    const h = el("h3", {}, box, w.label || t.label);
    el("span", { class: "type" }, h, t.label.toLowerCase());
    const set = (fn) => dashApi.edit((d) => { const x = DB().allWidgets(d).find((o) => o.id === w.id); if (x) fn(x); });
    const numOrNone = (v) => {
      v = v.trim();
      if (v === "") return undefined;
      const n = Number(v);
      if (!Number.isFinite(n)) throw new Error("a number, or nothing");
      return n;
    };
    const setNum = (key) => (v) => { const n = numOrNone(v); set((x) => { if (n === undefined) delete x[key]; else x[key] = n; }); };
    const setText = (key) => (v) => set((x) => { if (v.trim()) x[key] = v.trim(); else delete x[key]; });
    if (w.type === "text") {
      field(box, "Text", w.text ?? "", (v) => set((x) => { x.text = v; }), { textarea: 3 });
      field(box, "Style", w.style === "note" ? "note" : "heading", (v) => set((x) => { x.style = v; }), { options: [["heading", "heading"], ["note", "note (plain text)"]] });
      field(box, "Align", w.align || "left", (v) => set((x) => { if (v === "left") delete x.align; else x.align = v; }), { options: [["left", "left"], ["center", "centre"], ["right", "right"]] });
      return widgetButtons(box, w);
    }
    field(box, "Label", w.label, setText("label"), { placeholder: dashApi.name(w) || t.label });
    if (t.kind === "show" && w.type !== "scope") {
      const sigs = allSignals();
      const opts = [["", "(choose a signal)"], ...sigs];
      if (w.signal && !sigs.some(([v]) => v === w.signal)) opts.push([w.signal, `${w.signal} (not in the diagram)`]);
      field(box, "Signal", w.signal, setText("signal"), { options: opts, hint: "Any output of a block, inside subsystems too; it need not go to a scope." });
      field(box, "Element", w.element, setNum("element"), { placeholder: "1", hint: "For a vector signal: which element (1 is the first)." });
    }
    if (w.type === "scope") {
      const scopes = allBlocks((b) => b.type === "scope" || b.type === "xy_scope").map(([v, l]) => [v, l]);
      if ((st.model.blocks || []).some((b) => b.type === "outport")) scopes.push(["outports", "Outports (all)"]);
      field(box, "Scope", w.scope, setText("scope"), { options: [["", "(choose a scope block)"], ...scopes], hint: "Shows the live plot of that scope while the model runs." });
    }
    if (t.kind === "control") {
      const blocks = allBlocks((b) => !isComp(b) && b.type !== "subsystem" && (CONTROLS.has(b.type) || numberParams(b).length > 0));
      const opts = [["", "(choose a block)"], ...blocks.map(([v, l]) => [v, l])];
      if (w.block && !blocks.some(([v]) => v === w.block)) opts.push([w.block, `${w.block} (not in the diagram)`]);
      field(box, "Block", w.block, (v) => set((x) => {
        if (v) x.block = v; else delete x.block;
        const b = v && DB().findBlock(st.model, v)?.block;
        if (b && CONTROLS.has(b.type)) {
          // a control block is set itself, in its own range
          delete x.param;
          for (const k of ["min", "max", "step"]) { if (Number.isFinite(Number(b[k])) && b[k] !== undefined && !(k === "step" && !b[k])) x[k] = Number(b[k]); }
          return;
        }
        const ps = b ? numberParams(b) : [];
        if (!ps.includes(x.param)) { if (ps.length) x.param = ps[0]; else delete x.param; }
      }), { options: opts, hint: "The control sets a number parameter of this block, also while the model runs in real time." });
      const b = w.block && DB().findBlock(st.model, w.block)?.block;
      if (b && !CONTROLS.has(b.type)) field(box, "Parameter", w.param, setText("param"), { options: numberParams(b).map((k) => [k, k]) });
      else if (b) el("div", { class: "hint" }, box, `Sets the ${LABEL[b.type].toLowerCase()} block itself; while the model runs in real time it takes the new value at once.`);
    }
    if (w.type !== "scope" && w.type !== "switch" && w.type !== "button") {
      field(box, "Minimum", w.min, setNum("min"), { placeholder: String(DB().rangeOf(w)[0]) });
      field(box, "Maximum", w.max, setNum("max"), { placeholder: String(DB().rangeOf(w)[1]) });
    }
    if (["knob", "slider", "entry"].includes(w.type)) field(box, "Step", w.step, setNum("step"), { placeholder: "any", hint: "The value moves in steps of this size (arrow keys too)." });
    if (w.type !== "scope" && w.type !== "button" && w.type !== "switch") {
      const mu = dashApi.unitOf(w);
      field(box, "Unit", w.unit, setText("unit"), { placeholder: mu ? `${mu} (from the model)` : "none" });
      field(box, "Digits", w.digits, (v) => { const n = numOrNone(v); if (n !== undefined && !(Number.isInteger(n) && n >= 0 && n <= 12)) throw new Error("a whole number from 0 to 12"); setNum("digits")(v); }, { placeholder: "as needed", hint: "Decimals after the point." });
    }
    if (["dial", "bar", "number", "led"].includes(w.type)) {
      field(box, "Coloured zones", DB().zonesText(w.zones), (v) => { const z = DB().parseZones(v); set((x) => { if (z.length) x.zones = z; else delete x.zones; }); },
        { placeholder: "70..90 yellow; 90.. red", hint: "from..to colour, one after another with ; — an open end has no limit. Colours: green, yellow, orange, red, blue, gray or #rrggbb." });
    }
    if (w.type === "led") {
      field(box, "On above", w.threshold, setNum("threshold"), { placeholder: "0.5" });
      field(box, "Colour when on", w.color, setText("color"), { placeholder: "green" });
    }
    if (w.type === "switch" || w.type === "button") {
      field(box, "Value when on", w.on, setNum("on"), { placeholder: "1" });
      field(box, "Value when off", w.off, setNum("off"), { placeholder: "0" });
    }
    widgetButtons(box, w);
  }
  // a widget straight from the diagram: the selected block (or wire: port) on the dashboard
  const CONTROL_WIDGET = { knob: "knob", slider: "slider", toggle: "switch", push_button: "button" };
  /** What block b (port: a wire from that output) can become on the dashboard: [value, label, type, extra]. */
  function dashChoices(b, port) {
    const flat = [...st.stack, b.id].join("__");
    const out = [];
    if (port == null && CONTROL_WIDGET[b.type]) {
      const range = {};
      for (const k of ["min", "max", "step"]) if (Number.isFinite(Number(b[k])) && b[k] !== undefined && !(k === "step" && !b[k])) range[k] = Number(b[k]);
      const types = b.type === "knob" || b.type === "slider" ? ["knob", "slider", "entry"] : [CONTROL_WIDGET[b.type]];
      for (const t of types) out.push([`c:${t}`, `${DB().TYPES[t].label} that sets it`, t, { block: flat, label: b.id, ...range }]);
    }
    if (port == null && (b.type === "scope" || b.type === "xy_scope")) out.push(["scope", "Scope with its live plot", "scope", { scope: flat }]);
    const n = nOutputs(b);
    if (n > 0) {
      const k = port || 1;
      const signal = `${flat}${n > 1 ? `:${k}` : ""}`;
      const name = n > 1 ? `${b.id}:${k}` : b.id;
      for (const t of ["dial", "number", "bar", "led"]) out.push([`s:${t}`, `${DB().TYPES[t].label} showing ${port || n === 1 ? "its output" : "output 1"}`, t, { signal, label: name }]);
    }
    if (port == null && !CONTROL_WIDGET[b.type]) {
      const ps = numberParams(b);
      if (ps.length) for (const t of ["knob", "slider", "entry"]) out.push([`p:${t}`, `${DB().TYPES[t].label} setting ${ps[0]}`, t, { block: flat, param: ps[0], label: `${b.id}.${ps[0]}` }]);
    }
    return out;
  }
  function toDashboard(box, b, port) {
    if (!DB() || !dash) return;
    const choices = dashChoices(b, port);
    if (!choices.length) return;
    field(box, "Show on dashboard", "", (v) => {
      const c = choices.find((x) => x[0] === v);
      if (!c) return;
      const made = dash.addWidget(c[2], c[3]);
      const pages = DB().pagesOf(st.model.dashboard);
      toast(`Added a ${DB().TYPES[c[2]].label.toLowerCase()} for ${c[3].label} to the dashboard${pages.length > 1 ? ` (${DB().pageName(st.model.dashboard, dashApi.page())})` : ""}.`);
      return made;
    }, { options: [["", "add a widget…"], ...choices.map((c) => [c[0], c[1]])], hint: "Adds a widget for this " + (port == null ? "block" : "signal") + " to the dashboard; switch to Dashboard to place it." });
  }
  function widgetButtons(box, w) {
    const row = el("div", { class: "row" }, box);
    el("button", { onclick: () => dash?.duplicate(w.id), title: "Ctrl/⌘ D" }, row, "Duplicate");
    el("button", { onclick: () => { const c = dash?.copySel(); if (c) { toClipboard(c); toast("Copied: paste it on any page or another dashboard with Ctrl/⌘ V."); } }, title: "Ctrl/⌘ C" }, row, "Copy");
    const pages = DB().pagesOf(st.model.dashboard);
    if (pages.length > 1) {
      const here = DB().pageOf(st.model.dashboard, w.id);
      field(box, "Page", String(here), (v) => {
        const to = Number(v);
        if (to === here) return;
        dashApi.edit((d) => {
          const from = DB().pageWidgets(d, here), k = from.findIndex((o) => o.id === w.id);
          if (k < 0) return;
          const [x] = from.splice(k, 1);
          const dest = DB().pageWidgets(d, to);
          Object.assign(x, DB().freeSpot(dest, x.w, x.h));
          dest.push(x);
        });
        dashApi.setPage(to);
        dash?.render();
      }, { options: pages.map((p, i) => [String(i), DB().pageName(st.model.dashboard, i)]), hint: "Move the widget to another page." });
    }
    el("button", { onclick: () => dash?.removeSel(), title: "Delete" }, el("div", { class: "row" }, box), "Remove");
  }
  /** The page shown, in edit mode with no widget selected: its name, place, removal; paste. */
  function pageProps(box) {
    const d = st.model.dashboard;
    const pages = DB().pagesOf(d), i = DB().pageIndex(d, st.dashPage || 0);
    if (pages.length > 1) {
      field(box, "Page name", DB().pageName(d, i), (v) => {
        if (!v.trim()) throw new Error("a name for the tab");
        dashApi.edit((x) => { x.pages[i].name = v.trim(); });
        dash?.render();
      });
      const row = el("div", { class: "row" }, box);
      const move = (by) => { let j = i; dashApi.edit((x) => { j = DB().movePage(x, i, by); }); dashApi.setPage(j); dash?.render(); };
      if (i > 0) el("button", { onclick: () => move(-1) }, row, "← Move");
      if (i < pages.length - 1) el("button", { onclick: () => move(1) }, row, "Move →");
      el("button", { onclick: () => {
        const n = (pages[i].widgets || []).length;
        dashApi.edit((x) => DB().removePage(x, i));
        dashApi.setPage(Math.max(0, i - 1));
        dash?.render();
        toast(`Removed the page${n ? ` and its ${n} widget${n === 1 ? "" : "s"}` : ""}. Undo brings it back.`);
      } }, row, "Remove page");
    } else el("div", { class: "hint" }, box, "+ Page above adds another page; the dashboard then shows tabs.");
    const c = keptClip();
    if (c?.[DB().CLIP_MARK]) el("button", { onclick: () => dash?.paste(c), title: "Ctrl/⌘ V" }, el("div", { class: "row" }, box), `Paste ${c.widgets.length === 1 ? "widget" : `${c.widgets.length} widgets`}`);
  }

  // ------------------------------------------------------------ linearization points
  // Kept in the model as `linearization: [{ signal, type }]`, the signal being a block
  // output as the simulator flattens it (`sub__block:2`); drawn as a badge on the wires.
  const LIN_TYPES = [["", "none"], ["input", "input (added to the signal)"], ["output", "output (measured)"], ["loop", "loop transfer (opened here)"],
    ["open_input", "input, loop opened"], ["open_output", "output, loop opened"]];
  const LIN_BADGE = { input: "in", output: "out", loop: "loop", open_input: "×in", open_output: "out×" };
  const linPrefix = () => (st.stack.length ? st.stack.join("__") + "__" : "");
  const normSig = (sig) => sig.replace(/:1$/, "");
  function linSignal(src) {
    const e = parseEnd(src);
    return linPrefix() + e.id + (e.port > 1 ? `:${e.port}` : "");
  }
  const linPoint = (sig) => (st.model.linearization || []).find((p) => normSig(p.signal) === normSig(sig));
  function setLinPoint(sig, type) {
    mutate(() => {
      const keep = (st.model.linearization || []).filter((p) => normSig(p.signal) !== normSig(sig));
      if (type) keep.push({ signal: sig, type });
      if (keep.length) st.model.linearization = keep; else delete st.model.linearization;
    });
  }
  /** Drop the points of a deleted block (and of everything inside it). */
  function dropLinPoints(id) {
    const pre = linPrefix() + id;
    const keep = (st.model.linearization || []).filter((p) => !(p.signal.startsWith(pre) && /^(:|__|$)/.test(p.signal.slice(pre.length))));
    if (keep.length) st.model.linearization = keep; else delete st.model.linearization;
  }
  /** The selected blocks: one, or several (Shift or Ctrl/⌘ click, Shift drag, Ctrl/⌘ A). */
  const selIds = () => (st.sel?.kind === "block" ? st.sel.ids || [st.sel.id] : []);
  function selectBlocks(ids) {
    st.sel = ids.length ? { kind: "block", id: ids[ids.length - 1], ...(ids.length > 1 ? { ids } : {}) } : null;
  }
  function uniqueId(d, base) {
    base = base.replace(/[^A-Za-z0-9_]/g, "_");
    let i = 1;
    while (d.blocks.some((b) => b.id === `${base}${i}`)) i++;
    return `${base}${i}`;
  }

  // ------------------------------------------------------------ layout
  const W = 110, MIN_W = 60; // automatic and smallest width
  // blocks with named ports keep the ports below the title line
  // (the control ports of a conditional subsystem are on its top edge: not counted)
  const headerH = (b) => (isComp(b) ? 0 : inLabels(b).length - ctlPorts(b).length + cportsOn(b, "left").length > 1 || outLabels(b).length + cportsOn(b, "right").length > 1 ? 20 : 0);
  // `size: [width, height]` is set by dragging a corner; the ports always fit
  // `rotation` (90, 180, 270) turns the ports a quarter turn at a time, clockwise; names
  // and icons stay upright
  const rotOf = (b) => ((((b.rotation || 0) % 360) + 360) % 360) - ((((b.rotation || 0) % 360) + 360) % 90);
  const vertical = (b) => rotOf(b) % 180 !== 0;
  const isTri = (b) => b.type === "gain" && b.shape === "triangle";
  const DEFAULT_W = { led: 60, library_block: 140, if: 110, bus_selector: 110, pde2d: 140 };
  // Ports sit on the grid (GRID, 10): blocks are placed so that their first port is on a grid
  // point (snapPos), every port of a block is a whole number of grid steps from it, and sizes
  // are whole grid steps; sizes not set by hand are whole steps of 20 so that ports are centred.
  const GRID = PH.GRID;
  const up20 = (v) => Math.ceil(v / 20) * 20, upGrid = (v) => Math.ceil(v / GRID) * GRID;
  const portsLen = (b) => 20 * Math.max(nInputs(b) - ctlPorts(b).length + cportsOn(b, "left").length, nOutputs(b) + cportsOn(b, "right").length) + 14;
  const minH = (b) => up20(Math.max(b.type === "library_block" ? 64 : b.type === "pde2d" ? 100 : ctlPorts(b).length ? 56 : 40, (vertical(b) ? 0 : portsLen(b)) + headerH(b)));
  const minW = (b) => up20(Math.max(MIN_W, vertical(b) ? portsLen(b) : 0));
  /** Where the k-th of n ports goes along an edge of length `len` that starts at `from`: 20 or a
   * multiple of 20 apart, centred, on a whole grid step from the corner. */
  function gridAlong(len, from, k, n) {
    const room = len - from, pitch = 20 * Math.max(1, Math.floor(room / (Math.max(1, n) * 20)));
    return Math.round((from + (room - pitch * (n - 1)) / 2) / GRID) * GRID + pitch * k;
  }
  // Sum, Gain and Product can be drawn round (`shape: "circle"`): a round block takes its
  // second and third inputs on its bottom and top (`second_in: "top"` swaps them)
  const ROUNDABLE = new Set(["sum", "gain", "product"]);
  const isRound = (b) => ROUNDABLE.has(b.type) && b.shape === "circle" && nInputs(b) <= 3;
  // (round blocks and triangles: whole steps of 20, so that their middle is on the grid)
  const roundD = (b) => Math.max(40, Math.round(Math.min(b.size?.[0] ?? 40, b.size?.[1] ?? 40) / 20) * 20);
  // the edge the ports are spread along is whole steps of 20 also when sized by hand, so that
  // they are centred; the other way whole grid steps
  const alongW = (b) => vertical(b) || ctlPorts(b).length > 0;
  const blockW = (b) => (isComp(b) ? PH.turnedSize(symOf(b), PH.rotOf(b))[0] : isRound(b) ? roundD(b) : isTri(b) ? Math.max(40, up20(b.size?.[0] ?? 60)) : Math.max(minW(b), b.size?.[0] ? (alongW(b) ? up20 : upGrid)(b.size[0]) : up20(DEFAULT_W[b.type] ?? W)));
  const blockH = (b) => (isComp(b) ? PH.turnedSize(symOf(b), PH.rotOf(b))[1] : isRound(b) ? roundD(b) : isTri(b) ? Math.max(40, up20(b.size?.[1] ?? 40)) : Math.max(minH(b), b.size?.[1] ? (vertical(b) ? upGrid : up20)(b.size[1]) : 0));
  const roundSide = (b, k) => (k === 0 ? "left" : (k === 1) === (b.second_in !== "top") ? "bottom" : "top");
  // a quarter turn clockwise: left → top → right → bottom → left
  const ROT_SIDE = { left: ["left", "top", "right", "bottom"], top: ["top", "right", "bottom", "left"], right: ["right", "bottom", "left", "top"], bottom: ["bottom", "left", "top", "right"] };
  /** Where port k (`dir` "in" or "out") sits on the block: [x, y, side], the side the wire meets.
   * With `phys`, the k-th connection port of a subsystem on that side (after its signals). */
  function portAt(b, dir, k, phys = false) {
    if (isComp(b)) {
      const s = symOf(b), p = (dir === "in" ? s.ins : s.outs)?.[k];
      return p ? PH.turnPort(s, PH.rotOf(b), p) : [0, 0, "left"];
    }
    const w = blockW(b), h = blockH(b), nc = dir === "in" ? ctlPorts(b).length : 0, nd = (dir === "in" ? nInputs(b) : nOutputs(b)) - nc;
    // a subsystem's connection ports follow its signal ports on the same side
    const n = nd + cportsOn(b, dir === "in" ? "left" : "right").length, slot = phys ? nd + k : k;
    // the side before turning, and the place along it (0 … 1: top to bottom, left to right)
    let side = dir === "in" ? "left" : "right";
    let f = vertical(b) ? gridAlong(w, 0, slot, n) / w : gridAlong(h, headerH(b), slot, n) / h;
    // the control ports of a conditional subsystem sit on its top edge
    if (!phys && k >= nd) { side = "top"; f = gridAlong(w, 0, k - nd, nc) / w; }
    if (isRound(b) || isTri(b)) f = 0.5;
    if (dir === "in" && isRound(b)) side = roundSide(b, k);
    side = ROT_SIDE[side][rotOf(b) / 90];
    return [side === "left" ? 0 : side === "right" ? w : f * w, side === "top" ? 0 : side === "bottom" ? h : f * h, side];
  }
  const inXY = (b, k) => portAt(b, "in", k);
  /** A block's first port in its own frame (signal or physical), or null. */
  function firstPort(b) {
    if (isComp(b)) {
      if (!comp(b)) return null;
      const s = symOf(b), p = PH.symbolPorts(s)[0];
      return p ? PH.turnPort(s, PH.rotOf(b), p) : null;
    }
    if (nInputs(b)) return portAt(b, "in", 0);
    if (nOutputs(b)) return portAt(b, "out", 0);
    const pp = pportsOf(b, diagram())[0];
    return pp ? pportAt(b, pp.name) : null;
  }
  /** The place nearest (x, y) for block b where its ports are on grid points. */
  function snapPos(b, x, y) {
    const p = firstPort(b), m = (v) => ((v % GRID) + GRID) % GRID;
    const [ox, oy] = p ? [m(p[0]), m(p[1])] : [0, 0];
    return [Math.round((x + ox) / GRID) * GRID - ox, Math.round((y + oy) / GRID) * GRID - oy];
  }
  /** Put blocks (all of `d`, or those `only` picks) with their ports on the grid. */
  function snapBlocks(d, only = () => true) {
    for (const b of d.blocks) {
      if (!Array.isArray(b.pos) || (isComp(b) && !comp(b)) || !only(b)) continue;
      const p = snapPos(b, b.pos[0], b.pos[1]);
      if (p[0] !== b.pos[0] || p[1] !== b.pos[1]) b.pos = p;
    }
  }
  /**
   * Grid snapping (a preference; the Grid button): blocks move and land with their ports on
   * grid points, unless Alt is held while dragging. A model laid out before that (0.6 or older)
   * has its blocks moved by a few units once, when it is shown, and then carries
   * `"grid": "ports"`, so that blocks placed freely afterwards stay where they are.
   */
  let snapOn = true;
  try { snapOn = localStorage.getItem("numera.snapToGrid") !== "0"; } catch {}
  const blocksIn = (d) => (d.blocks || []).flatMap((b) => [b, ...(b.type === "subsystem" ? blocksIn(b) : [])]);
  function snapModel() {
    const m = st.model;
    if (!snapOn || !m || m.grid === "ports") return;
    if (blocksIn(m).some((b) => isComp(b) && !comp(b))) return; // the catalog is still loading
    const walk = (d) => { snapBlocks(d); for (const b of d.blocks || []) if (b.type === "subsystem") walk(b); };
    walk(m);
    m.grid = "ports";
  }
  const inPort = (b, k) => { const [x, y] = portAt(b, "in", k); return [b.pos[0] + x, b.pos[1] + y]; };
  const outPort = (b, k) => { const [x, y] = portAt(b, "out", k); return [b.pos[0] + x, b.pos[1] + y]; };

  /** Give blocks without a position a layered left-to-right layout. */
  function autoLayout(d) {
    const missing = d.blocks.filter((b) => !Array.isArray(b.pos));
    if (!missing.length) return;
    // breadth-first from the sources: feedback edges point back and are ignored
    const edges = d.connections.map(([s, t]) => [parseEnd(s).id, parseEnd(t).id]);
    const layer = new Map();
    const queue = d.blocks.filter((b) => nInputs(b) === 0).map((b) => b.id);
    queue.forEach((id) => layer.set(id, 0));
    while (queue.length) {
      const id = queue.shift();
      for (const [s, t] of edges) {
        if (s === id && !layer.has(t)) { layer.set(t, layer.get(id) + 1); queue.push(t); }
      }
    }
    for (const b of d.blocks) if (!layer.has(b.id)) layer.set(b.id, 0);
    const rows = new Map();
    for (const b of d.blocks) {
      if (Array.isArray(b.pos)) continue;
      const l = layer.get(b.id);
      const r = rows.get(l) || 0;
      rows.set(l, r + 1);
      b.pos = [40 + 180 * l, 40 + 110 * r];
    }
  }

  // ------------------------------------------------------------ DOM helpers
  const NS = "http://www.w3.org/2000/svg";
  function svgEl(tag, attrs = {}, parent) {
    const e = document.createElementNS(NS, tag);
    for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, v);
    if (parent) parent.appendChild(e);
    return e;
  }
  function el(tag, attrs = {}, parent, text) {
    const e = document.createElement(tag);
    for (const [k, v] of Object.entries(attrs)) {
      if (k === "class") e.className = v;
      else if (k.startsWith("on")) e.addEventListener(k.slice(2), v);
      else e.setAttribute(k, v);
    }
    if (text !== undefined) e.textContent = text;
    if (parent) parent.appendChild(e);
    return e;
  }

  // ------------------------------------------------------------ build UI
  const inOwnWindow = document.body.classList.contains("model-window");
  // The bar's buttons: a line icon with its name underneath, like the main toolbar.
  const BAR_ICONS = {
    undo: '<path d="M9 14 4 9l5-5"/><path d="M4 9h10.5a5.5 5.5 0 0 1 0 11H11"/>',
    redo: '<path d="m15 14 5-5-5-5"/><path d="M20 9H9.5a5.5 5.5 0 0 0 0 11H13"/>',
    save: '<path d="M19 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h11l5 5v11a2 2 0 0 1-2 2z"/><path d="M17 21v-7H7v7M7 3v4h8"/>',
    saveas: '<path d="M12 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h11l5 5v3"/><path d="M7 3v4h8M7 21v-7h5"/><path d="M14.5 21v-2.5l5-5 2.5 2.5-5 5z"/>',
    simulate: '<path d="M7 4.8v14.4a.8.8 0 0 0 1.2.7l11.2-7.2a.8.8 0 0 0 0-1.4L8.2 4.1A.8.8 0 0 0 7 4.8z" fill="currentColor" stroke="none"/>',
    stop: '<rect x="6" y="6" width="12" height="12" rx="1.5" fill="currentColor" stroke="none"/>',
    realtime: '<circle cx="12" cy="13.5" r="7.5"/><path d="M12 9.5v4l2.6 2.2M9.5 3h5M12 3v3"/>',
    codegen: '<rect x="6" y="6" width="12" height="12" rx="2"/><path d="M9 3v3M15 3v3M9 18v3M15 18v3M3 9h3M3 15h3M18 9h3M18 15h3"/><path d="M13.5 10.2a2.4 2.4 0 1 0 0 3.6"/>',
    fit: '<path d="M3 19c4-2 6-9 9-11s6-3 9-4"/><circle cx="5" cy="15" r="1.3" fill="currentColor" stroke="none"/><circle cx="9" cy="13" r="1.3" fill="currentColor" stroke="none"/><circle cx="13" cy="7" r="1.3" fill="currentColor" stroke="none"/><circle cx="18" cy="6.5" r="1.3" fill="currentColor" stroke="none"/>',
    linearize: '<path d="M3 19c3-1 5-4 7-8s4-6 7-7"/><path d="M4 17 20 6" stroke-dasharray="2 2.5"/><circle cx="12" cy="11.5" r="1.8" fill="currentColor" stroke="none"/>',
    tune: '<path d="M4 6h10M18 6h2M4 12h4M12 12h8M4 18h12"/><circle cx="16" cy="6" r="2"/><circle cx="10" cy="12" r="2"/><circle cx="18" cy="18" r="2"/>',
    popout: '<path d="M14 4h6v6M20 4l-8 8"/><path d="M18 14v4a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h4"/>',
    dock: '<path d="M10 20H4v-6M4 20l8-8"/><path d="M6 10V6a2 2 0 0 1 2-2h10a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2h-4"/>',
    close: '<path d="M6 6l12 12M18 6 6 18"/>',
    diagram: '<rect x="2.5" y="4" width="7" height="6" rx="1.2"/><rect x="14.5" y="14" width="7" height="6" rx="1.2"/><path d="M9.5 7h4a2 2 0 0 1 2 2v5"/>',
    plus: '<path d="M12 5v14M5 12h14"/>',
    props: '<path d="M4 6h10M18 6h2M4 12h4M12 12h8M4 18h12M20 18h0"/><circle cx="16" cy="6" r="2"/><circle cx="10" cy="12" r="2"/><circle cx="18" cy="18" r="2"/>',
  };
  const barIcon = (name) => `<svg class="icon" viewBox="0 0 24 24" aria-hidden="true">${BAR_ICONS[name]}</svg>`;
  const barButton = (act, label, title, cls = "") =>
    `<button data-act="${act}" class="tool-btn ${cls}" title="${title}" aria-label="${title}">${barIcon(act)}<span class="lbl">${label}</span></button>`;
  // In the main window the diagram's buttons go into the window's one toolbar, in a group of
  // their own that shows while a diagram is in view (style.css); the editor keeps only the
  // subsystem path and the file name. Its own window keeps the whole bar.
  let barEl = null; // where the buttons are: the toolbar's group or the editor's bar
  function placeBar(root) {
    const group = inOwnWindow ? null : document.getElementById("modelActions");
    const bar = root.querySelector(".me-bar");
    if (!group) return (barEl = bar);
    const grow = bar.querySelector(".grow");
    while (grow.nextSibling) group.appendChild(grow.nextSibling);
    grow.remove();
    bar.classList.add("crumbs-only");
    // the toolbar's Save saves the side in use, so the diagram's own Save button goes
    group.querySelector('[data-act="save"]').remove();
    group.addEventListener("click", (e) => {
      const b = e.target.closest("[data-act]");
      if (b) action(b.dataset.act);
    });
    barEl = group;
  }
  function build() {
    const root = el("section", { class: "me hidden", "aria-label": "Block diagram editor" }, document.body);
    root.innerHTML = `
      <header class="me-bar">
        <nav class="me-crumbs" aria-label="Subsystem path"></nav>
        <span class="me-file"></span>
        <span class="me-mode" role="group" aria-label="View">
          <button type="button" data-mode="diagram" aria-pressed="true" title="The block diagram">Diagram</button>
          <button type="button" data-mode="dash" aria-pressed="false" title="The dashboard: dials, knobs and more for a running simulation">Dashboard</button>
        </span>
        <span class="grow"></span>
        ${barButton("undo", "Undo", "Undo (Ctrl/⌘ Z)")}
        ${barButton("redo", "Redo", "Redo (Ctrl/⌘ Shift Z)")}
        <span class="sep"></span>
        ${barButton("save", "Save", "Save model (Ctrl/⌘ S)")}
        ${barButton("saveas", "Save as", "Save model as…")}
        <span class="sep"></span>
        ${barButton("simulate", "Simulate", "Simulate and plot the scopes and outports", "primary")}
        ${barButton("realtime", "Real time", "Real time: run paced to the clock, with live scopes, and take parameter changes while running")}
        <span class="me-rt hidden" title="Real-time runs">
          <select class="me-rt-speed" aria-label="Speed of real-time runs">${[0.1, 0.25, 0.5, 1, 2, 5, 10].map((v) => `<option value="${v}">×${v}</option>`).join("")}</select>
          <select class="me-rt-end" aria-label="End of real-time runs"><option value="t_end">to t_end</option><option value="stop">until Stop</option></select>
          <select class="me-rt-bus hidden" data-bus="can" aria-label="CAN connection of real-time runs" title="The CAN bus (or UDP) the CAN blocks use in a real-time run"></select>
          <select class="me-rt-bus hidden" data-bus="serial" aria-label="Serial connection of real-time runs" title="The serial port (or UDP) the serial blocks use in a real-time run"></select>
          <button type="button" class="me-rt-rec" data-act="record" aria-pressed="false" title="Record what the next real-time run reads from its controls and live inputs to a file (.nrec), to replay it later">● Record</button>
          <button type="button" class="me-rt-replay" data-act="replay" title="Replay a recording (.nrec) of a real-time run of this model, as fast as possible, with no connections">Replay…</button>
        </span>
        ${barButton("codegen", "Generate C", "Generate C code, or the whole program for the model's board")}
        ${barButton("linearize", "Linearize", "The linear model between the linearization points marked on wires (select a wire to mark one)")}
        ${barButton("fit", "Fit data", "Fit parameters of the model to measured data")}
        ${barButton("tune", "Live tuning", "Change parameters and watch signals while the program runs on the board", "hidden")}
        <span class="sep"></span>
        ${inOwnWindow
          ? barButton("dock", "Main window", "Move the diagram back into the main window")
          : `${barButton("popout", "Window", "Move the diagram to a window of its own")}
        ${barButton("close", "Close", "Close this diagram")}`}
      </header>
      <div class="me-tabs" role="tablist" aria-label="Open block diagrams"></div>
      <div class="me-body">
        <aside class="me-palette" aria-label="Block palette"></aside>
        <div class="me-canvas-wrap">
          <svg class="me-canvas" tabindex="0" aria-label="Diagram canvas">
            <defs>
              <pattern id="meGrid" width="20" height="20" patternUnits="userSpaceOnUse"><circle class="me-grid-dot" cx="1" cy="1" r="1"></circle></pattern>
              <marker id="meArrow" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto-start-reverse"><path class="me-arrow" d="M0,0 L10,5 L0,10 z"></path></marker>
              <marker id="meArrowBus" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="3.2" markerHeight="3.2" orient="auto-start-reverse"><path class="me-arrow" d="M0,0 L10,5 L0,10 z"></path></marker>
            </defs>
            <g class="me-view"><rect class="me-bg" x="-50000" y="-50000" width="100000" height="100000" fill="url(#meGrid)"></rect><g class="me-wires"></g><g class="me-blocks"></g><g class="me-temp"></g></g>
          </svg>
          <div class="me-empty-hint hidden">Drag blocks here from the palette</div>
          <div class="me-anim hidden" title="The active states during the last simulation">
            <button data-act="animplay" title="Play the run (again: pause)">▶</button>
            <input type="range" min="0" step="any" aria-label="Time">
            <span class="t"></span>
          </div>
          <div class="me-zoom">
            <button data-act="zoomout" title="Zoom out">−</button>
            <button data-act="snap" class="wide snap" title="Snap blocks so that their ports sit on the grid (hold Alt while dragging to place one freely)" aria-pressed="${snapOn}">Grid</button>
            <button data-act="fit" class="wide" title="Fit the diagram in view">Fit</button>
            <button data-act="zoomin" title="Zoom in">+</button>
          </div>
        </div>
        <div class="me-dash db hidden" aria-label="Dashboard"></div>
        <aside class="me-side">
          <button type="button" class="me-props-bar" data-act="props" title="Hide the properties" aria-label="Hide the properties" aria-expanded="true">${barIcon("props")}<span>Properties</span></button>
          <div class="me-props" aria-label="Properties"></div>
        </aside>
      </div>
      <section class="me-results hidden" aria-label="Results">
        <div class="me-results-head">
          <button class="tab" data-tab="plots">Plots</button>
          <button class="tab" data-tab="code">C code</button>
          <button class="tab" data-tab="linear">Linear</button>
          <button class="tab" data-tab="live">Live</button>
          <span class="meta"></span>
          <span class="grow" style="flex:1"></span>
          <button class="link" data-act="hideresults" title="Hide results">✕</button>
        </div>
        <div class="me-results-body"></div>
      </section>`;
    st.root = root;
    placeBar(root);
    for (const b of root.querySelectorAll(".me-mode [data-mode]")) b.addEventListener("click", () => setMode(b.dataset.mode));
    dash = window.NumeraDashboard?.create(root.querySelector(".me-dash"), dashApi);

    // palette: blocks, or the chart tools while a chart is open
    try { if (localStorage.getItem("numera.propsCollapsed") === "1") setPropsCollapsed(true, root); } catch {}
    const palRoot = root.querySelector(".me-palette");
    const cpal = el("div", { class: "pal-chart" }, palRoot);
    el("h4", {}, cpal, "Chart");
    const addS = el("button", { class: "item", title: "Add a state (or drag it onto the canvas)", draggable: "true" }, cpal);
    addS.innerHTML = `${iconSvg("state")}<span>State</span>`;
    addS.addEventListener("dragstart", (e) => { e.dataTransfer.setData("application/x-numera-block", "@state"); e.dataTransfer.effectAllowed = "copy"; });
    addS.addEventListener("click", () => {
      const r = svg().getBoundingClientRect();
      const [x, y] = toDiagram(r.left + r.width / 2, r.top + r.height / 2);
      addState(x - SW / 2, y - SH / 2);
    });
    for (const [kind, label, title, add] of [
      ["@junction", "Junction", "Add a junction: a point where transitions branch (or a step of a graphical function)", (x, y) => addJunction(x, y)],
      ["@function", "Function", "Add a graphical function: a flow of junctions that actions and guards call by name", (x, y) => addFunction(x - FW / 2, y - FH / 2)],
    ]) {
      const b = el("button", { class: "item", title: `${title} (or drag it onto the canvas)`, draggable: "true", "data-chart-tool": kind }, cpal);
      b.innerHTML = `${iconSvg(kind === "@junction" ? "junction" : "gfunction")}<span>${label}</span>`;
      b.addEventListener("dragstart", (e) => { e.dataTransfer.setData("application/x-numera-block", kind); e.dataTransfer.effectAllowed = "copy"; });
      b.addEventListener("click", () => {
        const r = svg().getBoundingClientRect();
        const [x, y] = toDiagram(r.left + r.width / 2, r.top + r.height / 2);
        add(x, y);
      });
    }
    el("div", { class: "hint" }, cpal, "Drag a state's dot onto another state to connect them.");
    const pal = el("div", { class: "pal-blocks" }, palRoot);
    const find = el("input", { class: "find", type: "search", placeholder: "Find a block", "aria-label": "Find a block", spellcheck: "false", autocomplete: "off" }, pal);
    // groups fold; the folded ones are remembered
    let folded = [];
    try { folded = JSON.parse(localStorage.getItem("numera.paletteFolded") || "[]"); } catch {}
    const groups = (st.palGroups = []);
    st.palFolded = folded;
    for (const [group, types] of CATALOG) {
      const box = el("details", {}, pal);
      box.open = !folded.includes(group);
      const head = el("summary", {}, box, group);
      head.addEventListener("click", () => setTimeout(() => {
        if (find.value.trim()) return; // a search opens groups by itself
        try { localStorage.setItem("numera.paletteFolded", JSON.stringify(groups.filter((g) => !g.box.open).map((g) => g.group))); } catch {}
      }));
      const items = [];
      groups.push({ group, box, items });
      for (const type of Object.keys(types)) {
        const b = el("button", { class: "item", draggable: "true", title: `${LABEL[type]}: ${ABOUT[type]}\nDrag it onto the canvas, or click to add it` }, box);
        b.innerHTML = `${iconSvg(type)}<span>${LABEL[type]}</span>`;
        items.push({ b, text: `${LABEL[type]} ${type} ${ABOUT[type]} ${group}`.toLowerCase() });
        b.addEventListener("dragstart", (e) => { e.dataTransfer.setData("application/x-numera-block", type); e.dataTransfer.effectAllowed = "copy"; });
        b.addEventListener("click", () => {
          const r = svg().getBoundingClientRect();
          const [x, y] = toDiagram(r.left + r.width / 2, r.top + r.height / 2);
          addBlock(type, x - W / 2, y - 23);
        });
      }
    }
    el("div", { class: "pal-phys" }, pal);
    {
      const box = el("details", {}, pal);
      box.open = !folded.includes("Annotation");
      el("summary", {}, box, "Annotation");
      const b = el("button", { class: "item", draggable: "true", title: "Text label: a title or a note anywhere in the diagram\nDrag it onto the canvas, click to add it, or double-click the background" }, box);
      b.innerHTML = `<svg class="me-icon" viewBox="0 0 24 24" aria-hidden="true"><path d="M5 6V4.5h14V6M12 4.5v15M9 19.5h6"/></svg><span>Text label</span>`;
      b.addEventListener("dragstart", (e) => { e.dataTransfer.setData("application/x-numera-block", "@note"); e.dataTransfer.effectAllowed = "copy"; });
      b.addEventListener("click", () => {
        if (st.chart) return;
        const r = svg().getBoundingClientRect();
        const [x, y] = toDiagram(r.left + r.width / 2, r.top + r.height / 2);
        addNote(x - 20, y - 10);
      });
      groups.push({ group: "Annotation", box, items: [{ b, text: "text label note annotation title comment" }] });
    }
    el("div", { class: "pal-libs" }, pal);
    const none = el("div", { class: "hint hidden" }, pal, "No block matches.");
    const filter = () => {
      const words = find.value.toLowerCase().split(/\s+/).filter(Boolean);
      let any = false;
      for (const g of groups) {
        let shown = false;
        for (const { b, text } of g.items) {
          const hit = words.every((w) => text.includes(w));
          b.classList.toggle("hidden", !hit);
          shown = shown || hit;
        }
        if (words.length) {
          if (g.before === undefined) g.before = g.box.open;
          g.box.open = true;
        } else if (g.before !== undefined) {
          g.box.open = g.before;
          g.before = undefined;
        }
        g.box.classList.toggle("hidden", !shown);
        any = any || shown;
      }
      none.classList.toggle("hidden", any);
    };
    st.palFilter = filter;
    find.addEventListener("input", filter);
    find.addEventListener("keydown", (e) => {
      if (e.key === "Enter" && find.value.trim()) pal.querySelector(".item:not(.hidden)")?.click();
      else if (e.key === "Escape") { find.value = ""; filter(); }
      else return;
      e.preventDefault();
    });

    root.querySelector(".me-anim input").addEventListener("input", (e) => {
      if (st.animTimer) { cancelAnimationFrame(st.animTimer); st.animTimer = null; }
      const v = Number(e.target.value);
      st.animT = v >= animEnd() ? null : v;
      renderDiagram();
    });
    root.addEventListener("click", (e) => {
      const b = e.target.closest("[data-act]");
      if (b) action(b.dataset.act);
      const t = e.target.closest(".me-results-head .tab");
      if (t) { st.resultTab = t.dataset.tab; renderResults(); }
    });
    barEl.querySelector(".me-rt").addEventListener("change", async (e) => {
      const bus = e.target.closest?.(".me-rt-bus");
      if (bus) {
        // the CAN or serial connection of real-time runs: on this computer, never in the model
        let v = bus.value;
        if (v === "@manage") v = (await window.NumeraConnections?.open({ pick: true })) || realtime[bus.dataset.bus] || "";
        realtime[bus.dataset.bus] = v || undefined;
        saveRealtime();
        return busPickers();
      }
      realtime.speed = Number(barEl.querySelector(".me-rt-speed").value) || 1;
      realtime.forever = barEl.querySelector(".me-rt-end").value === "stop";
      saveRealtime();
    });
    realtimeButton();

    const canvas = svg();
    canvas.addEventListener("dragover", (e) => { if (e.dataTransfer.types.includes("application/x-numera-block")) { e.preventDefault(); e.dataTransfer.dropEffect = "copy"; } });
    canvas.addEventListener("drop", (e) => {
      const type = e.dataTransfer.getData("application/x-numera-block");
      if (!type) return;
      e.preventDefault();
      const [x, y] = toDiagram(e.clientX, e.clientY);
      if (type === "@state") { if (st.chart) addState(x - SW / 2, y - SH / 2); return; }
      if (type === "@junction") { if (st.chart) addJunction(x, y); return; }
      if (type === "@function") { if (st.chart) addFunction(x - FW / 2, y - FH / 2); return; }
      if (st.chart) return;
      if (type === "@note") return addNote(x, y);
      addBlock(type, x - W / 2, y - 23);
    });
    canvas.addEventListener("pointerdown", onPointerDown);
    canvas.addEventListener("wheel", onWheel, { passive: false });
    window.addEventListener("pointermove", onPointerMove);
    window.addEventListener("pointerup", onPointerUp);
    window.addEventListener("keydown", onKey, true);
    document.addEventListener("copy", (e) => onCopy(e, false));
    document.addEventListener("cut", (e) => onCopy(e, true));
    document.addEventListener("paste", onPaste);
    document.addEventListener("beforecopy", (e) => enableClip(e, true));
    document.addEventListener("beforecut", (e) => enableClip(e, true));
    document.addEventListener("beforepaste", (e) => enableClip(e, false));
    window.addEventListener("resize", () => isOpen() && renderView());
  }

  const svg = () => st.root.querySelector(".me-canvas");
  function toDiagram(cx, cy) {
    const r = svg().getBoundingClientRect();
    return [(cx - r.left - st.view.x) / st.view.s, (cy - r.top - st.view.y) / st.view.s];
  }
  function renderView() {
    st.root.querySelector(".me-view").setAttribute("transform", `translate(${st.view.x} ${st.view.y}) scale(${st.view.s})`);
  }
  function zoomAt(f, cx, cy) {
    const r = svg().getBoundingClientRect();
    const px = cx - r.left, py = cy - r.top;
    const s = Math.min(4, Math.max(0.2, st.view.s * f));
    st.view.x = px - ((px - st.view.x) * s) / st.view.s;
    st.view.y = py - ((py - st.view.y) * s) / st.view.s;
    st.view.s = s;
    renderView();
  }
  function fit() {
    const d = diagram();
    const r = svg().getBoundingClientRect();
    const c = chartView();
    const boxes = c ? [...nodeBoxes(c).values(), ...(c.functions || []).filter((f) => f.pos).map(fnBox)] : [];
    const items = c ? boxes : d.blocks;
    if (!items.length || !r.width) { st.view = { x: 40, y: 30, s: 1 }; renderView(); return; }
    // text labels count too (their size as renderNotes draws them)
    const notes = c ? [] : (d.notes || []).map((n) => {
      const px = NOTE_PX[n.size || ""] ?? 13, lines = String(n.text || "").split("\n");
      return [n.pos[0], n.pos[1], n.pos[0] + 0.58 * px * Math.max(...lines.map((l) => l.length)) + 8, n.pos[1] + lines.length * px * 1.3 + 6];
    });
    const xs = c ? boxes.flatMap((b) => [b.x - 60, b.x + b.w + 40]) : [...d.blocks.flatMap((b) => [b.pos[0] - 20, b.pos[0] + blockW(b) + 20]), ...notes.flatMap((n) => [n[0] - 20, n[2] + 20])];
    const ys = c ? boxes.flatMap((b) => [b.y - 70, b.y + b.h + 40]) : [...d.blocks.flatMap((b) => [b.pos[1] - 20, b.pos[1] + blockH(b) + 34]), ...notes.flatMap((n) => [n[1] - 20, n[3] + 20])];
    const [x0, x1, y0, y1] = [Math.min(...xs), Math.max(...xs), Math.min(...ys), Math.max(...ys)];
    const s = Math.min(1.5, Math.max(0.2, Math.min(r.width / (x1 - x0), r.height / (y1 - y0))));
    st.view = { s, x: (r.width - (x1 - x0) * s) / 2 - x0 * s, y: (r.height - (y1 - y0) * s) / 2 - y0 * s };
    renderView();
  }

  // ------------------------------------------------------------ rendering
  function render() {
    const d = diagram();
    if (st.chart && !chartBlock()) st.chart = null;
    autoLayout(d);
    prune(d);
    st.root.classList.toggle("chart-mode", !!st.chart);
    renderCrumbs();
    renderMode();
    busPickers();
    renderDiagram();
    renderProps();
    renderView();
    setDirty(st.dirty);
    tuningButtons();
    tuneSync();
    rtSync();
    checkBuses();
  }

  // Which wires carry buses (drawn thick), and the units of the signals: asked of the kernel
  // after each change, only when the model has buses or units.
  let busTimer = null;
  function checkBuses() {
    clearTimeout(busTimer);
    const model = st.model;
    busTimer = setTimeout(() => {
      if (st.model !== model) return;
      const text = JSON.stringify({ ...model, dashboard: undefined }); // a widget's unit is the dashboard's own
      const hasUnits = text.includes('"unit"');
      if (!hasUnits && (st.units || st.unitError)) { st.units = null; st.unitError = null; if (st.sel) renderProps(); }
      if (!text.includes('"bus_')) {
        if (st.buses?.size) { st.buses = new Set(); st.busNames = []; renderDiagram(); }
        if (!hasUnits) return;
      }
      call("check_model", { model }).then((r) => {
        if (hasUnits && st.model === model) {
          const units = r.units || null, changed = JSON.stringify(units) !== JSON.stringify(st.units) || st.unitError;
          st.units = units;
          st.unitError = null;
          if (changed) { renderDiagram(); renderProps(); if (st.mode === "dash") dash?.render(); }
        }
        const next = new Set(r.buses || []);
        const same = st.buses && next.size === st.buses.size && [...next].every((x) => st.buses.has(x));
        st.busNames = r.bus_elements || [];
        // the bus type of each bus wire, and whether it is nonvirtual
        const kinds = new Map((r.buses || []).map((s, k) => [s, r.bus_kinds?.[k] || {}]));
        const kindsSame = st.busKinds && JSON.stringify([...kinds]) === JSON.stringify([...st.busKinds]);
        if ((!same || !kindsSame) && st.model === model) { st.buses = next; st.busKinds = kinds; renderDiagram(); }
      }, (e) => {
        // a unit that does not fit is a model error: shown at the unit fields until it is fixed
        if (!hasUnits || st.model !== model) return;
        const msg = String(e?.message || e).replace(/^Error:\s*/, "");
        if (!/unit|do not fit|does not fit|declared/i.test(msg)) return;
        if (msg !== st.unitError) { st.unitError = msg; st.units = null; renderProps(); }
      });
    }, 250);
  }
  /** The units at the outputs of block b of the open diagram, from the last check: [unit|null]. */
  const unitsOf = (b) => st.units?.[[...st.stack, b.id].join("__")] || null;
  /** A unit as written in the model, one or one per output port. */
  const unitText = (u) => (Array.isArray(u) ? u.join(", ") : u || "");
  function parseUnit(text, n) {
    const t = text.trim();
    if (!t) return undefined;
    if (!t.includes(",")) return t;
    const parts = t.split(",").map((x) => x.trim());
    if (parts.length !== n) throw new Error(`one unit per output: ${n}, not ${parts.length} (leave one empty for none)`);
    return parts;
  }
  function unitField(box, b, d, before) {
    const n = nOutputs(b), carried = unitsOf(b);
    const shown = carried && carried.some(Boolean) ? carried.map((u) => u || "–").join(", ") : "";
    field(box, "Unit", unitText(b.unit), (v) => { const u = parseUnit(v, n); mutate(() => { setOrDelete(b, "unit", u); prune(d); }); }, {
      placeholder: shown ? `${shown} (carried from its inputs)` : "none",
      hint: n > 1 ? "The unit of its outputs, such as V or m/s; one per output separated by commas (V, A). Checked when the model runs: units that do not fit are an error." : "The unit of its output, such as V, m/s or °C. Checked when the model runs: units that do not fit are an error, km into m too (put a gain between them).",
    });
    // the block a unit error is about: the first name in backticks (a flattened id)
    const about = st.unitError && (/`([^`]+)`/.exec(st.unitError)?.[1] || "");
    if (about && about === [...st.stack, b.id].join("__")) el("div", { class: "err" }, box, st.unitError);
    box.appendChild(before); // the block's buttons stay last
  }
  /** The flattened name of the signal at output `port` of block `sb` in the open diagram. */
  function wireSig(sb, port) {
    const pre = st.stack.length ? st.stack.join("__") + "__" : "";
    const inner = sb.type === "subsystem" ? sb.blocks.filter((x) => x.type === "outport").map((x) => x.id) : sb.type === "library_block" ? libPorts(sb, "outport") : null;
    if (inner) return inner[port - 1] ? `${pre}${sb.id}__${inner[port - 1]}` : null;
    return pre + sb.id + (nOutputs(sb) > 1 ? `:${port}` : "");
  }

  function renderCrumbs() {
    const nav = st.root.querySelector(".me-crumbs");
    nav.innerHTML = "";
    const names = [st.model.name || "model", ...st.stack, ...(st.chart ? [`${st.chart} (chart)`] : []), ...(st.chart && st.chartFn ? [`${st.chartFn} (function)`] : []), ...(st.chart && st.chartFlow ? [`${st.chartFlow} (flow)`] : [])];
    const chartAt = 1 + st.stack.length;
    names.forEach((n, i) => {
      if (i) el("span", { class: "chev" }, nav, "›");
      const last = i === names.length - 1;
      const up = () => (i === chartAt ? enterFn(null) : (dropEmptyFlow(), st.stack = st.stack.slice(0, i), st.chart = null, st.chartFn = null, st.chartFlow = null, st.sel = null, render(), fit()));
      el("button", { class: last ? "cur" : "", title: last ? "" : "Go up to this level", onclick: () => { if (!last) up(); } }, nav, n);
    });
  }

  function renderDiagram() {
    if (st.chart) return renderChart();
    renderAnim();
    const d = diagram();
    snapModel();
    const gw = st.root.querySelector(".me-wires");
    const gb = st.root.querySelector(".me-blocks");
    gw.innerHTML = "";
    gb.innerHTML = "";
    st.root.querySelector(".me-empty-hint").classList.toggle("hidden", d.blocks.length > 0);
    const by = new Map(d.blocks.map((b) => [b.id, b]));
    const usedIn = new Set(), usedOut = new Set();
    const badges = new Map();
    st.wirePts = [];
    const labels = [];
    // fixed-point formats, once per signal
    const fx = fixedHere(), fxShown = new Set();
    const fxName = (b, port) => {
      if (b.type !== "subsystem") return b.id;
      const outs = (b.blocks || []).filter((x) => x.type === "outport");
      return outs[port - 1] ? `${b.id}/${outs[port - 1].id}` : null;
    };
    d.connections.forEach((c, i) => {
      const [s, t] = c;
      const a = parseEnd(s), b = parseEnd(t);
      const sb = by.get(a.id), tb = by.get(b.id);
      if (!sb || !tb) return;
      usedOut.add(`${a.id}:${a.port}`);
      usedIn.add(`${b.id}:${b.port}`);
      const meta = wireData(c);
      let p;
      if (meta?.points?.length) {
        p = rounded(routedPts(sb, a.port - 1, tb, b.port - 1, meta.points));
      } else {
        const obs = d.blocks.filter((x) => x !== sb && x !== tb).map(blockRect);
        p = wireBetween(sb, a.port - 1, tb, b.port - 1, obs, [blockRect(sb), blockRect(tb)]);
      }
      st.wirePts[i] = lastRoute;
      const sel = st.sel && st.sel.kind === "wire" && st.sel.index === i;
      const bus = st.buses?.has(wireSig(sb, a.port));
      const kind = bus ? st.busKinds?.get(wireSig(sb, a.port)) : null;
      const wire = svgEl("path", { d: p, class: "me-wire" + (sel ? " selected" : "") + (bus ? " bus" : "") + (kind?.nonvirtual ? " nv" : ""), "marker-end": bus ? "url(#meArrowBus)" : "url(#meArrow)" }, gw);
      if (kind?.type) svgEl("title", {}, wire).textContent = `bus of type ${kind.type}${kind.nonvirtual ? " (nonvirtual)" : ""}`;
      svgEl("path", { d: p, class: "me-wire-hit", "data-wire": i }, gw);
      const fxKey = fx && fxName(sb, a.port);
      const q = fxKey && !fxShown.has(fxKey) ? fx.get(fxKey) : null;
      if (q) fxShown.add(fxKey);
      if (meta?.label || q) labels.push({ i, text: [meta?.label, q].filter(Boolean).join("\n"), at: labelAt(lastRoute), sel, fixed: !!q });
      const lp = linPoint(linSignal(s));
      if (lp && !badges.has(normSig(s))) badges.set(normSig(s), { at: outPort(sb, a.port - 1), lp, i });
    });
    // wire labels: at the middle of the wire's longest segment, on a background so they read
    for (const { i, text, at, sel, fixed } of labels) {
      const g = svgEl("g", { class: "me-wlabel" + (sel ? " selected" : "") + (fixed ? " fx" : ""), "data-wire": i }, gw);
      const lines = String(text).split("\n");
      const w = 8 + 6.4 * Math.max(...lines.map((l) => l.length)), h = 4 + 13 * lines.length;
      // below a horizontal segment (linearization badges sit above the wire), right of a vertical one
      const x = at.horiz ? at.x - w / 2 : at.x + 6, y = at.horiz ? at.y + 4 : at.y - h / 2;
      svgEl("rect", { x, y, width: w, height: h, rx: 3 }, g);
      lines.forEach((l, k) => { svgEl("text", { x: x + w / 2, y: y + 13 + 13 * k, "text-anchor": "middle" }, g).textContent = l; });
    }
    renderNotes(d, gb);
    const linked = renderLinks(d, gw, by);
    for (const { at, lp, i } of badges.values()) {
      const label = LIN_BADGE[lp.type] || lp.type;
      const bw = 8 + 6.2 * label.length;
      const g = svgEl("g", { class: `me-linpt ${lp.type}`, "data-wire": i, transform: `translate(${at[0] + 10} ${at[1] - 19})` }, gw);
      svgEl("title", {}, g).textContent = `Linearization point: ${LIN_TYPES.find((t) => t[0] === lp.type)?.[1] || lp.type} — ${lp.signal}`;
      svgEl("rect", { width: bw, height: 14, rx: 7 }, g);
      const tx = svgEl("text", { x: bw / 2, y: 10.5, "text-anchor": "middle" }, g);
      tx.textContent = label;
    }
    for (const b of d.blocks) {
      const h = blockH(b), w = blockW(b);
      const sel = selIds().includes(b.id);
      if (isComp(b)) { drawComponent(gb, b, sel, usedIn, usedOut, linked); continue; }
      const g = svgEl("g", { class: `me-block ${b.type}${sel ? " selected" : ""}`, "data-block": b.id, transform: `translate(${b.pos[0]} ${b.pos[1]})` }, gb);
      const title = svgEl("title", {}, g);
      title.textContent = b.type === "library_block" ? libTooltip(b) : `${b.id} (${LABEL[b.type] || b.type})${b.type === "subsystem" || b.type === "chart" ? " — double-click to open" : ""}`;
      const round = isRound(b), tri = isTri(b);
      if (tri) {
        // the triangle points to the output, as the block is turned
        const r = rotOf(b);
        const pts = r === 0 ? [[0, 0], [w, h / 2], [0, h]] : r === 90 ? [[0, 0], [w, 0], [w / 2, h]] : r === 180 ? [[w, 0], [0, h / 2], [w, h]] : [[0, h], [w, h], [w / 2, 0]];
        svgEl("path", { class: "body", d: `M${pts.map((p) => p.join(",")).join(" L")} Z` }, g);
        const cx = (pts[0][0] + pts[1][0] + pts[2][0]) / 3, cy = (pts[0][1] + pts[1][1] + pts[2][1]) / 3;
        const text = vfmt(b.k);
        const gl = svgEl("text", { class: "glyph" + (text.length > 2 ? " long" : ""), x: cx, y: cy, "text-anchor": "middle", "dominant-baseline": "central" }, g);
        gl.textContent = clip(text, Math.max(3, Math.round(w / 9)));
      } else if (round) {
        svgEl("circle", { class: "body", cx: w / 2, cy: h / 2, r: w / 2 }, g);
        const text = b.type === "sum" ? "Σ" : b.type === "product" ? "×" : vfmt(b.k);
        const gl = svgEl("text", { class: "glyph" + (text.length > 2 ? " long" : ""), x: w / 2, y: h / 2, "text-anchor": "middle", "dominant-baseline": "central" }, g);
        gl.textContent = clip(text, Math.max(3, Math.round(w / 7)));
      } else {
        svgEl("rect", { class: "body", width: w, height: h, rx: b.type === "subsystem" || b.type === "library_block" ? 3 : 7 }, g);
        if (b.type === "subsystem") svgEl("rect", { class: "body", x: 4, y: 4, width: w - 8, height: h - 8, rx: 2, "fill-opacity": 0 }, g);
        // the palette's icon names the block (its type is in the tooltip); blocks without
        // one, and the LED and the display, keep the name as a title line
        if (!blockIcon(b)) {
          const kind = svgEl("text", { class: "kind", x: w / 2, y: 13, "text-anchor": "middle" }, g);
          kind.textContent = clip(blockLabel(b), Math.round(w / 6));
          if (b.type === "library_block") drawLibBlock(g, b, w, h);
          if (b.type === "pde2d") drawPdePicture(g, b, w, h);
        }
      }
      if (LIVE_BLOCKS.has(b.type)) {
        // the state of its connection in the run: connected, no data yet, error, not live
        const ls = liveState(b);
        if (ls) {
          const dot = svgEl("circle", { class: `me-live-dot ${ls.state}`, cx: w - 7, cy: 7, r: 4 }, g);
          svgEl("title", {}, dot).textContent = `${LIVE_STATE[ls.state] || ls.state}${ls.message ? `: ${ls.message}` : ""}`;
        }
      }
      if (b.type === "led") {
        const r = Math.max(6, Math.min(w, h - 14) / 2 - 7), c = ledColor(b);
        const lamp = svgEl("circle", { class: "led-lamp", cx: w / 2, cy: (h + 14) / 2, r }, g);
        lamp.style.fill = c.color;
        if (c.lit) lamp.style.filter = `drop-shadow(0 0 ${Math.round(r / 2)}px ${c.color})`;
      }
      if (!round && !tri && blockIcon(b)) {
        const hh = headerH(b);
        const text = ICON_ONLY.has(b.type) ? "" : summary(b);
        // a turned block may have ports on its top or bottom edge: keep clear of them
        const onSide = (side) => [...Array(nInputs(b)).keys()].some((k) => portAt(b, "in", k)[2] === side) || [...Array(nOutputs(b)).keys()].some((k) => portAt(b, "out", k)[2] === side);
        const top = onSide("top") ? 5 : 0, bottom = onSide("bottom") ? 4 : 0;
        const foot = text && !hh ? 13 + bottom : bottom;
        const room = h - foot - top - (hh ? 2 : 8);
        // named ports keep their labels at the sides; a lone icon may grow with the block
        const icon = hh ? Math.max(14, Math.min(16, hh - 4)) : Math.max(16, Math.min(ICON_ONLY.has(b.type) ? 200 : 30, w - 14, room - 4));
        if (hh) {
          // named ports keep their labels at the sides below the title line: the icon and
          // the parameters share that line
          const shown = clip(text, Math.max(0, Math.round((w - icon - 20) / 5.9)));
          const tw = shown ? 4 + 5.9 * shown.length : 0;
          const x0 = (w - icon - tw) / 2;
          const ic = svgEl("svg", { class: "me-icon", viewBox: "0 0 24 24", x: x0, y: (hh - icon) / 2 + 2, width: icon, height: icon }, g);
          ic.style.width = ic.style.height = `${icon}px`;
          ic.innerHTML = blockIcon(b);
          if (shown) svgEl("text", { class: "summary small", x: x0 + icon + 4, y: hh / 2 + 5.5 }, g).textContent = shown;
        } else {
          // the icon above, the parameters in small text along the bottom edge
          const ic = svgEl("svg", { class: "me-icon", viewBox: "0 0 24 24", x: (w - icon) / 2, y: top + 4 + (room - icon) / 2, width: icon, height: icon }, g);
          ic.style.width = ic.style.height = `${icon}px`;
          ic.innerHTML = blockIcon(b);
          if (CONTROLS.has(b.type)) {
            ic.classList.add("me-ctl");
            ic.setAttribute("data-ctl", b.type);
            const tip = { knob: "Drag up or down to turn it (also while it runs)", slider: "Drag left or right to slide it", toggle: "Click to switch it", push_button: "Hold to press it" }[b.type];
            svgEl("title", {}, ic).textContent = tip;
          }
          if (text) {
            const sm = svgEl("text", { class: "summary small", x: w / 2, y: h - 5 - bottom, "text-anchor": "middle" }, g);
            sm.textContent = clip(text, Math.round((w - 8) / 5.9));
          }
        }
      } else if (!round && !tri && b.type === "pde2d" && pdePicture(b)) {
        // the mesh fills the block: the summary goes along the bottom
        const sm = svgEl("text", { class: "summary small", x: w / 2, y: h - 5, "text-anchor": "middle" }, g);
        sm.textContent = clip(summary(b), Math.round((w - 8) / 5.9));
      } else if (!round && !tri && b.type !== "led" && b.type !== "library_block") {
        const sm = svgEl("text", { class: b.type === "display" ? "summary dvalue" : "summary", x: w / 2, y: headerH(b) ? (h + headerH(b)) / 2 + 4 : h / 2 + 10, "text-anchor": "middle" }, g);
        sm.textContent = clip(summary(b), Math.round((w - (headerH(b) ? 50 : 0)) / 6.8));
      }
      const below = [...Array(nInputs(b)).keys()].some((k) => portAt(b, "in", k)[2] === "bottom") || [...Array(nOutputs(b)).keys()].some((k) => portAt(b, "out", k)[2] === "bottom");
      const idt = svgEl("text", below ? { class: "bid", x: w + 2, y: h + 10 } : { class: "bid", x: w / 2, y: h + 15, "text-anchor": "middle" }, g);
      idt.textContent = b.id + (DISCRETE.has(b.type) || (b.type === "script" && b.ts !== undefined) ? ` · Ts ${b.ts ?? st.model.dt}${b.ts_offset ? ` +${b.ts_offset}` : ""}` : "");
      const il = inLabels(b), ol = outLabels(b);
      for (let k = 0; k < nInputs(b); k++) {
        const [x, y, side] = inXY(b, k);
        const ctl = k >= nInputs(b) - ctlPorts(b).length;
        svgEl("circle", { class: "me-port in" + (ctl ? " ctl" : "") + (usedIn.has(`${b.id}:${k + 1}`) ? " connected" : ""), cx: x, cy: y, r: 5, "data-port": "in", "data-k": k }, g);
        if (round) {
          // the signs of a round sum sit just outside, next to their inputs
          if (b.type !== "sum") continue;
          const at = side === "top" ? { x: x + 8, y: -4 } : side === "bottom" ? { x: x + 8, y: y + 12 } : side === "right" ? { x: x + 6, y: y - 7 } : { x: -6, y: y - 7, "text-anchor": "end" };
          const t = svgEl("text", { class: "sign", ...at }, g);
          t.textContent = il[k] === "-" ? "−" : "+";
        } else if (ctl) {
          // a control port's name sits outside, beside the wire that comes in from above
          const at = side === "top" ? { x: x + 7, y: y - 5 } : side === "bottom" ? { x: x + 7, y: y + 13 } : side === "left" ? { x: x - 7, y: y - 6, "text-anchor": "end" } : { x: x + 7, y: y - 6 };
          svgEl("text", { class: "plabel ctl", ...at }, g).textContent = il[k];
        } else if (il[k] && nInputs(b) > 1) portLabel(g, x, y, side, il[k]);
      }
      for (let k = 0; k < nOutputs(b); k++) {
        const [x, y, side] = portAt(b, "out", k);
        svgEl("circle", { class: "me-port out" + (usedOut.has(`${b.id}:${k + 1}`) ? " connected" : ""), cx: x, cy: y, r: 5, "data-port": "out", "data-k": k }, g);
        if (ol[k] && nOutputs(b) > 1) portLabel(g, x, y, side, ol[k], ROUTE_LABELS.has(b.type) || nInputs(b) <= 1 ? Math.max(6, Math.round((blockW(b) - 30) / 5.7)) : 6);
      }
      if (isCport(b) || hasCports(b)) drawPports(g, b, d, linked);
      if (sel) {
        for (const c of ["nw", "ne", "sw", "se"]) {
          svgEl("rect", { class: `me-size ${c}`, x: (c[1] === "e" ? w : 0) - 4, y: (c[0] === "s" ? h : 0) - 4, width: 8, height: 8, rx: 1.5, "data-size": c }, g);
        }
      }
    }
  }

  // ------------------------------------------------------------ physical links and components
  /** The route of a link between two physical ports ([x, y, side] each): out of each port, with one or two corners. */
  function linkRoute(a, b, obs) {
    const [dx1, dy1] = DIRS[a[2]], [dx2, dy2] = DIRS[b[2]];
    const from = [a[0], a[1]], to = [b[0], b[1]];
    const s1 = [from[0] + 12 * dx1, from[1] + 12 * dy1], e1 = [to[0] + 12 * dx2, to[1] + 12 * dy2];
    const cost = (pts) => {
      let c = 0;
      for (let i = 2; i < pts.length - 1; i++) for (const R of obs) if (crosses(pts[i - 1][0], pts[i - 1][1], pts[i][0], pts[i][1], R)) c++;
      return c;
    };
    // facing ports on one line: straight across
    if (a[1] === b[1] && ((a[2] === "right" && b[2] === "left" && a[0] < b[0]) || (a[2] === "left" && b[2] === "right" && a[0] > b[0]))) return [from, to];
    if (a[0] === b[0] && ((a[2] === "bottom" && b[2] === "top" && a[1] < b[1]) || (a[2] === "top" && b[2] === "bottom" && a[1] > b[1]))) return [from, to];
    const xm = (s1[0] + e1[0]) / 2, ym = (s1[1] + e1[1]) / 2;
    // the cost is counted on the full route (a route that turns back over its own block crosses it)
    const routes = [[[s1[0], e1[1]]], [[e1[0], s1[1]]], [[xm, s1[1]], [xm, e1[1]]], [[s1[0], ym], [e1[0], ym]]].map((mid) => [from, s1, ...mid, e1, to]);
    let best = routes[0], bc = Infinity;
    for (const r of routes) { const c = cost(r) * 1000 + simplify(r).length; if (c < bc) { best = r; bc = c; } }
    return simplify(best);
  }
  /** The corners of a dragged link route ({ points } as on a wire), with its ends where the ports are now. */
  function routedLink(a, b, points) {
    const P = points.map((p) => [...p]), L = P.length - 1;
    if (across(a[2])) P[0][1] = a[1]; else P[0][0] = a[0];
    if (across(b[2])) P[L][1] = b[1]; else P[L][0] = b[0];
    return [[a[0], a[1]], ...P, [b[0], b[1]]];
  }
  /** Draw the links; returns how many links meet at each port ("R1.p" -> n). */
  function renderLinks(d, gw, by) {
    const count = new Map();
    st.linkPts = [];
    (d.links || []).forEach((l, i) => {
      const ends = l.slice(0, 2).map((e) => { const { id, port } = PH.linkEnd(e); const b = by.get(id); return b && (comp(b) || !isComp(b)) ? { b, port, at: pportXY(b, port) } : null; });
      if (ends.some((e) => !e?.at)) return;
      for (const e of l.slice(0, 2)) count.set(e, (count.get(e) || 0) + 1);
      const body = (b) => [b.pos[0], b.pos[1], b.pos[0] + blockW(b), b.pos[1] + blockH(b)];
      const obs = [...d.blocks.filter((x) => x !== ends[0].b && x !== ends[1].b).map(blockRect), body(ends[0].b), body(ends[1].b)];
      const pts = wireData(l)?.points;
      const P = pts?.length ? routedLink(ends[0].at, ends[1].at, pts) : linkRoute(ends[0].at, ends[1].at, obs);
      st.linkPts[i] = P;
      const domain = ends.map((e) => pportsOf(e.b, d).find((p) => p.name === e.port)?.domain).find(Boolean);
      const sel = st.sel?.kind === "link" && st.sel.index === i;
      const path = svgEl("path", { d: rounded(P, 4), class: "me-link" + (sel ? " selected" : "") }, gw);
      path.style.stroke = PH.DOMAIN_COLOR[domain] || "";
      svgEl("path", { d: rounded(P, 4), class: "me-wire-hit", "data-link": i }, gw);
    });
    // a port where several links meet is a node: a dot
    for (const [e, n] of count) {
      if (n < 2) continue;
      const { id, port } = PH.linkEnd(e), at = pportXY(by.get(id), port);
      const dot = svgEl("circle", { class: "me-node", cx: at[0], cy: at[1], r: 3.5 }, gw);
      dot.style.fill = PH.DOMAIN_COLOR[pportsOf(by.get(id), d).find((p) => p.name === port)?.domain] || "";
    }
    return count;
  }
  /** Which of the free sides of a block (no ports there) comes first in `order`. */
  function freeSide(b, order, taken = []) {
    const s = symOf(b), r = PH.rotOf(b);
    const used = new Set([...Object.values(s.ports), ...(s.ins || []), ...(s.outs || [])].map((p) => PH.turnSide(p[2], r)));
    return order.find((x) => !used.has(x) && !taken.includes(x)) || null;
  }
  /** Text beside a block on one side: [attrs] for an svg text. */
  function besideAt(side, w, h, line = 0) {
    if (side === "top") return { x: w / 2, y: -6 - 13 * line, "text-anchor": "middle" };
    if (side === "bottom") return { x: w / 2, y: h + 14 + 13 * line, "text-anchor": "middle" };
    if (side === "left") return { x: -6, y: h / 2 + 4 + 13 * line, "text-anchor": "end" };
    return { x: w + 6, y: h / 2 + 4 + 13 * line };
  }
  /** A component: its symbol, its value and name beside it, square physical ports, round signal ports. */
  function drawComponent(gb, b, sel, usedIn, usedOut, linked) {
    const c = comp(b), w = blockW(b), h = blockH(b), s = symOf(b), r = PH.rotOf(b);
    const g = svgEl("g", { class: `me-block phys${sel ? " selected" : ""}${c ? "" : " unknown"}`, "data-block": b.id, transform: `translate(${b.pos[0]} ${b.pos[1]})` }, gb);
    svgEl("title", {}, g).textContent = c ? `${b.id} (${b.type}): ${c.doc}` : `${b.id}: ${phys ? `there is no component ${b.type}` : "loading the components…"}`;
    svgEl("rect", { class: "phys-hit", x: -3, y: -3, width: w + 6, height: h + 6, rx: 4 }, g);
    const sym = svgEl("g", { class: "phys-sym", transform: PH.transform(s, r) }, g);
    sym.innerHTML = s.body;
    for (const [x, y, t] of s.texts || []) {
      const [tx, ty] = PH.turnPoint(s, r, x, y);
      svgEl("text", { class: "sym-text", x: tx, y: ty, "text-anchor": "middle", "dominant-baseline": "central" }, g).textContent = t;
    }
    const value = c ? PH.blockValue(c, b) : "";
    // the value and the name go on sides without ports; with one free side they share it
    const vside = value ? freeSide(b, ["top", "bottom", "right", "left"]) || "top" : null;
    if (value) svgEl("text", { class: "phys-value", ...besideAt(vside, w, h) }, g).textContent = value;
    const iside = freeSide(b, ["bottom", "top", "right", "left"], vside ? [vside] : []);
    const idAt = iside ? besideAt(iside, w, h) : besideAt(vside, w, h, 1); // above the value on top, below it elsewhere
    svgEl("text", { class: "bid", ...idAt }, g).textContent = b.id;
    for (const p of c?.ports || []) {
      const at = pportAt(b, p.name);
      if (!at) continue;
      const q = svgEl("rect", { class: "me-pport" + (linked.has(`${b.id}.${p.name}`) ? " connected" : ""), x: at[0] - 4, y: at[1] - 4, width: 8, height: 8, rx: 1, "data-pport": p.name }, g);
      q.style.fill = PH.DOMAIN_COLOR[p.domain] || "";
      svgEl("title", {}, q).textContent = `${b.id}.${p.name} (${p.domain})`;
    }
    for (let k = 0; k < nInputs(b); k++) {
      const [x, y] = portAt(b, "in", k);
      svgEl("circle", { class: "me-port in" + (usedIn.has(`${b.id}:${k + 1}`) ? " connected" : ""), cx: x, cy: y, r: 5, "data-port": "in", "data-k": k }, g);
    }
    for (let k = 0; k < nOutputs(b); k++) {
      const [x, y] = portAt(b, "out", k);
      svgEl("circle", { class: "me-port out" + (usedOut.has(`${b.id}:${k + 1}`) ? " connected" : ""), cx: x, cy: y, r: 5, "data-port": "out", "data-k": k }, g);
    }
  }
  /** The domain of a physical port, "R1.p". */
  const portDomain = (e) => { const { id, port } = PH.linkEnd(e), b = blockById(id); return b && pportsOf(b, diagram()).find((p) => p.name === port)?.domain; };
  /** The physical ports of a connection port block or a subsystem: squares, the subsystem's named. */
  function drawPports(g, b, d, linked) {
    for (const p of pportsOf(b, d)) {
      const at = pportAt(b, p.name);
      if (!at) continue;
      const q = svgEl("rect", { class: "me-pport" + (linked.has(`${b.id}.${p.name}`) ? " connected" : ""), x: at[0] - 4, y: at[1] - 4, width: 8, height: 8, rx: 1, "data-pport": p.name }, g);
      q.style.fill = PH.DOMAIN_COLOR[p.domain] || "";
      svgEl("title", {}, q).textContent = `${b.id}.${p.name}${p.domain ? ` (${p.domain})` : ""}`;
      if (hasCports(b)) portLabel(g, at[0], at[1], at[2], p.name);
    }
  }

  // ------------------------------------------------------------ text labels (notes)
  // `notes: [{ text, pos: [x, y], size? }]` on a diagram: free text anywhere, for titles and
  // explanations; the simulator ignores them.
  const NOTE_SIZES = [["", "Normal"], ["small", "Small"], ["large", "Large"], ["title", "Title"]];
  const NOTE_PX = { small: 11, "": 13, large: 17, title: 24 };
  function renderNotes(d, layer) {
    (d.notes || []).forEach((n, i) => {
      const sel = st.sel?.kind === "note" && st.sel.index === i;
      const px = NOTE_PX[n.size || ""] ?? 13;
      const lines = String(n.text || "").split("\n");
      const w = Math.max(30, 0.58 * px * Math.max(...lines.map((l) => l.length))) + 8, h = lines.length * px * 1.3 + 6;
      const g = svgEl("g", { class: `me-note ${n.size || ""}` + (sel ? " selected" : ""), "data-note": i, transform: `translate(${n.pos[0]} ${n.pos[1]})` }, layer);
      svgEl("rect", { class: "me-note-box", x: -4, y: -2, width: w, height: h, rx: 3 }, g);
      lines.forEach((l, k) => { const t = svgEl("text", { x: 0, y: px * (1 + 1.3 * k) }, g); t.style.fontSize = `${px}px`; t.textContent = l || " "; });
    });
  }
  function addNote(x, y) {
    const d = diagram();
    mutate(() => {
      d.notes = d.notes || [];
      d.notes.push({ text: "Text", pos: [Math.round(x / 5) * 5, Math.round(y / 5) * 5] });
      st.sel = { kind: "note", index: d.notes.length - 1 };
    });
    setTimeout(() => { const t = st.root.querySelector(".me-props textarea"); if (t) { t.focus(); t.select(); } });
  }

  const DIRS = { left: [-1, 0], right: [1, 0], top: [0, -1], bottom: [0, 1] };
  /** The wire from output `sp` of block `sb` to input `tp` of `tb`, whichever sides they face. */
  function wireBetween(sb, sp, tb, tp, obs, ends) {
    const [ox, oy, oside] = portAt(sb, "out", sp), [ix, iy, iside] = portAt(tb, "in", tp);
    const from = [sb.pos[0] + ox, sb.pos[1] + oy], to = [tb.pos[0] + ix, tb.pos[1] + iy];
    if (oside === "right" && iside === "left") return wirePath(from, to, obs, ends);
    if (oside === "right" && (iside === "top" || iside === "bottom")) return wireInto(from, to, iside, obs);
    // turned blocks: out of the port, into the port, with one or two corners between;
    // the route that crosses the fewest blocks (the two ends by their bodies only)
    const [dx1, dy1] = DIRS[oside], [dx2, dy2] = DIRS[iside];
    const s1 = [from[0] + 14 * dx1, from[1] + 14 * dy1], e1 = [to[0] + 18 * dx2, to[1] + 18 * dy2], tip = [to[0] + 6 * dx2, to[1] + 6 * dy2];
    const body = (b) => [b.pos[0], b.pos[1], b.pos[0] + blockW(b), b.pos[1] + blockH(b)];
    const all = [...obs, body(sb), body(tb)];
    const cost = (pts) => {
      let c = 0;
      for (let i = 2; i < pts.length - 1; i++) for (const R of all) if (crosses(pts[i - 1][0], pts[i - 1][1], pts[i][0], pts[i][1], R)) c++;
      return c;
    };
    const xm = (s1[0] + e1[0]) / 2, ym = (s1[1] + e1[1]) / 2;
    const routes = [
      [[s1[0], e1[1]]],
      [[e1[0], s1[1]]],
      [[xm, s1[1]], [xm, e1[1]]],
      [[s1[0], ym], [e1[0], ym]],
    ].map((mid) => [from, s1, ...mid, e1, tip]);
    let best = routes[0], bc = Infinity;
    for (const r of routes) { const c = cost(r); if (c < bc) { best = r; bc = c; } }
    return rounded(best);
  }

  /** A wire from an output on the right into an input on the top or the bottom of a block. */
  function wireInto(from, to, side, obs) {
    const s = side === "top" ? -1 : 1;
    const [x1, y1] = from;
    const tip = to[1] + s * 6; // room for the arrow head
    // straight across and then in, when the source is beyond that side already and the way is clear
    const clear = (pts) => !obs.some((R) => pts.slice(1).some((p, i) => crosses(pts[i][0], pts[i][1], p[0], p[1], R)));
    const straight = [[x1, y1], [to[0], y1], [to[0], tip]];
    if ((s < 0 ? y1 <= to[1] - 14 : y1 >= to[1] + 14) && to[0] > x1 + 12 && clear(straight)) return rounded(straight);
    // otherwise out to the right, around below (or above) what is in the way, and in
    const xo = x1 + 14;
    let ya = to[1] + s * 24;
    for (let i = 0; i < 20; i++) {
      const R = obs.find((r) => crosses(Math.min(xo, to[0]), ya, Math.max(xo, to[0]), ya, r));
      if (!R) break;
      ya = s > 0 ? R[3] + 10 : R[1] - 10;
    }
    return rounded([[x1, y1], [xo, y1], [xo, ya], [to[0], ya], [to[0], tip]]);
  }

  /** A port's name, just inside the block next to the port. */
  function portLabel(g, x, y, side, text, max = 6) {
    const at = side === "left" ? { x: x + 8, y: y + 3 } : side === "right" ? { x: x - 8, y: y + 3, "text-anchor": "end" } : side === "top" ? { x, y: y + 13, "text-anchor": "middle" } : { x, y: y - 5, "text-anchor": "middle" };
    svgEl("text", { class: "plabel", ...at }, g).textContent = clip(text, max);
  }
  /** The latest values of a display or LED block from the running or finished simulation. */
  const sinkValues = (b) => st.values?.[[...st.stack, b.id].join("__")] || null;
  function displayText(b) {
    const v = sinkValues(b);
    if (!v || !v.length) return "—";
    const d = Math.min(15, Math.max(1, Math.round(b.digits ?? 4)));
    return v.map((x) => (Number.isFinite(x) ? String(+x.toPrecision(d)) : String(x))).join(" ");
  }
  const LED_COLORS = { onoff: ["#3a3f4b", "#2fd15a"], levels: ["#3a3f4b", "#e5484d", "#f5b83d", "#2fd15a"] };
  function ledColor(b) {
    const style = b.style === "levels" ? "levels" : "onoff";
    const colors = b.colors?.length >= 2 ? b.colors : LED_COLORS[style];
    const v = sinkValues(b)?.[0];
    if (v === undefined || !Number.isFinite(v)) return { color: colors[0], lit: false };
    const i = style === "levels" ? Math.min(colors.length - 1, Math.max(0, Math.round(v))) : v >= (b.threshold ?? 0.5) ? 1 : 0;
    return { color: colors[i], lit: i > 0 };
  }

  /** SVG path through `pts` with rounded corners. */
  let lastRoute = null; // the corners of the route `rounded` drew last
  function rounded(pts, r = 6) {
    lastRoute = pts;
    let d = `M${pts[0][0]},${pts[0][1]}`;
    for (let i = 1; i < pts.length - 1; i++) {
      const [ax, ay] = pts[i - 1], [bx, by] = pts[i], [cx, cy] = pts[i + 1];
      const l1 = Math.hypot(bx - ax, by - ay), l2 = Math.hypot(cx - bx, cy - by);
      const rr = Math.min(r, l1 / 2, l2 / 2);
      if (rr < 0.5) { d += ` L${bx},${by}`; continue; }
      d += ` L${bx - ((bx - ax) / l1) * rr},${by - ((by - ay) / l1) * rr} Q${bx},${by} ${bx + ((cx - bx) / l2) * rr},${by + ((cy - by) / l2) * rr}`;
    }
    const e = pts[pts.length - 1];
    return `${d} L${e[0]},${e[1]}`;
  }
  /** Does the axis-aligned segment (x0,y0)–(x1,y1) cross the rectangle R = [left, top, right, bottom]? */
  const crosses = (x0, y0, x1, y1, R) => Math.max(x0, x1) > R[0] && Math.min(x0, x1) < R[2] && Math.max(y0, y1) > R[1] && Math.min(y0, y1) < R[3];
  /** Rectangle a wire keeps out of (the block and its name below it). */
  const blockRect = (b) => [b.pos[0] - 8, b.pos[1] - 8, b.pos[0] + blockW(b) + 8, b.pos[1] + blockH(b) + 20];

  // ------------------------------------------------------------ wire routes and labels
  // A connection may carry editor data as a third element: { points: [[x, y], …], label }.
  // `points` are the corners of a route the user dragged (without the two ends); when a block
  // moves, the first and last corners slide with its port so the wire stays orthogonal.
  const wireData = (c) => (c[2] && typeof c[2] === "object" ? c[2] : null);
  function setWireData(c, key, v) {
    const m = { ...(wireData(c) || {}) };
    if (v === undefined || v === "" || (Array.isArray(v) && !v.length)) delete m[key];
    else m[key] = v;
    if (Object.keys(m).length) c[2] = m;
    else c.length = 2;
  }
  /** Editor data moved by (dx, dy): its route moves with the blocks. */
  function shiftWire(m, dx, dy) {
    if (!m || typeof m !== "object") return m;
    const o = JSON.parse(JSON.stringify(m));
    if (Array.isArray(o.points)) o.points = o.points.map(([x, y]) => [x + dx, y + dy]);
    return o;
  }
  const across = (side) => side === "left" || side === "right";
  /** The ends of a wire: its output port, and the arrow tip just outside its input port. */
  function wireEnds(sb, sp, tb, tp) {
    const [ox, oy, oside] = portAt(sb, "out", sp), [ix, iy, iside] = portAt(tb, "in", tp);
    const [dx, dy] = DIRS[iside];
    return { from: [sb.pos[0] + ox, sb.pos[1] + oy], oside, tip: [tb.pos[0] + ix + 6 * dx, tb.pos[1] + iy + 6 * dy], iside };
  }
  /** The corners of a dragged route, with its ends where the ports are now. */
  function routedPts(sb, sp, tb, tp, points) {
    const { from, oside, tip, iside } = wireEnds(sb, sp, tb, tp);
    const P = points.map((p) => [...p]);
    if (across(oside)) P[0][1] = from[1]; else P[0][0] = from[0];
    const L = P.length - 1;
    if (across(iside)) P[L][1] = tip[1]; else P[L][0] = tip[0];
    return [from, ...P, tip];
  }
  /** Leave out corners that do not turn (and repeated points); the two ends stay. */
  function simplify(P) {
    const out = [P[0]];
    for (let i = 1; i < P.length; i++) {
      const p = P[i], q = out[out.length - 1];
      if (Math.abs(p[0] - q[0]) < 0.5 && Math.abs(p[1] - q[1]) < 0.5 && i < P.length - 1) continue;
      if (out.length >= 2 && i < P.length - 1) {
        const r = out[out.length - 2];
        if ((Math.abs(r[0] - q[0]) < 0.5 && Math.abs(q[0] - p[0]) < 0.5) || (Math.abs(r[1] - q[1]) < 0.5 && Math.abs(q[1] - p[1]) < 0.5)) out.pop();
      }
      out.push(p);
    }
    return out;
  }
  /** The nearest segment of polyline `P` to (x, y). */
  function nearestSeg(P, x, y) {
    let best = 0, bd = Infinity;
    for (let i = 0; i < P.length - 1; i++) {
      const [ax, ay] = P[i], [bx, by] = P[i + 1];
      const l2 = (bx - ax) ** 2 + (by - ay) ** 2 || 1;
      const t = Math.max(0, Math.min(1, ((x - ax) * (bx - ax) + (y - ay) * (by - ay)) / l2));
      const dd = Math.hypot(x - ax - t * (bx - ax), y - ay - t * (by - ay));
      if (dd < bd) { bd = dd; best = i; }
    }
    return best;
  }
  /**
   * Route `P` with segment `i` moved sideways to pass through (x, y). A segment at a port
   * keeps a short stub there, so the wire still leaves and enters its ports straight.
   */
  function dragSegment(P0, i, x, y) {
    const P = P0.map((p) => [...p]);
    const horiz = Math.abs(P[i][1] - P[i + 1][1]) < 0.5;
    const k = horiz ? 1 : 0, v = Math.round((horiz ? y : x) / 5) * 5;
    const stub = (a, b) => {
      const s = [...a], len = b[1 - k] - a[1 - k];
      s[1 - k] = a[1 - k] + Math.sign(len || 1) * Math.min(14, Math.abs(len) / 2);
      return s;
    };
    if (i + 1 === P.length - 1) {
      const t = stub(P[P.length - 1], P[i]);
      P.splice(P.length - 1, 0, [...t], t);
    }
    if (i === 0) {
      const s = stub(P[0], P[1]);
      P.splice(1, 0, s, [...s]);
      i = 2;
    }
    P[i][k] = v;
    P[i + 1][k] = v;
    return simplify(P);
  }
  /** Where a wire's label goes: the middle of its longest segment. */
  function labelAt(P) {
    let best = 0, bl = -1;
    for (let i = 0; i < P.length - 1; i++) {
      const l = Math.abs(P[i + 1][0] - P[i][0]) + Math.abs(P[i + 1][1] - P[i][1]);
      if (l > bl) { bl = l; best = i; }
    }
    const [a, b] = [P[best], P[best + 1]];
    return { x: (a[0] + b[0]) / 2, y: (a[1] + b[1]) / 2, horiz: Math.abs(a[1] - b[1]) < 0.5 };
  }

  /**
   * Orthogonal wire from an output port to an input port. Forward wires run right, down or
   * up in a vertical channel chosen to cross as few blocks (`obs`) as possible, then right;
   * wires going back (feedback) leave right, run above or below everything in between
   * (including the two blocks `ends`), and come in from the left.
   */
  function wirePath([x1, y1], [x2, y2], obs = [], ends = []) {
    const tip = x2 - 6; // room for the arrow head
    const cost = (pts) => {
      let c = 0;
      for (let i = 1; i < pts.length; i++) for (const R of obs) if (crosses(pts[i - 1][0], pts[i - 1][1], pts[i][0], pts[i][1], R)) c++;
      return c;
    };
    if (x2 - x1 >= 24) {
      if (Math.abs(y2 - y1) < 1 && !cost([[x1, y1], [tip, y1]])) return rounded([[x1, y1], [tip, y1]]);
      let best = null;
      const mid = (x1 + x2) / 2, step = (x2 - x1 - 24) / 16;
      for (let j = 0; j <= 16; j++) {
        const xm = Math.round(mid + (j % 2 ? 1 : -1) * Math.ceil(j / 2) * step);
        if (xm < x1 + 12 || xm > x2 - 12) continue;
        const pts = [[x1, y1], [xm, y1], [xm, y2], [tip, y2]];
        const c = cost(pts);
        if (!best || c < best.c) best = { c, pts };
        if (!c) break;
      }
      return rounded(best.pts);
    }
    const xa = x1 + 16, xb = x2 - 16;
    const span = [...ends, ...obs].filter((R) => R[2] > Math.min(xa, xb) && R[0] < Math.max(xa, xb));
    const clear = (y, dir) => {
      for (let n = 0; n < 50; n++) {
        const R = span.find((R) => crosses(xb, y, xa, y, R));
        if (!R) return y;
        y = dir > 0 ? R[3] + 6 : R[1] - 6;
      }
      return y;
    };
    const below = clear(Math.max(y1, y2) + 14, 1), above = clear(Math.min(y1, y2) - 14, -1);
    const yb = below - Math.max(y1, y2) <= Math.min(y1, y2) - above ? below : above;
    return rounded([[x1, y1], [xa, y1], [xa, yb], [xb, yb], [xb, y2], [tip, y2]]);
  }

  // ------------------------------------------------------------ properties panel
  const PDE2D_SETS = new Set(["value_inputs", "flux_inputs", "source_inputs", "output_edges", "output_faces", "output_cells"]);
  function vecText(v) { return Array.isArray(v) ? v.map((x) => (Array.isArray(x) ? x.join(" ") : x)).join(Array.isArray(v[0]) ? "; " : " ") : String(v ?? ""); }
  function parseVec(s) {
    const t = s.replace(/[[\],]/g, " ").trim();
    if (!t) return [];
    const v = t.split(/\s+/).map(Number);
    if (v.some((x) => !Number.isFinite(x))) throw new Error("not a list of numbers");
    return v;
  }
  function parseMat(s) {
    const rows = s.replace(/[[\]]/g, "").split(";").map((r) => parseVec(r)).filter((r) => r.length);
    if (rows.some((r) => r.length !== rows[0].length)) throw new Error("rows must have equal length");
    return rows;
  }
  /** A parser that also accepts a workspace expression (kept as text, evaluated by the kernel). */
  const orExpr = (parse) => (s) => {
    try { return parse(s); } catch (e) {
      const t = s.trim();
      if (!t || /^[-+\d.\s;,eE[\]]+$/.test(t)) throw e; // numbers that do not fit
      return t;
    }
  };
  const names = (s) => {
    const v = s.split(/[\s,]+/).filter(Boolean);
    for (const n of v) if (!isName(n)) throw new Error(`\`${n}\` is not a valid name`);
    if (new Set(v).size !== v.length) throw new Error("names must be distinct");
    return v;
  };
  /** "name = value" lines ↔ an object (values: numbers, vectors or expressions). */
  const assignText = (o) => Object.entries(o || {}).map(([k, v]) => `${k} = ${vecText(v)}`).join("\n");
  function parseAssign(s, scalar) {
    const o = {};
    for (const line of s.split(/[\n;]+/).map((l) => l.trim()).filter(Boolean)) {
      const m = line.match(/^([A-Za-z]\w*)\s*=\s*(.+)$/);
      if (!m) throw new Error(`write name = value (in \`${line}\`)`);
      const v = orExpr(scalar ? parseNum : parseVec)(m[2]);
      o[m[1]] = Array.isArray(v) && v.length === 1 ? v[0] : v;
    }
    return o;
  }
  const eventsText = (ev) =>
    (ev || []).map((e) => (e.scope && e.scope !== "input" ? `${e.name}:${e.scope}` : e.trigger && e.trigger !== "rising" ? `${e.name}:${e.trigger}` : e.name)).join(", ");
  function parseEvents(s) {
    return s.split(/[\s,]+/).filter(Boolean).map((x) => {
      const [name, kind = "rising"] = x.split(":");
      if (!isName(name)) throw new Error(`\`${name}\` is not a valid name`);
      if (kind === "local" || kind === "output") return { name, scope: kind };
      if (!["rising", "falling", "either", "count"].includes(kind)) throw new Error("after the colon: rising, falling, either, count, local or output");
      return kind === "rising" ? { name } : { name, trigger: kind };
    });
  }
  const setOrDelete = (o, k, v) => { if (v === undefined || v === "" || (Array.isArray(v) && !v.length) || (typeof v === "object" && !Array.isArray(v) && !Object.keys(v).length)) delete o[k]; else o[k] = v; };

  // boards that firmware can be made for, from the kernel
  let boards = null;
  async function loadBoards() {
    if (boards) return;
    try { boards = await call("boards", {}); } catch { boards = []; }
    if (st.root && st.model) renderProps();
  }
  const board = () => (boards || []).find((x) => x.id === st.model.target?.board);
  const PIN_USE = { digital_in: "digital", digital_out: "digital", analog_in: "analog", pwm_out: "pwm", encoder: "encoder" };
  /** Ids of the blocks on each pin, in the whole model. */
  function pinUsers(blocks, map = new Map()) {
    for (const b of blocks) {
      for (const p of [b.pin, b.pin_b, b.index, b.cs]) if (typeof p === "string" && p) map.set(p, [...(map.get(p) || []), b]);
      if (b.blocks) pinUsers(b.blocks, map);
    }
    return map;
  }
  /** The pins the board's ports take (serial, live tuning, CAN, I²C, SPI), as in the board settings. */
  function portPins(m, bd) {
    const t = m.target || {}, map = new Map();
    const uses = (kind, bs) => bs.some((x) => x.type.startsWith(kind) || (x.blocks && uses(kind, x.blocks)));
    const take = (pair, what) => { if (pair) for (const p of pair.split("/")) if (!map.has(p)) map.set(p, what); };
    const serial = uses("serial_", m.blocks), first = bd.serial_pins?.[0];
    if (serial) take(t.serial_pins || first, "the serial blocks");
    if (t.tuning && t.board !== "desktop") take(serial ? t.tuning_pins || first : t.serial_pins || first, "live tuning");
    if (uses("can_", m.blocks)) take(t.can_pins || bd.can_pins?.[0], "CAN");
    if (uses("i2c_", m.blocks)) take(t.i2c_pins || bd.i2c_pins?.[0], "I²C");
    if (uses("spi_", m.blocks)) take(t.spi_pins || bd.spi_pins?.[0], "SPI");
    return map;
  }
  function pinField(box, b, key = "pin", label = "Pin", use = PIN_USE[b.type] || "digital", none = "choose a pin") {
    const bd = board();
    if (!bd) {
      field(box, label, b[key] || "", (s) => mutate(() => (b[key] = s.trim().toUpperCase())), { placeholder: "PA5 or GPIO17", hint: "Choose a board in the model's settings (click the background) to pick from its pins." });
      return;
    }
    const users = pinUsers(st.model.blocks);
    const ports = portPins(st.model, bd);
    const options = [["", none]];
    for (const p of bd.pins.filter((p) => p.can.includes(use))) {
      const other = (users.get(p.name) || []).find((x) => x !== b);
      const port = ports.get(p.name);
      options.push([p.name, [p.name, p.label, other ? `used by ${other.id}` : port && `used by ${port}`].filter(Boolean).join(" · ")]);
    }
    if (b[key] && !options.some((o) => o[0] === b[key])) options.push([b[key], `${b[key]} · not possible on this board`]);
    field(box, label, b[key] || "", (v) => mutate(() => { if (v || key !== "index") b[key] = v; else { delete b.index; delete b.index_mode; } }), { options, hint: options.length === 1 ? `The ${bd.name} has no pins for this.` : undefined });
  }
  /** CAN signals as in a DBC file: "speed : 0|16@1+ (0.1,0)". */
  const signalsText = (v) => (v || []).map((x) =>
    `${x.name} : ${x.start}|${x.length}@${x.order === "big" ? 0 : 1}${x.signed ? "-" : "+"} (${x.scale ?? 1},${x.offset ?? 0})`).join("\n");
  function parseSignals(s, old) {
    const out = [];
    for (const line of s.split("\n").map((l) => l.trim()).filter(Boolean)) {
      const m = line.match(/^(?:SG_\s+)?([A-Za-z]\w*)\s*:?\s*(\d+)\s*\|\s*(\d+)(?:\s*@\s*([01])\s*([+-]))?(?:\s*\(\s*([^,\s]+)\s*,\s*([^)\s]+)\s*\))?/);
      if (!m) throw new Error(`write name : start|length@1+ (scale,offset), in \`${line}\``);
      const x = { name: m[1], start: +m[2], length: +m[3] };
      if (m[4] === "0") x.order = "big";
      if (m[5] === "-") x.signed = true;
      if (m[6] !== undefined) {
        const scale = parseNum(m[6]), offset = parseNum(m[7]);
        if (scale !== 1) x.scale = scale;
        if (offset !== 0) x.offset = offset;
      }
      const before = (old || []).find((o) => o.name === x.name);
      if (before?.value !== undefined) x.value = before.value; // not in the text
      out.push(x);
    }
    if (!out.length) throw new Error("at least one signal");
    return out;
  }
  function canProps(box, b, d) {
    field(box, "Message id", "0x" + Number(b.message).toString(16).toUpperCase(), (s) => {
      const v = Number(s.trim());
      if (s.trim() === "" || !Number.isInteger(v) || v < 0 || v > 0x1fffffff) throw new Error("a number such as 0x100 or 256");
      mutate(() => { b.message = v; if (v > 0x7ff) b.extended = true; });
    }, { hint: PARAM_HINT.message });
    field(box, "Signals", signalsText(b.signals), (s) => { const v = parseSignals(s, b.signals); mutate(() => { setSignals(b, v); prune(d); }); }, { textarea: 4, hint: PARAM_HINT.signals });
    if (b.type === "can_receive") startValues(box, b, "message");
    else {
      periodField(box, b);
      safeField(box, b, "message");
      field(box, "bytes", b.bytes ?? "", (s) => {
        const v = s.trim() === "" ? undefined : parseNum(s);
        if (v !== undefined && !(Number.isInteger(v) && v >= 1 && v <= 8)) throw new Error("1 to 8");
        mutate(() => setOrDelete(b, "bytes", v));
      }, { placeholder: "as needed", hint: "data length, 1 to 8" });
    }
  }
  /** Bytes as typed: 0x30 0 48, separated by spaces or commas. */
  function parseBytes(s) {
    const v = s.split(/[\s,;]+/).filter(Boolean).map(Number);
    if (v.some((x) => !Number.isInteger(x) || x < 0 || x > 255)) throw new Error("bytes 0 to 255, such as 0x30 0x00");
    if (v.length > 32) throw new Error("at most 32 bytes");
    return v;
  }
  const bytesText = (v) => (v || []).map((x) => "0x" + x.toString(16).toUpperCase().padStart(2, "0")).join(" ");
  function busProps(box, b, d) {
    const hex = (k, label, opt) => field(box, label, b[k] == null ? "" : "0x" + Number(b[k]).toString(16).toUpperCase().padStart(2, "0"), (s) => {
      const v = s.trim() === "" && opt ? undefined : Number(s.trim());
      if (v !== undefined && (s.trim() === "" || !Number.isInteger(v) || v < 0 || v > (k === "address" ? 0x77 : 255))) throw new Error(k === "address" ? "0x08 to 0x77" : "0 to 255, such as 0x01");
      mutate(() => setOrDelete(b, k, v));
    }, { hint: PARAM_HINT[k], placeholder: opt ? "none" : undefined });
    const presets = window.NumeraDevices ? window.NumeraDevices.forType(b.type) : [];
    if (presets.length) {
      field(box, "Device", window.NumeraDevices.match(b)?.id || "", (v) => { if (v) mutate(() => { window.NumeraDevices.apply(b, v); prune(d); }); },
        { options: [["", "own settings"], ...presets.map((p) => [p.id, p.label])], hint: "fills in the address, set-up, register and signals of a common chip" });
    }
    if (b.type.startsWith("i2c_")) { hex("address", "Address"); hex("register", "Register", true); }
    else {
      if (!boards) loadBoards();
      pinField(box, b, "cs", "Chip select");
      field(box, "Command", bytesText(b.command), (s) => { const v = parseBytes(s); mutate(() => setOrDelete(b, "command", v.length ? v : undefined)); }, { hint: PARAM_HINT.command, placeholder: "none" });
    }
    field(box, "Signals", signalsText(b.signals), (s) => { const v = parseSignals(s, b.signals); mutate(() => { b.signals = v; prune(d); }); }, { textarea: 3, hint: PARAM_HINT.signals });
    field(box, "bytes", b.bytes ?? "", (s) => {
      const v = s.trim() === "" ? undefined : parseNum(s);
      if (v !== undefined && !(Number.isInteger(v) && v >= 1 && v <= 32)) throw new Error("1 to 32");
      mutate(() => setOrDelete(b, "bytes", v));
    }, { placeholder: "as needed", hint: "bytes in a transfer, 1 to 32" });
    field(box, "Setup", (b.setup || []).map(bytesText).join("\n"), (s) => {
      const v = s.split("\n").map((l) => l.trim()).filter(Boolean).map(parseBytes);
      mutate(() => setOrDelete(b, "setup", v.length ? v : undefined));
    }, { textarea: 2, hint: PARAM_HINT.setup, placeholder: "none" });
    if (b.type.endsWith("_read")) startValues(box, b, "transfer");
    else periodField(box, b);
  }
  // safe values (can_transmit, serial_transmit): one per signal, sent once when a real-time run
  // stops, ends or fails; they follow their signals when signals are added, removed or reordered
  const SV = () => window.NumeraSafeValues;
  function setSignals(b, v) {
    if (b.safe !== undefined && b.type.endsWith("_transmit")) {
      const r = SV().refitSafe(b.safe, b.signals, v);
      setOrDelete(b, "safe", r.safe);
      if (r.added.length) toast(`${b.id}: safe value 0 for the new signal${r.added.length > 1 ? "s" : ""} ${r.added.join(", ")}; check it in the properties`);
    }
    b.signals = v;
  }
  function safeField(box, b, what) {
    field(box, "Safe values", SV().safeText(b.safe), (s) => {
      const v = SV().parseSafe(s, b.signals);
      mutate(() => setOrDelete(b, "safe", v));
    }, { placeholder: "none", hint: `one number per signal (${(b.signals || []).map((x) => x.name).join(", ")}), sent in one last ${what} when a real-time run stops, ends or fails: a motor stopped, a valve closed. Empty sends nothing.` });
  }
  function startValues(box, b, what) {
    field(box, "Start values", (b.signals || []).map((x) => x.value ?? 0).join(" "), (s) => {
      const v = parseVec(s);
      if (v.length !== b.signals.length) throw new Error("one number per signal");
      mutate(() => b.signals.forEach((x, i) => { if (v[i]) x.value = v[i]; else delete x.value; }));
    }, { hint: `one per signal: on the board before the first ${what}, and in simulation` });
  }
  function periodField(box, b) {
    field(box, "period", b.period ?? "", (s) => {
      const v = s.trim() === "" ? undefined : parseNum(s);
      if (v !== undefined && !(v > 0)) throw new Error("must be > 0");
      mutate(() => setOrDelete(b, "period", v));
    }, { placeholder: `dt = ${st.model.dt}`, hint: PARAM_HINT.period });
  }
  function serialProps(box, b, d) {
    field(box, "Numbers (names)", (b.signals || []).map((x) => x.name).join(", "), (s) => {
      const v = names(s);
      if (!v.length || v.length > 16) throw new Error("1 to 16 names");
      mutate(() => { setSignals(b, v.map((name) => b.signals.find((x) => x.name === name) || { name })); prune(d); });
    }, { hint: "in the order of the line, separated by commas" });
    if (b.type === "serial_receive") startValues(box, b, "line");
    else { periodField(box, b); safeField(box, b, "line"); }
  }
  /** The board and its settings, in the model's properties. */
  function boardProps(box, m) {
    if (!boards) { loadBoards(); return; }
    field(box, "Board", m.target?.board || "", (v) => mutate(() => { if (v) m.target = { ...m.target, board: v }; else delete m.target;
      if (m.target) { delete m.target.can_pins; delete m.target.serial_pins; delete m.target.tuning_pins; delete m.target.i2c_pins; delete m.target.spi_pins; }
      if (m.target && !boards.find((x) => x.id === v)?.single) delete m.target.precision;
    }), {
      options: [["", "none: C code only"], ...boards.map((x) => [x.id, `${x.name} (${x.chip})`])],
      hint: "Generate C then makes a complete program for the board.",
    });
    const t = m.target, bd = board();
    if (!t) return;
    const set = (k, plain) => (v) => mutate(() => setOrDelete(t, k, v === plain ? undefined : v));
    if (!bd || bd.single) field(box, "Number format", t.precision || "double", set("precision", "double"), {
      options: [["double", "double: as in the simulator"], ["single", "single: much faster on this chip"]],
    });
    if (!bd) return;
    const desktop = bd.id === "desktop";
    field(box, "Live tuning", t.tuning ? "yes" : "no", (v) => mutate(() => setOrDelete(t, "tuning", v === "yes" ? true : undefined)), {
      options: [["no", "no"], ["yes", desktop ? "yes: over UDP" : "yes: over the serial port"]],
      hint: desktop
        ? "Change parameters and watch signals here while the program runs; it answers on UDP port 17725. The shared library then also offers the parameters."
        : "Change parameters and watch signals here while the program runs on the board, over a serial port. With serial blocks too, each has a port of its own.",
    });
    if (desktop) el("div", { class: "hint" }, box, "Generate C makes a program with a real-time loop for macOS, Linux and Windows (inports and outports over UDP, CAN, serial ports) and a shared library with a step function. See its README.md.");
    const uses = (kind, bs) => bs.some((b) => b.type.startsWith(kind) || (b.blocks && uses(kind, b.blocks)));
    if ((t.tuning && !desktop) || uses("serial_", m.blocks)) {
      field(box, "Serial speed", String(t.serial_baud ?? 115200), (v) => set("serial_baud", 115200)(+v), { options: [9600, 19200, 38400, 57600, 115200, 230400, 460800, 921600].map((r) => [String(r), `${r} bit/s`]) });
      const label = (p) => { const l = bd.pins.find((x) => x.name === p.split("/")[0])?.label; return l ? `${p} · ${l}` : p; };
      if (bd.serial_pins.length) field(box, "Serial pins (RX/TX)", t.serial_pins || bd.serial_pins[0], set("serial_pins", bd.serial_pins[0]), { options: bd.serial_pins.map((p) => [p, label(p)]) });
      // live tuning's own port, next to the serial blocks' one
      if (t.tuning && !desktop && uses("serial_", m.blocks)) {
        const speeds = [9600, 19200, 38400, 57600, 115200, 230400, 460800, 921600].map((r) => [String(r), `${r} bit/s`]);
        field(box, "Live tuning speed", String(t.tuning_baud ?? t.serial_baud ?? 115200), (v) => mutate(() => setOrDelete(t, "tuning_baud", +v === (t.serial_baud ?? 115200) ? undefined : +v)), { options: speeds });
        if (bd.serial_pins.length) {
          field(box, "Live tuning pins (RX/TX)", t.tuning_pins || bd.serial_pins[0], set("tuning_pins", bd.serial_pins[0]), {
            options: bd.serial_pins.map((p) => [p, label(p)]),
            hint: "Live tuning and the serial blocks need different ports: choose other pins for one of them.",
          });
        } else {
          el("div", { class: "hint" }, box, "Live tuning uses its own serial device: start the program with --tuning DEVICE (default /dev/ttyUSB0).");
        }
      }
    }
    if (uses("i2c_", m.blocks)) {
      field(box, "I²C speed", String(t.i2c_speed ?? 400000), (v) => set("i2c_speed", 400000)(+v), { options: [["100000", "100 kbit/s (standard)"], ["400000", "400 kbit/s (fast)"]] });
      if (bd.i2c_pins?.length) field(box, "I²C pins (SCL/SDA)", t.i2c_pins || bd.i2c_pins[0], set("i2c_pins", bd.i2c_pins[0]), { options: bd.i2c_pins.map((p) => [p, p]) });
    }
    if (uses("spi_", m.blocks) && bd.spi_pins?.length) {
      field(box, "SPI pins (SCK/MISO/MOSI)", t.spi_pins || bd.spi_pins[0], set("spi_pins", bd.spi_pins[0]), { options: bd.spi_pins.map((p) => [p, p]) });
    }
    if (!uses("can_", m.blocks)) return;
    field(box, "CAN bit rate", String(t.can_bitrate ?? 500000), (v) => set("can_bitrate", 500000)(+v), { options: [125000, 250000, 500000, 1000000].map((r) => [String(r), `${r / 1000} kbit/s`]) });
    if (bd.can_pins.length) field(box, "CAN pins (RX/TX)", t.can_pins || bd.can_pins[0], set("can_pins", bd.can_pins[0]), { options: bd.can_pins.map((p) => [p, p]) });
    field(box, "CAN loopback", t.can_loopback ? "yes" : "no", (v) => mutate(() => setOrDelete(t, "can_loopback", v === "yes" ? true : undefined)), { options: [["no", "no"], ["yes", "yes: connected to itself, for tests without a bus"]] });
    if (t.board === "raspberry_pi_4" || desktop) {
      field(box, "CAN FD", t.can_fd ? "yes" : "no", (v) => mutate(() => { setOrDelete(t, "can_fd", v === "yes" ? true : undefined); if (v !== "yes") delete t.can_data_bitrate; }), { options: [["no", "no: classic CAN, 8 bytes"], ["yes", "yes: up to 64 bytes"]] });
      if (t.can_fd) field(box, "CAN FD data bit rate", String(t.can_data_bitrate ?? 2000000), (v) => set("can_data_bitrate", 2000000)(+v), { options: [1000000, 2000000, 4000000, 5000000, 8000000].map((r) => [String(r), `${r / 1e6} Mbit/s`]) });
    }
  }

  /** The offset of a discrete block's sample hits (`ts_offset`). */
  function offsetField(box, b) {
    field(box, "ts offset", b.ts_offset ?? "", (s) => {
      const v = s.trim() === "" ? undefined : parseNum(s);
      if (v !== undefined && !(v >= 0)) throw new Error("must be ≥ 0");
      mutate(() => setOrDelete(b, "ts_offset", v || undefined));
    }, { placeholder: "0", hint: "the first sample hit, in s: it runs at offset + k·ts (0 ≤ offset < ts); until then its outputs are their initial values" });
  }
  /** Properties of script and chart blocks. */
  function userProps(box, b, d) {
    const nm = (k, label) => field(box, label, (b[k] || []).join(", "), (s) => { const v = names(s); mutate(() => { b[k] = v; prune(d); }); });
    if (b.type === "chart") {
      sizedNames(box, b, d, "inputs", "Inputs (names)");
      sizedNames(box, b, d, "outputs", "Outputs (names)");
    } else {
      nm("inputs", "Inputs (names)");
      nm("outputs", "Outputs (names)");
    }
    if (b.type === "script") {
      field(box, "Code", b.code || "", (s) => mutate(() => (b.code = s)), { textarea: 8, hint: PARAM_HINT.code });
      field(box, "Parameters", assignText(b.params), (s) => { const v = parseAssign(s, false); mutate(() => setOrDelete(b, "params", v)); }, { textarea: 2, hint: PARAM_HINT.params });
      field(box, "State variables", assignText(b.state), (s) => { const v = parseAssign(s, false); mutate(() => setOrDelete(b, "state", v)); }, { textarea: 2, hint: PARAM_HINT.state });
      field(box, "Output widths", vecText(b.output_widths || []), (s) => { const v = parseVec(s); mutate(() => setOrDelete(b, "output_widths", v)); }, { placeholder: "1 each", hint: "elements of each output, e.g. 1 3" });
      field(box, "ts", b.ts ?? "", (s) => { const v = s.trim() === "" ? undefined : orExpr(parseNum)(s); if (typeof v === "number" && !(v > 0)) throw new Error("must be > 0"); mutate(() => setOrDelete(b, "ts", v)); },
        { placeholder: "continuous", hint: PARAM_HINT.script_ts });
      if (b.ts !== undefined) offsetField(box, b);
      return;
    }
    field(box, "Events", eventsText(b.events), (s) => { const v = parseEvents(s); mutate(() => { setOrDelete(b, "events", v); prune(d); }); }, { hint: PARAM_HINT.events });
    field(box, "Variables", assignText(b.variables), (s) => { const v = parseAssign(s, false); mutate(() => setOrDelete(b, "variables", v)); }, { textarea: 2, hint: PARAM_HINT.variables + "; a vector such as [0 0 0] makes a vector variable" });
    field(box, "Parameters", assignText(b.params), (s) => { const v = parseAssign(s, false); mutate(() => setOrDelete(b, "params", v)); }, { textarea: 2, hint: PARAM_HINT.params });
    chartSettings(box, b, d);
  }
  /** A chart's (or a graphical function's: no diagram `d`) inputs or outputs: names,
   *  `name[3]` for a vector of 3 (kept in `sizes`). */
  function sizedNames(box, b, d, k, label, need = false) {
    const text = (b[k] || []).map((n) => (b.sizes?.[n] > 1 ? `${n}[${b.sizes[n]}]` : n)).join(", ");
    field(box, label, text, (s) => {
      const list = s.split(/[\s,]+/).filter(Boolean).map((x) => {
        const m = x.match(/^([A-Za-z]\w*)(?:\[(\d+)\])?$/);
        if (!m || !isName(m[1])) throw new Error(`\`${x}\`: write a name, or name[n] for a vector of n`);
        if (m[2] !== undefined && !(+m[2] >= 1)) throw new Error(`\`${x}\`: a vector has at least 1 element`);
        return [m[1], m[2] ? +m[2] : 1];
      });
      if (new Set(list.map((x) => x[0])).size !== list.length) throw new Error("names must be distinct");
      if (need && !list.length) throw new Error("at least one output");
      mutate(() => {
        b[k] = list.map((x) => x[0]);
        const other = k === "inputs" ? b.outputs || [] : b.inputs || [];
        const sizes = Object.fromEntries(Object.entries(b.sizes || {}).filter(([n]) => other.includes(n)));
        for (const [n, w] of list) if (w > 1) sizes[n] = w;
        setOrDelete(b, "sizes", Object.keys(sizes).length ? sizes : undefined);
        if (d) prune(d);
      });
    }, { hint: "comma-separated; name[3] makes a vector of 3, indexed as name(k) in the code" });
  }
  /** A truth table: its inputs and outputs, then the grid of conditions, decisions and actions. */
  /** The same for a state transition table, with its own grid (`grid`). */
  function truthTableProps(box, b, d, grid = TT.truthTableEditor) {
    const nm = (k, label) => field(box, label, (b[k] || []).join(", "), (s) => { const v = names(s); mutate(() => { b[k] = v; prune(d); }); });
    nm("inputs", "Inputs (names)");
    nm("outputs", "Outputs (names)");
    if (b.type === "state_table") {
      field(box, "Events", eventsText(b.events), (s) => { const v = parseEvents(s); mutate(() => { setOrDelete(b, "events", v); prune(d); }); }, { hint: PARAM_HINT.events });
    }
    grid(box, b, { el, mutate });
    field(box, "Parameters", assignText(b.params), (s) => { const v = parseAssign(s, true); mutate(() => setOrDelete(b, "params", v)); }, { textarea: 2, hint: PARAM_HINT.params });
    field(box, "ts", b.ts ?? "", (s) => { const v = s.trim() === "" ? undefined : orExpr(parseNum)(s); if (typeof v === "number" && !(v > 0)) throw new Error("must be > 0"); mutate(() => setOrDelete(b, "ts", v)); },
      { placeholder: "dt", hint: "how often it runs (s); its outputs hold in between" });
    offsetField(box, b);
  }
  /** Settings of a whole chart: the top-level states, the state output, exact triggers. */
  function chartSettings(box, b, d) {
    const top = (b.states || []).filter((x) => !x.parent);
    const states = top.map((x) => [x.name, x.name]);
    field(box, "Top-level states", b.parallel ? "parallel" : "exclusive", (v) => mutate(() => setOrDelete(b, "parallel", v === "parallel" ? true : undefined)),
      { options: [["exclusive", "exclusive: one active at a time"], ["parallel", "parallel: all active together"]] });
    if (!b.parallel) field(box, "Initial state", b.initial || (states[0] || [""])[0], (v) => mutate(() => { if (v === (top[0] || {}).name) delete b.initial; else b.initial = v; }),
      { options: [...states, ...(b.junctions || []).map((j) => [j.name, `junction ${j.name}: its segments pick the state`])] });
    field(box, "State output", b.state_output ? "yes" : "no", (v) => mutate(() => { setOrDelete(b, "state_output", v === "yes" ? true : undefined); prune(d); }),
      { options: [["no", "no"], ["yes", "yes: an output with the innermost active state's number"]] });
    field(box, "Exact triggers", b.exact ? "yes" : "no", (v) => mutate(() => setOrDelete(b, "exact", v === "yes" ? true : undefined)),
      { options: [["no", "no: events and guards are sampled every Ts"], ["yes", "yes: also run when an event, a guard or a timer fires"]],
        hint: "With yes, the solver locates the instant an input event crosses zero, a guard on the inputs becomes true or an after/every time is reached, and the chart runs then (adaptive solvers exactly; fixed-step solvers at the next step)." });
  }

  function parseNum(s) {
    const v = Number(s.trim());
    if (s.trim() === "" || !Number.isFinite(v)) throw new Error("not a number");
    return v;
  }

  function field(box, label, value, apply, opts = {}) {
    el("label", {}, box, label);
    let input;
    if (opts.options) {
      input = el("select", {}, box);
      for (const [v, t] of opts.options) { const o = el("option", { value: v }, input, t); if (String(value ?? "") === v) o.selected = true; }
    } else if (opts.textarea) {
      input = el("textarea", { spellcheck: "false", rows: String(opts.textarea) }, box);
      input.value = value ?? "";
      if (opts.placeholder) input.placeholder = opts.placeholder;
    } else {
      input = el("input", { type: "text", spellcheck: "false", value: value ?? "" }, box);
      if (opts.placeholder) input.placeholder = opts.placeholder;
    }
    if (opts.hint) el("div", { class: "hint" }, box, opts.hint);
    input.addEventListener("change", () => {
      try {
        apply(input.value);
        input.classList.remove("bad");
      } catch (e) {
        input.classList.add("bad");
        input.title = e.message;
      }
    });
    return input;
  }

  function setSnap(on) {
    snapOn = on;
    try { localStorage.setItem("numera.snapToGrid", on ? "1" : "0"); } catch {}
    const btn = st.root?.querySelector('[data-act="snap"]');
    if (btn) { btn.setAttribute("aria-pressed", String(on)); btn.classList.toggle("on", on); }
    if (on && st.model && isOpen()) renderDiagram();
  }
  function mutate(fn) {
    snapshot();
    // the formats of fixed-point subsystems no longer fit the model
    st.fixed = null;
    // blocks added or turned land with their ports on the grid
    const shape = (b) => `${b.rotation || 0}|${b.size || ""}|${b.shape || ""}|${b.type}`;
    const was = new Map((st.chart ? [] : diagram().blocks).map((b) => [b, shape(b)]));
    fn();
    if (snapOn && !st.chart && isOpen()) snapBlocks(diagram(), (b) => was.get(b) !== shape(b));
    setDirty(true);
    render();
  }

  // ------------------------------------------------------------ conditional subsystems, buses
  const COND_KEYS = ["control", "trigger", "reset_states", "reset_outputs", "initial_outputs", "conditions", "cases", "names", "select", "bus_type", "nonvirtual"];
  /** The bus type of a bus creator, an inport or an outport (and whether a bus creator's bus is nonvirtual). */
  function busTypeProps(box, b, d) {
    const types = Object.keys(st.model.bus_types || {});
    if (!types.length && !b.bus_type) return;
    const what = b.type === "bus_creator" ? "makes a bus of this type: its inputs in the type's order" : b.type === "inport" && !st.stack.length ? "receives a (nonvirtual) bus of this type: a C struct in the generated code" : "checks that its bus is of this type";
    field(box, "Bus type", b.bus_type || "", (v) => mutate(() => {
      setOrDelete(b, "bus_type", v || undefined);
      if (b.type === "bus_creator" && v) { b.inputs = (st.model.bus_types[v] || []).length || b.inputs; delete b.names; prune(d); }
      if (!v) delete b.nonvirtual;
    }), { options: [["", "none"], ...[...new Set([...types, ...(b.bus_type ? [b.bus_type] : [])])].map((t) => [t, t])], hint: b.bus_type ? `It ${what}. Edit the types in the model's settings.` : "Define bus types in the model's settings (click the background)." });
    if (b.type === "bus_creator" && b.bus_type) {
      field(box, "Bus", b.nonvirtual ? "nonvirtual" : "virtual", (v) => mutate(() => setOrDelete(b, "nonvirtual", v === "nonvirtual" || undefined)), {
        options: [["virtual", "virtual: a bundle of wires"], ["nonvirtual", "nonvirtual: one value of the type, a C struct at the model's ports"]],
      });
    }
  }
  /** The kind of a (conditional) subsystem, its trigger and what it does while it does not run. */
  function condProps(box, b, d) {
    field(box, "Runs", b.control || "", (v) => mutate(() => {
      setOrDelete(b, "control", v || undefined);
      if (v === "triggered" || v === "enabled_triggered") b.trigger = b.trigger || "rising";
      else delete b.trigger;
      if (!v || v === "triggered") delete b.reset_states;
      if (!v) { delete b.reset_outputs; delete b.initial_outputs; }
      prune(d);
    }), {
      options: [["", "always (plain subsystem)"], ["enabled", "while enabled (en > 0)"], ["triggered", "at trigger events"], ["enabled_triggered", "at trigger events while enabled"], ["action", "when chosen by an if or switch case block"]],
      hint: b.control ? "The control ports are on the top edge." : undefined,
    });
    if (!b.control) return;
    if (b.control.includes("trig")) {
      field(box, "Trigger", b.trigger || "rising", (v) => mutate(() => (b.trigger = v)), {
        options: [["rising", "rising edge ↑"], ["falling", "falling edge ↓"], ["either", "either edge ↕"], ["function_call", "function call: each change (a chart's output event)"]],
        hint: "An edge is a zero crossing of the trigger signal; a function call runs once each time the signal changes, such as the count of a state machine's output event.",
      });
    }
    if (b.control !== "triggered") {
      field(box, "States when it runs again", b.reset_states ? "reset" : "held", (v) => mutate(() => setOrDelete(b, "reset_states", v === "reset" || undefined)), {
        options: [["held", "held (continue)"], ["reset", "reset to their initial values"]],
      });
    }
    field(box, "Outputs when not running", b.reset_outputs ? "reset" : "held", (v) => mutate(() => setOrDelete(b, "reset_outputs", v === "reset" || undefined)), {
      options: [["held", "held at their last value"], ["reset", "reset to the initial outputs"]],
    });
    field(box, "Initial outputs", vecText(b.initial_outputs ?? []), (s) => {
      const v = s.trim() ? parseVec(s) : [];
      mutate(() => setOrDelete(b, "initial_outputs", v));
    }, { placeholder: "0", hint: "one value per outport, or one for all: the outputs before the first run (and while not running, if reset)" });
  }
  // ------------------------------------------------------------ controls (knob, slider, toggle, push button)
  // Set in the diagram or from the dashboard. While a real-time run is under way the value goes
  // to it at once (the kernel's live_set; without it, as a parameter change).
  let noSetCall = false;
  const flatId = (b) => [...st.stack, b.id].join("__");
  /** Turn, slide or press control `b` (found by its flattened id `flat`) to `v`; `phase` is
   *  "start" | "move" | "end", one undo step from start to end. */
  function setControl(flat, b, v, phase) {
    let model = null;
    if (b.type === "knob" || b.type === "slider") {
      const lo = Number(b.min ?? 0), hi = Number(b.max ?? 1), step = Number(b.step ?? 0);
      v = Math.min(hi, Math.max(lo, v));
      if (step > 0) v = Math.min(hi, lo + Math.round((v - lo) / step) * step);
      v = +v.toPrecision(12);
      model = v;
    } else if (b.type === "toggle") model = !!v;
    if (phase === "start" && model !== null) snapshot();
    if (model !== null && b.value !== model) {
      b.value = model;
      st.fixed = null;
    }
    if (b.type === "push_button") { st.held ??= new Set(); if (v) st.held.add(flat); else st.held.delete(flat); }
    // the runner takes a position (clamped, rounded to step) or a state (anything but 0: on)
    const out = b.type === "toggle" ? model : b.type === "push_button" ? (v ? 1 : 0) : v;
    if (st.job && st.jobRealtime) {
      if (!noSetCall) {
        call("live_set", { job: st.job, block: flat, value: out }).catch((err) => {
          if (/unknown command|not a command|no command/i.test(String(err))) { noSetCall = true; rtSync(); }
        });
      } else rtSync();
    }
    if (st.mode !== "dash") renderDiagram();
    dash?.refresh();
    if (phase === "end") { if (model !== null) setDirty(true); renderProps(); }
  }
  /** Does the model read or write a connection through live blocks? (CAN and serial: busConnections) */
  function usesConnections(d) {
    return (d.blocks || []).some((b) => LIVE_BLOCKS.has(b.type) || (b.type === "subsystem" && usesConnections(b)));
  }
  /** A drag, click or hold on a control's picture in the diagram. */
  function ctlPointer(e, b) {
    e.preventDefault();
    e.stopPropagation();
    const flat = flatId(b);
    if (b.type === "toggle") { setControl(flat, b, !b.value, "start"); setControl(flat, b, b.value, "end"); return; }
    if (b.type === "push_button") {
      setControl(flat, b, 1, "start");
      const up = () => { window.removeEventListener("pointerup", up, true); window.removeEventListener("pointercancel", up, true); setControl(flat, b, 0, "end"); };
      window.addEventListener("pointerup", up, true);
      window.addEventListener("pointercancel", up, true);
      return;
    }
    const lo = Number(b.min ?? 0), hi = Number(b.max ?? 1);
    const v0 = Number(b.value ?? lo), x0 = e.clientX, y0 = e.clientY;
    setControl(flat, b, v0, "start");
    const move = (ev) => {
      // the whole range in 150 px: up or right turns it up
      const d = b.type === "slider" ? ev.clientX - x0 : y0 - ev.clientY + (ev.clientX - x0) * 0.25;
      setControl(flat, b, v0 + (d / 150) * (hi - lo), "move");
    };
    const up = () => {
      window.removeEventListener("pointermove", move, true);
      window.removeEventListener("pointerup", up, true);
      window.removeEventListener("pointercancel", up, true);
      setControl(flat, b, Number(b.value), "end");
    };
    window.addEventListener("pointermove", move, true);
    window.addEventListener("pointerup", up, true);
    window.addEventListener("pointercancel", up, true);
  }

  // ------------------------------------------------------------ live blocks
  // live_in and live_out name a connection stored on this computer (connections.js, the
  // kernel's connections.rs); the model holds the name only, never an address or password.
  const LIVE_BLOCKS = new Set(["live_in", "live_out"]);
  const LIVE_KEYS = ["connection", "topic", "field", "timeout", "period", "qos", "retain", "method", "safe"];
  /** Fill a block's "In this run" line from the newest live state; hidden when there is none. */
  function liveLine(line, b) {
    const state = liveState(b);
    line.className = `hint me-live-state ${state?.state || ""}`;
    line.classList.toggle("hidden", !state);
    line.textContent = state ? `In this run: ${LIVE_STATE[state.state] || state.state}${state.message ? ` — ${state.message}` : ""}` : "";
  }
  const LIVE_STATE = { on: "live", error: "error", off: "not live in this run (simulated)" };
  /** The state of a live block in the run under way or the last one, or null: the poll's
   *  `realtime.live` is a list of `{ block, connection, input, state: on | off | error, message }`. */
  const liveState = (b) => {
    const list = (st.job && st.liveList) || st.result?.realtime?.live;
    const id = [...st.stack, b.id].join("__");
    return Array.isArray(list) ? list.find((x) => x.block === id) || null : null;
  };
  function liveProps(box, b) {
    const isIn = b.type === "live_in";
    const conn = field(box, "Connection", b.connection || "", (v) => mutate(() => (b.connection = v)), {
      options: [[b.connection || "", b.connection || "(choose a connection)"]],
      hint: "A connection stored on this computer, by its name: the model keeps only the name, so it can be shared without addresses or passwords.",
    });
    // the stored connections, once the kernel answers
    call("connections", {}).then((r) => {
      const names = (r?.connections || []).map((c) => [c.name, `${c.name} (${c.kind}${c.address ? `, ${c.address}` : ""})`]);
      if (b.connection === "loopback" || !names.length) names.unshift(["loopback", "loopback (no network: what is sent is read back)"]);
      if (b.connection && !names.some(([n]) => n === b.connection)) names.push([b.connection, `${b.connection} (not on this computer)`]);
      conn.innerHTML = "";
      if (!b.connection) el("option", { value: "" }, conn, "(choose a connection)");
      for (const [v, t] of names) el("option", { value: v, ...(v === b.connection ? { selected: "" } : {}) }, conn, t);
    }).catch(() => {});
    const row = el("div", { class: "row" }, box);
    el("button", { type: "button", onclick: async () => {
      const name = await window.NumeraConnections?.open({ pick: true });
      if (name) mutate(() => (b.connection = name));
    }, title: "Add, change, test or choose connections" }, row, "Connections…");
    // kept up to date during the run by liveLine(), without redrawing the panel
    liveLine(el("div", { class: "hint me-live-state", "data-live": b.id }, box), b);
    field(box, "Topic or path", b.topic || "", (v) => mutate(() => setOrDelete(b, "topic", v.trim() || undefined)), {
      placeholder: isIn ? "home/room/temp" : "home/heater/set", hint: "The MQTT topic, or the path after an HTTP connection's address.",
    });
    field(box, "Field", b.field || "", (v) => mutate(() => setOrDelete(b, "field", v.trim() || undefined)), {
      placeholder: "the whole message", hint: isIn ? "In a JSON message: the value to take, such as temp or sensors.0.value." : "Sends {\"field\": value} instead of a plain number.",
    });
    const optNum = (key, label, hint, placeholder) => field(box, label, b[key] ?? "", (v) => {
      const n = v.trim() === "" ? undefined : parseNum(v);
      if (n !== undefined && !(n > 0)) throw new Error("must be > 0");
      mutate(() => setOrDelete(b, key, n));
    }, { placeholder, hint });
    if (isIn) {
      optNum("timeout", "Timeout (s)", "With status outputs: late is 1 when no value came for this long.", "never");
      optNum("period", "Poll every (s)", "For HTTP: how often to ask.", "the connection's");
    } else {
      optNum("period", "Send every (s)", "Empty: send when the value changes.", "on change");
      field(box, "Safe value", b.safe == null ? "" : vecText(b.safe), (v) => { const x = v.trim() === "" ? undefined : parseVec(v); mutate(() => setOrDelete(b, "safe", x && x.length === 1 ? x[0] : x)); },
        { placeholder: "none", hint: "Sent once when the run stops, ends or fails: a heater off, a motor stopped." });
      field(box, "Retain (MQTT)", b.retain ? "yes" : "no", (v) => mutate(() => setOrDelete(b, "retain", v === "yes" || undefined)), { options: [["no", "no"], ["yes", "yes"]] });
      field(box, "Method (HTTP)", b.method || "POST", (v) => mutate(() => setOrDelete(b, "method", v === "POST" ? undefined : v)), { options: [["POST", "POST"], ["PUT", "PUT"]] });
    }
    field(box, "QoS (MQTT)", String(b.qos ?? 0), (v) => mutate(() => setOrDelete(b, "qos", v === "1" ? 1 : undefined)), { options: [["0", "0: at most once"], ["1", "1: at least once"]] });
  }

  /** Fixed point: the subsystem runs in integers in the generated C, with a format per signal from a simulation. */
  function fixedProps(box, b) {
    const fx = b.fixed_point;
    field(box, "Arithmetic in C", fx ? String(fx.word || 16) : "", (v) => mutate(() => setOrDelete(b, "fixed_point", v ? { ...(b.fixed_point || {}), word: Number(v) } : undefined)), {
      options: [["", "floating point"], ...[8, 16, 24, 32].map((w) => [String(w), `fixed point, ${w}-bit words`])],
      hint: fx
        ? "Integers only, for chips without a floating-point unit (the Pico): each signal gets a Q format from its range in a simulation of the model, with 25 % to spare; results are rounded and saturated. With live tuning the board turns each new value into an integer; a value beyond its signal's format saturates."
        : undefined,
    });
    if (!fx) return;
    const box2 = el("div", { class: "me-fx" }, box);
    const info = st.fixed?.[b.id];
    const btn = el("button", { type: "button" }, box2, info ? "Simulate again" : "Show the formats");
    btn.addEventListener("click", () => loadFixed());
    if (st.fixedError) el("div", { class: "hint bad" }, box2, st.fixedError);
    if (!info) return;
    el("div", { class: "hint" }, box2, "On the wires inside the subsystem too. Value = raw / 2^fraction bits. Give a signal its own word or fraction bits where its range in the simulation is not what the board sees (an integrator that winds up further, a gain that is tuned).");
    const t = el("table", {}, box2);
    const head = el("tr", {}, t);
    for (const [h, title] of [["signal", "and its range in the simulation"], ["format", ""], ["word", "its own word: bits with the sign"], ["frac", "its own fraction bits (empty: from its range)"]]) el("th", title ? { title } : {}, head, h);
    const given = fx.signals || {};
    // a signal's own word or fraction bits ("" or null: from the subsystem and the range)
    const setOwn = (name, key, v) => {
      mutate(() => {
        const all = { ...(b.fixed_point.signals || {}) };
        const one = { ...(all[name] || {}) };
        if (v === "" || v == null) delete one[key];
        else one[key] = v;
        if (Object.keys(one).length) all[name] = one;
        else delete all[name];
        b.fixed_point = { ...b.fixed_point };
        if (Object.keys(all).length) b.fixed_point.signals = all;
        else delete b.fixed_point.signals;
      });
      loadFixed();
    };
    // a bus: a row for each element (`d.a`), in its own format
    const rows = info.signals.flatMap((s) => (s.elements?.length ? s.elements.map((e) => ({ ...e, width: 1 })) : [s]));
    for (const s of rows) {
      const own = given[s.name] || {};
      const r = el("tr", { class: own.word != null || own.frac != null ? "own" : "" }, t);
      const name = el("td", {}, r, s.name + (s.width > 1 ? ` (×${s.width})` : ""));
      el("div", { class: "range" }, name, `${shortNum(s.range[0])} … ${shortNum(s.range[1])}`);
      el("td", {}, r, s.q);
      const sel = el("select", { "aria-label": `word of ${s.name}` }, el("td", {}, r));
      for (const [v, text] of [["", "—"], ...[8, 16, 24, 32].map((w) => [String(w), String(w)])]) el("option", { value: v }, sel, text);
      sel.value = own.word != null ? String(own.word) : "";
      sel.addEventListener("change", () => setOwn(s.name, "word", sel.value ? Number(sel.value) : null));
      const inp = el("input", { type: "number", step: "1", min: "-64", max: "96", placeholder: String(s.frac), "aria-label": `fraction bits of ${s.name}` }, el("td", {}, r));
      inp.value = own.frac != null ? String(own.frac) : "";
      inp.addEventListener("change", () => {
        const v = inp.value.trim();
        if (v && !(Number.isInteger(Number(v)) && Number(v) >= -64 && Number(v) <= 96)) {
          inp.value = own.frac != null ? String(own.frac) : "";
          return;
        }
        setOwn(s.name, "frac", v ? Number(v) : null);
      });
    }
  }
  const shortNum = (v) => (Math.abs(v) < 1e-12 ? "0" : Number(v.toPrecision(4)).toString());
  /** The formats of the fixed-point subsystems, from a simulation of the model. */
  async function loadFixed() {
    if (!(await allowRun(st))) return;
    try {
      const r = await call("fixed_formats", { model: st.model });
      st.fixed = Object.fromEntries(r.subsystems.map((s) => [s.subsystem, s]));
      st.fixedError = null;
    } catch (e) {
      st.fixed = null;
      st.fixedError = String(e);
    }
    render();
  }
  /** Inside a fixed-point subsystem whose formats are known: its formats by block, relative to the diagram shown. */
  function fixedHere() {
    const info = st.stack.length && st.fixed?.[st.stack[0]];
    if (!info) return null;
    const path = st.stack.slice(1).join("/");
    const m = new Map();
    for (const s of info.signals) {
      if (path && !s.name.startsWith(path + "/")) continue;
      // a bus shows each element's format
      const q = s.elements?.length ? s.elements.map((e) => e.q).join(", ") : s.q + (s.width > 1 ? ` ×${s.width}` : "");
      m.set(path ? s.name.slice(path.length + 1) : s.name, q);
    }
    return m;
  }

  /** The lists of the if, switch case and bus blocks: one entry per line. */
  function routeProps(box, b, d) {
    const lines = (s) => s.split(/\n/).map((x) => x.trim()).filter(Boolean);
    if (b.type === "if") {
      field(box, "Conditions", (b.conditions || []).join("\n"), (s) => {
        const v = lines(s);
        if (!v.length) throw new Error("at least one condition");
        mutate(() => { b.conditions = v; prune(d); });
      }, { textarea: 3, hint: "one per line: if, elseif, … — expressions of u1, u2, … such as u1 > 0 && u2 <= 3 (also ~= ! || abs min max floor round). Each has an output; else is the last." });
    } else if (b.type === "switch_case") {
      field(box, "Cases", (b.cases || []).map((c) => (Array.isArray(c) ? c.join(" ") : String(c))).join("\n"), (s) => {
        const v = lines(s).map((l) => { const r = parseVec(l); if (!r.length || r.some((x) => !Number.isInteger(x))) throw new Error("whole numbers"); return r.length === 1 ? r[0] : r; });
        if (!v.length) throw new Error("at least one case");
        mutate(() => { b.cases = v; prune(d); });
      }, { textarea: 3, hint: "one case per line: a whole number, or several such as 1 2; the input is truncated to a whole number. Each case has an output; default is the last." });
    } else if (b.type === "bus_creator") {
      field(box, "Element names", (b.names || []).join(", "), (s) => {
        const v = s.split(/[\s,]+/).filter(Boolean);
        if (v.some((x) => !/^[A-Za-z_][A-Za-z0-9_]*$/.test(x))) throw new Error("names: letters, digits and _");
        if (new Set(v).size !== v.length) throw new Error("the names must differ");
        mutate(() => setOrDelete(b, "names", v));
      }, { placeholder: "the source blocks' names", hint: "one per input, in order; an empty list names each element after the block it comes from. A bus as input becomes a nested bus." });
    } else if (b.type === "bus_selector") {
      field(box, "Elements", (b.select || []).join("\n"), (s) => {
        const v = lines(s);
        if (!v.length) throw new Error("at least one element");
        if (v.some((x) => !/^[A-Za-z_][A-Za-z0-9_]*(\.[A-Za-z_][A-Za-z0-9_]*)*$/.test(x))) throw new Error("names such as speed or motion.pos");
        mutate(() => { b.select = v; prune(d); });
      }, { textarea: 3, hint: "one per line, an output each; an element of a nested bus as motion.pos" + (st.busNames?.length ? ". This model's bus elements: " + st.busNames.join(", ") : "") });
    }
  }

  function renderProps() {
    const box = st.root.querySelector(".me-props");
    box.innerHTML = "";
    if (st.mode === "dash") return renderDashProps(box);
    if (st.chart) return renderChartProps(box);
    const d = diagram();
    if (selIds().length > 1) {
      const n = selIds().length;
      el("h3", {}, box, `${n} blocks selected`);
      el("div", { class: "hint" }, box, "Drag one to move them all. Ctrl/⌘ C copies them with the wires between them, Ctrl/⌘ X cuts, Ctrl/⌘ V pastes (also inside a subsystem or in another tab), Ctrl/⌘ D duplicates, Ctrl/⌘ G makes them a subsystem, R turns them, Delete removes them. Shift or Ctrl/⌘ click adds or removes a block; Shift drag on the background draws a selection box.");
      const row = el("div", { class: "row" }, box);
      el("button", { onclick: () => groupSelection(), title: "Put the selected blocks in a subsystem; wires that cross its edge get inports and outports, physical links connection ports (Ctrl/⌘ G)" }, row, "Make subsystem");
      el("button", { onclick: () => { const sub = groupSelection(); if (sub) saveAsLibraryBlock(sub); }, title: "Put the selected blocks in a subsystem and save it as a block of a block library" }, row, "Save as library block…");
      return;
    }
    if (st.sel && st.sel.kind === "block") {
      const b = blockById(st.sel.id);
      if (!b) { st.sel = null; return renderProps(); }
      const h = el("h3", {}, box, b.id);
      el("span", { class: "type" }, h, blockLabel(b));
      field(box, "Name", b.id, (v) => {
        v = v.trim();
        if (!/^[A-Za-z_][A-Za-z0-9_]*$/.test(v)) throw new Error("letters, digits and _ only, not starting with a digit");
        if (v !== b.id && d.blocks.some((x) => x.id === v)) throw new Error("name already used");
        if (v.includes("__")) throw new Error("double underscores are reserved for subsystem paths");
        mutate(() => { renameBlock(d, b.id, v); b.id = v; st.sel.id = v; });
      });
      if (b.type === "library_block") return libraryProps(box, b, d);
      if (isComp(b)) return componentProps(box, b);
      if (b.type === "truth_table") return truthTableProps(box, b, d);
      if (b.type === "state_table") return truthTableProps(box, b, d, TT.stateTableEditor);
      if (b.type === "script" || b.type === "chart") userProps(box, b, d);
      if (b.type === "fmu") return fmuProps(box, b);
      if (b.type in PIN_USE) { if (!boards) loadBoards(); pinField(box, b, "pin", b.type === "encoder" ? "Pin A" : "Pin"); }
      if (b.type === "encoder") {
        pinField(box, b, "pin_b", "Pin B");
        pinField(box, b, "index", "Index pin", "digital", "none");
        if (b.index) field(box, "Index pulse", b.index_mode || "reset", (v) => mutate(() => { if (v === "reset") delete b.index_mode; else b.index_mode = v; }), { options: OPTIONS.index_mode });
      }
      if (b.type.startsWith("serial_")) serialProps(box, b, d);
      if (b.type.startsWith("can_")) canProps(box, b, d);
      if (b.type.startsWith("i2c_") || b.type.startsWith("spi_")) busProps(box, b, d);
      if (b.type === "subsystem") condProps(box, b, d);
      if (b.type === "subsystem" && !b.control && !st.stack.length) fixedProps(box, b);
      if (["if", "switch_case", "bus_creator", "bus_selector"].includes(b.type)) routeProps(box, b, d);
      if (["bus_creator", "inport", "outport"].includes(b.type)) busTypeProps(box, b, d);
      if (LIVE_BLOCKS.has(b.type)) liveProps(box, b);
      // edited above
      const own = new Set([...(b.type === "led" ? ["colors"] : []), "reset", "fixed_point", ...COND_KEYS,
        ...(b.type === "random_number" ? (b.distribution === "uniform" ? ["mean", "variance"] : ["min", "max"]) : []), "pin", "pin_b", "index", "index_mode", "message", "signals", "address", "register", "cs", "command", "setup", "bytes",
        ...(b.type.endsWith("_transmit") || b.type.endsWith("_write") ? ["period", "bytes"] : []),
        ...(LIVE_BLOCKS.has(b.type) ? LIVE_KEYS : []), ...(b.type === "can_transmit" || b.type === "serial_transmit" ? ["safe"] : []), "unit"]);
      const keys = b.type === "script" || b.type === "chart" ? [] : Object.keys(DEFAULTS[b.type] || {}).filter((k) => k !== "blocks" && k !== "connections");
      if (b.type !== "script" && b.type !== "chart") for (const k of Object.keys(b)) if (!["id", "pos", "size", "type", "blocks", "connections", "links", "notes", "ts", "ts_offset", "reset", "shape", "second_in", "rotation"].includes(k) && !keys.includes(k)) keys.push(k);
      for (const k of keys.filter((k) => !own.has(k))) {
        const def = DEFAULTS[b.type]?.[k];
        const val = b[k] ?? def;
        const opts = OPTIONS[`${b.type}.${k}`] || OPTIONS[k];
        if (typeof def === "boolean") {
          const label = k === "sim_input" ? "simulation input" : k === "adc" ? "model the converter (ADC)" : k;
          field(box, label, val ? "yes" : "no", (v) => mutate(() => { b[k] = v === "yes"; prune(d); }), { options: [["no", "no"], ["yes", "yes"]], hint: PARAM_HINT[`${b.type}.${k}`] || PARAM_HINT[k] });
        } else if (opts) {
          field(box, k, val, (v) => mutate(() => { b[k] = v; if (k === "style" && b.type === "led") b.colors = [...LED_COLORS[v === "levels" ? "levels" : "onoff"]]; prune(d); }), { options: opts, hint: PARAM_HINT[`${b.type}.${k}`] || PARAM_HINT[k] });
        } else if (isVals(b, k)) {
          field(box, k, vecText(val), (s) => {
            const v = orExpr((x) => { const r = parseVec(x); if (!r.length) throw new Error("not a number"); return r; })(s);
            mutate(() => (b[k] = Array.isArray(v) && v.length === 1 ? v[0] : v));
          }, { hint: PARAM_HINT[`${b.type}.${k}`] || PARAM_HINT[k] || PARAM_HINT.expr });
        } else if (b.type === "signal_builder" && k === "values") {
          field(box, k, vecText(val), (s) => { const m = orExpr((x) => (x.includes(";") ? parseMat(x) : parseVec(x)))(s); mutate(() => (b[k] = m)); },
            { hint: PARAM_HINT[`${b.type}.${k}`] });
        } else if (b.type === "derivative" && k === "c") {
          field(box, k, val ?? "", (s) => { const v = s.trim() === "" ? undefined : parseNum(s); if (v !== undefined && !(v > 0)) throw new Error("must be > 0"); mutate(() => setOrDelete(b, "c", v)); },
            { placeholder: "none", hint: PARAM_HINT["derivative.c"] });
        } else if (b.type === "pde2d" && PDE2D_SETS.has(k)) {
          // sets of edge or face numbers, one per input or output: "4; 1 3" (rows may differ in length)
          field(box, k, Array.isArray(val) ? val.map((x) => [].concat(x).join(" ")).join("; ") : String(val ?? ""), (s) => {
            const v = orExpr((x) => x.split(";").map((r) => r.trim()).filter(Boolean).map((r) => { const n = parseVec(r); if (!n.length || n.some((y) => !Number.isInteger(y) || y < 1)) throw new Error("edge and face numbers are whole numbers from 1"); return n; }))(s);
            mutate(() => (b[k] = v));
          }, { placeholder: "none", hint: PARAM_HINT[`pde2d.${k}`] });
        } else if (b.type === "pde2d" && k === "output_points") {
          field(box, k, vecText(val), (s) => {
            const v = s.trim() === "" ? [] : orExpr((x) => { const m = parseMat(x.includes(";") ? x : x + ";"); if (m.some((r) => r.length !== 2 && r.length !== 3)) throw new Error("x y (or x y z) per point"); return m; })(s);
            mutate(() => (b[k] = v));
          }, { placeholder: "none", hint: PARAM_HINT["pde2d.output_points"] });
        } else if (b.type === "pde2d" && (k === "input_equations" || k === "output_equations")) {
          // one equation number for all, or one per input or output
          field(box, k, vecText(val ?? 1), (s) => {
            const v = s.trim() === "" ? 1 : orExpr((x) => { const n = parseVec(x); if (n.some((y) => !Number.isInteger(y) || y < 1)) throw new Error("equation numbers are whole numbers from 1"); return n; })(s);
            mutate(() => (b[k] = Array.isArray(v) && v.length === 1 ? v[0] : v));
          }, { placeholder: "1", hint: PARAM_HINT[`pde2d.${k}`] });
        } else if (b.type === "state_space" && SS_MATS.has(k)) {
          // a number, a vector or rows separated by ;
          field(box, k, vecText(val), (s) => {
            const m = orExpr((x) => (x.includes(";") || k === "a" ? parseMat(x) : parseVec(x)))(s);
            mutate(() => (b[k] = Array.isArray(m) && !s.includes(";") && k !== "a" && m.length === 1 && k === "d" ? m[0] : m));
          }, { hint: k === "a" ? PARAM_HINT.a : "a vector, or rows separated by ; for several inputs or outputs" });
        } else if (Array.isArray(def) && Array.isArray(def[0]) || Array.isArray(val) && Array.isArray(val[0])) {
          field(box, k, vecText(val), (s) => { const m = orExpr(parseMat)(s); mutate(() => (b[k] = m)); }, { hint: PARAM_HINT[k] });
        } else if (Array.isArray(def) || Array.isArray(val)) {
          field(box, k, vecText(val), (s) => { const v = orExpr(parseVec)(s); mutate(() => (b[k] = v)); }, { hint: PARAM_HINT[k] });
        } else if (b.type === "probe" && k === "signal") {
          // every variable of the components on this level, `C1.v`, `R1.p.v`
          const opts = [["", "— choose —"]];
          for (const x of diagram().blocks) {
            for (const v of (isComp(x) && comp(x)?.variables) || []) opts.push([`${x.id}.${v.name}`, `${x.id}.${v.name}${v.unit ? ` [${PH.showUnit(v.unit)}]` : ""}`]);
          }
          if (val && !opts.some((o) => o[0] === val)) opts.push([val, `${val} (not in this diagram)`]);
          field(box, "Variable", val, (s) => mutate(() => (b.signal = s)), { options: opts, hint: "The probe gives this variable of a physical component as a signal, for a scope or a controller." });
        } else if (typeof def === "string" || (typeof val === "string" && typeof def !== "number")) {
          field(box, k, val, (s) => { if (k === "signs" && !/^[+\-| ]+$/.test(s)) throw new Error("use + and -"); mutate(() => (b[k] = s.trim())); }, { hint: PARAM_HINT[`${b.type}.${k}`] || PARAM_HINT[k] });
        } else {
          const structural = k === "inputs" || k === "outputs";
          field(box, k, val, (s) => {
            const v = structural ? parseNum(s) : orExpr(parseNum)(s);
            if (structural && !(Number.isInteger(v) && v >= 1)) throw new Error("a whole number ≥ 1");
            mutate(() => { b[k] = v; prune(d); });
          }, { hint: PARAM_HINT[`${b.type}.${k}`] || PARAM_HINT[k] || (structural ? undefined : PARAM_HINT.expr) });
        }
      }
      if (DISCRETE.has(b.type)) {
        field(box, "ts", b.ts ?? "", (s) => { const v = s.trim() === "" ? undefined : parseNum(s); if (v !== undefined && !(v > 0)) throw new Error("must be > 0"); mutate(() => { if (v === undefined) delete b.ts; else b.ts = v; }); },
          { placeholder: `dt = ${st.model.dt}`, hint: PARAM_HINT.ts });
        offsetField(box, b);
      }
      if (b.type === "led") {
        field(box, "Colours", (b.colors?.length ? b.colors : LED_COLORS[b.style === "levels" ? "levels" : "onoff"]).join(" "), (s) => {
          const v = s.split(/[\s,]+/).filter(Boolean);
          if (v.some((c) => !/^(#[0-9a-fA-F]{3,8}|[a-zA-Z]+)$/.test(c))) throw new Error("colours such as #2fd15a or green");
          if (v.length < 2) throw new Error("at least two colours");
          mutate(() => (b.colors = v));
        }, { hint: b.style === "levels" ? "one for each value: 0 1 2 …" : "off, then on" });
      }
      field(box, "Rotation", String(rotOf(b)), (v) => mutate(() => { setOrDelete(b, "rotation", +v || undefined); delete b.size; }),
        { options: [["0", "0°"], ["90", "90° (inputs on top)"], ["180", "180° (inputs on the right)"], ["270", "270° (inputs below)"]], hint: "R turns the selected block a quarter turn, Shift R back" });
      if (ROUNDABLE.has(b.type)) {
        const shapes = [["rectangle", "rectangle"], ["circle", "circle"], ...(b.type === "gain" ? [["triangle", "triangle"]] : [])];
        field(box, "Shape", shapes.some(([v]) => v === b.shape) ? b.shape : "rectangle", (v) => mutate(() => { setOrDelete(b, "shape", v === "rectangle" ? undefined : v); delete b.size; }),
          { options: shapes, hint: b.type === "gain" && b.shape === "triangle" ? undefined : nInputs(b) > 3 ? "a circle takes at most 3 inputs" : "a circle takes its second and third inputs on the bottom and top" });
        if (b.shape === "circle" && nInputs(b) >= 2) {
          field(box, "Second input", b.second_in === "top" ? "top" : "bottom", (v) => mutate(() => setOrDelete(b, "second_in", v === "top" ? "top" : undefined)),
            { options: [["bottom", "on the bottom"], ["top", "on the top"]], hint: nInputs(b) === 3 ? "the third input takes the other side" : undefined });
        }
      }
      if (b.type === "derivative" && !("c" in b)) {
        field(box, "c", "", (s) => { const v = s.trim() === "" ? undefined : parseNum(s); if (v !== undefined && !(v > 0)) throw new Error("must be > 0"); mutate(() => setOrDelete(b, "c", v)); },
          { placeholder: "none", hint: PARAM_HINT["derivative.c"] });
      }
      if (isIntegrator(b)) {
        field(box, "reset", b.reset ?? "", (v) => mutate(() => { if (v) b.reset = v; else delete b.reset; }),
          { options: [["", "none"], ["rising", "rising"], ["falling", "falling"], ["either", "either"]], hint: PARAM_HINT.reset });
      }
      const row = el("div", { class: "row" }, box);
      if (b.type === "subsystem") {
        el("button", { onclick: () => enter(b.id) }, row, "Open subsystem");
        el("button", { onclick: () => expandSubsystem(b.id), title: "Put its blocks back in this diagram, in its place, the wires joined up (Ctrl/⌘ Shift G)" }, row, "Expand subsystem");
        el("button", { onclick: () => saveAsLibraryBlock(b), title: "Save this subsystem as a block of a block library, with parameters set on each instance" }, row, "Save as library block…");
      }
      if (!["subsystem", "inport", "outport"].includes(b.type)) {
        el("button", { onclick: () => { const sub = groupSelection(); if (sub) saveAsLibraryBlock(sub); }, title: "Put this block in a subsystem and save it as a block of a block library" }, row, "Save as library block…");
      }
      if (b.type === "chart") el("button", { onclick: () => enterChart(b.id) }, row, "Open chart");
      el("button", { onclick: () => deleteSelection(), title: "Delete (Del)" }, row, "Delete block");
      if (!st.chart && !isComp(b) && nOutputs(b) > 0) unitField(box, b, d, row);
      if (!st.chart && !isComp(b)) toDashboard(box, b, null);
      return;
    }
    if (st.sel && st.sel.kind === "wire") {
      const c = d.connections[st.sel.index];
      el("h3", {}, box, "Connection");
      el("div", { class: "info" }, box, `${c[0]} → ${c[1]}`);
      const sig = linSignal(c[0]);
      field(box, "Linearization point", linPoint(sig)?.type || "", (v) => setLinPoint(sig, v), {
        options: LIN_TYPES,
        hint: "Marks the signal for Linearize: inputs and outputs of the linear model; a loop point gives the loop transfer for margin.",
      });
      field(box, "Label", wireData(c)?.label || "", (v) => mutate(() => setWireData(c, "label", v.trim() ? v : undefined)), {
        placeholder: "e.g. speed [rad/s]",
        hint: "Shown on the wire. Drag a segment of the wire to route it your way.",
      });
      const row = el("div", { class: "row" }, box);
      if (wireData(c)?.points) el("button", { onclick: () => mutate(() => setWireData(c, "points", undefined)), title: "Forget the dragged route and route the wire automatically again" }, row, "Automatic route");
      row.appendChild(el("button", { onclick: () => deleteSelection() }, null, "Delete connection"));
      const src = parseEnd(c[0]), sb = blockById(src.id);
      const u = sb && unitsOf(sb)?.[(src.port || 1) - 1];
      if (u) el("div", { class: "hint" }, box, `Unit: ${u}`);
      if (sb && !st.chart) toDashboard(box, sb, src.port);
      return;
    }
    if (st.sel?.kind === "link" && d.links?.[st.sel.index]) {
      const [a, b] = d.links[st.sel.index];
      el("h3", {}, box, "Physical link");
      el("div", { class: "info" }, box, `${a} — ${b}`);
      const l = d.links[st.sel.index];
      el("div", { class: "hint" }, box, `Joins the two ports into one node: their ${LINK_RULE[portDomain(a)] || LINK_RULE.translational}. Drag from a port onto a link to join that node too. Drag a segment of the link to route it your way.`);
      const row = el("div", { class: "row" }, box);
      if (wireData(l)?.points) el("button", { onclick: () => mutate(() => setWireData(l, "points", undefined)), title: "Forget the dragged route and route the link automatically again" }, row, "Automatic route");
      row.appendChild(el("button", { onclick: () => deleteSelection(), title: "Delete (Del)" }, null, "Delete link"));
      return;
    }
    if (st.sel && st.sel.kind === "note") {
      const n = d.notes?.[st.sel.index];
      if (n) {
        el("h3", {}, box, "Text label");
        field(box, "Text", n.text || "", (v) => mutate(() => (n.text = v)), { textarea: 3 });
        field(box, "Size", n.size || "", (v) => mutate(() => setOrDelete(n, "size", v || undefined)), { options: NOTE_SIZES });
        el("div", { class: "hint" }, box, "Drag the label to move it. Double-click the background to add another one.");
        el("div", { class: "row" }, box).appendChild(el("button", { onclick: () => deleteSelection(), title: "Delete (Del)" }, null, "Delete label"));
        return;
      }
    }
    // model settings
    const m = st.model;
    const here = parentOf();
    const ownCopy = here && here.d.blocks.find((b) => b.id === here.id)?.type === "library_block";
    el("h3", {}, box, !st.stack.length ? "Model" : ownCopy ? `Library block ${here.id} (own copy)` : `Subsystem ${here.id}`);
    if (ownCopy) {
      el("div", { class: "info" }, box, "The link of this instance to its library is broken: this is its own copy of the block, and changes here stay in this model. Its parameters are those of the block's mask.");
    } else if (st.stack.length) {
      el("div", { class: "info" }, box, "Inport blocks are the subsystem's inputs and outport blocks its outputs, numbered in the order they were added. Connection port blocks are its physical ports: link to them here, and to the subsystem's port outside.");
    }
    field(box, "Model name", m.name, (v) => { if (!v.trim()) throw new Error("required"); mutate(() => (m.name = v.trim())); });
    field(box, "Solver", m.solver || "rk4", (v) => mutate(() => (m.solver = v)), {
      options: [["rk4", "RK4 (fixed step)"], ["euler", "Euler (fixed step)"], ["dopri45", "Dormand–Prince 4(5) (adaptive)"], ["rosenbrock", "Rosenbrock 2(3) (stiff, loose tol.)"], ["rodas4", "Rodas4 (stiff, tight tol.)"], ["ros2", "ROS2 (fixed step, stiff)"]],
      hint: "Code generation and real time need a fixed step: RK4, Euler or ROS2. ROS2 keeps stiff physical models stable at a large step.",
    });
    if (!st.stack.length && anyComp(m.blocks)) {
      field(box, "Physical start", m.steady_start ? "steady" : "start", (v) => mutate(() => setOrDelete(m, "steady_start", v === "steady" || undefined)), {
        options: [["start", "start values (capacitors at v0, masses at rest, …)"], ["steady", "steady state (all derivatives zero)"]],
        hint: "How the physical components start. Rodas4 suits most physical models: they are often stiff.",
      });
    }
    field(box, "Stop time t_end [s]", m.t_end, (s) => { const v = parseNum(s); if (v < 0) throw new Error("must be ≥ 0"); mutate(() => (m.t_end = v)); });
    const adaptive = ["dopri45", "ode45", "rosenbrock", "ode23s", "rodas4", "rodas"].includes(m.solver);
    field(box, adaptive ? "Output interval dt [s]" : "Step size dt [s]", m.dt ?? 0.001, (s) => { const v = parseNum(s); if (!(v > 0)) throw new Error("must be > 0"); mutate(() => (m.dt = v)); },
      { hint: "Also the default sample time of discrete blocks." });
    if (adaptive) {
      const opt = (k, label, def) => field(box, label, m[k] ?? "", (s) => { const v = s.trim() === "" ? undefined : parseNum(s); if (v !== undefined && !(v > 0)) throw new Error("must be > 0"); mutate(() => { if (v === undefined) delete m[k]; else m[k] = v; }); }, { placeholder: def });
      opt("rtol", "Relative tolerance rtol", "1e-6");
      opt("atol", "Absolute tolerance atol", "1e-8");
      opt("max_step", "Max step [s]", "t_end / 50");
      // record at given times instead of every dt (log-spaced output over many decades)
      field(box, "Output times [s]", PH.outputTimesText(m.output_times), (s) => {
        if (s.includes("…")) return; // the summary of a long list, unchanged
        const ts = PH.parseOutputTimes(s);
        if (ts.some((t) => t > m.t_end)) throw new Error("after the stop time");
        mutate(() => setOrDelete(m, "output_times", ts.length ? ts : undefined));
      }, { placeholder: "every dt", hint: "Record only at these times: numbers, or logspace(-5, 8, 40) for 40 times from 1e-5 to 1e8. Events are recorded too." });
    }
    if (!st.stack.length && m.mask) maskProps(box, m);
    if (!st.stack.length) {
      boardProps(box, m);
      field(box, "Init code", m.init || "", (s) => mutate(() => setOrDelete(m, "init", s.trim() ? s : undefined)), {
        textarea: 3, placeholder: "Kp = 2; tau = 0.5;",
        hint: "Runs in the workspace before each simulation: define the variables that parameters refer to.",
      });
      TT.busTypesEditor(box, m, { el, mutate });
    }
    const info = el("div", { class: "info" }, box, "");
    call("check_model", { model: st.model }).then(
      (r) => {
        // a structural check: init code and parameter expressions are evaluated only when the model runs
        info.textContent = r.states === undefined ? `${r.blocks} blocks after flattening`
          : `${r.blocks} blocks after flattening · ${r.states} continuous + ${r.discrete_states} discrete states · ${r.zero_crossings} zero crossings`;
        if (r.estimated?.length) el("div", { class: "muted" }, info, `${r.states === undefined ? "States" : "Counts are estimates"}: init code and parameter expressions run only when you simulate.`);
        if (r.target) el("div", {}, info, r.target);
        if (r.units && Object.values(r.units).some((us) => us.some(Boolean))) el("div", { class: "muted" }, info, "Units fit.");
        for (const line of (r.target_error || "").split("\n").filter(Boolean)) el("div", { class: "err" }, info, `Firmware: ${line}`);
      },
      (e) => { info.className = "err"; info.textContent = String(e?.message || e).replace(/^Error:\s*/, ""); },
    );
    const help = el("div", { class: "help" }, box);
    help.innerHTML = `<b>How to</b><br>Drag blocks from the palette (or click them). Drag from an output port (right) to an input port (left) to connect. Click a block to edit it, and drag a corner to resize it; double-click a subsystem to open it.<br>Drag a segment of a wire to route it; click a wire to give it a label. Double-click the background to add a text label.<br>
      Scroll or pinch to zoom, drag the background to pan.<br>Shift or Ctrl/⌘ click, or Shift drag on the background, selects several blocks; <kbd>Ctrl/⌘ A</kbd> selects all.<br><kbd>Ctrl/⌘ C</kbd> / <kbd>X</kbd> / <kbd>V</kbd> copy, cut and paste blocks with the wires between them, <kbd>Ctrl/⌘ D</kbd> duplicates, <kbd>R</kbd> turns, <kbd>Del</kbd> deletes, <kbd>Ctrl/⌘ Z</kbd> undoes.`;
  }

  // ------------------------------------------------------------ FMU blocks
  // An FMU block's ports are the FMU's inputs and outputs: the kernel reads them (fmu_info)
  // from the file, relative to the model's folder; cached by model file and FMU file.
  const fmuCache = new Map();
  function fmuOf(b) {
    const key = `${st.path || ""}|${b.file || ""}`;
    if (!fmuCache.has(key)) {
      fmuCache.set(key, null);
      call("fmu_info", { file: b.file || "", path: st.path || "" }).then(
        (r) => { fmuCache.set(key, r); renderDiagram(); if (st.sel?.id === b.id) renderProps(); },
        (e) => { fmuCache.set(key, { error: String(e) }); renderDiagram(); if (st.sel?.id === b.id) renderProps(); },
      );
    }
    return fmuCache.get(key);
  }
  function fmuProps(box, b) {
    field(box, "file", b.file || "", (s) => mutate(() => (b.file = s.trim())), { hint: "the .fmu file; relative to the model file" });
    const info = fmuOf(b);
    if (info?.error) el("div", { class: "err" }, box, info.error);
    else if (!info) el("div", { class: "muted" }, box, "reading the FMU…");
    else {
      const ifaces = [info.cs && "Co-Simulation", info.me && "Model Exchange", info.se && "Scheduled Execution"].filter(Boolean).join(" and ");
      el("div", { class: "info" }, box, `${info.model_name} · FMI ${info.fmi} · ${ifaces} · ${info.inputs.length} inputs, ${info.outputs.length} outputs`);
    }
    const opts = [["", "default (the first it has: Co-Simulation, Model Exchange, Scheduled Execution)"], ["cs", "Co-Simulation"], ["me", "Model Exchange"], ["se", "Scheduled Execution (FMI 3)"]];
    field(box, "interface", b.interface || "", (v) => mutate(() => setOrDelete(b, "interface", v || undefined)),
      { options: opts, hint: "Co-Simulation: the FMU steps itself at the sample time. Model Exchange: the model's solver integrates the FMU's states. Scheduled Execution: Numera runs the FMU's model partitions at the ticks of its input clocks (a triggered clock is an input of the block: it ticks when that input rises above 0)." });
    if (b.interface !== "me") {
      field(box, "ts", b.ts ?? "", (s) => { const v = s.trim() === "" ? undefined : parseNum(s); if (v !== undefined && !(v > 0)) throw new Error("must be > 0"); mutate(() => setOrDelete(b, "ts", v)); },
        { placeholder: info?.step_size ? `the FMU's step ${info.step_size}` : `dt = ${st.model.dt}`, hint: "how often the FMU takes a step (its outputs are those of its last step)" });
    }
    const ps = info?.params || [];
    const text = Object.entries(b.params || {}).map(([k, v]) => `${k} = ${v}`).join("\n");
    field(box, "parameters", text, (s) => {
      const out = {};
      for (const line of s.split(/[\n;,]+/).map((x) => x.trim()).filter(Boolean)) {
        const m = line.match(/^([^=]+?)\s*=\s*(.+)$/);
        if (!m) throw new Error("name = value, one per line");
        const v = Number(m[2]);
        if (!Number.isFinite(v)) throw new Error(`${m[1]}: not a number`);
        out[m[1]] = v;
      }
      mutate(() => setOrDelete(b, "params", Object.keys(out).length ? out : undefined));
    }, { textarea: 3, placeholder: ps.length ? ps.slice(0, 3).map((p) => `${p.name} = ${p.start ?? 0}`).join("\n") : "name = value",
      hint: (ps.length ? `its parameters: ${ps.map((p) => p.name).join(", ")}` : "this FMU has no Real parameters")
        + ((info?.settable_clocks || []).length ? `; the intervals of its clocks, in seconds: ${info.settable_clocks.map((c) => c.interval == null ? `${c.name} (needed)` : `${c.name} (${c.interval} s)`).join(", ")}` : "") });
  }

  // ------------------------------------------------------------ block libraries
  // Libraries come from the kernel (list_libraries); each is a palette section of its own.
  // An instance is { type: "library_block", library, block, params, copy }: it links to the
  // library and keeps a copy of the definition, so the model still works without the library.
  // The kernel refreshes the copies when a model is opened, checked or simulated.
  let libs = null; // { libraries: [{ id, name, description, path, blocks: [{ name, title, path, definition }] }], errors, folders, user_folder }
  const libPorts = (b, type) => (b.copy?.blocks || []).filter((x) => x.type === type).map((x) => x.id);
  const libEntry = (lib, name) => libs?.libraries?.find((l) => l.id === lib)?.blocks.find((x) => x.name === name);
  const libParams = (def) => def?.mask?.params || [];
  const libTitle = (b) => b.copy?.mask?.title || b.block || "Library block";
  const blockLabel = (b) => (b.type === "library_block" ? libTitle(b) : isComp(b) ? b.type : LABEL[b.type] || b.type);
  const IMG_RE = /^[MmLlHhVvCcSsQqTtAaZz0-9eE.,\s+-]+$/; // SVG path data only: nothing a shared library could run
  const escHtml = (t) => String(t).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);
  /** "missing": no library and no copy; "broken": the link is broken, the instance has its own copy;
   * "unlinked": the library is not here, the copy is used; "outdated": the library holds a newer version. */
  const libStatus = (b) => {
    if (!b.copy) return "missing";
    if (b.linked === false) return "broken";
    const e = libs && libEntry(b.library, b.block);
    if (libs && !e) return "unlinked";
    return e && b.version && (e.version || 1) > b.version ? "outdated" : "";
  };
  const LIB_BADGE = { missing: "✕", unlinked: "⚠", broken: "✎", outdated: "↑" };
  /** The change notes of a library block after version `since`. */
  const changesSince = (def, since) => (def?.mask?.changes || []).filter((c) => c.version > since).sort((a, b) => a.version - b.version);
  function libSummary(b) {
    const p = b.params || {};
    return libParams(b.copy).filter((x) => x.name in p).map((x) => `${x.name}=${vecText(p[x.name])}`).join(" ");
  }
  function libTooltip(b) {
    const s = libStatus(b);
    return `${b.id} (${b.library} ▸ ${b.block})${b.copy?.mask?.description ? "\n" + b.copy.mask.description : ""}` +
      (s === "missing" ? "\nThe library is missing and the model holds no copy of this block."
        : s === "unlinked" ? "\nThe library is not here: the copy saved in the model is used."
        : s === "broken" ? "\nThe link to the library is broken: this instance has its own copy. Double-click to open it."
        : s === "outdated" ? "\nThe library holds a newer version of this block: select it to read what changed."
        : "\nDouble-click to edit the library block.");
  }
  // ---- the pde2d block's picture: its mesh with the inputs and outputs marked (PDE's picture(),
  // through the kernel's pde2d_picture, which runs the model's init: asked for only once the model
  // has run, so trust is settled). Cached by what it depends on; asked again after a change.
  const pdePics = new Map();
  const PDE_KEYS = ["pde", "value_inputs", "flux_inputs", "source_inputs", "output_points", "output_edges", "output_faces", "output_cells", "input_equations", "output_equations"];
  const pdeKey = (b) => JSON.stringify([st.path || "", st.model?.init || "", PDE_KEYS.map((k) => b[k] ?? null)]);
  let pdeTimer = 0, noBlockPicture = false;
  /** The picture's SVG text, or null (none yet: it is asked for when the model has run). */
  function pdePicture(b) {
    if (noBlockPicture || !b.pde) return null;
    const key = pdeKey(b), got = pdePics.get(key);
    if (got !== undefined) return got?.svg || null;
    if (st.result) {
      clearTimeout(pdeTimer);
      pdeTimer = setTimeout(() => askPdePicture(b, key), 600);
    }
    return null;
  }
  async function askPdePicture(b, key) {
    if (pdePics.has(key)) return;
    pdePics.set(key, null);
    try {
      const r = await call("pde2d_picture", { model: st.model, block: b });
      pdePics.set(key, r?.svg ? { svg: r.svg } : { error: r?.error || "no picture" });
    } catch (e) {
      if (/unknown command/i.test(String(e))) noBlockPicture = true;
      pdePics.set(key, { error: String(e?.message || e) });
    }
    if (pdePics.get(key)?.svg && isOpen()) renderDiagram();
  }
  function drawPdePicture(g, b, w, h) {
    const svg = pdePicture(b);
    if (!svg) return;
    const doc = new DOMParser().parseFromString(svg, "image/svg+xml");
    const pic = doc.documentElement;
    if (pic.nodeName !== "svg") return;
    const top = 17, bottom = 15;
    pic.setAttribute("x", "4");
    pic.setAttribute("y", String(top));
    pic.setAttribute("width", String(w - 8));
    pic.setAttribute("height", String(Math.max(10, h - top - bottom)));
    pic.setAttribute("preserveAspectRatio", "xMidYMid meet");
    pic.setAttribute("class", "me-pde-pic");
    pic.setAttribute("aria-hidden", "true");
    g.appendChild(document.importNode(pic, true)); // Numera's own picture of the mesh
  }
  function libIconSvg(def) {
    const img = def?.mask?.image;
    if (img && IMG_RE.test(img)) return `<svg class="me-icon" viewBox="0 0 24 24" aria-hidden="true"><path d="${img}"/></svg>`;
    const t = String(def?.mask?.icon || def?.name || "?").slice(0, 3);
    return `<svg class="me-icon" viewBox="0 0 24 24" aria-hidden="true"><text x="12" y="16" font-size="${t.length > 2 ? 8 : 11}" text-anchor="middle">${escHtml(t)}</text></svg>`;
  }
  /** The icon (image or text) in the middle, the parameters set on this instance below it. */
  function drawLibBlock(g, b, w, h) {
    const sm = libSummary(b), top = 17, bottom = sm ? 15 : 5;
    const mask = b.copy?.mask || {};
    const room = Math.max(12, Math.min(w - 16, h - top - bottom));
    const cy = top + (h - top - bottom) / 2;
    if (mask.image && IMG_RE.test(mask.image)) {
      const size = Math.min(room, 90);
      const ic = svgEl("svg", { class: "me-icon", viewBox: "0 0 24 24", x: (w - size) / 2, y: cy - size / 2, width: size, height: size }, g);
      svgEl("path", { d: mask.image }, ic);
    } else {
      const text = String(mask.icon || b.block || "?");
      const t = svgEl("text", { class: "glyph lib-icon", x: w / 2, y: cy, "text-anchor": "middle", "dominant-baseline": "central" }, g);
      t.style.fontSize = `${Math.max(10, Math.min(room * 0.6, (w - 12) / Math.max(1, text.length) * 1.6, 28))}px`;
      t.textContent = clip(text, 12);
    }
    if (sm) {
      const t = svgEl("text", { class: "summary", x: w / 2, y: h - 5, "text-anchor": "middle" }, g);
      t.textContent = clip(sm, Math.round(w / 6));
    }
    const s = libStatus(b);
    if (s) {
      const t = svgEl("text", { class: `lib-badge ${s}`, x: w + 3, y: 2 }, g);
      t.textContent = LIB_BADGE[s];
    }
  }

  async function loadLibraries(announce) {
    try {
      libs = await call("list_libraries", { path: st.path || "" });
    } catch (e) {
      libs = { libraries: [], errors: [String(e)] };
    }
    relinkTabs();
    if (!st.root) return;
    renderLibPalette();
    renderPhysPalette();
    if (st.model && isOpen()) { renderDiagram(); if (!st.chart && (!st.sel || st.sel.kind === "block")) renderProps(); }
    if (announce) {
      const n = libs.libraries.length;
      toast(libs.errors?.length ? libs.errors.join("\n") : `${n} block librar${n === 1 ? "y" : "ies"}`, !!libs.errors?.length);
    }
  }
  /** Instances in the open diagrams take the library's current definition. */
  function relinkTabs() {
    const walk = (blocks) => {
      for (const b of blocks || []) {
        if (b.type === "subsystem") walk(b.blocks);
        if (b.type !== "library_block" || b.linked === false) continue;
        const e = libEntry(b.library, b.block);
        if (e && JSON.stringify(e.definition) !== JSON.stringify(b.copy)) b.copy = JSON.parse(JSON.stringify(e.definition));
      }
    };
    tabs.forEach((t, i) => walk(tabState(i)?.model?.blocks));
  }
  function renderLibPalette() {
    const box = st.root.querySelector(".pal-libs");
    if (!box || !st.palGroups) return;
    box.innerHTML = "";
    for (let i = st.palGroups.length - 1; i >= 0; i--) if (st.palGroups[i].lib) st.palGroups.splice(i, 1);
    const head = el("h4", { class: "pal-libs-head" }, box, "Block libraries");
    el("button", { type: "button", class: "link", title: "Look for libraries again", "aria-label": "Reload the block libraries", onclick: () => loadLibraries(true) }, head, "↻");
    for (const lib of libs?.libraries || []) {
      const group = `lib:${lib.id}`;
      const det = el("details", { class: "lib", title: `${lib.description ? lib.description + "\n" : ""}${lib.path}${lib.locked ? "\nLocked: its blocks can be used and opened, not changed." : ""}` }, box);
      det.open = !st.palFolded.includes(group);
      el("summary", {}, det, lib.locked ? `${lib.name} 🔒` : lib.name);
      det.querySelector("summary").addEventListener("click", () => setTimeout(() => {
        const f = st.palFolded.filter((g) => g !== group);
        if (!det.open) f.push(group);
        st.palFolded.splice(0, st.palFolded.length, ...f);
        try { localStorage.setItem("numera.paletteFolded", JSON.stringify(st.palFolded)); } catch {}
      }));
      const items = [];
      for (const blk of lib.blocks) {
        const key = `lib:${lib.id}/${blk.name}`;
        const b = el("button", { class: "item", draggable: "true", title: `${blk.title}${blk.description ? ": " + blk.description : ""}\nDrag it onto the canvas, or click to add it` }, det);
        b.innerHTML = `${libIconSvg(blk.definition)}<span></span>`;
        b.querySelector("span").textContent = blk.title;
        items.push({ b, text: `${blk.title} ${blk.name} ${blk.description} ${lib.name}`.toLowerCase() });
        b.addEventListener("dragstart", (e) => { e.dataTransfer.setData("application/x-numera-block", key); e.dataTransfer.effectAllowed = "copy"; });
        b.addEventListener("click", () => {
          if (st.chart) return;
          const r = svg().getBoundingClientRect();
          const [x, y] = toDiagram(r.left + r.width / 2, r.top + r.height / 2);
          addBlock(key, x - W / 2, y - 32);
        });
      }
      if (!lib.blocks.length) el("div", { class: "hint" }, det, "No blocks yet.");
      st.palGroups.push({ group, box: det, items, lib: true });
    }
    if (!libs?.libraries?.length) {
      el("div", { class: "hint" }, box, `No libraries yet. Select blocks or a subsystem and choose “Save as library block…”, or put library folders in ${libs?.user_folder || "the user library folder"} (Settings ▸ Block libraries).`);
    }
    st.palFilter?.();
  }

  /** The physical components, a palette group per domain. */
  function renderPhysPalette() {
    const box = st.root.querySelector(".pal-phys");
    if (!box || !st.palGroups || !phys) return;
    box.innerHTML = "";
    for (let i = st.palGroups.length - 1; i >= 0; i--) if (st.palGroups[i].phys) st.palGroups.splice(i, 1);
    for (const [domain, title] of PHYS_GROUPS) {
      const det = el("details", { class: "phys" }, box);
      det.open = !st.palFolded.includes(title);
      el("summary", {}, det, title);
      det.querySelector("summary").addEventListener("click", () => setTimeout(() => {
        const f = st.palFolded.filter((g) => g !== title);
        if (!det.open) f.push(title);
        st.palFolded.splice(0, st.palFolded.length, ...f);
        try { localStorage.setItem("numera.paletteFolded", JSON.stringify(st.palFolded)); } catch {}
      }));
      const items = [];
      for (const c of phys.values()) {
        if (c.domain !== domain) continue;
        const key = `phys:${c.name}`;
        const b = el("button", { class: "item", draggable: "true", title: `${c.name}: ${c.doc}\nDrag it onto the canvas, or click to add it` }, det);
        b.innerHTML = `${PH.iconSvg(c)}<span></span>`;
        b.querySelector("span").textContent = physName(c.name);
        items.push({ b, text: `${c.name} ${c.doc} ${title} physical`.toLowerCase() });
        b.addEventListener("dragstart", (e) => { e.dataTransfer.setData("application/x-numera-block", key); e.dataTransfer.effectAllowed = "copy"; });
        b.addEventListener("click", () => {
          if (st.chart) return;
          const r = svg().getBoundingClientRect();
          const [x, y] = toDiagram(r.left + r.width / 2, r.top + r.height / 2);
          addBlock(key, x - 40, y - 20);
        });
      }
      st.palGroups.push({ group: title, box: det, items, phys: true });
    }
    st.palFilter?.();
  }
  /** A component's properties: its parameters (a number or an expression of the workspace), with units and defaults. */
  function componentProps(box, b) {
    const c = comp(b);
    if (!c) {
      el("div", { class: "hint" }, box, phys ? `There is no physical component ${b.type}.` : "Loading the components…");
      return;
    }
    el("div", { class: "hint" }, box, c.doc);
    for (const p of c.params) {
      const unit = p.unit ? ` [${PH.showUnit(p.unit)}]` : "";
      const v = b[p.name];
      field(box, `${p.name}${unit}`, v === undefined ? "" : vecText(v), (s) => {
        const t = s.trim();
        mutate(() => setOrDelete(b, p.name, t === "" ? undefined : paramValue(t)));
      }, { placeholder: p.default === undefined || p.default === null ? "" : `${p.default} (default)`, hint: p.doc });
    }
    const ports = c.ports.map((p) => `${p.name} (${p.domain})`).join(", ");
    const sig = [...c.inputs.map((x) => `input ${x.name}${x.unit ? ` [${PH.showUnit(x.unit)}]` : ""}`), ...c.outputs.map((x) => `output ${x.name}${x.unit ? ` [${PH.showUnit(x.unit)}]` : ""}`)].join(", ");
    el("div", { class: "hint" }, box, `Ports: ${ports}${sig ? `. Signals: ${sig}` : ""}. Drag from a square port to another to link them.`);
    field(box, "Rotation", String(PH.rotOf(b)), (v) => mutate(() => setOrDelete(b, "rotation", +v || undefined)),
      { options: [["0", "0°"], ["90", "90°"], ["180", "180°"], ["270", "270°"]], hint: "R turns the selected block a quarter turn, Shift R back" });
    el("div", { class: "row" }, box).appendChild(el("button", { onclick: () => deleteSelection(), title: "Delete (Del)" }, null, "Delete block"));
  }
  function addLibraryBlock(key, x, y) {
    const [lib, name] = key.split("/");
    const e = libEntry(lib, name);
    if (!e) return toast(`Library block ${lib}/${name} was not found`, true);
    const d = diagram();
    const b = { id: uniqueId(d, name), pos: [Math.round(x / 10) * 10, Math.round(y / 10) * 10], type: "library_block", library: lib, block: name, version: e.version || 1, params: {}, copy: JSON.parse(JSON.stringify(e.definition)) };
    placeFree(d, b);
    mutate(() => { d.blocks.push(b); st.sel = { kind: "block", id: b.id }; });
  }

  /** A number, a vector, a matrix, or else an expression of the model's workspace (kept as text). */
  const paramValue = orExpr((x) => {
    const m = x.includes(";") ? parseMat(x) : parseVec(x);
    if (!m.length) throw new Error("not a number");
    return !x.includes(";") && m.length === 1 ? m[0] : m;
  });

  /** A literal value of a typed parameter checked as the kernel does it (expressions are checked when the model runs). */
  function checkParam(p, v) {
    if (typeof v === "string") return;
    const xs = (Array.isArray(v) ? v.flat() : [v]).map(Number);
    const unit = p.unit ? ` ${p.unit}` : "";
    if (p.type === "integer" && xs.some((x) => !Number.isInteger(x))) throw new Error(`${p.name} must be a whole number`);
    if (p.type === "boolean" && (xs.length !== 1 || (xs[0] !== 0 && xs[0] !== 1))) throw new Error(`${p.name} must be 0 or 1`);
    if (p.min !== undefined && p.min !== null && xs.some((x) => !(x >= p.min))) throw new Error(`${p.name} must be at least ${p.min}${unit}`);
    if (p.max !== undefined && p.max !== null && xs.some((x) => !(x <= p.max))) throw new Error(`${p.name} must be at most ${p.max}${unit}`);
  }
  /** A choice's options as [value, label]. */
  const paramOptions = (p) => (p.options || []).map((o) => (typeof o === "object" ? [Number(o.value), o.label || String(o.value)] : [Number(o), String(o)]));
  const rangeText = (p) => {
    const lo = p.min ?? null, hi = p.max ?? null, u = p.unit ? ` ${p.unit}` : "";
    return lo !== null && hi !== null ? `from ${lo} to ${hi}${u}` : lo !== null ? `at least ${lo}${u}` : hi !== null ? `at most ${hi}${u}` : "";
  };
  /** The field of one mask parameter, by its type: a list for booleans and choices, text for numbers. */
  function paramField(box, b, p) {
    const cur = b.params?.[p.name];
    const set = (v) => mutate(() => { b.params ||= {}; if (v === undefined) delete b.params[p.name]; else b.params[p.name] = v; });
    const label = `${p.name}${p.label ? " — " + p.label : ""}${p.unit ? ` [${p.unit}]` : ""}`;
    const def = vecText(p.default ?? 0);
    if (p.type === "boolean" || p.type === "choice") {
      const opts = p.type === "boolean" ? [[1, "on"], [0, "off"]] : paramOptions(p);
      const name = (x) => opts.find(([v]) => String(v) === String(x))?.[1] ?? x;
      const list = [["", `default (${name(def)})`], ...opts.map(([v, t]) => [String(v), t])];
      // an expression set in the file stays selectable
      if (cur !== undefined && !list.some(([v]) => v === String(cur))) list.push([String(cur), `${cur} (expression)`]);
      field(box, label, cur === undefined ? "" : String(cur), (s) => set(s === "" ? undefined : list.some(([v]) => v === s) && !isNaN(+s) ? +s : s), { options: list, hint: p.doc });
      return;
    }
    const range = rangeText(p);
    field(box, label, cur === undefined ? "" : vecText(cur), (s) => {
      const v = s.trim() === "" ? undefined : paramValue(s);
      if (v !== undefined) checkParam(p, v);
      set(v);
    }, { placeholder: `default: ${def}`, hint: [p.type === "integer" ? "a whole number" : "", range].filter(Boolean).join(", ") || undefined });
  }
  function libraryProps(box, b, d) {
    const e = libEntry(b.library, b.block);
    const status = libStatus(b);
    const lib = libs?.libraries?.find((l) => l.id === b.library);
    el("div", { class: "info" }, box, `Library ${b.library} ▸ ${b.block}${b.version ? `, version ${b.version}` : ""}${b.copy?.mask?.description ? " — " + b.copy.mask.description : ""}`);
    if (status === "missing") el("div", { class: "err" }, box, `Library “${b.library}” was not found and the model holds no copy of this block, so the model cannot run. Add the library in Settings ▸ Block libraries.`);
    if (status === "unlinked") el("div", { class: "warn" }, box, `Library “${b.library}” is not here: the copy saved in the model is used. Add the library (Settings ▸ Block libraries) to follow its changes.`);
    if (status === "broken") el("div", { class: "warn" }, box, "The link to the library is broken: this instance has its own copy of the block, which you can open and change. Changes to the library no longer reach it.");
    if (status === "outdated") {
      const box2 = el("div", { class: "warn" }, box);
      el("div", {}, box2, `The library now holds version ${e.version} of this block; this instance was made with version ${b.version}. It already uses the new version. What changed:`);
      const notes = changesSince(e.definition, b.version);
      const ul = el("ul", {}, box2);
      for (const c of notes) el("li", {}, ul, `version ${c.version}: ${c.note}`);
      if (!notes.length) el("li", {}, ul, "(no change notes)");
      el("button", { onclick: () => mutate(() => { b.version = e.version; }), title: "Record that this instance follows the current version" }, el("div", { class: "row" }, box2), "Mark as reviewed");
    }
    const params = libParams(b.copy);
    for (const p of params) paramField(box, b, p);
    if (params.length) el("div", { class: "hint" }, box, "Each parameter is a number or an expression of workspace variables; empty takes the default.");
    else el("div", { class: "hint" }, box, "This block has no parameters.");
    field(box, "Rotation", String(rotOf(b)), (v) => mutate(() => { setOrDelete(b, "rotation", +v || undefined); delete b.size; }),
      { options: [["0", "0°"], ["90", "90° (inputs on top)"], ["180", "180° (inputs on the right)"], ["270", "270° (inputs below)"]] });
    const row = el("div", { class: "row" }, box);
    if (status === "broken") {
      el("button", { onclick: () => enter(b.id), title: "Open this instance's own copy of the block (double-click)" }, row, "Open block");
      if (e) el("button", { onclick: () => restoreLink(b), title: "Use the library's block again; this instance's changes are dropped" }, row, "Restore link");
    } else {
      if (e) el("button", { onclick: () => editLibraryBlock(b), title: lib?.locked ? "Open the block's diagram from its library (locked: read-only)" : "Open the block's diagram from its library; saving it updates every model that uses it" }, row, lib?.locked ? "View library block" : "Edit library block");
      if (b.copy) el("button", { onclick: () => breakLink(b), title: "Give this instance its own copy of the block, to change it in this model only" }, row, "Break link");
    }
    el("button", { onclick: () => deleteSelection(), title: "Delete (Del)" }, row, "Delete block");
  }
  async function breakLink(b) {
    const ok = await dialog(`Break the link of ${b.id} to ${b.library} ▸ ${b.block}?`, [], "Break link",
      "The instance keeps its own copy of the block, which you can then open and change in this model. Changes to the library will no longer reach it; Restore link takes the library's block again.");
    if (ok) mutate(() => { b.linked = false; });
  }
  async function restoreLink(b) {
    const e = libEntry(b.library, b.block);
    if (!e) return;
    const ok = await dialog(`Restore the link of ${b.id}?`, [], "Restore link", `The instance uses ${b.library} ▸ ${b.block} from the library again (version ${e.version || 1}); the changes made to its own copy are dropped.`);
    if (!ok) return;
    mutate(() => {
      delete b.linked;
      b.copy = JSON.parse(JSON.stringify(e.definition));
      b.version = e.version || 1;
      // parameters the library block no longer has
      const names = new Set(libParams(b.copy).map((p) => p.name));
      for (const k of Object.keys(b.params || {})) if (!names.has(k)) delete b.params[k];
    });
  }

  function editLibraryBlock(b) {
    const e = libEntry(b.library, b.block);
    if (!e) return toast(`Library “${b.library}” is not here: add it in Settings ▸ Block libraries to edit ${b.block}.`, true);
    open(e.path);
  }

  /** Put the selected blocks in a new subsystem; wires that cross its edge get inports and outports, links connection ports. */
  function groupSelection() {
    const d = diagram();
    const ids = new Set(selIds());
    if (!ids.size || st.chart) return null;
    const inner = d.blocks.filter((b) => ids.has(b.id));
    if (inner.some((b) => b.type === "inport" || b.type === "outport" || isCport(b))) {
      toast("Leave inports, outports and connection ports out of the selection: the new subsystem gets its own.", true);
      return null;
    }
    const x0 = Math.min(...inner.map((b) => b.pos[0])), y0 = Math.min(...inner.map((b) => b.pos[1]));
    const blocks = inner.map((b) => ({ ...JSON.parse(JSON.stringify(b)), pos: [b.pos[0] - x0 + 180, b.pos[1] - y0 + 40] }));
    const right = Math.max(...blocks.map((b) => b.pos[0] + blockW(b))) + 80;
    const ins = [], outs = [], conns = [], keep = [];
    const taken = () => ({ blocks: [...blocks, ...ins, ...outs] });
    const sub = { id: uniqueId(d, "subsystem"), pos: [x0, y0], type: "subsystem" };
    const inBy = new Map(), outBy = new Map();
    // the new inports and outports in the order of the blocks they lead to and come from, top
    // to bottom, so their wires do not cross
    const yOf = (s) => d.blocks.find((b) => b.id === parseEnd(s).id)?.pos?.[1] ?? 0;
    const order = (c) => (ids.has(parseEnd(c[1]).id) ? yOf(c[1]) : yOf(c[0]));
    for (const c of [...d.connections].sort((a, b) => order(a) - order(b))) {
      const [s, t] = c;
      const si = ids.has(parseEnd(s).id), ti = ids.has(parseEnd(t).id);
      if (si && ti) conns.push(c.map((x, i) => (i === 2 ? shiftWire(x, -x0 + 180, -y0 + 40) : x)));
      else if (!si && ti) {
        if (!inBy.has(s)) {
          const id = uniqueId(taken(), "in");
          ins.push({ id, pos: [40, 40 + 70 * ins.length], type: "inport", value: 0 });
          inBy.set(s, id);
          keep.push([s, `${sub.id}:${ins.length}`]);
        }
        conns.push([inBy.get(s), t]);
      } else if (si && !ti) {
        if (!outBy.has(s)) {
          const id = uniqueId(taken(), "out");
          outs.push({ id, pos: [right, 40 + 70 * outs.length], type: "outport" });
          outBy.set(s, outs.length);
          conns.push([s, `${id}:1`]);
        }
        const k = outBy.get(s);
        keep.push([k === 1 ? sub.id : `${sub.id}:${k}`, t]);
      } else keep.push(c);
    }
    // physical links across the edge go through connection ports, on the side of what they
    // are linked to outside
    const cports = [];
    const newPort = () => { const id = uniqueId({ blocks: [...taken().blocks, ...cports] }, "P"); cports.push({ id, type: "connection_port" }); return id; };
    const split = SUBS.splitLinks(d.links, ids, sub.id, newPort);
    const xMid = (x0 + Math.max(...inner.map((b) => b.pos[0] + blockW(b)))) / 2;
    const n = { left: ins.length, right: outs.length };
    const yOfEnd = (e) => d.blocks.find((b) => b.id === PH.linkEnd(e).id)?.pos?.[1] ?? 0;
    for (const p of split.ports.sort((a, b) => yOfEnd(a.end) - yOfEnd(b.end))) {
      const o = d.blocks.find((b) => b.id === PH.linkEnd(p.outside).id), side = o && o.pos[0] + blockW(o) / 2 > xMid ? "right" : "left";
      Object.assign(cports.find((c) => c.id === p.id), { side, pos: [side === "left" ? 40 : right, 40 + 70 * n[side]++] });
    }
    const innerLinks = split.inner.map((l) => (l.length > 2 ? [l[0], l[1], shiftWire(l[2], -x0 + 180, -y0 + 40)] : l));
    sub.blocks = [...ins, ...blocks, ...outs, ...cports];
    sub.connections = conns;
    if (innerLinks.length) sub.links = innerLinks;
    mutate(() => {
      ids.forEach(dropLinPoints);
      d.blocks = [...d.blocks.filter((b) => !ids.has(b.id)), sub];
      d.connections = keep;
      if (split.outer.length) d.links = split.outer;
      else delete d.links;
      st.sel = { kind: "block", id: sub.id };
    });
    return sub;
  }

  /** Put a subsystem's blocks back into the diagram that holds it (subsystems.js). */
  function expandSubsystem(id) {
    const d = diagram();
    const tried = SUBS.expand(JSON.parse(JSON.stringify(d)), id);
    if (tried.error) return toast(`Cannot expand: ${tried.error}.`, true);
    mutate(() => {
      dropLinPoints(id);
      selectBlocks(SUBS.expand(d, id).ids);
    });
  }

  // names a parameter refers to (candidates for mask parameters); text keys hold names or code
  const NOT_PARAMS = new Set(["id", "type", "pos", "size", "rotation", "shape", "second_in", "signs", "code", "states", "transitions", "events", "inputs", "outputs", "interp", "extrap",
    "op", "function", "reset", "file", "pin", "pin_b", "index", "index_mode", "pull", "cs", "style", "colors", "distribution", "name", "initial", "library", "block", "copy", "signals", "message", "left", "right"]);
  const KNOWN_NAMES = new Set(["pi", "e", "i", "j", "Inf", "inf", "NaN", "nan", "eps", "true", "false", "end"]);
  function freeNames(blocks, found = new Set()) {
    const scan = (v) => {
      if (typeof v === "string") { for (const m of v.matchAll(/\b([A-Za-z_]\w*)\b(?!\s*\()/g)) if (!KNOWN_NAMES.has(m[1])) found.add(m[1]); }
      else if (Array.isArray(v)) v.forEach(scan);
      else if (v && typeof v === "object") Object.values(v).forEach(scan);
    };
    for (const b of blocks || []) {
      for (const [k, v] of Object.entries(b)) {
        if (k === "blocks") freeNames(v, found);
        else if (!NOT_PARAMS.has(k)) scan(v);
      }
    }
    return found;
  }
  /** "name = default  % label" lines ↔ mask parameters. */
  const paramsText = (list) => list.map((p) => `${p.name} = ${vecText(p.default ?? 0)}${p.label ? "  % " + p.label : ""}`).join("\n");
  function parseParams(s) {
    const out = [];
    for (const line of s.split("\n")) {
      if (!line.trim()) continue;
      const m = line.match(/^\s*([A-Za-z_]\w*)\s*(?:=\s*([^%]*?))?\s*(?:%\s*(.*?))?\s*$/);
      if (!m) throw new Error(`“${line.trim()}”: write name = default`);
      if (m[1].includes("__")) throw new Error(`${m[1]}: double underscores are reserved`);
      if (out.some((p) => p.name === m[1])) throw new Error(`${m[1]} appears twice`);
      const p = { name: m[1], default: m[2] ? paramValue(m[2]) : 0 };
      if (m[3]) p.label = m[3];
      out.push(p);
    }
    return out;
  }

  /** A small form over the editor; resolves to the values, or null when cancelled. */
  function dialog(title, fields, ok, text) {
    return new Promise((resolve) => {
      const back = el("div", { class: "me-dialog-back" }, st.root);
      const form = el("form", { class: "me-dialog", role: "dialog", "aria-label": title }, back);
      el("h3", {}, form, title);
      if (text) el("p", {}, form, text);
      const inputs = {};
      for (const f of fields) {
        const lab = el("label", {}, form, f.label);
        const input = f.textarea ? el("textarea", { rows: String(f.textarea), spellcheck: "false" }, form) : el("input", { type: "text", spellcheck: "false", autocomplete: "off" }, form);
        input.value = f.value ?? "";
        if (f.placeholder) input.placeholder = f.placeholder;
        if (f.list) {
          const id = `meList${Math.random().toString(36).slice(2)}`;
          const dl = el("datalist", { id }, form);
          for (const o of f.list) el("option", { value: o }, dl);
          input.setAttribute("list", id);
        }
        if (f.hint) el("div", { class: "hint" }, form, f.hint);
        lab.htmlFor = input.id = `meDlg_${f.key}`;
        inputs[f.key] = input;
      }
      const err = el("div", { class: "err" }, form);
      const row = el("div", { class: "row" }, form);
      const cancel = el("button", { type: "button" }, row, "Cancel");
      el("button", { type: "submit", class: "primary" }, row, ok);
      const done = (v) => { back.remove(); resolve(v); };
      cancel.addEventListener("click", () => done(null));
      back.addEventListener("keydown", (e) => { if (e.key === "Escape") { e.stopPropagation(); done(null); } });
      form.addEventListener("submit", (e) => {
        e.preventDefault();
        const v = Object.fromEntries(Object.entries(inputs).map(([k, i]) => [k, i.value]));
        try {
          for (const f of fields) if (f.check) f.check(v[f.key], v);
          done(v);
        } catch (x) { err.textContent = x.message; }
      });
      setTimeout(() => (fields.length ? inputs[fields[0].key] : form.querySelector("button.primary"))?.focus(), 0);
    });
  }

  async function saveAsLibraryBlock(sub) {
    if (!libs) await loadLibraries();
    const used = [...freeNames(sub.blocks)];
    let last = "";
    try { last = localStorage.getItem("numera.lastLibrary") || ""; } catch {}
    const ids = (libs?.libraries || []).filter((l) => !l.locked).map((l) => l.id);
    const locked = (libs?.libraries || []).filter((l) => l.locked).map((l) => l.id);
    if (locked.includes(last)) last = "";
    const v = await dialog("Save as library block", [
      { key: "library", label: "Library", value: last || ids[0] || "my_blocks", list: ids, hint: `An existing library, or a new one in ${libs?.user_folder || "the user library folder"}.`,
        check: (x) => {
          if (!/^[\p{L}\p{N}_][\p{L}\p{N}_ .-]*$/u.test(x.trim())) throw new Error("Library: letters, digits, spaces, - and _");
          if (locked.includes(x.trim())) throw new Error(`Library ${x.trim()} is locked (read-only): choose another one`);
        } },
      { key: "name", label: "Block name", value: sub.id.replace(/\d+$/, "") || "block", check: (x) => { if (!/^[A-Za-z_][A-Za-z0-9_]*$/.test(x.trim()) || x.includes("__")) throw new Error("Block name: letters, digits and _, not starting with a digit"); } },
      { key: "title", label: "Title", value: "", placeholder: "shown in the palette and on the block" },
      { key: "icon", label: "Icon text", value: "", placeholder: "a short text drawn in the block, e.g. PI" },
      { key: "description", label: "Description", value: "", textarea: 2 },
      { key: "params", label: "Parameters (one per line: name = default  % label)", textarea: 4, value: paramsText(used.map((n) => ({ name: n, default: 1 }))),
        hint: used.length ? `Found in the blocks' parameters: ${used.join(", ")}. This instance keeps using the model's variables of the same name.` : "Inner parameters can use these names.",
        check: (x) => parseParams(x) },
    ], "Save");
    if (!v) return;
    const library = v.library.trim(), name = v.name.trim();
    const params = parseParams(v.params);
    const def = {
      format: 1,
      name,
      mask: { title: v.title.trim() || name, ...(v.icon.trim() ? { icon: v.icon.trim() } : {}), ...(v.description.trim() ? { description: v.description.trim() } : {}), params },
      dt: st.model.dt, t_end: st.model.t_end, ...(st.model.solver ? { solver: st.model.solver } : {}),
      blocks: JSON.parse(JSON.stringify(sub.blocks)),
      connections: JSON.parse(JSON.stringify(sub.connections || [])),
      // physical links, with the connection ports that are the block's physical ports
      ...(sub.links?.length ? { links: JSON.parse(JSON.stringify(sub.links)) } : {}),
    };
    try {
      const r = await call("save_library_block", { library, block: def, path: st.path || "" });
      try { localStorage.setItem("numera.lastLibrary", library); } catch {}
      await loadLibraries();
      const d = diagram();
      const at = d.blocks.findIndex((b) => b.id === sub.id);
      if (at >= 0) {
        // the subsystem becomes an instance; names the model defines keep their values
        const inst = { id: sub.id, pos: sub.pos, type: "library_block", library, block: name, version: libEntry(library, name)?.version || 1, params: Object.fromEntries(params.filter((p) => used.includes(p.name)).map((p) => [p.name, p.name])), copy: libEntry(library, name)?.definition || def };
        for (const k of ["size", "rotation"]) if (sub[k] !== undefined) inst[k] = sub[k];
        mutate(() => { d.blocks[at] = inst; st.sel = { kind: "block", id: inst.id }; });
      }
      toast(`Saved ${name} in library ${library} (${r.path.split(/[\\/]/).pop()})`);
    } catch (e) {
      toast(String(e), true);
    }
  }

  /** The mask of a library block file: what instances show and set. */
  function maskProps(box, m) {
    if (st.locked) el("div", { class: "warn" }, box, "This block belongs to a locked library: it opens read-only, and Save is refused. Use Save as… to keep a changed copy elsewhere.");
    el("div", { class: "info" }, box, "This is a block of a library: its inports and outports are the block's ports (its connection ports its physical ports), and its parameters are set on each instance. Save to update the library; models pick up the change when opened or simulated.");
    const mask = m.mask;
    const set = (k) => (s) => mutate(() => setOrDelete(mask, k, s.trim() ? s.trim() : undefined));
    field(box, "Block title", mask.title || "", set("title"));
    field(box, "Icon text", mask.icon || "", set("icon"), { placeholder: "e.g. PI" });
    field(box, "Icon image", mask.image || "", (s) => { if (s.trim() && !IMG_RE.test(s.trim())) throw new Error("SVG path data only, such as M2 20h5l4-14h11"); set("image")(s); },
      { placeholder: "SVG path data, 24×24", hint: "Optional: drawn in place of the icon text." });
    field(box, "Description", mask.description || "", set("description"), { textarea: 2 });
    field(box, "Parameters", paramsText(mask.params || []), (s) => {
      // the types and ranges set below stay with their parameter
      const old = new Map((mask.params || []).map((p) => [p.name, p]));
      const p = parseParams(s).map((x) => { const o = old.get(x.name) || {}; const keep = Object.fromEntries(["type", "min", "max", "unit", "options", "doc"].filter((k) => k in o).map((k) => [k, o[k]])); return { ...keep, ...x }; });
      mutate(() => (mask.params = p));
    }, { textarea: 4, placeholder: "Kp = 1  % proportional gain", hint: "One per line: name = default  % label. Inner parameters, and the init code, use these names; a default may use the ones before it." });
    for (const p of mask.params || []) paramSpecProps(box, p);
    // versions: instances record theirs, and see the notes of later ones
    const version = mask.version || 1;
    el("h4", {}, box, `Version ${version}`);
    const changes = [...(mask.changes || [])].sort((a, b) => b.version - a.version);
    if (changes.length) {
      const ul = el("ul", { class: "me-changes" }, box);
      for (const c of changes) el("li", {}, ul, `${c.version}: ${c.note}`);
    } else el("div", { class: "hint" }, box, "No change notes yet.");
    el("button", { title: "Raise the version and say what changed: models that use the block show the note when they are opened", onclick: async () => {
      const v = await dialog(`New version ${version + 1} of ${m.name || "this block"}`, [
        { key: "note", label: "What changed", textarea: 3, value: "", check: (x) => { if (!x.trim()) throw new Error("Write a short note for the users of the block"); } },
      ], "Raise version");
      if (v) mutate(() => { mask.version = version + 1; mask.changes = [...(mask.changes || []), { version: version + 1, note: v.note.trim() }]; });
    } }, el("div", { class: "row" }, box), "New version…");
  }
  /** Type, unit and range of one mask parameter: the instances' dialog and the checks follow them. */
  // which parameters' type settings are unfolded: kept while the panel is drawn again
  const openParams = new Set();
  function paramSpecProps(box, p) {
    const det = el("details", { class: "me-param" }, box);
    det.open = openParams.has(p.name);
    det.addEventListener("toggle", () => { if (det.open) openParams.add(p.name); else openParams.delete(p.name); });
    el("summary", {}, det, `${p.name}: ${p.type || "number"}${p.unit ? ` [${p.unit}]` : ""}${rangeText(p) ? `, ${rangeText(p)}` : ""}`);
    const set = (k, v) => mutate(() => setOrDelete(p, k, v));
    const num = (k) => (s) => { const t = s.trim(); if (t !== "" && !isFinite(+t)) throw new Error("a number"); set(k, t === "" ? undefined : +t); };
    field(det, "Type", p.type || "number", (v) => mutate(() => {
      setOrDelete(p, "type", v === "number" ? undefined : v);
      if (v === "choice" && !p.options?.length) p.options = [{ value: 1, label: "first" }, { value: 2, label: "second" }];
      if (v !== "choice") delete p.options;
      if (v === "boolean") { delete p.min; delete p.max; }
    }), { options: [["number", "number (or vector, matrix)"], ["integer", "whole number"], ["boolean", "on/off (1 or 0)"], ["choice", "one of a list"]] });
    if (p.type === "choice") {
      field(det, "Options", paramOptions(p).map(([v, t]) => `${v} = ${t}`).join("\n"), (s) => {
        const opts = s.split("\n").filter((l) => l.trim()).map((l) => {
          const m = l.match(/^\s*(-?[\d.eE+-]+)\s*(?:=\s*(.*?))?\s*$/);
          if (!m || !isFinite(+m[1])) throw new Error(`“${l.trim()}”: write value = label`);
          return m[2] ? { value: +m[1], label: m[2] } : +m[1];
        });
        if (!opts.length) throw new Error("at least one option");
        set("options", opts);
      }, { textarea: 3, hint: "One per line: value = label, such as 1 = linear." });
    } else if (p.type !== "boolean") {
      field(det, "Unit", p.unit || "", (s) => set("unit", s.trim() || undefined), { placeholder: "shown only, e.g. kg" });
      field(det, "Minimum", p.min ?? "", num("min"), { placeholder: "none" });
      field(det, "Maximum", p.max ?? "", num("max"), { placeholder: "none" });
    }
  }

  // ------------------------------------------------------------ editing
  // Moves a new block `b` (its `pos` is where it was asked for) to the nearest spot, on the
  // 10-unit grid, where it overlaps no other block or block name (the name is drawn under the
  // block). Rings of growing size are tried around the asked-for spot, nearest first.
  /** A component's name as words: "GasValve52" is "Gas Valve 5/2". */
  const physName = (n) => n.replace(/([a-z])([A-Z])/g, "$1 $2").replace(/Valve(\d)(\d)$/, "Valve $1/$2").replace(/([a-z])(\d)/g, "$1 $2");
  function placeFree(d, b) {
    const GAP = 20, LABEL = 22;
    // a physical component shows its value above its symbol and its name beside it
    const pad = (o) => (phys?.has(o.type) ? [40, 20, 40] : [0, 0, 0]);
    const rects = d.blocks.filter((o) => o !== b && o.pos).map((o) => { const [l, t, r] = pad(o); return [o.pos[0] - l, o.pos[1] - t, o.pos[0] + blockW(o) + r, o.pos[1] + blockH(o) + LABEL]; });
    const [pl, pt, pr] = pad(b);
    const w = blockW(b) + pl + pr, h = blockH(b) + LABEL + pt;
    const free = (x, y) => rects.every(([x0, y0, x1, y1]) => x - pl + w + GAP <= x0 || x - pl >= x1 + GAP || y - pt + h + GAP <= y0 || y - pt >= y1 + GAP);
    const [x0, y0] = b.pos;
    if (free(x0, y0)) return;
    for (let r = 1; r <= 60; r++) {
      const ring = [];
      for (let i = -r; i <= r; i++) for (let j = -r; j <= r; j++) {
        if (Math.max(Math.abs(i), Math.abs(j)) !== r) continue;
        ring.push([x0 + i * 20, y0 + j * 20]);
      }
      ring.sort((a, c) => Math.hypot(a[0] - x0, a[1] - y0) - Math.hypot(c[0] - x0, c[1] - y0));
      const hit = ring.find(([x, y]) => free(x, y));
      if (hit) { b.pos = hit; return; }
    }
  }
  function addBlock(type, x, y) {
    if (type.startsWith("lib:")) return addLibraryBlock(type.slice(4), x, y);
    if (type.startsWith("phys:")) return addComponent(type.slice(5), x, y);
    const d = diagram();
    const def = JSON.parse(JSON.stringify(DEFAULTS[type] || {}));
    const base = type === "inport" ? "in" : type === "outport" ? "out" : PALETTE_ID[type] || type;
    const b = Object.assign({ id: uniqueId(d, base), pos: [Math.round(x / 10) * 10, Math.round(y / 10) * 10], type: PALETTE_TYPE[type] || type }, def);
    placeFree(d, b);
    mutate(() => { d.blocks.push(b); st.sel = { kind: "block", id: b.id }; });
  }
  /** A physical component, with the value its symbol shows set to the default. */
  function addComponent(name, x, y) {
    const c = phys?.get(name);
    if (!c) return toast(`There is no component ${name}`, true);
    const d = diagram();
    const b = { id: uniqueId(d, PHYS_ID[name] || name), pos: [Math.round(x / 10) * 10, Math.round(y / 10) * 10], type: name };
    const main = c.params.find((p) => p.name === c.label);
    if (main && main.default !== undefined) b[main.name] = main.default;
    placeFree(d, b);
    mutate(() => { d.blocks.push(b); st.sel = { kind: "block", id: b.id }; });
  }
  /** Join two physical ports ("R1.p"); a port is joined to the same node only once. */
  function addLink(a, b) {
    const d = diagram();
    if (a === b) return renderDiagram();
    const node = PH.nodes(d.links);
    if (node.has(a) && node.get(a) === node.get(b)) { toast("These ports are joined already"); return renderDiagram(); }
    mutate(() => { linksOf(d).push([a, b]); st.sel = { kind: "link", index: d.links.length - 1 }; });
  }
  function deleteSelection() {
    const d = diagram();
    if (!st.sel) return;
    if (st.chart) {
      const c = chartView();
      const keep = (f) => c.transitions.splice(0, Infinity, ...c.transitions.filter(f));
      mutate(() => {
        if (st.sel.kind === "junction") {
          const n = st.sel.name;
          const list = c.fn ? c.fn.junctions : c.junctions || [];
          list.splice(0, Infinity, ...list.filter((j) => j.name !== n));
          keep((t) => t.from !== n && t.to !== n);
          if (c.fn && c.fn.start === n) delete c.fn.start;
          if (!c.fn) for (const x of [c, ...(c.states || [])]) if (x.initial === n) delete x.initial;
          if (!c.fn && !list.length) delete c.junctions;
        } else if (st.sel.kind === "fn") {
          c.functions = (c.functions || []).filter((f) => f.name !== st.sel.name);
          if (!c.functions.length) delete c.functions;
        } else if (st.sel.kind === "state") {
          const n = st.sel.name;
          const gone = stateOf(c, n);
          // its substates move up to its parent
          for (const o of c.states) if (o.parent === n) setOrDelete(o, "parent", gone?.parent);
          c.states = c.states.filter((x) => x.name !== n);
          c.transitions = c.transitions.filter((t) => t.from !== n && t.to !== n);
          for (const o of [c, ...c.states]) if (o.initial === n) delete o.initial;
        } else if (st.sel.kind === "trans") {
          c.transitions.splice(st.sel.index, 1);
        }
        st.sel = null;
      });
      return;
    }
    mutate(() => {
      if (st.sel.kind === "block") {
        const ids = new Set(selIds());
        ids.forEach(dropLinPoints);
        for (const b of d.blocks) if (ids.has(b.id) && isCport(b)) relinkParent(b.id);
        d.blocks = d.blocks.filter((b) => !ids.has(b.id));
        d.connections = d.connections.filter(([s, t]) => !ids.has(parseEnd(s).id) && !ids.has(parseEnd(t).id));
        if (d.links) d.links = d.links.filter(([a, b]) => !ids.has(PH.linkEnd(a).id) && !ids.has(PH.linkEnd(b).id));
      } else if (st.sel.kind === "link") {
        d.links.splice(st.sel.index, 1);
      } else if (st.sel.kind === "note") {
        d.notes.splice(st.sel.index, 1);
        if (!d.notes.length) delete d.notes;
      } else {
        d.connections.splice(st.sel.index, 1);
      }
      st.sel = null;
    });
  }
  function duplicateSelection() {
    const clip = copyBlocks();
    if (clip) pasteBlocks(clip, 1);
  }

  // ------------------------------------------------------------ copy and paste
  // The selected blocks, and the wires between them, go to the clipboard as JSON text, so
  // they paste into another tab, another window or another Numera.
  const CLIP_MARK = "numera-blocks";
  let pasteCount = 0;
  function copyBlocks() {
    const ids = new Set(selIds());
    if (!ids.size || st.chart) return null;
    const d = diagram();
    const blocks = d.blocks.filter((b) => ids.has(b.id));
    const connections = d.connections.filter(([s, t]) => ids.has(parseEnd(s).id) && ids.has(parseEnd(t).id));
    const links = (d.links || []).filter(([a, b]) => ids.has(PH.linkEnd(a).id) && ids.has(PH.linkEnd(b).id));
    pasteCount = 0;
    return JSON.parse(JSON.stringify({ [CLIP_MARK]: 1, from: clipPlace(), blocks, connections, ...(links.length ? { links } : {}) }));
  }
  /** The diagram and level in view, to tell a paste where it was copied from from one elsewhere. */
  const clipPlace = () => `${st.path || st.model?.name || ""}|${st.stack.join("/")}`;
  /** The part of the diagram in sight: [x0, y0, x1, y1]. */
  function viewBox() {
    const r = svg()?.getBoundingClientRect();
    if (!r?.width) return null;
    const [x0, y0] = toDiagram(r.left, r.top), [x1, y1] = toDiagram(r.right, r.bottom);
    return [x0, y0, x1, y1];
  }
  function pasteBlocks(clip, n) {
    if (!clip?.blocks?.length || st.chart) return;
    const d = diagram();
    const box = [Math.min(...clip.blocks.map((b) => b.pos?.[0] ?? 0)), Math.min(...clip.blocks.map((b) => b.pos?.[1] ?? 0)),
      Math.max(...clip.blocks.map((b) => (b.pos?.[0] ?? 0) + blockW(b))), Math.max(...clip.blocks.map((b) => (b.pos?.[1] ?? 0) + blockH(b)))];
    const [dx, dy] = SUBS.pasteOffset(box, viewBox(), clip.from === undefined || clip.from === clipPlace(), n);
    const rename = new Map();
    const blocks = clip.blocks.map((b0) => {
      const b = JSON.parse(JSON.stringify(b0));
      const id = d.blocks.some((x) => x.id === b.id) || [...rename.values()].includes(b.id) ? uniqueId({ blocks: [...d.blocks, ...[...rename.values()].map((id) => ({ id }))] }, b.id.replace(/\d+$/, "") || b.type) : b.id;
      rename.set(b.id, id);
      b.id = id;
      b.pos = [(b.pos?.[0] ?? 0) + dx, (b.pos?.[1] ?? 0) + dy];
      return b;
    });
    const ren = (s) => { const e = parseEnd(s); return rename.get(e.id) + s.slice(e.id.length); };
    const connections = (clip.connections || []).filter(([s, t]) => rename.has(parseEnd(s).id) && rename.has(parseEnd(t).id)).map(([s, t, m]) => (m ? [ren(s), ren(t), shiftWire(m, dx, dy)] : [ren(s), ren(t)]));
    const links = (clip.links || []).filter(([a, b]) => rename.has(PH.linkEnd(a).id) && rename.has(PH.linkEnd(b).id))
      .map(([a, b, m]) => [a, b].map((e) => { const { id, port } = PH.linkEnd(e); return `${rename.get(id)}.${port}`; }).concat(m ? [shiftWire(m, dx, dy)] : []));
    mutate(() => {
      d.blocks.push(...blocks);
      d.connections.push(...connections);
      if (links.length) linksOf(d).push(...links);
      selectBlocks(blocks.map((b) => b.id));
    });
  }
  /** Copy, cut and paste reach the diagram when it has the focus and no text is being edited or selected. */
  function clipTarget() {
    if (!isOpen() || st.chart) return false;
    const a = document.activeElement;
    if (/^(INPUT|TEXTAREA|SELECT)$/.test(a?.tagName || "") || a?.isContentEditable) return false;
    if (document.body.dataset.split === "on" && !st.root.contains(a)) return false;
    if (st.root.querySelector(".me-results")?.contains(window.getSelection()?.anchorNode)) return false;
    return true;
  }
  // Two ways in: the copy, cut and paste events (they also reach the system clipboard), and
  // the key press itself, for a WebView whose Edit menu does not send the events when no
  // text is selected. `clipOp` keeps the two from doing the same thing twice.
  let clipOp = null;
  const keepClip = (clip) => { try { localStorage.setItem("numera.blockClipboard", JSON.stringify(clip)); } catch {} };
  /** For a button (no copy event): the system clipboard too, so it pastes in another window or Numera. */
  const toClipboard = (clip) => { keepClip(clip); navigator.clipboard?.writeText(JSON.stringify(clip, null, 1)).catch(() => {}); };
  const keptClip = () => { try { return JSON.parse(localStorage.getItem("numera.blockClipboard") || "null"); } catch { return null; } };
  function pasteClip(clip) {
    pasteCount += 1;
    pasteBlocks(clip, pasteCount);
  }
  // on the dashboard the clipboard holds widgets (dashboard.js CLIP_MARK), in the diagram blocks
  const dashClip = () => st.mode === "dash" && dash;
  const copyAny = () => (dashClip() ? dash.copySel() : copyBlocks());
  const cutAny = () => (dashClip() ? dash.removeSel() : deleteSelection());
  function pasteAny(c) {
    if (dashClip()) { if (c?.[DB().CLIP_MARK]) dash.paste(c); }
    else if (c?.[CLIP_MARK]) pasteClip(c);
  }
  const ourClip = (c) => !!(c && (c[CLIP_MARK] || c[DB()?.CLIP_MARK]));
  function onClipKey(k) {
    const op = (clipOp = { kind: k, done: false, t: performance.now() });
    if (k === "v") {
      setTimeout(() => { if (!op.done) { op.done = true; pasteAny(keptClip()); } }, 150);
      return;
    }
    const clip = copyAny();
    if (!clip) return;
    keepClip(clip);
    if (k === "x") setTimeout(() => { if (!op.done) { op.done = true; cutAny(); } }, 150);
  }
  function onCopy(e, cut) {
    if (!clipTarget()) return;
    const clip = copyAny();
    if (!clip) return;
    e.preventDefault();
    e.clipboardData?.setData("text/plain", JSON.stringify(clip, null, 1));
    keepClip(clip);
    if (cut && !(clipOp?.kind === "x" && clipOp.done)) {
      if (clipOp) clipOp.done = true;
      cutAny();
    }
  }
  function onPaste(e) {
    if (!clipTarget()) return;
    // after Ctrl/⌘ V the key press pastes if this event does not come in time
    const op = clipOp?.kind === "v" && performance.now() - clipOp.t < 1000 ? clipOp : null;
    if (op?.done) return;
    if (op) op.done = true;
    const text = e.clipboardData?.getData("text/plain");
    let clip = null;
    try { clip = text ? JSON.parse(text) : keptClip(); } catch { clip = null; }
    if (!ourClip(clip)) return; // other text on the clipboard: not ours
    e.preventDefault();
    pasteAny(clip);
  }
  // WebKit enables Edit ▸ Copy, Cut and Paste without a text selection only when asked to
  const enableClip = (e, need) => { if (clipTarget() && (!need || (dashClip() ? dash.selected() : selIds().length))) e.preventDefault(); };
  function connect(src, srcPort, dst, dstPort) {
    const d = diagram();
    mutate(() => {
      d.connections = d.connections.filter(([, t]) => { const e = parseEnd(t); return !(e.id === dst.id && e.port === dstPort); });
      d.connections.push([srcString(src, srcPort), `${dst.id}:${dstPort}`]);
      st.sel = null;
    });
  }
  function enter(id) {
    st.stack.push(id);
    st.sel = null;
    render();
    fit();
  }


  // ------------------------------------------------------------ state-machine charts
  // A chart block is edited in place of the diagram: states are boxes, transitions arrows,
  // junctions small circles, graphical functions boxes that open like a chart of their own.
  const SW = 150, SH = 74, PAD = 16, JR = 8, FW = 210, FH = 58;
  const chartBlock = () => (st.chart ? blockById(st.chart) : null);
  /** What the chart editor shows: the open chart, (st.chartFn) one of its graphical
   *  functions or (st.chartFlow) the flow of one of its states, as { states, junctions,
   *  transitions } (with `fn` the function or the flow, and `flowOf` the state's name). */
  function chartView() {
    const c = chartBlock();
    if (c && st.chartFlow) {
      const x = (c.states || []).find((s) => s.name === st.chartFlow);
      if (!x) { st.chartFlow = null; return c; }
      x.flow = x.flow || {};
      x.flow.junctions = x.flow.junctions || [];
      x.flow.transitions = x.flow.transitions || [];
      return { fn: x.flow, flowOf: x.name, chart: c, states: [], junctions: x.flow.junctions, transitions: x.flow.transitions };
    }
    if (!c || !st.chartFn) return c;
    const f = (c.functions || []).find((x) => x.name === st.chartFn);
    if (!f) { st.chartFn = null; return c; }
    f.junctions = f.junctions || [];
    f.transitions = f.transitions || [];
    return { fn: f, chart: c, states: [], junctions: f.junctions, transitions: f.transitions };
  }
  const junctionOf = (c, name) => (c.junctions || []).find((j) => j.name === name);
  const fnOf = (c, name) => (c.functions || []).find((f) => f.name === name);
  /** A name not used by a state or junction of c: prefix + 1, 2, … */
  function freeNodeName(c, prefix) {
    let n = 1;
    while (stateOf(c, `${prefix}${n}`) || junctionOf(c, `${prefix}${n}`)) n++;
    return `${prefix}${n}`;
  }
  /** The boxes of the states and (small squares around) the junctions, by name. */
  function nodeBoxes(c, skip) {
    const boxes = chartBoxes(c, skip);
    for (const j of c.junctions || []) if (Array.isArray(j.pos)) boxes.set(j.name, { x: j.pos[0] - JR, y: j.pos[1] - JR, w: 2 * JR, h: 2 * JR, kids: 0, junction: true });
    return boxes;
  }
  const fnBox = (f) => ({ x: f.pos[0], y: f.pos[1], w: (f.size || [])[0] || FW, h: (f.size || [])[1] || FH });
  const fnSignature = (f) => {
    const sz = (n) => (f.sizes?.[n] > 1 ? `${n}[${f.sizes[n]}]` : n);
    const outs = (f.outputs || []).map(sz);
    return `${outs.length === 1 ? outs[0] : `[${outs.join(", ")}]`} = ${f.name}(${(f.inputs || []).map(sz).join(", ")})`;
  };
  const stateOf = (c, name) => c.states.find((x) => x.name === name);
  /** Substates of the state named `name` (the top-level states for none). */
  const kidsOf = (c, name) => c.states.filter((x) => (x.parent || null) === (name || null));
  /** Is state x the state named `anc` or inside it? */
  function isUnder(c, x, anc) {
    for (let p = x, n = 0; p && n < 100; p = p.parent ? stateOf(c, p.parent) : null, n++) if (p.name === anc) return true;
    return false;
  }
  const depthOf = (c, x) => { let d = 0; for (let p = x; p.parent && stateOf(c, p.parent) && d < 100; p = stateOf(c, p.parent)) d++; return d; };
  const headH = (x) => 30 + 14 * ["entry", "during", "exit", "flow"].filter((k) => x[k]).length;
  /** A state's flow, for its box: none when it has no junctions. */
  const flowText = (x) => {
    const f = x.flow;
    if (!f || !(f.junctions || []).length) return "";
    const n = (f.transitions || []).length;
    return `${f.when && f.when !== "during" ? `${f.when} ` : ""}flow: ${f.junctions.length} junction${f.junctions.length === 1 ? "" : "s"}, ${n} segment${n === 1 ? "" : "s"}`;
  };
  function chartLayout(c) {
    c.states = c.states || [];
    c.transitions = c.transitions || [];
    // states without a place: a tree, each state's box around its own substates only
    CL.placeStates(c, { SW, SH, PAD, headH });
    // junctions without a place go in rows below the states
    const below = Math.max(0, ...c.states.map((x) => x.pos[1] + SH)) + 100;
    (c.junctions || []).forEach((j, i) => { if (!Array.isArray(j.pos)) j.pos = [100 + 180 * (i % 4), below + 120 * Math.floor(i / 4)]; });
    (c.functions || []).forEach((f, i) => { if (!Array.isArray(f.pos)) f.pos = [40 + 240 * i, -120]; });
  }
  /** Boxes of the states: a state without substates at its position, one with substates
   *  around them (its header above). `skip`: a state left out, with what is inside it. */
  function chartBoxes(c, skip) {
    const boxes = new Map();
    const box = (x, seen) => {
      if (boxes.has(x.name)) return boxes.get(x.name);
      const kids = kidsOf(c, x.name).filter((k) => !(skip && isUnder(c, k, skip)));
      let b;
      if (!kids.length || seen.has(x.name)) b = { x: x.pos[0], y: x.pos[1], w: SW, h: SH, kids: 0 };
      else {
        seen.add(x.name);
        const bs = kids.map((k) => box(k, seen));
        const x0 = Math.min(...bs.map((q) => q.x)) - PAD, y0 = Math.min(...bs.map((q) => q.y)) - headH(x) - 6;
        const x1 = Math.max(...bs.map((q) => q.x + q.w)) + PAD, y1 = Math.max(...bs.map((q) => q.y + q.h)) + PAD;
        b = { x: x0, y: y0, w: Math.max(x1 - x0, SW), h: y1 - y0, kids: kids.length };
      }
      boxes.set(x.name, b);
      return b;
    };
    c.states.filter((x) => !(skip && isUnder(c, x, skip))).forEach((x) => box(x, new Set()));
    return boxes;
  }
  /** The innermost state whose box holds (px, py), leaving out `skip` and what is inside it. */
  function stateAt(c, boxes, px, py, skip) {
    let best = null;
    for (const x of c.states) {
      if (skip && isUnder(c, x, skip)) continue;
      const b = boxes.get(x.name);
      if (b && px >= b.x && px <= b.x + b.w && py >= b.y && py <= b.y + b.h && (!best || depthOf(c, x) > depthOf(c, best))) best = x;
    }
    return best;
  }
  /** The substate entered by default in the state named `name` (or at the top). */
  function initialOf(c, name) {
    const kids = kidsOf(c, name);
    const want = name ? stateOf(c, name)?.initial : c.initial;
    // a default junction picks the substate when the state is entered: no state is marked
    if (want && junctionOf(c, want)) return null;
    return kids.find((k) => k.name === want) || kids[0];
  }
  /** Move state x into the state named p (none: the top level). */
  function reparent(c, x, p) {
    const old = x.parent ? stateOf(c, x.parent) : c;
    if (old && old.initial === x.name) delete old.initial;
    setOrDelete(x, "parent", p || undefined);
  }
  function enterChart(id) {
    st.chart = id;
    st.chartFn = null;
    st.chartFlow = null;
    st.sel = null;
    render();
    fit();
  }
  function exitChart() {
    dropEmptyFlow();
    st.chart = null;
    st.chartFn = null;
    st.chartFlow = null;
    st.sel = null;
    render();
    fit();
  }
  /** Open graphical function `name` of the open chart (none: back to the chart). */
  function enterFn(name) {
    dropEmptyFlow();
    st.chartFn = name || null;
    st.chartFlow = null;
    st.sel = null;
    render();
    fit();
  }
  /** Open the flow of state `name` of the open chart. */
  function enterFlow(name) {
    st.chartFn = null;
    st.chartFlow = name;
    st.sel = null;
    render();
    fit();
  }
  /** Leaving a flow that has no junctions: the state has no flow. */
  function dropEmptyFlow() {
    const c = chartBlock();
    const x = c && st.chartFlow && (c.states || []).find((s) => s.name === st.chartFlow);
    if (x && x.flow && !(x.flow.junctions || []).length && !(x.flow.transitions || []).length) delete x.flow;
  }
  /** Where the line from the centre of box b towards (tx, ty) leaves it. */
  function boxEdge(b, tx, ty) {
    const cx = b.x + b.w / 2, cy = b.y + b.h / 2;
    const dx = tx - cx, dy = ty - cy;
    const k = Math.min(b.w / 2 / Math.max(Math.abs(dx), 1e-9), b.h / 2 / Math.max(Math.abs(dy), 1e-9));
    return [cx + dx * k, cy + dy * k];
  }
  function transLabel(c, t) {
    const parts = [];
    const from = c.transitions.filter((x) => x.from === t.from);
    if (from.length > 1) parts.push(`${from.indexOf(t) + 1}:`);
    if (t.event) parts.push(t.count !== undefined ? `after(${t.count}, ${t.event})` : t.event);
    if (t.guard) parts.push(`[${t.guard}]`);
    if (t.after !== undefined) parts.push(`after(${t.after})`);
    if (t.before !== undefined) parts.push(`before(${t.before})`);
    if (t.every !== undefined) parts.push(`every(${t.every})`);
    if (t.action) parts.push(`/ ${t.action.replace(/\s+/g, " ")}`);
    return parts.join(" ");
  }
  /** Path and label position of transition t. */
  function transGeom(c, t, boxes) {
    const a = boxes.get(t.from), b = boxes.get(t.to);
    if (!a || !b) return null;
    if (a === b && a.junction) {
      const n = c.transitions.filter((x) => x.from === t.from && x.to === t.to).indexOf(t);
      const x = a.x + JR, y = a.y, r = 26 + 12 * n;
      return { d: `M${x - 5},${y} C${x - r},${y - 1.6 * r} ${x + r},${y - 1.6 * r} ${x + 5},${y - 3}`, lx: x, ly: y - 1.25 * r - 4 };
    }
    if (a === b) {
      const n = c.transitions.filter((x) => x.from === t.from && x.to === t.to).indexOf(t);
      const x = a.x + a.w - 30 - 34 * n, y = a.y;
      return { d: `M${x - 12},${y} C${x - 22},${y - 44} ${x + 22},${y - 44} ${x + 12},${y - 4}`, lx: x, ly: y - 42 };
    }
    // between a state and one inside it: from / to the inner state's left edge
    const inside = (p, q) => q.x >= p.x && q.y >= p.y && q.x + q.w <= p.x + p.w && q.y + q.h <= p.y + p.h;
    if (inside(a, b) || inside(b, a)) {
      const inner = inside(a, b) ? b : a;
      const p = [inner.x, inner.y + inner.h / 2], q = [inner.x - 40, inner.y + inner.h / 2 - 30];
      const d = inner === b ? `M${q[0]},${q[1]} Q${q[0]},${p[1]} ${p[0]},${p[1]}` : `M${p[0]},${p[1]} Q${q[0]},${p[1]} ${q[0]},${q[1]}`;
      return { d, lx: q[0], ly: q[1] - 6 };
    }
    const ca = [a.x + a.w / 2, a.y + a.h / 2], cb = [b.x + b.w / 2, b.y + b.h / 2];
    const len = Math.hypot(cb[0] - ca[0], cb[1] - ca[1]) || 1;
    const nx = -(cb[1] - ca[1]) / len, ny = (cb[0] - ca[0]) / len; // left normal
    // several segments between the same two: each its own bend, so all can be seen and picked.
    // Both directions: each on its own left side; one direction: spread around the straight line.
    const twin = c.transitions.some((x) => x.from === t.to && x.to === t.from);
    const same = c.transitions.filter((x) => x.from === t.from && x.to === t.to);
    const k = same.indexOf(t);
    const bend = twin ? 22 + 44 * k : (k - (same.length - 1) / 2) * 52;
    const p0 = boxEdge(a, cb[0] + nx * bend, cb[1] + ny * bend);
    const p1 = boxEdge(b, ca[0] + nx * bend, ca[1] + ny * bend);
    const mx = (p0[0] + p1[0]) / 2 + nx * bend, my = (p0[1] + p1[1]) / 2 + ny * bend;
    // the label beside the curve's middle (half way to the control point), on its outer side
    const side = bend < 0 ? -1 : 1, off = bend / 2 + side * (twin ? 17 : same.length > 1 ? 9 : 6);
    const hx = (p0[0] + p1[0]) / 2, hy = (p0[1] + p1[1]) / 2;
    return { d: `M${p0[0]},${p0[1]} Q${mx},${my} ${p1[0]},${p1[1]}`, lx: hx + nx * off, ly: hy + ny * off + (ny * side > 0 ? 8 : 0) };
  }
  /** Where a state's (or junction's) transition handle is, in box coordinates. */
  const handleAt = (b) => (b.junction ? [b.w + 7, b.h / 2] : [b.w, b.kids ? 15 : b.h / 2]);

  // animation: the active states of the open chart from the last (or running) simulation
  const chartPath = () => [...st.stack, st.chart].join("__");
  function chartTrace() {
    const src = st.live?.charts || st.result?.charts;
    return (st.chart && src && src[chartPath()]) || null;
  }
  const animEnd = () => (st.live ? st.live.time : st.model.t_end);
  function chartActive() {
    const tr = chartTrace();
    if (!tr || !tr.t.length) return null;
    const t = st.animT ?? Infinity;
    if (tr.t[0] > t + 1e-12) return new Set();
    let lo = 0, hi = tr.t.length - 1; // the last change at or before t
    while (lo < hi) { const m = (lo + hi + 1) >> 1; if (tr.t[m] <= t + 1e-12) lo = m; else hi = m - 1; }
    return new Set(tr.active[lo].map((k) => tr.states[k]));
  }
  function renderAnim() {
    const bar = st.root.querySelector(".me-anim");
    if (!bar) return;
    const tr = chartTrace();
    bar.classList.toggle("hidden", !tr);
    if (!tr) return;
    const end = animEnd();
    const range = bar.querySelector("input");
    range.max = String(end);
    range.value = String(st.animT ?? end);
    bar.querySelector(".t").textContent = `t = ${fmt(Math.min(st.animT ?? end, end))} s${st.live ? " (running)" : ""}`;
    bar.querySelector("button").textContent = st.animTimer ? "❚❚" : "▶";
  }
  function animPlay() {
    if (st.animTimer) { cancelAnimationFrame(st.animTimer); st.animTimer = null; return renderAnim(); }
    if (!chartTrace()) return;
    const end = animEnd();
    let t = st.animT == null || st.animT >= end ? 0 : st.animT;
    const speed = end / Math.min(10, Math.max(3, end)); // the whole run in 3 to 10 seconds
    let last = performance.now();
    const tick = (now) => {
      t += ((now - last) / 1000) * speed;
      last = now;
      if (t >= end || !st.chart) { t = end; st.animTimer = null; } else st.animTimer = requestAnimationFrame(tick);
      st.animT = t;
      if (st.chart) renderDiagram();
    };
    st.animTimer = requestAnimationFrame(tick);
  }

  function renderChart() {
    const c = chartView();
    chartLayout(c);
    const boxes = nodeBoxes(c);
    const active = c.fn ? null : chartActive();
    renderAnim();
    const gw = st.root.querySelector(".me-wires");
    const gb = st.root.querySelector(".me-blocks");
    gw.innerHTML = "";
    gb.innerHTML = "";
    st.root.querySelector(".me-empty-hint").classList.toggle("hidden", c.states.length + (c.junctions || []).length > 0);
    for (const f of c.functions || []) {
      const b = fnBox(f);
      const sel = st.sel && st.sel.kind === "fn" && st.sel.name === f.name;
      const g = svgEl("g", { class: "me-gfn" + (sel ? " selected" : ""), "data-fn": f.name, transform: `translate(${b.x} ${b.y})` }, gb);
      svgEl("title", {}, g).textContent = `graphical function ${fnSignature(f)} — double-click to open it; actions and guards call it by name`;
      svgEl("rect", { class: "body", width: b.w, height: b.h, rx: 4 }, g);
      svgEl("text", { class: "fkind", x: 10, y: 16 }, g).textContent = "function";
      svgEl("text", { class: "sname", x: 10, y: 38 }, g).textContent = clip(fnSignature(f), Math.round(b.w / 7.6));
    }
    for (const j of c.junctions || []) {
      const b = boxes.get(j.name);
      const sel = st.sel && st.sel.kind === "junction" && st.sel.name === j.name;
      const start = c.fn ? (c.fn.start || c.junctions[0]?.name) === j.name : c.initial === j.name || c.states.some((x) => x.initial === j.name);
      const g = svgEl("g", { class: "me-junction" + (sel ? " selected" : ""), "data-junction": j.name, transform: `translate(${b.x + JR} ${b.y + JR})` }, gb);
      svgEl("title", {}, g).textContent = `junction ${j.name} — the segments leaving it are tried in order; drag its dot onto a state or junction to add one`;
      svgEl("circle", { class: "body", r: JR }, g);
      svgEl("text", { class: "jname", x: 0, y: JR + 13, "text-anchor": "middle" }, g).textContent = clip(j.name, 14);
      svgEl("circle", { class: "me-port out me-handle", cx: JR + 7, cy: 0, r: 5, "data-handle": j.name }, g);
      if (start) {
        svgEl("circle", { class: "me-initial", cx: -JR - 26, cy: 0, r: 5 }, g);
        svgEl("path", { class: "me-wire", d: `M${-JR - 21},0 L${-JR - 3},0`, "marker-end": "url(#meArrow)" }, g);
      }
    }
    const order = [...c.states].sort((a, b) => depthOf(c, a) - depthOf(c, b));
    for (const x of order) {
      const b = boxes.get(x.name);
      const kids = b.kids > 0;
      const up = x.parent ? stateOf(c, x.parent) : c;
      const sel = st.sel && st.sel.kind === "state" && st.sel.name === x.name;
      const cls = ["me-state", kids ? "composite" : "", up?.parallel ? "par" : "", sel ? "selected" : "", active?.has(x.name) ? "active" : ""].filter(Boolean).join(" ");
      const g = svgEl("g", { class: cls, "data-state": x.name, transform: `translate(${b.x} ${b.y})` }, gb);
      svgEl("title", {}, g).textContent = `${x.name}${kids ? (x.parallel ? " — parallel substates" : " — substates") : ""} — drag the dot on the right onto another state to add a transition; drag the state into another to nest it`;
      svgEl("rect", { class: "body", width: b.w, height: b.h, rx: kids ? 10 : 14 }, g);
      const name = svgEl("text", { class: "sname", x: 12, y: 19 }, g);
      name.textContent = clip(x.name, Math.round(b.w / 8.5));
      svgEl("line", { class: "sep", x1: 0, x2: b.w, y1: 26, y2: 26 }, g);
      let y = 40;
      for (const k of ["entry", "during", "exit", "flow"]) {
        const text = k === "flow" ? flowText(x) : x[k] && `${k}: ${x[k].replace(/\s+/g, " ")}`;
        if (!text) continue;
        const tx = svgEl("text", { class: "saction", x: 10, y }, g);
        tx.textContent = clip(text, Math.round(b.w / 6.3));
        y += 14;
      }
      if (x.history && kids) {
        const hb = svgEl("g", { class: "me-history", transform: `translate(${b.w - 18} 13)` }, g);
        svgEl("circle", { r: 9 }, hb);
        const ht = svgEl("text", { y: 3.5, "text-anchor": "middle" }, hb);
        ht.textContent = x.history === "deep" ? "H*" : "H";
        svgEl("title", {}, hb).textContent = `${x.history} history: entering ${x.name} resumes ${x.history === "deep" ? "all the substates" : "the substate"} active when it was left`;
      }
      const [hx, hy] = handleAt(b);
      svgEl("circle", { class: "me-port out me-handle", cx: hx, cy: hy, r: 6, "data-handle": x.name }, g);
      if (!up?.parallel && initialOf(c, x.parent) === x) {
        const iy = kids ? 15 : b.h / 2;
        svgEl("circle", { class: "me-initial", cx: -30, cy: iy, r: 5 }, g);
        svgEl("path", { class: "me-wire", d: `M-25,${iy} L-6,${iy}`, "marker-end": "url(#meArrow)" }, g);
      }
    }
    c.transitions.forEach((t, i) => {
      const g = transGeom(c, t, boxes);
      if (!g) return;
      const sel = st.sel && st.sel.kind === "trans" && st.sel.index === i;
      // above the states, so arrows into substates stay visible
      svgEl("path", { d: g.d, class: "me-wire me-trans" + (sel ? " selected" : ""), "marker-end": "url(#meArrow)" }, gb);
      svgEl("path", { d: g.d, class: "me-wire-hit", "data-trans": i }, gb);
      const label = transLabel(c, t);
      if (label) {
        const tx = svgEl("text", { class: "me-trans-label" + (sel ? " selected" : ""), x: g.lx, y: g.ly, "text-anchor": "middle", "data-trans": i }, gb);
        tx.textContent = clip(label, 44);
        svgEl("title", {}, tx).textContent = label;
      }
    });
  }
  function addJunction(x, y) {
    const v = chartView();
    if (!v) return;
    chartLayout(v);
    const name = freeNodeName(v, v.fn ? "j" : "j");
    mutate(() => {
      const j = { name, pos: [Math.round(x / 10) * 10, Math.round(y / 10) * 10] };
      if (v.fn) v.fn.junctions.push(j);
      else (v.junctions = v.junctions || []).push(j);
      st.sel = { kind: "junction", name };
    });
  }
  function addFunction(x, y) {
    const c = chartBlock();
    if (!c || st.chartFn || st.chartFlow) return;
    let n = 1;
    while (fnOf(c, `f${n}`)) n++;
    const name = `f${n}`;
    mutate(() => {
      (c.functions = c.functions || []).push({ name, inputs: ["x"], outputs: ["y"], pos: [Math.round(x / 10) * 10, Math.round(y / 10) * 10],
        junctions: [{ name: "a", pos: [80, 80] }, { name: "b", pos: [320, 80] }], transitions: [{ from: "a", to: "b", action: "y = x;" }] });
      st.sel = { kind: "fn", name };
    });
  }
  function addState(x, y) {
    const c = chartView();
    if (c.fn) return toast(`A ${c.flowOf ? "flow" : "graphical function"} has junctions only: add a junction`, true);
    chartLayout(c);
    const name = freeNodeName(c, "S");
    const into = stateAt(c, chartBoxes(c), x + SW / 2, y + SH / 2);
    mutate(() => {
      const s = { name, pos: [Math.round(x / 10) * 10, Math.round(y / 10) * 10] };
      if (into) s.parent = into.name;
      c.states.push(s);
      st.sel = { kind: "state", name };
    });
  }
  /** Rename node `from` (a state or junction) to `to` in the transitions of c. */
  /** Code with the name `from` (a whole word, not a field after a dot, outside strings and comments) renamed `to`. */
  function renameWord(code, from, to) {
    if (!code) return code;
    // strings ("…", and '…' where a quote cannot be a transpose) and comments stay as they are
    return code.replace(/%[^\n]*|"[^"\n]*"|(?<![\w)\]}'.])'[^'\n]*'|(?<![\w.])[A-Za-z_]\w*/g, (m) => (m === from ? to : m));
  }
  /** Rename graphical function `from` to `to` in every action and guard of chart `chart` and of its functions. */
  function renameCalls(chart, from, to) {
    for (const x of chart.states || []) for (const k of ["entry", "during", "exit"]) if (x[k]) x[k] = renameWord(x[k], from, to);
    const segs = [...(chart.transitions || []), ...(chart.functions || []).flatMap((f) => f.transitions || []), ...(chart.states || []).flatMap((x) => x.flow?.transitions || [])];
    for (const t of segs) for (const k of ["guard", "action"]) if (t[k]) t[k] = renameWord(t[k], from, to);
  }
  function renameNode(c, from, to) {
    for (const t of c.transitions) { if (t.from === from) t.from = to; if (t.to === from) t.to = to; }
    // a default junction is named by the `initial` of the chart or of a state
    if (!c.fn) for (const x of [c, ...(c.states || [])]) if (x.initial === from) x.initial = to;
  }
  function renderChartProps(box) {
    const c = chartView();
    const sel = st.sel;
    if (sel && sel.kind === "junction") {
      const j = junctionOf(c, sel.name);
      if (!j) { st.sel = null; return renderChartProps(box); }
      const h = el("h3", {}, box, j.name);
      el("span", { class: "type" }, h, "Junction");
      field(box, "Name", j.name, (v) => {
        v = v.trim();
        if (!v) throw new Error("required");
        if (v !== j.name && (stateOf(c, v) || junctionOf(c, v))) throw new Error("name already used");
        mutate(() => {
          renameNode(c, j.name, v);
          if (c.fn && c.fn.start === j.name) c.fn.start = v;
          j.name = v;
          st.sel.name = v;
        });
      });
      const out = c.transitions.filter((t) => t.from === j.name);
      el("div", { class: "info" }, box, c.fn
        ? `${out.length} segment(s) leave it. The ${c.flowOf ? "flow" : "function"} goes along the first one whose guard holds, running its action; where none does, the ${c.flowOf ? "flow ends" : "function returns"}.`
        : `${out.length} segment(s) leave it, tried in order. A path from a state through junctions to a state is taken only when every guard on it holds; its actions then run in order.`);
      const row = el("div", { class: "row" }, box);
      if (c.fn && (c.fn.start || c.junctions[0]?.name) !== j.name) el("button", { onclick: () => mutate(() => (c.fn.start = j.name)) }, row, "Make start");
      el("button", { onclick: () => deleteSelection(), title: "Delete (Del)" }, row, "Delete junction");
      return;
    }
    if (c.flowOf && !sel) {
      const f = c.fn;
      const h = el("h3", {}, box, `Flow of ${c.flowOf}`);
      el("span", { class: "type" }, h, "Flow");
      const js = f.junctions.map((j) => [j.name, j.name]);
      if (js.length) field(box, "Start junction", f.start || js[0][0], (v) => mutate(() => { if (v === js[0][0]) delete f.start; else f.start = v; }), { options: js });
      field(box, "Runs after", f.when || "during", (v) => mutate(() => { if (v === "during") delete f.when; else f.when = v; }), {
        options: [["entry", "the entry action: once, when the state is entered"], ["during", "the during action: each time the state runs"], ["exit", "the exit action: once, when the state is left"]],
      });
      const help = el("div", { class: "help" }, box);
      help.innerHTML = `A flow of junctions inside the state <b>${escHtml(c.flowOf)}</b>: it runs after the state's ${escHtml(f.when || "during")} action (a during flow before the substates run). It starts at the start junction and at each junction takes the first segment whose guard holds, running its action; it ends at a junction where none does. Loops are allowed. Unlike a graphical function, its actions change the chart's outputs and variables and send events, as the state's own actions do; <code>duration(C)</code> measures in the state.`;
      const row = el("div", { class: "row" }, box);
      el("button", { onclick: () => enterFn(null) }, row, "Back to the chart");
      el("button", { onclick: () => { const x = stateOf(c.chart, c.flowOf); st.chartFlow = null; mutate(() => { delete x.flow; st.sel = null; }); } }, row, "Delete flow");
      return;
    }
    if ((sel && sel.kind === "fn") || (c.fn && !sel)) {
      const f = c.fn || fnOf(c, sel.name);
      if (!f) { st.sel = null; return renderChartProps(box); }
      const chart = c.chart || c;
      const h = el("h3", {}, box, f.name);
      el("span", { class: "type" }, h, "Graphical function");
      el("div", { class: "info" }, box, fnSignature(f));
      field(box, "Name", f.name, (v) => {
        v = v.trim();
        if (!isName(v)) throw new Error("not a valid name");
        if (v !== f.name && fnOf(chart, v)) throw new Error("name already used");
        mutate(() => { renameCalls(chart, f.name, v); if (st.chartFn === f.name) st.chartFn = v; if (st.sel?.kind === "fn") st.sel.name = v; f.name = v; });
      }, { hint: "its calls in the chart's actions and guards are renamed too" });
      sizedNames(box, f, null, "inputs", "Inputs (names)");
      sizedNames(box, f, null, "outputs", "Outputs (names)", true);
      const js = (f.junctions || []).map((j) => [j.name, j.name]);
      if (js.length) field(box, "Start junction", f.start || js[0][0], (v) => mutate(() => { if (v === js[0][0]) delete f.start; else f.start = v; }), { options: js });
      const help = el("div", { class: "help" }, box);
      help.innerHTML = `A flow of junctions: it starts at the start junction and at each junction takes the first segment whose guard holds, running its action; it returns at a junction where none does. Loops are allowed. The code sees the function's inputs, outputs and own variables, and reads (but does not change) the chart's inputs, outputs, variables and parameters and the time <code>t</code>. Its own inputs and outputs written as <code>x[3]</code> are vectors. Call it from actions and guards as <code></code>.`;
      [...help.querySelectorAll("code")].pop().textContent = fnSignature(f);
      const row = el("div", { class: "row" }, box);
      if (!c.fn) el("button", { onclick: () => enterFn(f.name) }, row, "Open function");
      else el("button", { onclick: () => enterFn(null) }, row, "Back to the chart");
      el("button", { onclick: () => { if (!c.fn) return deleteSelection(); const name = f.name; st.chartFn = null; mutate(() => { chart.functions = chart.functions.filter((x) => x.name !== name); if (!chart.functions.length) delete chart.functions; st.sel = null; }); } }, row, "Delete function");
      return;
    }
    if (sel && sel.kind === "state") {
      const x = stateOf(c, sel.name);
      if (!x) { st.sel = null; return renderChartProps(box); }
      const h = el("h3", {}, box, x.name);
      el("span", { class: "type" }, h, "State");
      field(box, "Name", x.name, (v) => {
        v = v.trim();
        if (!v) throw new Error("required");
        if (v !== x.name && stateOf(c, v)) throw new Error("name already used");
        mutate(() => {
          for (const t of c.transitions) { if (t.from === x.name) t.from = v; if (t.to === x.name) t.to = v; }
          for (const o of [c, ...c.states]) if (o.initial === x.name) o.initial = v;
          for (const o of c.states) if (o.parent === x.name) o.parent = v;
          x.name = v;
          st.sel.name = v;
        });
      });
      for (const [k, hint] of [["entry", "runs when the state is entered"], ["during", "runs at each execution while the state stays active (before its substates)"], ["exit", "runs when the state is left (after its substates)"]]) {
        field(box, `${k[0].toUpperCase()}${k.slice(1)} action`, x[k] || "", (v) => mutate(() => setOrDelete(x, k, v.trim() ? v : undefined)), { textarea: 2, hint });
      }
      const inside = [["", "the chart (top level)"], ...c.states.filter((o) => !isUnder(c, o, x.name)).map((o) => [o.name, o.name])];
      field(box, "Inside", x.parent || "", (v) => mutate(() => reparent(c, x, v)), { options: inside, hint: "the state this one is a substate of; dragging a state into another does the same" });
      const kids = kidsOf(c, x.name);
      if (kids.length) {
        field(box, "Substates", x.parallel ? "parallel" : "exclusive", (v) => mutate(() => setOrDelete(x, "parallel", v === "parallel" ? true : undefined)),
          { options: [["exclusive", "exclusive (OR): one active at a time"], ["parallel", "parallel (AND): all active together"]], hint: "parallel substates run in the order they are listed, drawn with dashed borders" });
        if (!x.parallel) {
          field(box, "Initial substate", initialOf(c, x.name)?.name ?? x.initial, (v) => mutate(() => { if (v === kids[0].name) delete x.initial; else x.initial = v; }),
            { options: [...kids.map((k) => [k.name, k.name]), ...(c.junctions || []).map((j) => [j.name, `junction ${j.name}: its segments pick the substate`])],
              hint: "a junction: the first path from it whose guards hold picks the substate (the last path needs no guard)" });
        }
        field(box, "History", x.history || "", (v) => mutate(() => setOrDelete(x, "history", v || undefined)), {
          options: [["", "none: enter the initial substates"], ["shallow", "shallow (H): resume the last active substate"], ["deep", "deep (H*): resume all substates below"]],
        });
      }
      const row = el("div", { class: "row" }, box);
      const up = x.parent ? stateOf(c, x.parent) : c;
      if (up && !up.parallel && initialOf(c, x.parent) !== x) el("button", { onclick: () => mutate(() => (up.initial = x.name)) }, row, "Make initial");
      el("button", { title: "A flow of junctions that runs after the during action (or the entry or exit action), and can change outputs and variables", onclick: () => {
        if (flowText(x)) return enterFlow(x.name);
        mutate(() => { x.flow = { junctions: [{ name: "a", pos: [80, 80] }, { name: "b", pos: [320, 80] }], transitions: [{ from: "a", to: "b" }] }; });
        enterFlow(x.name);
      } }, row, flowText(x) ? "Open flow" : "Add flow");
      el("button", { onclick: () => deleteSelection(), title: "Delete (Del)" }, row, "Delete state");
      return;
    }
    if (sel && sel.kind === "trans") {
      const t = c.transitions[sel.index];
      if (!t) { st.sel = null; return renderChartProps(box); }
      const h = el("h3", {}, box, `${t.from} → ${t.to}`);
      // a segment leaving a junction (and every segment of a function) has only a guard and an action
      const segment = !!c.fn || !!junctionOf(c, t.from);
      el("span", { class: "type" }, h, segment ? "Segment" : "Transition");
      if (!segment) {
        const evs = [["", "none"], ...(chartBlock().events || []).map((e) => [e.name, e.name])];
        field(box, "Event", t.event || "", (v) => mutate(() => { setOrDelete(t, "event", v || undefined); if (!v) delete t.count; }), { options: evs, hint: "add events in the chart's properties" });
        if (t.event) {
          field(box, "Count", t.count ?? "", (v) => {
            const n = v.trim() === "" ? undefined : parseNum(v);
            if (n !== undefined && !(Number.isInteger(n) && n >= 1)) throw new Error("must be a whole number ≥ 1");
            mutate(() => setOrDelete(t, "count", n));
          }, { placeholder: "1", hint: `taken from the n-th time ${t.event} comes while the state is active, counted from when it was entered: after(n, ${t.event})` });
        }
      }
      field(box, "Guard", t.guard || "", (v) => mutate(() => setOrDelete(t, "guard", v.trim() || undefined)), { placeholder: "e.g. speed > 10", hint: c.fn && !c.flowOf ? "a condition on the function's inputs and variables" : "a condition on inputs, outputs, variables and t" });
      const num = (k, hint) => field(box, `${k} [s]`, t[k] ?? "", (v) => {
        const n = v.trim() === "" ? undefined : parseNum(v);
        if (n !== undefined && !(n >= 0)) throw new Error("must be ≥ 0");
        mutate(() => setOrDelete(t, k, n));
      }, { hint });
      if (!segment) {
        num("after", "only after the state has been active this long");
        num("before", "only while the state has been active less than this long (with an event: a press within 0.5 s)");
        num("every", "periodically; a self-transition with every keeps the state (an \"on every\" action)");
      }
      field(box, "Action", t.action || "", (v) => mutate(() => setOrDelete(t, "action", v.trim() ? v : undefined)), { textarea: 2, hint: segment ? (c.fn ? `runs when the ${c.flowOf ? "flow" : "function"} goes along this segment${c.flowOf ? "; it can change outputs and variables and send events" : ""}` : "runs (after the actions before it on the path) when the whole path is taken") : "runs when the transition is taken" });
      const same = c.transitions.filter((x) => x.from === t.from);
      const k = same.indexOf(t);
      el("label", {}, box, "Priority");
      el("div", { class: "info" }, box, `${k + 1} of ${same.length} ${segment ? "segments" : "transitions"} leaving ${t.from} (the first enabled one is taken${junctionOf(c, t.to) && !c.fn ? "; through a junction, only if a whole path to a state is enabled" : ""})`);
      const move = (dir) => {
        const other = same[k + dir];
        if (!other) return;
        mutate(() => {
          const i = c.transitions.indexOf(t), j = c.transitions.indexOf(other);
          [c.transitions[i], c.transitions[j]] = [c.transitions[j], c.transitions[i]];
          st.sel.index = j;
        });
      };
      const row = el("div", { class: "row" }, box);
      if (k > 0) el("button", { onclick: () => move(-1) }, row, "↑ Earlier");
      if (k < same.length - 1) el("button", { onclick: () => move(1) }, row, "↓ Later");
      el("button", { onclick: () => deleteSelection(), title: "Delete (Del)" }, row, "Delete transition");
      return;
    }
    if (c.fn) { st.sel = null; return renderChartProps(box); }
    const h = el("h3", {}, box, c.id);
    el("span", { class: "type" }, h, "State machine");
    el("div", { class: "info" }, box, `Inputs: ${(c.inputs || []).join(", ") || "none"} · outputs: ${(c.outputs || []).join(", ") || "none"} · events: ${eventsText(c.events) || "none"}`);
    chartSettings(box, c, diagram());
    const help = el("div", { class: "help" }, box);
    help.innerHTML = `<b>How to</b><br>Add states with the palette; drop one onto a state, or drag it there, to make it a substate. Drag the dot on a state's right edge onto another state (or onto itself) to add a transition. Click a state or a transition to edit its actions, guard and timing.<br>
      A <b>junction</b> branches a transition: the segments leaving it are tried in order (an if / elseif / else), and the path is taken only when it reaches a state. A <b>function</b> is a flow of junctions that actions and guards call by name; double-click it to edit it. A state's <b>flow</b> (Add flow, in its properties) runs after its during action (or its entry or exit action) and can change outputs and variables. Inputs and outputs written as <code>u[3]</code>, and variables with a vector value, are vectors: index them as <code>u(k)</code>.<br>
      Actions are Numera code over the inputs, outputs, variables and <code>t</code>; <code>send(name)</code> sends a local or output event. The chart runs every Ts: in each active state, the first enabled transition leaving it is taken (exits, action, entries); otherwise its during action runs and then its substates.<br>
      After a simulation the active states are highlighted; the bar at the top plays the run.<br><kbd>Esc</kbd> goes back to the diagram.`;
    el("div", { class: "row" }, box).appendChild(el("button", { onclick: () => exitChart() }, null, "Back to the diagram"));
  }

  // ------------------------------------------------------------ pointer interaction
  function onChartPointerDown(e) {
    const c = chartView();
    const [x, y] = toDiagram(e.clientX, e.clientY);
    const handle = e.target.closest("[data-handle]");
    const g = e.target.closest("[data-state]");
    const tr = e.target.closest("[data-trans]");
    const jg = e.target.closest("[data-junction]");
    const fg = e.target.closest("[data-fn]");
    if (e.button === 0 && handle) {
      st.drag = { kind: "newtrans", from: handle.dataset.handle };
      e.preventDefault();
      return;
    }
    if (e.button === 0 && (jg || fg)) {
      const kind = jg ? "junction" : "fn";
      const name = (jg || fg).dataset[jg ? "junction" : "fn"];
      const obj = jg ? junctionOf(c, name) : fnOf(c, name);
      const now = performance.now();
      if (fg && st.lastDown && st.lastDown.id === `fn:${name}` && now - st.lastDown.t < 450) {
        st.lastDown = null;
        enterFn(name);
        e.preventDefault();
        return;
      }
      st.lastDown = { id: `${kind}:${name}`, t: now };
      if (!st.sel || st.sel.kind !== kind || st.sel.name !== name) { st.sel = { kind, name }; renderDiagram(); renderProps(); }
      st.drag = { kind: "nodemove", obj, x0: obj.pos[0], y0: obj.pos[1], dx: x - obj.pos[0], dy: y - obj.pos[1], moved: false, before: JSON.stringify({ model: st.model, stack: st.stack }) };
      e.preventDefault();
      return;
    }
    if (e.button === 0 && g) {
      const x0 = stateOf(c, g.dataset.state);
      if (!st.sel || st.sel.kind !== "state" || st.sel.name !== x0.name) { st.sel = { kind: "state", name: x0.name }; renderDiagram(); renderProps(); }
      const before = JSON.stringify({ model: st.model, stack: st.stack });
      const boxes = chartBoxes(c);
      // a state with substates keeps where it is drawn, for when it has none left
      for (const s of c.states) { const b = boxes.get(s.name); if (b.kids) s.pos = [b.x, b.y]; }
      const b = boxes.get(x0.name);
      const group = c.states.filter((s) => isUnder(c, s, x0.name)).map((s) => ({ s, x: s.pos[0], y: s.pos[1] }));
      st.drag = { kind: "statemove", state: x0, x0: b.x, y0: b.y, dx: x - b.x, dy: y - b.y, group, moved: false, before };
      e.preventDefault();
      return;
    }
    if (e.button === 0 && tr) {
      st.sel = { kind: "trans", index: +tr.dataset.trans };
      renderDiagram();
      renderProps();
      return;
    }
    if (st.sel) { st.sel = null; renderDiagram(); renderProps(); }
    st.drag = { kind: "pan", x0: e.clientX, y0: e.clientY, vx: st.view.x, vy: st.view.y };
    svg().classList.add("panning");
  }

  function onPointerDown(e) {
    if (e.button !== 0 && e.button !== 1) return;
    svg().focus({ preventScroll: true });
    if (st.chart) return onChartPointerDown(e);
    const port = e.target.closest("[data-port]");
    const g = e.target.closest("[data-block]");
    const wire = e.target.closest("[data-wire]");
    const ctl = e.target.closest("[data-ctl]");
    if (e.button === 0 && ctl && g && !e.shiftKey && !e.metaKey && !e.ctrlKey && !st.locked) return ctlPointer(e, blockById(g.dataset.block));
    const [x, y] = toDiagram(e.clientX, e.clientY);
    const corner = e.target.closest("[data-size]");
    if (e.button === 0 && corner && g) {
      const b = blockById(g.dataset.block);
      const left = b.pos[0], top = b.pos[1];
      st.drag = { kind: "size", block: b, corner: corner.dataset.size, box: [left, top, left + blockW(b), top + blockH(b)], moved: false, before: JSON.stringify({ model: st.model, stack: st.stack }) };
      e.preventDefault();
      return;
    }
    if (e.button === 0 && port && g) {
      const b = blockById(g.dataset.block);
      st.drag = { kind: "wire", from: port.dataset.port, block: b, k: +port.dataset.k };
      e.preventDefault();
      return;
    }
    // from a physical port: a link to another port, or onto a link (its nearer end)
    const pport = e.target.closest("[data-pport]");
    if (e.button === 0 && pport && g) {
      const b = blockById(g.dataset.block);
      st.drag = { kind: "link", block: b, port: pport.dataset.pport, end: `${b.id}.${pport.dataset.pport}` };
      e.preventDefault();
      return;
    }
    const link = e.target.closest("[data-link]");
    if (e.button === 0 && link) {
      const i = +link.dataset.link;
      const P = st.linkPts?.[i];
      if (!(st.sel?.kind === "link" && st.sel.index === i)) { st.sel = { kind: "link", index: i }; renderDiagram(); renderProps(); }
      // a drag on the link moves the segment under the pointer, as on a wire
      if (P && P.length >= 2) st.drag = { kind: "segment", link: true, index: i, P, seg: nearestSeg(P, x, y), x0: x, y0: y, moved: false, before: JSON.stringify({ model: st.model, stack: st.stack }) };
      e.preventDefault();
      return;
    }
    if (e.button === 0 && g) {
      const b = blockById(g.dataset.block);
      // double-click (detected here: selecting re-renders the block between the clicks)
      const now = performance.now();
      if (st.lastDown && st.lastDown.id === b.id && now - st.lastDown.t < 450) {
        st.lastDown = null;
        if (b.type === "subsystem") { enter(b.id); e.preventDefault(); return; }
        if (b.type === "chart") { enterChart(b.id); e.preventDefault(); return; }
        if (b.type === "library_block") { if (b.linked === false) enter(b.id); else editLibraryBlock(b); e.preventDefault(); return; }
      } else {
        st.lastDown = { id: b.id, t: now };
      }
      const ids = selIds();
      if (e.shiftKey || e.metaKey || e.ctrlKey) {
        // add to the selection, or take it out
        selectBlocks(ids.includes(b.id) ? ids.filter((i) => i !== b.id) : [...ids, b.id]);
        renderDiagram();
        renderProps();
        if (!selIds().includes(b.id)) { e.preventDefault(); return; }
      } else if (!ids.includes(b.id)) { st.sel = { kind: "block", id: b.id }; renderDiagram(); renderProps(); }
      // all selected blocks move together
      const group = selIds().map(blockById).filter(Boolean).map((m) => ({ b: m, x: m.pos[0], y: m.pos[1] }));
      // dragged routes of wires and links between two moving blocks move with them
      const moving = new Set(group.map((m) => m.b.id)), dd = diagram();
      const routes = [...dd.connections.map((c) => [c, parseEnd(c[0]).id, parseEnd(c[1]).id]), ...(dd.links || []).map((l) => [l, PH.linkEnd(l[0]).id, PH.linkEnd(l[1]).id])]
        .filter(([c, a, z]) => wireData(c)?.points && moving.has(a) && moving.has(z)).map(([c]) => ({ c, points: wireData(c).points.map((p) => [...p]) }));
      st.drag = { kind: "move", block: b, group, routes, x0: b.pos[0], y0: b.pos[1], dx: x - b.pos[0], dy: y - b.pos[1], moved: false, before: JSON.stringify({ model: st.model, stack: st.stack }) };
      e.preventDefault();
      return;
    }
    const note = e.target.closest("[data-note]");
    if (e.button === 0 && note) {
      const i = +note.dataset.note, n = diagram().notes[i];
      if (!(st.sel?.kind === "note" && st.sel.index === i)) { st.sel = { kind: "note", index: i }; renderDiagram(); renderProps(); }
      st.drag = { kind: "notemove", note: n, x0: n.pos[0], y0: n.pos[1], dx: x - n.pos[0], dy: y - n.pos[1], moved: false, before: JSON.stringify({ model: st.model, stack: st.stack }) };
      e.preventDefault();
      return;
    }
    if (e.button === 0 && wire) {
      const i = +wire.dataset.wire;
      const P = st.wirePts?.[i];
      if (!(st.sel?.kind === "wire" && st.sel.index === i)) { st.sel = { kind: "wire", index: i }; renderDiagram(); renderProps(); }
      // a drag on the wire (not on its label) moves the segment under the pointer
      if (P && P.length >= 2 && wire.classList.contains("me-wire-hit")) {
        st.drag = { kind: "segment", index: i, P, seg: nearestSeg(P, x, y), x0: x, y0: y, moved: false, before: JSON.stringify({ model: st.model, stack: st.stack }) };
        e.preventDefault();
      }
      return;
    }
    if (e.button === 0 && !e.shiftKey) {
      // double-click on the background: a new text label there
      const now = performance.now();
      if (st.lastBg && now - st.lastBg.t < 450 && Math.hypot(e.clientX - st.lastBg.x, e.clientY - st.lastBg.y) < 6) {
        st.lastBg = null;
        addNote(x, y);
        e.preventDefault();
        return;
      }
      st.lastBg = { t: now, x: e.clientX, y: e.clientY };
    }
    if (e.button === 0 && e.shiftKey) {
      // a box drawn with Shift held selects the blocks it touches
      st.drag = { kind: "box", x0: x, y0: y, keep: selIds() };
      e.preventDefault();
      return;
    }
    if (st.sel) { st.sel = null; renderDiagram(); renderProps(); }
    st.drag = { kind: "pan", x0: e.clientX, y0: e.clientY, vx: st.view.x, vy: st.view.y };
    svg().classList.add("panning");
  }
  function boxBlocks(dr, x, y) {
    const [x0, x1] = [Math.min(dr.x0, x), Math.max(dr.x0, x)], [y0, y1] = [Math.min(dr.y0, y), Math.max(dr.y0, y)];
    return diagram().blocks.filter((b) => b.pos[0] < x1 && b.pos[0] + blockW(b) > x0 && b.pos[1] < y1 && b.pos[1] + blockH(b) > y0).map((b) => b.id);
  }

  function onPointerMove(e) {
    const dr = st.drag;
    if (!dr) return;
    if (dr.kind === "pan") {
      st.view.x = dr.vx + e.clientX - dr.x0;
      st.view.y = dr.vy + e.clientY - dr.y0;
      renderView();
    } else if (dr.kind === "move") {
      const [x, y] = toDiagram(e.clientX, e.clientY);
      const [nx, ny] = snapOn && !e.altKey ? snapPos(dr.block, x - dr.dx, y - dr.dy) : [Math.round(x - dr.dx), Math.round(y - dr.dy)];
      if (nx !== dr.block.pos[0] || ny !== dr.block.pos[1]) {
        for (const m of dr.group) m.b.pos = [m.x + nx - dr.x0, m.y + ny - dr.y0];
        for (const r of dr.routes) setWireData(r.c, "points", r.points.map(([px, py]) => [px + nx - dr.x0, py + ny - dr.y0]));
        dr.moved = true;
        renderDiagram();
      }
    } else if (dr.kind === "notemove") {
      const [x, y] = toDiagram(e.clientX, e.clientY);
      const nx = Math.round((x - dr.dx) / 5) * 5, ny = Math.round((y - dr.dy) / 5) * 5;
      if (nx !== dr.note.pos[0] || ny !== dr.note.pos[1]) {
        dr.note.pos = [nx, ny];
        dr.moved = true;
        renderDiagram();
      }
    } else if (dr.kind === "segment") {
      const [x, y] = toDiagram(e.clientX, e.clientY);
      if (!dr.moved && Math.hypot(x - dr.x0, y - dr.y0) < 3) return;
      const c = dr.link ? diagram().links[dr.index] : diagram().connections[dr.index];
      const P = dragSegment(dr.P, dr.seg, x, y);
      setWireData(c, "points", P.length > 2 ? P.slice(1, -1) : undefined);
      dr.moved = true;
      renderDiagram();
    } else if (dr.kind === "box") {
      const [x, y] = toDiagram(e.clientX, e.clientY);
      const t = st.root.querySelector(".me-temp");
      t.innerHTML = "";
      svgEl("rect", { class: "me-box", x: Math.min(dr.x0, x), y: Math.min(dr.y0, y), width: Math.abs(x - dr.x0), height: Math.abs(y - dr.y0) }, t);
      selectBlocks([...new Set([...dr.keep, ...boxBlocks(dr, x, y)])]);
      st.root.querySelectorAll(".me-block").forEach((g) => g.classList.toggle("selected", selIds().includes(g.dataset.block)));
    } else if (dr.kind === "size") {
      // the opposite corner stays where it is
      const step = snapOn && !e.altKey ? GRID : 1;
      const [x, y] = toDiagram(e.clientX, e.clientY).map((v) => Math.round(v / step) * step);
      const b = dr.block;
      let [x0, y0, x1, y1] = dr.box;
      if (dr.corner[1] === "e") x1 = Math.max(x, x0 + MIN_W); else x0 = Math.min(x, x1 - MIN_W);
      if (dr.corner[0] === "s") y1 = Math.max(y, y0 + minH(b)); else y0 = Math.min(y, y1 - minH(b));
      if (x1 - x0 !== blockW(b) || y1 - y0 !== blockH(b)) {
        b.pos = [x0, y0];
        b.size = [x1 - x0, y1 - y0];
        dr.moved = true;
        renderDiagram();
      }
    } else if (dr.kind === "statemove") {
      const [x, y] = toDiagram(e.clientX, e.clientY);
      const ox = Math.round((x - dr.dx - dr.x0) / 10) * 10, oy = Math.round((y - dr.dy - dr.y0) / 10) * 10;
      if (ox !== dr.ox || oy !== dr.oy) {
        for (const m of dr.group) m.s.pos = [m.x + ox, m.y + oy];
        dr.ox = ox;
        dr.oy = oy;
        dr.moved = true;
        renderDiagram();
      }
    } else if (dr.kind === "nodemove") {
      const [x, y] = toDiagram(e.clientX, e.clientY);
      const nx = Math.round((x - dr.dx) / 10) * 10, ny = Math.round((y - dr.dy) / 10) * 10;
      if (nx !== dr.obj.pos[0] || ny !== dr.obj.pos[1]) {
        dr.obj.pos = [nx, ny];
        dr.moved = true;
        renderDiagram();
      }
    } else if (dr.kind === "newtrans") {
      const [x, y] = toDiagram(e.clientX, e.clientY);
      const a = nodeBoxes(chartView()).get(dr.from);
      const [hx, hy] = handleAt(a);
      const t = st.root.querySelector(".me-temp");
      t.innerHTML = "";
      svgEl("path", { class: "me-wire temp", d: `M${a.x + hx},${a.y + hy} L${x},${y}`, "marker-end": "url(#meArrow)" }, t);
    } else if (dr.kind === "link") {
      const [x, y] = toDiagram(e.clientX, e.clientY);
      const p = pportXY(dr.block, dr.port);
      const t = st.root.querySelector(".me-temp");
      t.innerHTML = "";
      const tmp = svgEl("path", { class: "me-link temp", d: `M${p[0]},${p[1]} L${x},${y}` }, t);
      tmp.style.stroke = PH.DOMAIN_COLOR[portDomain(dr.end)] || "";
      st.root.querySelectorAll(".me-pport.target, .me-wire-hit.target").forEach((c) => c.classList.remove("target"));
      const to = linkTarget(e, dr);
      if (to?.el) to.el.classList.add("target");
    } else if (dr.kind === "wire") {
      const [x, y] = toDiagram(e.clientX, e.clientY);
      const b = dr.block;
      const p = dr.from === "out" ? outPort(b, dr.k) : inPort(b, dr.k);
      const t = st.root.querySelector(".me-temp");
      t.innerHTML = "";
      svgEl("path", { class: "me-wire temp", d: dr.from === "out" ? wirePath(p, [x + 6, y]) : wirePath([x, y], [p[0] + 6, p[1]]) }, t);
      st.root.querySelectorAll(".me-port.target").forEach((c) => c.classList.remove("target"));
      const over = document.elementFromPoint(e.clientX, e.clientY);
      const op = over && over.closest && over.closest("[data-port]");
      if (op && op.dataset.port !== dr.from) op.classList.add("target");
    }
  }

  /** Where a link being dragged would go: a physical port, or the nearer end of a link under the pointer. */
  function linkTarget(e, dr) {
    const over = document.elementFromPoint(e.clientX, e.clientY);
    const pp = over?.closest?.("[data-pport]"), og = pp?.closest("[data-block]");
    let end = null, el = null;
    if (pp && og) { end = `${og.dataset.block}.${pp.dataset.pport}`; el = pp; }
    const ln = !end && over?.closest?.("[data-link]");
    if (ln) {
      const l = diagram().links?.[+ln.dataset.link];
      if (!l) return null;
      const [x, y] = toDiagram(e.clientX, e.clientY);
      const dist = (s) => { const { id, port } = PH.linkEnd(s), p = pportXY(blockById(id), port); return Math.hypot(p[0] - x, p[1] - y); };
      end = dist(l[0]) <= dist(l[1]) ? l[0] : l[1];
      el = ln;
    }
    if (!end || end === dr.end) return null;
    const a = portDomain(dr.end), b = portDomain(end);
    const an = (w) => (/^[aeiou]/.test(w) ? "an" : "a");
    if (a && b && a !== b) return { bad: `${an(a) === "an" ? "An" : "A"} ${a} port cannot be joined to ${an(b)} ${b} port`, el: null };
    return { end, el };
  }
  function onPointerUp(e) {
    const dr = st.drag;
    if (!dr) return;
    st.drag = null;
    svg().classList.remove("panning");
    if (dr.kind === "box") {
      st.root.querySelector(".me-temp").innerHTML = "";
      renderDiagram();
      renderProps();
    } else if (dr.kind === "statemove" && dr.moved) {
      // dropped into another state: it becomes a substate there (or a top-level state)
      const c = chartView();
      const b = chartBoxes(c).get(dr.state.name);
      const into = stateAt(c, chartBoxes(c, dr.state.name), b.x + b.w / 2, b.y + Math.min(b.h / 2, 20), dr.state.name);
      if ((into?.name || undefined) !== (dr.state.parent || undefined)) reparent(c, dr.state, into?.name);
      st.undo.push(dr.before);
      st.redo = [];
      setDirty(true);
      render();
    } else if ((dr.kind === "move" || dr.kind === "size" || dr.kind === "notemove" || dr.kind === "segment" || dr.kind === "nodemove") && dr.moved) {
      st.undo.push(dr.before);
      st.redo = [];
      setDirty(true);
      if (dr.kind === "size" || dr.kind === "segment") renderProps();
    } else if (dr.kind === "newtrans") {
      st.root.querySelector(".me-temp").innerHTML = "";
      const over = document.elementFromPoint(e.clientX, e.clientY);
      const g = over && over.closest && (over.closest("[data-state]") || over.closest("[data-junction]"));
      if (g) {
        const c = chartView();
        const to = g.dataset.state ?? g.dataset.junction;
        mutate(() => { c.transitions.push({ from: dr.from, to }); st.sel = { kind: "trans", index: c.transitions.length - 1 }; });
      } else renderDiagram();
    } else if (dr.kind === "link") {
      st.root.querySelector(".me-temp").innerHTML = "";
      const to = linkTarget(e, dr);
      if (to?.bad) { toast(to.bad, true); renderDiagram(); } else if (to) addLink(dr.end, to.end); else renderDiagram();
    } else if (dr.kind === "wire") {
      st.root.querySelector(".me-temp").innerHTML = "";
      const over = document.elementFromPoint(e.clientX, e.clientY);
      const op = over && over.closest && over.closest("[data-port]");
      const og = op && op.closest("[data-block]");
      if (op && og && op.dataset.port !== dr.from) {
        const other = blockById(og.dataset.block);
        if (dr.from === "out") connect(dr.block, dr.k + 1, other, +op.dataset.k + 1);
        else connect(other, +op.dataset.k + 1, dr.block, dr.k + 1);
      } else {
        renderDiagram();
      }
    }
  }

  function onWheel(e) {
    e.preventDefault();
    if (e.ctrlKey || e.metaKey || Math.abs(e.deltaY) > 40 && !e.deltaX) {
      zoomAt(Math.exp(-e.deltaY * (e.ctrlKey ? 0.01 : 0.002)), e.clientX, e.clientY);
    } else {
      st.view.x -= e.deltaX;
      st.view.y -= e.deltaY;
      renderView();
    }
  }

  function onKey(e) {
    if (!isOpen()) return;
    const typing = /^(INPUT|TEXTAREA|SELECT)$/.test(document.activeElement?.tagName || "");
    const modKey = navigator.platform.toUpperCase().includes("MAC") ? e.metaKey : e.ctrlKey;
    const k = e.key.toLowerCase();
    // new, open and save: see fileCommand in app.js
    if (typing) return;
    // beside the notebook: only when the diagram has the focus
    if (document.body.dataset.split === "on" && !st.root.contains(document.activeElement)) return;
    if (modKey && k === "z") { e.preventDefault(); e.stopImmediatePropagation(); e.shiftKey ? restore(st.redo, st.undo) : restore(st.undo, st.redo); }
    else if (modKey && k === "y") { e.preventDefault(); e.stopImmediatePropagation(); restore(st.redo, st.undo); }
    else if (st.mode === "dash") {
      // the dashboard has keys of its own; copy, cut and paste go through the clipboard here
      if (modKey && !e.shiftKey && !e.altKey && (k === "c" || k === "x" || k === "v") && clipTarget() && dash?.editing()) onClipKey(k);
    }
    else if (modKey && k === "d") { e.preventDefault(); e.stopImmediatePropagation(); if (!st.chart) duplicateSelection(); }
    else if (modKey && k === "g" && !e.altKey && !st.chart) {
      // Ctrl/⌘ G: the selection into a subsystem; Ctrl/⌘ Shift G: a subsystem's blocks back out
      e.preventDefault();
      e.stopImmediatePropagation();
      const one = selIds().length === 1 ? blockById(selIds()[0]) : null;
      if (e.shiftKey) { if (one?.type === "subsystem") expandSubsystem(one.id); }
      else if (selIds().length) groupSelection();
    }
    else if (!modKey && !e.altKey && k === "r" && st.sel?.kind === "block" && !st.chart) {
      e.preventDefault();
      const bs = selIds().map(blockById).filter(Boolean);
      mutate(() => { for (const b of bs) { setOrDelete(b, "rotation", (rotOf(b) + (e.shiftKey ? 270 : 90)) % 360 || undefined); delete b.size; } });
    }
    else if (modKey && !e.shiftKey && !e.altKey && (k === "c" || k === "x" || k === "v") && clipTarget()) onClipKey(k); // the events follow
    else if (modKey && k === "a" && !st.chart) { e.preventDefault(); e.stopImmediatePropagation(); selectBlocks(diagram().blocks.map((b) => b.id)); renderDiagram(); renderProps(); }
    else if (e.ctrlKey && !e.altKey && (e.key === "PageDown" || e.key === "PageUp") && tabs.length > 1) {
      e.preventDefault();
      e.stopImmediatePropagation();
      switchTab((cur + (e.key === "PageDown" ? 1 : -1) + tabs.length) % tabs.length);
    }
    else if (e.key === "Delete" || e.key === "Backspace") { if (st.sel) { e.preventDefault(); deleteSelection(); } }
    else if (e.key === "Escape") { if (st.chart) { if (st.sel) { st.sel = null; render(); } else if (st.chartFn || st.chartFlow) enterFn(null); else exitChart(); } else if (st.stack.length) { st.stack.pop(); st.sel = null; render(); fit(); } else if (st.sel) { st.sel = null; render(); } }
  }

  // ------------------------------------------------------------ toolbar actions
  /** The properties panel folds to a narrow bar on the right; a click on the bar opens it again. */
  function setPropsCollapsed(on, root = st.root) {
    root.classList.toggle("props-collapsed", on);
    const bar = root.querySelector(".me-props-bar");
    const t = on ? "Show the properties" : "Hide the properties";
    bar.title = t;
    bar.setAttribute("aria-label", t);
    bar.setAttribute("aria-expanded", String(!on));
    try { localStorage.setItem("numera.propsCollapsed", on ? "1" : "0"); } catch {}
  }

  async function action(act) {
    switch (act) {
      case "undo": return restore(st.undo, st.redo);
      case "redo": return restore(st.redo, st.undo);
      case "save": return save(false);
      case "saveas": return save(true);
      case "props": return setPropsCollapsed(!st.root.classList.contains("props-collapsed"));
      case "simulate": return simulate();
      case "realtime": realtime.on = !realtime.on; saveRealtime(); return realtimeButton();
      case "record": recordNext = !recordNext; return recordButton();
      case "replay": return replay();
      case "codegen": return codegen();
      case "linearize": return linearizeModel();
      case "fit": return openFit();
      case "tune": return openTuning();
      case "close": return close();
      case "popout": return window.ModelView.popOut();
      case "dock": return window.ModelView.dock();
      case "zoomin": { const r = svg().getBoundingClientRect(); return zoomAt(1.25, r.left + r.width / 2, r.top + r.height / 2); }
      case "zoomout": { const r = svg().getBoundingClientRect(); return zoomAt(0.8, r.left + r.width / 2, r.top + r.height / 2); }
      case "fit": return fit();
      case "snap": return setSnap(!snapOn);
      case "animplay": return animPlay();
      case "hideresults": st.root.querySelector(".me-results").classList.add("hidden"); return;
      case "savecode": return saveCode();
    }
  }

  async function save(saveAs) {
    let path = st.path;
    // a file of the older .nmodel.json name is saved under the new extension
    const old = OLD_MODEL_EXT.test(path || "");
    if (!path || saveAs || old) {
      path = await pickSavePath((!st.path && st.suggested) || fileName().replace(OLD_MODEL_EXT, MODEL_EXT), [{ name: "Simulation model", extensions: ["nsim"] }]);
      if (!path) return;
      path = path.replace(OLD_MODEL_EXT, "").replace(/\.json$/i, "");
      if (!/\.nsim$/i.test(path)) path += MODEL_EXT;
    }
    try {
      const r = await call("save_model", { path, model: st.model });
      st.path = r.path;
      setDirty(false);
      addRecent(r.path);
      toast(`Saved ${fileName()}`);
      // a library block was edited, or the model moved next to other libraries
      loadLibraries();
    } catch (e) {
      toast(String(e), true);
    }
  }

  function showResults(tab) {
    st.resultTab = tab;
    st.root.querySelector(".me-results").classList.remove("hidden");
    renderResults();
  }

  // Simulations run in the kernel's background; the plots are refreshed from snapshots
  // while they run (live scopes), and the button stops them.
  // Recording and replay of real-time runs (sim's .nrec: what the run took in from its controls,
  // live inputs and parameter changes, step by step). Recording is asked for each run.
  let recordNext = false;
  function recordButton(rec) {
    const b = barEl?.querySelector(".me-rt-rec");
    if (!b) return;
    b.setAttribute("aria-pressed", String(recordNext || !!rec));
    b.classList.toggle("on-air", !!rec);
    b.textContent = rec ? `● REC ${rec.events ?? 0}` : "● Record";
    b.title = rec ? `Recording to ${rec.path}${rec.note ? ` — ${rec.note}` : ""}` : "Record what the next real-time run reads from its controls and live inputs to a file (.nrec), to replay it later";
  }
  const REC_FILTERS = [{ name: "Recording of a live run", extensions: ["nrec"] }];
  async function pickRecording() {
    if (window.__TAURI__?.dialog) return window.__TAURI__.dialog.open({ multiple: false, directory: false, filters: REC_FILTERS });
    return prompt("Recording to replay (path of a .nrec file):", "");
  }
  async function replay() {
    if (st.job) return toast("Stop the run first.");
    const path = await pickRecording();
    if (!path) return;
    let info;
    try { info = await call("recording_info", { path }); } catch (e) { return toast(String(e?.message || e).replace(/^Error:\s*/, ""), true); }
    if (!(await confirmReplay(path, info))) return;
    return simulate({ replay: path });
  }
  /** What a recording holds, before it is replayed: true to replay. */
  function confirmReplay(path, info) {
    return new Promise((resolve) => {
      const d = document.createElement("dialog");
      d.className = "nm-dialog me-replay-dialog";
      d.setAttribute("aria-labelledby", "meReplayTitle");
      const served = (info.points || []).filter((x) => x.served);
      const other = info.model && st.model?.name && info.model !== st.model.name;
      d.innerHTML = `<form method="dialog"><h3 id="meReplayTitle">Replay a recording</h3>
        <p class="me-replay-file"></p><ul class="me-replay-facts"></ul><p class="me-replay-warn err hidden"></p>
        <p class="hint">It runs as fast as possible with what the run took in, step by step; nothing connects and nothing is sent. The model must have the same live points.</p>
        <div class="nm-dialog-buttons"><button value="no">Cancel</button><button value="yes" class="primary">Replay</button></div></form>`;
      d.querySelector(".me-replay-file").textContent = String(path).split(/[\\/]/).pop();
      const facts = d.querySelector(".me-replay-facts");
      const li = (t) => { const x = document.createElement("li"); x.textContent = t; facts.appendChild(x); };
      li(`Model: ${info.model || "?"}`);
      if (Number.isFinite(info.duration)) li(`${fmt(info.duration)} s, ${info.steps ?? "?"} steps of ${fmt(info.dt)} s`);
      li(`${info.events ?? 0} values taken${info.updates ? `, ${info.updates} parameter change${info.updates === 1 ? "" : "s"}` : ""}`);
      if (info.complete === false) li("The recording ends early (the run did not finish writing it): it replays up to its last value.");
      if (served.length) li(`From: ${served.map((x) => x.block).join(", ")}`);
      if (other) { const w = d.querySelector(".me-replay-warn"); w.textContent = `It was recorded with the model “${info.model}”, not “${st.model.name}”: the replay stops at the first live point that differs.`; w.classList.remove("hidden"); }
      d.addEventListener("close", () => { d.remove(); resolve(d.returnValue === "yes"); });
      document.body.appendChild(d);
      d.showModal();
      d.querySelector('button[value="yes"]').focus();
    });
  }

  // ------------------------------------------------------------ parameter fitting (simfit)
  // A dialog around physical's simfit: workspace parameters with start and bounds, measured data
  // (a struct or table in the workspace) matched to signals the model records, the fit, and the
  // values written back. The kernel's fit job is used when it has one; until then the fit runs
  // as Numera code through `eval`, with its answer as JSON.
  const FIT = () => window.NumeraSimFit;
  const FIT_TMP = ["numera_fit_d_", "numera_fit_p_", "numera_fit_i_", "numera_fit_out_"];
  /** Runs simfit through eval (blocking); `onTick(text)` while it runs, from its output function's lines. */
  async function runFit(req, onTick, stopper) {
    const t0 = performance.now();
    let polling = true, last = null;
    const secs = () => `${Math.round((performance.now() - t0) / 1000)} s`;
    (async () => {
      while (polling) {
        await new Promise((r) => setTimeout(r, 400));
        const r = polling ? await call("eval_progress", {}).catch(() => null) : null;
        const p = FIT().fitProgress(r?.output).filter((x) => x.state === "iter").pop();
        if (p) last = p;
        if (polling) onTick(last ? `iteration ${last.iteration} · residual ${fmt(fitNum(last.resnorm))} · ${secs()}` : secs());
      }
    })();
    stopper.stop = () => call("interrupt", {}).catch(() => {});
    try {
      const r = await call("eval", { code: FIT().fitCode(req, FIT_TMP) });
      const out = String(r.output ?? "");
      if (r.error?.interrupted) throw Object.assign(new Error("stopped"), { stopped: true, iteration: last?.iteration });
      if (r.error) throw new Error(String(r.error.message || r.error).replace(/^error:\s*/, ""));
      const line = out.split("\n").reverse().find((l) => l.trim().startsWith("{"));
      if (!line) throw new Error(out.trim().replace(/^error:\s*/, "") || "simfit gave no answer");
      const j = JSON.parse(line);
      return { ...j.info, p: j.p, data: j.data, done: true };
    } finally {
      polling = false;
      call("eval", { code: `clear ${FIT().fitTemps(req, FIT_TMP).join(" ")}` }).catch(() => {});
    }
  }
  const fitNum = (x) => (Number.isFinite(x) ? +x.toPrecision(6) : x);
  /** A small plot of measured and simulated values. */
  function fitPlot(t, meas, simv, name) {
    const W = 300, H = 110, P = 6;
    const all = [...meas, ...simv].filter(Number.isFinite);
    if (!t?.length || !all.length) return "";
    const lo = Math.min(...all), hi = Math.max(...all), t0 = t[0], t1 = t[t.length - 1] || 1;
    const X = (v) => P + ((v - t0) / (t1 - t0 || 1)) * (W - 2 * P), Y = (v) => H - P - ((v - lo) / (hi - lo || 1)) * (H - 2 * P);
    const line = (ys) => ys.map((y, k) => `${k ? "L" : "M"}${X(t[k]).toFixed(1)},${Y(y).toFixed(1)}`).join("");
    return `<svg viewBox="0 0 ${W} ${H}" class="me-fit-plot" role="img" aria-label="${String(`${name}: measured and fitted`).replace(/[&<>"]/g, (c) => `&#${c.charCodeAt(0)};`)}"><path class="meas" d="${line(meas)}"/><path class="sim" d="${line(simv)}"/></svg>`;
  }
  async function openFit() {
    if (!st.model) return;
    // simfit plays a data column named after a top-level control into that block, as it was moved
    const playedControls = (columns) => columns.filter((c) => (st.model.blocks || []).some((b) => b.id === c && ["knob", "slider", "toggle", "push_button"].includes(b.type)));
    if (st.job) return toast("Stop the running simulation first", true);
    const vars = await call("variables", {}).catch(() => []);
    const varVal = Object.fromEntries((vars || []).filter((v) => v.size === "1×1" && Number.isFinite(Number(v.preview))).map((v) => [v.name, Number(v.preview)]));
    const init = FIT().initValues(st.model.init);
    // a name the workspace holds as more than one number (input data, a table) is not a parameter
    const big = new Set((vars || []).filter((v) => v.size !== "1×1").map((v) => v.name));
    const names = [...freeNames(st.model.blocks)].filter((n) => !n.includes("__") && !(big.has(n) && !(n in init))).sort();
    const datas = (vars || []).filter((v) => /^(struct|table)$/i.test(v.type));
    const signals = Object.keys(st.result?.signals || {});
    // the choices are remembered per model (its file, or its name while unsaved)
    const fitKey = st.path || `name:${st.model.name || ""}`;
    const fs = ((st.fitSettings ??= {})[fitKey] ??= { params: {}, experiments: [], weights: {} });
    if (!fs.experiments.length) fs.experiments.push({ kind: "var", data: "", file: "", time: "t", outputs: {}, vars: "" });
    const d = document.createElement("dialog");
    d.className = "nm-dialog me-fit-dialog";
    d.setAttribute("aria-labelledby", "meFitTitle");
    d.innerHTML = `<form method="dialog"><h3 id="meFitTitle">Fit parameters to measurements</h3>
      <p class="hint">Choose the workspace parameters to fit, with a start value and optional limits, and the measured data: a struct or table in the workspace, or a recorded run (.nrec), with the sample times and one column per measured signal. Several experiments are fitted together; a parameter ticked under Each gets one value per experiment (an initial condition). Each try simulates the model (simfit).</p>
      <fieldset><legend>Parameters</legend><table class="me-fit-params"><thead><tr><th scope="col">Fit</th><th scope="col">Name</th><th scope="col">Start</th><th scope="col">Lower</th><th scope="col">Upper</th><th scope="col" title="One value per experiment, such as an initial condition">Each</th></tr></thead><tbody></tbody></table></fieldset>
      <div class="me-fit-exps"></div>
      <div class="me-fit-more"><button type="button" data-fit="add">Add experiment</button><span class="me-fit-weights"></span></div>
      <div class="me-fit-run"><button type="button" class="primary" data-fit="run">Fit</button><button type="button" data-fit="stop" disabled>Stop</button><span class="me-fit-status" role="status"></span></div>
      <div class="me-fit-result"></div>
      <div class="nm-dialog-buttons"><button type="button" data-fit="write" disabled title="Set the fitted values in the workspace, and in the model's init code where it assigns them">Use these values</button><button value="close">Close</button></div></form>`;
    const tbody = d.querySelector("tbody");
    const rows = new Map();
    for (const n of names) {
      const tr = el("tr", {}, tbody);
      const keep = fs.params[n] || {};
      const start = keep.start ?? init[n] ?? varVal[n];
      const on = el("input", { type: "checkbox", "aria-label": `Fit ${n}` }, el("td", {}, tr));
      on.checked = !!keep.on;
      el("td", {}, tr, n);
      const inp = (v, label) => el("input", { type: "text", size: "8", value: v == null || v === "" ? "" : String(v), "aria-label": `${label} of ${n}`, placeholder: label === "Start" ? "value" : label === "Lower" ? "−∞" : "∞" }, el("td", {}, tr));
      const r = { on, start: inp(start, "Start"), lo: inp(keep.lo ?? "", "Lower"), hi: inp(keep.hi ?? "", "Upper") };
      r.each = el("input", { type: "checkbox", "aria-label": `One value of ${n} per experiment`, title: "One value per experiment (an initial condition)" }, el("td", {}, tr));
      r.each.checked = !!keep.each;
      rows.set(n, r);
    }
    if (!names.length) el("tr", {}, tbody).innerHTML = `<td colspan="6" class="muted">The model's blocks refer to no workspace variables: write a name (such as J) in a parameter to fit it.</td>`;
    const expBox = d.querySelector(".me-fit-exps");
    const weightBox = d.querySelector(".me-fit-weights");
    const status = d.querySelector(".me-fit-status");
    const result = d.querySelector(".me-fit-result");
    // the columns of each experiment's data, as last read
    const columnsOf = new Map();
    const sourceExpr = (e) => (e.kind === "file" ? (e.file ? `nrecread(${FIT().nmStr(e.file)})` : "") : e.data);
    const ticked = () => [...new Set(fs.experiments.flatMap((e) => Object.entries(e.outputs).filter(([c, o]) => o.on && (columnsOf.get(e) || []).includes(c) && c !== e.time).map(([, o]) => o.signal)))];
    function drawWeights() {
      weightBox.textContent = "";
      const sigs = ticked();
      if (!sigs.length) return;
      el("span", { class: "muted" }, weightBox, "Weights: ");
      for (const s of sigs) {
        const inp = el("input", { type: "text", size: "4", value: fs.weights[s] ?? "1", "aria-label": `Weight of ${s}`, title: `How much ${s} counts in the misfit (1: as measured)` }, el("label", {}, weightBox, `${s} `));
        inp.onchange = () => { fs.weights[s] = inp.value; };
      }
    }
    function drawExperiments() {
      expBox.textContent = "";
      fs.experiments.forEach((e, k) => drawExperiment(e, k));
      drawWeights();
    }
    function drawExperiment(e, k) {
      const many = fs.experiments.length > 1;
      const box = el("fieldset", { class: "me-fit-exp" }, expBox);
      const leg = el("legend", {}, box, many ? `Experiment ${k + 1}` : "Data");
      if (many) {
        const rm = el("button", { type: "button", class: "me-fit-rm", "aria-label": `Remove experiment ${k + 1}`, title: "Remove this experiment" }, leg, "×");
        rm.onclick = () => { fs.experiments.splice(k, 1); columnsOf.delete(e); drawExperiments(); };
      }
      const srcRow = el("div", { class: "me-fit-data" }, box);
      const sel = el("select", { "aria-label": many ? `Measured data of experiment ${k + 1}` : "Measured data" }, el("label", {}, srcRow, "Measured data "));
      el("option", { value: "" }, sel, datas.length ? "choose a variable…" : "no struct or table in the workspace");
      for (const v of datas) el("option", { value: v.name }, sel, `${v.name} (${v.type} ${v.size})`);
      el("option", { value: "\u0000file" }, sel, "Recorded run (.nrec file)…");
      sel.value = e.kind === "file" ? "\u0000file" : datas.some((v) => v.name === e.data) ? e.data : "";
      const fileRow = el("div", { class: "me-fit-file" }, box);
      const path = el("input", { type: "text", value: e.file || "", placeholder: "path of a .nrec file", "aria-label": "Recorded run" }, el("label", {}, fileRow, "File "));
      const browse = el("button", { type: "button" }, fileRow, "Browse…");
      fileRow.hidden = e.kind !== "file";
      const colBox = el("div", { class: "me-fit-cols" }, box);
      const varsIn = el("input", { type: "text", value: e.vars || "", placeholder: "Vin = Vin2; w0 = 0", "aria-label": `Workspace values for experiment ${k + 1}`,
        title: "Workspace values set for this run only, such as the input it was measured with (a From Workspace block's variable)" }, el("label", { class: "me-fit-vars" }, box, "Workspace values for this run "));
      varsIn.onchange = () => { e.vars = varsIn.value; };
      if (!signals.length && k === 0) el("p", { class: "hint" }, box, "Simulate the model once, so the signals it records can be matched to the data's columns.");
      async function load() {
        colBox.textContent = "";
        const expr = sourceExpr(e);
        if (!expr) { columnsOf.delete(e); drawWeights(); return; }
        const v = datas.find((x) => x.name === e.data);
        const code = e.kind !== "file" && /table/i.test(v?.type) ? `disp(jsonencode(${expr}.Properties.VariableNames))` : `disp(jsonencode(fieldnames(${expr})))`;
        let columns = [];
        try {
          const r = await call("eval", { code });
          if (r.error) throw new Error(String(r.error.message || r.error).replace(/^error:\s*/, ""));
          columns = [].concat(JSON.parse(String(r.output).trim().split("\n").pop()));
        } catch (err) {
          columnsOf.delete(e);
          el("p", { class: "err" }, colBox, e.kind === "file" ? `Cannot read the recording: ${err.message || err}` : `${e.data} has no columns`);
          drawWeights();
          return;
        }
        columnsOf.set(e, columns);
        if (!columns.length) { el("p", { class: "err" }, colBox, "The data has no columns"); return; }
        const tSel = el("select", { "aria-label": "Time column" }, el("label", {}, colBox, "Times "));
        for (const c of columns) el("option", { value: c }, tSel, c);
        tSel.value = columns.includes(e.time) ? e.time : columns.find((c) => /^(t|time)$/i.test(c)) || columns[0];
        e.time = tSel.value;
        const tbl = el("table", { class: "me-fit-map" }, colBox);
        tbl.innerHTML = `<thead><tr><th scope="col">Fit</th><th scope="col">Column</th><th scope="col">Model signal</th></tr></thead>`;
        const tb = el("tbody", {}, tbl);
        const played = playedControls(columns);
        if (played.length) el("p", { class: "hint" }, colBox, `Played back into their controls during the fit, as they were moved in the run: ${played.join(", ")}.`);
        const draw = () => {
          tb.textContent = "";
          for (const c of columns.filter((c) => c !== tSel.value)) {
            const tr = el("tr", {}, tb);
            const keep = e.outputs[c] || {};
            const on = el("input", { type: "checkbox", "aria-label": `Fit column ${c}` }, el("td", {}, tr));
            el("td", {}, tr, c);
            const sig = el("select", { "aria-label": `Signal for ${c}` }, el("td", {}, tr));
            for (const s of signals.length ? signals : [c]) el("option", { value: s }, sig, s);
            // a recording's block_2 is the model's block[2]
            const asSignal = (x) => (signals.includes(x) ? x : signals.find((s) => s === x.replace(/_(\d+)$/, "[$1]")));
            sig.value = keep.signal && (signals.includes(keep.signal) || !signals.length) ? keep.signal : asSignal(c) || sig.options[0]?.value;
            // ticked when it names a signal, or when the data has this one column
            on.checked = keep.on ?? (!!asSignal(c) || !signals.length || columns.length === 2);
            const save = () => { e.outputs[c] = { on: on.checked, signal: sig.value }; drawWeights(); };
            on.onchange = sig.onchange = save;
            e.outputs[c] = { on: on.checked, signal: sig.value };
          }
          drawWeights();
        };
        tSel.onchange = () => { e.time = tSel.value; draw(); };
        draw();
      }
      sel.onchange = () => {
        if (sel.value === "\u0000file") { e.kind = "file"; fileRow.hidden = false; if (!e.file) return browse.click(); }
        else { e.kind = "var"; e.data = sel.value; fileRow.hidden = true; }
        load();
      };
      path.onchange = () => { e.file = path.value.trim(); load(); };
      browse.onclick = async () => {
        const p = await pickRecording();
        if (!p) return;
        path.value = e.file = String(p);
        load();
      };
      load();
    }
    d.querySelector('[data-fit="add"]').onclick = () => {
      // a new experiment measures the same signals: it starts from the last one's choices
      const prev = fs.experiments[fs.experiments.length - 1];
      fs.experiments.push({ kind: "var", data: "", file: "", time: prev?.time || "t", outputs: {}, vars: prev?.vars || "" });
      drawExperiments();
      expBox.lastElementChild?.querySelector("select")?.focus();
    };
    drawExperiments();
    const num = (s, dflt) => { const t = String(s).trim().replace(/^−/, "-"); if (t === "") return dflt; const x = parseNum(t); if (!Number.isFinite(x) && !/^-?inf$/i.test(t)) throw new Error(`“${s}” is not a number`); return /^-?inf$/i.test(t) ? (t.startsWith("-") ? -Infinity : Infinity) : x; };
    const stopper = {};
    let last = null;
    const runBtn = d.querySelector('[data-fit="run"]'), stopBtn = d.querySelector('[data-fit="stop"]'), writeBtn = d.querySelector('[data-fit="write"]');
    function request() {
      const params = {};
      for (const [n, r] of rows) {
        fs.params[n] = { on: r.on.checked, start: r.start.value, lo: r.lo.value, hi: r.hi.value, each: r.each.checked };
        if (!r.on.checked) continue;
        const s = num(r.start.value, NaN);
        if (!Number.isFinite(s)) throw new Error(`${n} needs a start value`);
        const lo = num(r.lo.value, -Infinity), hi = num(r.hi.value, Infinity);
        if (!(lo <= s && s <= hi)) throw new Error(`the start of ${n} must lie between its limits`);
        params[n] = r.each.checked ? { start: s, lower: lo, upper: hi, each: true } : [s, lo, hi];
      }
      if (!Object.keys(params).length) throw new Error("Tick at least one parameter to fit");
      const many = fs.experiments.length > 1;
      const experiments = fs.experiments.map((e, k) => {
        const where = many ? `Experiment ${k + 1}: ` : "";
        const data = sourceExpr(e);
        if (!data) throw new Error(`${where}choose the measured data`);
        const columns = columnsOf.get(e);
        if (!columns) throw new Error(`${where}the data's columns could not be read`);
        const outputs = Object.entries(e.outputs).filter(([c, o]) => o.on && columns.includes(c) && c !== e.time).map(([c, o]) => ({ column: c, signal: o.signal }));
        if (!outputs.length) throw new Error(`${where}tick at least one measured column`);
        if (new Set(outputs.map((o) => o.signal)).size < outputs.length) throw new Error(`${where}each column needs a signal of its own`);
        let vs;
        try { vs = FIT().splitVars(e.vars); } catch (err) { throw new Error(`${where}${err.message}`); }
        return { data, time: e.time, outputs, vars: vs, controls: playedControls(columns).filter((c) => c !== e.time) };
      });
      const weights = {};
      for (const s of ticked()) {
        const w = num(fs.weights[s] ?? "1", 1);
        if (!(w >= 0)) throw new Error(`the weight of ${s} must be 0 or more`);
        weights[s] = w;
      }
      return { model: JSON.stringify(st.model), path: st.path || null, experiments, params, weights };
    }
    runBtn.onclick = async () => {
      result.textContent = "";
      let req;
      try { req = request(); } catch (e) {
        status.textContent = "";
        el("p", { class: "err" }, result, e.message);
        return;
      }
      if (!(await allowRun(st))) return;
      runBtn.disabled = true; stopBtn.disabled = false; writeBtn.disabled = true;
      status.textContent = "Fitting…";
      try {
        last = await runFit(req, (t) => (status.textContent = `Fitting… ${t}`), stopper);
        status.textContent = `Done: ${last.iterations ?? "?"} iteration${last.iterations === 1 ? "" : "s"}`;
        showFit(last, req);
        writeBtn.disabled = false;
      } catch (e) {
        status.textContent = "";
        el("p", { class: "err" }, result, e.stopped ? `Stopped${e.iteration != null ? ` at iteration ${e.iteration}` : ""}: no values were kept.` : String(e.message || e));
      } finally {
        runBtn.disabled = false; stopBtn.disabled = true;
      }
    };
    stopBtn.onclick = () => stopper.stop?.();
    function showFit(r, req) {
      result.textContent = "";
      const many = req.experiments.length > 1;
      const tbl = el("table", { class: "me-fit-table" }, result);
      tbl.innerHTML = `<caption>Fitted values</caption><thead><tr><th scope="col">Parameter</th><th scope="col">Value</th><th scope="col">± std</th><th scope="col">95 % interval</th><th scope="col"></th></tr></thead>`;
      const tb = el("tbody", {}, tbl);
      for (const x of FIT().fitRows(r)) {
        const tr = el("tr", {}, tb);
        el("th", { scope: "row" }, tr, x.k != null ? `${x.name}, experiment ${x.k}` : x.name);
        el("td", {}, tr, fmt(fitNum(x.value)));
        el("td", {}, tr, x.std != null ? fmt(fitNum(x.std)) : "–");
        el("td", {}, tr, x.ci ? `${fmt(fitNum(x.ci[0]))} … ${fmt(fitNum(x.ci[1]))}` : "–");
        el("td", { class: x.determined ? "muted" : "err" }, tr, x.determined ? "" : "not determined");
      }
      const fits = el("p", { class: "me-fit-pct" }, result);
      fits.textContent = "Fit: " + FIT().fitPercents(r).map(({ signal, values }) =>
        `${signal} ${values.map((f, k) => `${fmt(+f.toFixed(1))} %${values.length > 1 ? ` (experiment ${k + 1})` : ""}`).join(", ")}`).join("; ");
      for (const n of [].concat(r.notes || [])) if (n) el("p", { class: "me-fit-note" }, result, n);
      const plots = el("div", { class: "me-fit-plots" }, result);
      const sims = [].concat(r.sim || []), dts = [].concat(r.data || []);
      // the data's field of a signal: its column's name in the first experiment that has it (sim-fit.js)
      const field = new Map();
      for (const e of req.experiments) for (const o of e.outputs) if (!field.has(o.signal)) field.set(o.signal, FIT().fieldFor(o));
      req.experiments.forEach((e, k) => {
        const s = sims[k] || {}, dt = dts[k] || {};
        for (const o of e.outputs) {
          const fig = el("figure", {}, plots);
          fig.innerHTML = fitPlot(dt.t || s.t, [].concat(dt[field.get(o.signal)] || []), [].concat(s[o.signal] || []), o.signal);
          el("figcaption", {}, fig, `${many ? `Experiment ${k + 1}, ` : ""}${o.signal}: measured (${o.column}) and fitted`);
        }
      });
    }
    writeBtn.onclick = async () => {
      if (!last?.p) return;
      // a value per experiment has no one place in the model
      const perRun = Object.entries(last.p).filter(([, v]) => Array.isArray(v)).map(([n]) => n);
      const entries = Object.entries(last.p).filter(([, v]) => Number.isFinite(v));
      let init = st.model.init || "", inInit = [];
      for (const [n, v] of entries) { const nx = FIT().setInitValue(init, n, String(fitNum(v))); if (nx != null) { init = nx; inInit.push(n); } }
      if (inInit.length) mutate(() => { st.model.init = init; });
      try { if (entries.length) await call("eval", { code: entries.map(([n, v]) => `${n} = ${v};`).join(" ") }); } catch {}
      window.NumeraApp?.refreshVariables?.();
      toast(`${entries.length ? `${entries.map(([n]) => n).join(", ")} set in the workspace${inInit.length ? ` and in the init code (${inInit.join(", ")})` : ""}` : "Nothing set"}${perRun.length ? `; ${perRun.join(", ")} (one value per experiment) left as they were` : ""}`);
    };
    d.addEventListener("close", () => { stopper.stop?.(); d.remove(); });
    document.body.appendChild(d);
    d.showModal();
    (tbody.querySelector("input") || expBox.querySelector("select"))?.focus();
  }
  async function simulate(opts = {}) {
    if (st.job) {
      // second press: stop the running simulation
      try { await call("simulate_model_stop", { job: st.job }); } catch (e) { /* already finished */ }
      return;
    }
    // a press while the run is being started (a question open): one start at a time
    if (st.starting) return;
    const s = st; // the tab the run starts from, also if another is shown meanwhile
    s.starting = true;
    let run;
    try { run = await startRun(opts); } finally { s.starting = false; }
    return run;
  }
  async function startRun(opts) {
    if (!(await allowRun(st))) return;
    let job;
    const model = st.model;
    const replaying = opts.replay || null;
    const rt = realtime.on && !replaying ? { speed: realtime.speed, until_stopped: realtime.forever } : null;
    // a recording of this run: asked where, each time (cancel: no run)
    let record;
    if (rt && recordNext) {
      const stem = (st.path ? fileName().replace(/\.[^.]+$/, "") : model.name || "run") + "-" + new Date().toISOString().slice(0, 16).replace(/[:T]/g, "-");
      record = await pickSavePath(`${stem}.nrec`, REC_FILTERS);
      if (!record) return;
      if (!/\.nrec$/i.test(record)) record += ".nrec";
    }
    // another tab shown while the run starts: the run belongs to the diagram it started from
    const elsewhere = () => (st.model === model ? null : tabs.find((t) => t.s?.model === model)?.s);
    // the signals the dashboard shows are read by hidden display blocks, or by name
    const probe = dashProbe(model);
    // a real-time run with live blocks connects only as allowed now (desktop's connections.js)
    let grant;
    const buses = rt ? busConnections(model) : undefined;
    if (rt && (usesConnections(model) || buses)) {
      let plan = null;
      try { plan = await call("live_plan", { model, path: st.path || undefined, connections: buses }); } catch (e) { if (!/unknown command|not a command|no command/i.test(String(e))) { st.error = String(e); showResults("plots"); return; } }
      if (plan?.links?.length && window.NumeraConnections?.confirmLive) {
        grant = await window.NumeraConnections.confirmLive(plan);
        if (!grant) return;
      }
    }
    try {
      job = (await call("simulate_model_start", { model: probe.model, path: st.path || undefined, realtime: rt || undefined, live: grant, connections: buses, record, replay: replaying || undefined })).job;
    } catch (e) {
      const other = elsewhere();
      if (other) { Object.assign(other, { result: null, live: null, error: String(e), resultsShown: true }); return; }
      if (st.model !== model) return;
      st.result = null;
      st.live = null;
      st.error = String(e);
      showResults("plots");
      return;
    }
    const other = elsewhere();
    const live = { time: 0, t_end: rt?.until_stopped || replaying ? null : model.t_end, figures: [], realtime: rt && { speed: rt.speed }, replay: replaying };
    const rtState = { jobRealtime: !!rt, rtSent: rt ? JSON.stringify(model) : "", rtError: null, dashWhere: probe.where, dashVals: null, replayPath: replaying };
    if (record) { recordNext = false; recordButton({ path: record, events: 0 }); } // one recording per press
    if (other) { Object.assign(other, { job, result: null, values: null, error: null, live, resultsShown: true, ...rtState }); return; }
    if (st.model !== model) { call("simulate_model_stop", { job }).catch(() => {}); return; } // closed meanwhile
    st.result = null;
    st.values = null;
    st.animT = null;
    st.live = live;
    Object.assign(st, rtState);
    st.error = null;
    if (st.mode !== "dash") showResults("plots");
    dash?.refresh();
    st.starting = false; // started: from here a press stops it
    return follow(job);
  }

  function simulateButton() {
    const btn = barEl?.querySelector('[data-act="simulate"]');
    if (!btn) return;
    btn.innerHTML = `${barIcon(st.job ? "stop" : "simulate")}<span class="lbl">${st.job ? "Stop" : "Simulate"}</span>`;
    btn.title = st.job ? "Stop the simulation" : realtime.on ? "Simulate in real time, with live scopes" : "Simulate and plot the scopes and outports";
    btn.setAttribute("aria-label", btn.title);
  }

  // Real-time runs: paced to the clock (with a speed factor). While one runs, every change of
  // the model goes to it and is taken between two steps if only numbers changed.
  const realtime = (() => {
    try { return { on: false, speed: 1, forever: false, ...JSON.parse(localStorage.getItem("numera.realtime") || "{}") }; } catch { return { on: false, speed: 1, forever: false }; }
  })();
  function saveRealtime() {
    try { localStorage.setItem("numera.realtime", JSON.stringify(realtime)); } catch {}
    simulateButton();
  }
  function realtimeButton() {
    const btn = barEl?.querySelector('[data-act="realtime"]');
    if (!btn) return;
    btn.setAttribute("aria-pressed", String(realtime.on));
    barEl.querySelector(".me-rt").classList.toggle("hidden", !realtime.on);
    barEl.querySelector(".me-rt-speed").value = String(realtime.speed);
    barEl.querySelector(".me-rt-end").value = realtime.forever ? "stop" : "t_end";
    busPickers();
    simulateButton();
  }
  // CAN and serial blocks are linked per run (simulate_model_start's `connections`), not per block
  const BUS_KINDS = { can: ["can", "udp"], serial: ["serial", "udp"] };
  const usesBus = (d, bus) => (d?.blocks || []).some((b) => b.type.startsWith(`${bus}_`) || (b.type === "subsystem" && usesBus(b, bus)));
  let busList = null;
  function busPickers() {
    for (const sel of barEl?.querySelectorAll(".me-rt-bus") || []) {
      const bus = sel.dataset.bus, chosen = realtime[bus] || "";
      sel.classList.toggle("hidden", !realtime.on || !usesBus(st.model, bus));
      const names = (busList || []).filter((c) => BUS_KINDS[bus].includes(c.kind)).map((c) => c.name);
      if (chosen && !names.includes(chosen)) names.push(chosen);
      sel.innerHTML = "";
      el("option", { value: "" }, sel, `${bus === "can" ? "CAN" : "serial"}: simulated`);
      for (const n of names) el("option", { value: n }, sel, `${bus === "can" ? "CAN" : "serial"}: ${n}`);
      el("option", { value: "@manage" }, sel, "Connections…");
      sel.value = chosen;
    }
    if (busList === null && barEl?.querySelector(".me-rt-bus:not(.hidden)")) {
      busList = [];
      call("connections", {}).then((r) => { busList = r?.connections || []; busPickers(); }).catch(() => {});
    }
  }
  /** The run's CAN and serial connections, for the model's blocks that use them, or undefined. */
  function busConnections(model) {
    const out = {};
    for (const bus of ["can", "serial"]) if (realtime[bus] && usesBus(model, bus)) out[bus] = realtime[bus];
    return Object.keys(out).length ? out : undefined;
  }
  // one call at a time; the last model counts
  async function rtSync() {
    const s = st;
    if (!s.job || !s.jobRealtime || s.rtBusy) { if (s.rtBusy) s.rtAgain = true; return; }
    const model = JSON.stringify(s.model);
    if (model === s.rtSent) return;
    s.rtBusy = true;
    s.rtSent = model;
    try {
      await call("simulate_model_update", { job: s.job, model: dashProbe(JSON.parse(model)).model, path: s.path || undefined });
      s.rtError = null;
    } catch (e) {
      s.rtError = String(e);
    }
    s.rtBusy = false;
    if (s.rtAgain) { s.rtAgain = false; if (st === s) rtSync(); }
  }

  // Show the progress and the result of a running simulation.
  async function follow(job) {
    st.job = job;
    if (st.liveJob !== job) { st.liveJob = job; st.liveSeen = null; st.liveList = null; } // a new run: no old states
    // a loop of its own: switching tabs ends it, and coming back starts a new one
    const gen = (followGen += 1);
    const gone = () => st.job !== job || followGen !== gen;
    simulateButton();
    try {
      for (;;) {
        await new Promise((r) => setTimeout(r, 150));
        if (gone()) return; // the editor was closed, another run started, or another tab shown
        const names = window.NumeraDashboard?.polledNames(st.dashWhere || {}) || [];
        st.poll = call("simulate_model_poll", names.length ? { job, signals: names } : { job });
        const p = await st.poll;
        if (gone()) return;
        const rec = p.realtime?.recording;
        if (rec) recordButton(rec);
        const liveNow = JSON.stringify(p.realtime?.live || null);
        if ((p.values && Object.keys(p.values).length) || liveNow !== st.liveSeen) {
          if (p.values && Object.keys(p.values).length) st.values = p.values;
          if (liveNow !== st.liveSeen) { st.liveSeen = liveNow; st.liveList = p.realtime?.live || null; }
          if (st.mode !== "dash") renderDiagram();
          for (const line of st.root?.querySelectorAll(".me-props .me-live-state[data-live]") || []) {
            const b = diagram().blocks.find((x) => x.id === line.dataset.live);
            if (b) liveLine(line, b);
          }
        }
        dashTake(p);
        if (p.done) {
          st.result = p;
          st.live = null;
          // the model has run: pde2d blocks may now show their mesh
          if (st.chart || diagram().blocks.some((b) => b.type === "pde2d")) renderDiagram();
          if (p.saved?.length) window.NumeraApp?.refreshVariables?.();
          break;
        }
        if (p.figures.length || (st.chart && p.charts && Object.keys(p.charts).length)) {
          st.live = p;
          if (st.resultTab === "plots" && !st.root.querySelector(".me-results").classList.contains("hidden")) renderResults();
          if (st.chart) renderDiagram();
          dash?.refresh();
        }
      }
    } catch (e) {
      if (gone()) return;
      st.result = null;
      if (/simulation stopped/.test(String(e)) && st.live && st.live.figures.length) {
        st.live.stopped = true; // keep the plots up to where it stopped
        st.error = null;
      } else {
        st.live = null;
        st.error = /simulation stopped/.test(String(e)) ? "Simulation stopped." : String(e);
      }
    } finally {
      if (st.job === job) {
        st.job = null;
        st.jobRealtime = false;
        st.replayPath = null;
        recordButton();
        simulateButton();
      }
    }
    showResults("plots");
  }

  async function codegen() {
    if (!(await allowRun(st))) return;
    try {
      st.code = await call("codegen_model", { model: st.model });
      st.codeError = null;
      st.codeTab = 1;
    } catch (e) {
      st.code = null;
      st.codeError = String(e);
    }
    showResults("code");
  }

  async function saveCode() {
    let dir;
    if (window.__TAURI__) dir = await window.__TAURI__.dialog.open({ directory: true, multiple: false });
    else dir = prompt("Folder to write the C files to:", `${(st.model.name || "model").replace(/\W/g, "_")}_c`);
    if (!dir || !(await allowRun(st))) return;
    try {
      await call("codegen_model", { model: st.model, dir });
      toast(`Wrote ${st.code.files.length} files to ${dir}`);
    } catch (e) {
      toast(String(e), true);
    }
  }

  // ------------------------------------------------------------ linearization
  const linSettings = () => (st.linSet ||= { op: "initial", t: 0, ts: "", name: "linsys" });
  async function linearizeModel() {
    st.resultTab = "linear";
    st.root.querySelector(".me-results").classList.remove("hidden");
    const ls = linSettings();
    if (!(st.model.linearization || []).length) {
      st.lin = null;
      st.linError = "Mark linearization points first: select a wire and pick input, output or loop under Linearization point.";
      return renderResults();
    }
    if (!(await allowRun(st))) return;
    st.linError = null;
    st.lin = { busy: true };
    renderResults();
    try {
      const args = { model: st.model, op: ls.op, t: ls.t, name: ls.name || "linsys", path: st.path || "" };
      if (String(ls.ts).trim() !== "") args.ts = parseNum(String(ls.ts));
      const sweep = TT.sweepArg(ls.sweep);
      if (sweep?.error) throw new Error(sweep.error);
      if (sweep) args.sweep = sweep;
      st.lin = await call("linearize_model", args);
    } catch (e) {
      st.lin = null;
      st.linError = String(e);
    }
    renderResults();
  }
  function renderLinear(body, meta) {
    const ls = linSettings();
    const form = el("div", { class: "me-lin-form" }, body);
    const opSel = el("select", { title: "Where to linearize" }, el("label", {}, form, "Operating point "));
    for (const [v, t] of [["initial", "initial state"], ["trim", "steady state (trim)"], ["snapshot", "simulated up to t"]]) el("option", { value: v }, opSel, t);
    opSel.value = ls.op;
    opSel.onchange = () => { ls.op = opSel.value; renderResults(); };
    if (ls.op === "snapshot") {
      const t = el("input", { type: "text", value: String(ls.t), size: "6", title: "time in s" }, el("label", {}, form, "t [s] "));
      t.onchange = () => { ls.t = Number(t.value) || 0; };
    }
    const ts = el("input", { type: "text", value: String(ls.ts), size: "6", placeholder: "auto", title: "sample time of the result: empty = continuous for a continuous model, else the slowest rate; 0 = continuous" }, el("label", {}, form, "Ts [s] "));
    ts.onchange = () => { ls.ts = ts.value; };
    const nm = el("input", { type: "text", value: ls.name, size: "8", title: "workspace variable for the system (a cell array of systems for a sweep)" }, el("label", {}, form, "Save as "));
    nm.onchange = () => { ls.name = nm.value.trim() || "linsys"; };
    TT.sweepEditor(form, ls, { el, onchange: () => renderResults() });
    el("button", { class: "primary", onclick: () => linearizeModel() }, form, "Linearize");
    if (st.linError) { el("div", { class: "me-error" }, body, st.linError); return; }
    const r = st.lin;
    if (!r) {
      el("div", { class: "empty" }, body, "Select a wire and set its Linearization point (input, output or loop), then press Linearize.");
      return;
    }
    if (r.busy) { el("div", { class: "empty" }, body, "Linearizing…"); return; }
    if (r.sweep) return renderSweep(body, meta, r);
    const kind = r.ts > 0 ? `discrete, Ts = ${fmt(r.ts)} s` : "continuous";
    meta.title = meta.textContent = `${r.states.length} states · ${r.inputs.length} input${r.inputs.length === 1 ? "" : "s"} · ${r.outputs.length} output${r.outputs.length === 1 ? "" : "s"} · ${kind} · in the workspace as ${r.name}`;
    const grid = el("div", { class: "me-lin" }, body);
    el("figure", { style: "margin:0" }, grid).innerHTML = r.figure; // Numera's own SVG renderer
    const side = el("div", { class: "me-lin-info" }, grid);
    const line = (k, v) => { const d = el("div", {}, side); el("b", {}, d, k + " "); d.appendChild(document.createTextNode(v)); };
    line("Inputs", r.inputs.join(", "));
    line("Outputs", r.outputs.join(", "));
    line("States", r.states.join(", ") || "none");
    if (r.delays.length) line("Internal delays", r.delays.map((d) => fmt(d) + " s").join(", "));
    if (r.margins) {
      const m = r.margins;
      line("Gain margin", m.gm_db === null ? "∞" : `${fmt(m.gm_db)} dB at ${fmt(m.wcg)} rad/s`);
      line("Phase margin", m.pm === null ? "∞" : `${fmt(m.pm)}° at ${fmt(m.wcp)} rad/s`);
    }
    if (r.poles) line("Poles", r.poles.map(([re, im]) => (im ? `${fmt(re)} ${im < 0 ? "−" : "+"} ${fmt(Math.abs(im))}i` : fmt(re))).join(", ") || "none");
    if (r.op.residual !== null) line("Steady state", `equations met to ${r.op.residual.toExponential(1)}`);
    for (const n of r.notes) el("div", { class: "note" }, side, n);
    if (r.matrices) {
      const mat = (x) => x.map((row) => row.map((v) => fmt(v)).join("  ")).join("\n");
      el("pre", { class: "me-code" }, side, ["A", "B", "C", "D"].map((k) => `${k} =\n${mat(r.matrices[k.toLowerCase()]) || "  []"}`).join("\n\n"));
    }
    el("div", { class: "help" }, side, `Use it in the console, e.g. bode(${r.name}), margin(${r.name}), step(feedback(${r.name}, 1)).`);
  }

  /** The models of a sweep: one Bode diagram with a curve each, and a row each. */
  function renderSweep(body, meta, r) {
    const sw = r.sweep;
    const kind = r.ts > 0 ? `discrete, Ts = ${fmt(r.ts)} s` : "continuous";
    meta.title = meta.textContent = `${sw.points.length} models (${sw.kind === "charts" ? "one per combination of chart states" : `a grid of ${sw.names.join(", ")}`}) · ${kind} · in the workspace as ${r.name}{1…${sw.points.length}}`;
    const grid = el("div", { class: "me-lin" }, body);
    const fig = el("figure", { style: "margin:0" }, grid);
    fig.innerHTML = r.figure; // Numera's own SVG renderer
    const side = el("div", { class: "me-lin-info" }, grid);
    // a click on a row highlights that model's curves (again: all of them)
    const view = st.sweepView && st.sweepView.figure === r.figure ? st.sweepView : (st.sweepView = { figure: r.figure, pick: null, only: false });
    const rows = [];
    const show = () => {
      const svg = fig.querySelector("svg");
      const ok = svg && TT.sweepHighlight(svg, sw.points.length, view.pick, view.only);
      rows.forEach((tr, k) => tr.classList.toggle("picked", ok && view.pick === k));
      only.disabled = !ok || view.pick == null;
    };
    const bar = el("label", { class: "me-sweep-only", title: "show only the model picked in the table" }, side);
    const only = el("input", { type: "checkbox" }, bar);
    only.checked = view.only;
    only.onchange = () => { view.only = only.checked; show(); };
    bar.append(" only the picked model");
    const tbl = el("table", { class: "me-sweep-table" }, side);
    const head = el("tr", {}, tbl);
    for (const h of ["", sw.kind === "charts" ? "Active states" : "Point", "Gain margin", "Phase margin", "Poles"]) el("th", {}, head, h);
    sw.points.forEach((p, k) => {
      const tr = el("tr", { title: "Click to highlight its curves; click again for all" }, tbl);
      rows.push(tr);
      tr.onclick = () => { view.pick = view.pick === k ? null : k; show(); };
      el("td", {}, tr, String(k + 1));
      el("td", { title: sw.kind === "charts" ? `${p.active.join(", ")}: first entered at t = ${fmt(p.entered)} s, linearized at ${fmt(p.t)} s` : p.label }, tr, p.label);
      const m = p.margins;
      el("td", {}, tr, !m ? "—" : m.gm_db === null ? "∞" : `${fmt(m.gm_db)} dB`);
      el("td", {}, tr, !m ? "—" : m.pm === null ? "∞" : `${fmt(m.pm)}°`);
      const ok = TT.stable(p.poles, r.ts);
      el("td", { class: ok === "unstable" ? "unstable" : "", title: TT.polesText(p.poles, fmt) || "with internal delays" }, tr, ok || "—");
    });
    const notes = [...new Set(sw.points.flatMap((p) => p.notes))];
    for (const n of notes) el("div", { class: "note" }, side, n);
    el("div", { class: "help" }, side, `Use them in the console, e.g. bode(${r.name}{1}, ${r.name}{2}) or cellfun(@(s) max(real(pole(s))), ${r.name}).`);
    show();
  }

  /** How a real-time run kept up with the clock. */
  function realtimeText(rt) {
    const n = rt.overruns || 0;
    const late = n ? ` (latest ${fmt(1000 * rt.max_late)} ms)` : "";
    const rec = rt.recording;
    const recText = rec ? ` · recorded ${rec.events ?? 0} values${rec.updates ? ` and ${rec.updates} change${rec.updates === 1 ? "" : "s"}` : ""} (${fmtBytes(rec.bytes || 0)}) to ${String(rec.path || "").split(/[\\/]/).pop()}${rec.note ? ` — ${rec.note}` : ""}` : "";
    return `${n} overrun${n === 1 ? "" : "s"}${late} · load ${(100 * (rt.load || 0)).toFixed(0)}%, most ${(100 * (rt.max_load || 0)).toFixed(0)}%${rt.updates ? ` · ${rt.updates} change${rt.updates === 1 ? "" : "s"} taken` : ""}${recText}`;
  }
  const fmtBytes = (n) => (n < 1024 ? `${n} B` : n < 1048576 ? `${(n / 1024).toFixed(0)} kB` : `${(n / 1048576).toFixed(1)} MB`);
  function replayText(p) {
    return p ? `replaying ${String(p).split(/[\\/]/).pop()}` : "";
  }

  function renderResults() {
    const head = st.root.querySelector(".me-results-head");
    head.querySelectorAll(".tab").forEach((t) => t.classList.toggle("active", t.dataset.tab === st.resultTab));
    const meta = head.querySelector(".meta");
    const body = st.root.querySelector(".me-results-body");
    body.innerHTML = "";
    meta.textContent = meta.title = "";
    if (st.resultTab === "plots") {
      if (st.live) {
        const pct = st.live.t_end > 0 ? Math.min(100, (100 * st.live.time) / st.live.t_end) : 0;
        const rt = st.live.realtime;
        const when = st.live.t_end == null ? `t = ${fmt(st.live.time)} s` : `t = ${fmt(st.live.time)} s of ${fmt(st.live.t_end)} s (${pct.toFixed(0)}%)`;
        meta.textContent = `${st.live.stopped ? "stopped" : "running"}${rt ? ` in real time ×${rt.speed}` : ""}${st.replayPath ? ` · ${replayText(st.replayPath)}` : ""} · ${when}${rt?.steps ? ` · ${realtimeText(rt)}` : ""}`;
        meta.title = meta.textContent;
        if (rt) {
          const note = st.rtError || (rt.note ? `Not taken while running: ${rt.note}` : "");
          el("div", { class: note ? "me-error" : "hint me-rt-hint" }, body, note || "Change parameters in the diagram: the run takes them between two steps.");
        }
        const grid = el("div", { class: "me-plots" }, body);
        for (const f of st.live.figures) el("figure", { style: "margin:0" }, grid).innerHTML = f; // Numera's own SVG renderer
        if (!st.live.figures.length) el("div", { class: "empty" }, body, "Simulating…");
        return;
      }
      if (st.error) { el("div", { class: "me-error" }, body, st.error); return; }
      if (!st.result) { el("div", { class: "empty" }, body, "Press ▶ Simulate to plot the scopes and outports."); return; }
      const r = st.result;
      const s = r.stats;
      meta.title = meta.textContent = `${r.replay ? `replayed ${r.replay.events ?? 0} values${r.replay.updates ? `, ${r.replay.updates} changes` : ""}${r.replay.note ? ` — ${r.replay.note}` : ""} · ` : ""}${r.realtime ? `real time ×${r.realtime.speed}: ${realtimeText(r.realtime)} · ` : ""}${r.solver || st.model.solver || "rk4"} · ${s.steps} steps${s.rejected ? ` (${s.rejected} rejected${s.dense_rejected ? `, ${s.dense_rejected} for output accuracy` : ""})` : ""} · ${s.rhs_evals} evaluations${s.jacobians ? ` · ${s.jacobians} Jacobians` : ""}${r.events.length ? ` · ${r.events.length} events` : ""} · ${r.t.length} points`;
      const grid = el("div", { class: "me-plots" }, body);
      for (const f of r.figures) {
        const fig = el("figure", { style: "margin:0" }, grid);
        fig.innerHTML = f; // produced by Numera's own SVG renderer
      }
      if (r.saved?.length) el("div", { class: "info" }, body, `Saved: ${r.saved.join(" · ")}`);
      if (!r.figures.length && !r.saved?.length) el("div", { class: "empty" }, body, "Add a scope or outport block to see signals here.");
    } else if (st.resultTab === "live") {
      renderTuning(body);
    } else if (st.resultTab === "linear") {
      renderLinear(body, meta);
    } else {
      if (st.codeError) { el("div", { class: "me-error" }, body, st.codeError); return; }
      if (!st.code) { el("div", { class: "empty" }, body, "Press Generate C to produce allocation-free C99 code."); return; }
      meta.textContent = st.code.files.some((f) => f.name === "CMakeLists.txt")
        ? "A complete program for the board: save the files, then see README.md."
        : "C99, static memory: call init() once, then step() every dt.";
      const tabs = el("div", { class: "me-code-tabs" }, body);
      st.code.files.forEach((f, i) => el("button", { class: i === st.codeTab ? "active" : "", onclick: () => { st.codeTab = i; renderResults(); } }, tabs, f.name));
      el("span", { style: "flex:1" }, tabs);
      el("button", { "data-act": "savecode", title: "Write the files to a folder" }, tabs, "Save files…");
      el("pre", { class: "me-code" }, body, st.code.files[st.codeTab].content);
    }
  }

  // ------------------------------------------------------------ live tuning of the board
  // st.tune holds the connection: plain data, because it can move to another window. The
  // model is the place to edit; every change of a parameter in it is passed on to the board.
  const tuning = () => !!st.model?.target?.tuning;
  const WINDOWS = [5, 10, 30, 120];

  function tuningButtons() {
    const on = tuning() || !!st.tune;
    barEl.querySelector('[data-act="tune"]').classList.toggle("hidden", !on);
    st.root.querySelector('.tab[data-tab="live"]').classList.toggle("hidden", !on);
    if (!on && st.resultTab === "live") { st.resultTab = "plots"; renderResults(); }
  }

  async function openTuning() {
    showResults("live");
    if (!st.tune) await findPorts();
  }

  const DESKTOP_TUNING = "udp://127.0.0.1:17725";
  const onDesktop = () => st.model?.target?.board === "desktop";
  async function findPorts() {
    try { st.ports = await call("serial_ports", {}); } catch (e) { st.ports = []; }
    if (onDesktop()) st.ports = [DESKTOP_TUNING, ...st.ports];
    if (st.resultTab === "live" && !st.tune) renderResults();
  }

  async function connectBoard(port) {
    st.tuneError = null;
    st.port = port;
    try {
      const r = await call("tune_start", { model: st.model, port });
      followBoard((st.tune = { ...r, port, window: 10, poll: null, note: "" }));
    } catch (e) {
      st.tuneError = String(e);
    }
    renderResults();
  }

  function stopTuning() {
    if (!st.tune) return;
    call("tune_stop", { job: st.tune.job }).catch(() => {});
    st.tune = null;
    st.tuneError = null;
  }

  // Show what the board does until the connection ends.
  async function followBoard(t) {
    while (st.tune === t) {
      try {
        const p = await call("tune_poll", { job: t.job, window: t.window });
        if (st.tune !== t) return;
        t.poll = p;
        if (p.status === "ended") throw p.error || "The connection ended.";
        updateTuning();
      } catch (e) {
        if (st.tune !== t) return;
        stopTuning();
        st.tuneError = String(e);
        tuningButtons();
        if (st.resultTab === "live") renderResults();
        return;
      }
      await new Promise((r) => setTimeout(r, 200));
    }
  }

  // Pass changes of the model on to the board; one call at a time, the last one counts.
  let syncing = false, syncAgain = false, synced = "";
  async function tuneSync() {
    const t = st.tune;
    if (!t) { synced = ""; return; }
    const model = JSON.stringify(st.model);
    if (model === synced) return;
    if (syncing) { syncAgain = true; return; }
    syncing = true;
    synced = model;
    try {
      const r = await call("tune_sync", { job: t.job, model: JSON.parse(model) });
      t.note = r.matches ? "" : "The diagram now differs from the program on the board, so changes are not sent. Undo the change, or generate, build and flash the program again.";
    } catch (e) {
      t.note = `Not sent to the board: ${e}`;
    }
    syncing = false;
    updateTuning();
    if (syncAgain) { syncAgain = false; tuneSync(); }
  }

  /** Where the model keeps a parameter: its text for the user, and how to change it. */
  function modelParam(p) {
    const ids = p.block.split("__");
    let blocks = st.model.blocks, b;
    for (const id of ids) { b = blocks?.find((x) => x.id === id); blocks = b?.blocks; }
    if (!b) return null;
    const own = b.type === "script" ? b.params || {} : b;
    const v = own[p.key];
    const put = (x) => { if (Array.isArray(own[p.key])) own[p.key][p.element ?? 0] = x; else own[p.key] = x; };
    const now = Array.isArray(v) ? v[p.element ?? 0] : v;
    // an expression for the whole vector, or for this value
    return { expr: typeof now === "string" ? now : null, put };
  }
  /** Change parameters in the model: [parameter, value] pairs. Those set by expressions stay. */
  function putParams(list) {
    const todo = list.map(([p, v]) => [modelParam(p), v]).filter(([m]) => m && m.expr === null);
    if (todo.length) mutate(() => todo.forEach(([m, v]) => m.put(v)));
    return todo.length === list.length;
  }

  function renderTuning(body) {
    const t = st.tune;
    if (!t) {
      const box = el("div", { class: "me-live-start" }, body);
      if (st.tuneError) el("div", { class: "me-error" }, box, st.tuneError);
      if (!tuning()) { el("div", { class: "empty" }, box, "Switch on Live tuning in the model's board settings."); return; }
      const row = el("form", { class: "row" }, box);
      el("label", { for: "mePort" }, row, onDesktop() ? "Program at" : "Serial port");
      const input = el("input", { id: "mePort", type: "text", spellcheck: "false", list: "mePorts", placeholder: onDesktop() ? "udp://HOST:PORT" : "/dev/…", value: st.port || st.ports?.[0] || "" }, row);
      const list = el("datalist", { id: "mePorts" }, row);
      for (const p of st.ports || []) el("option", { value: p }, list);
      const go = el("button", { class: "primary", type: "submit" }, row, "Connect");
      el("button", { type: "button", title: "Look for serial ports again", onclick: () => { st.port = null; findPorts(); } }, row, "Search again");
      row.addEventListener("submit", (e) => { e.preventDefault(); go.disabled = true; connectBoard(input.value.trim()); });
      el("p", { class: "hint" }, box, onDesktop()
        ? "Start the program that Generate C makes from this diagram (see its README.md); it answers on UDP port 17725, or the one given with --tuning. Then every change of a parameter in the diagram goes to it at once."
        : st.ports && !st.ports.length
        ? "No serial port found. Connect the board with its USB cable, then search again."
        : "The board must run the program that Generate C makes from this diagram. Then every change of a parameter in the diagram goes to the board at once.");
      return;
    }
    const bar = el("div", { class: "me-live-bar" }, body);
    el("span", { class: "me-live-note" }, bar);
    el("span", { style: "flex:1" }, bar);
    const win = el("select", { title: "Time shown in the plots", "aria-label": "Time shown in the plots" }, bar);
    for (const w of WINDOWS) { const o = el("option", { value: w }, win, `${w} s`); o.selected = w === t.window; }
    win.addEventListener("change", () => { t.window = +win.value; });
    el("button", { class: "send", title: "Give the board all values of the diagram", onclick: () => call("tune_send", { job: t.job }).catch((e) => toast(String(e), true)) }, bar, "Send the diagram's values");
    el("button", { class: "keep", title: "Take the values on the board over into the diagram", onclick: () => {
      const list = t.parameters.map((p, k) => [p, t.poll?.parameters[k]]).filter(([, q]) => q && !q.same && q.board !== null).map(([p, q]) => [p, q.board]);
      if (!putParams(list)) toast("Parameters that are set by an expression were not changed.");
    } }, bar, "Keep the board's values");
    el("button", { onclick: () => { stopTuning(); tuningButtons(); findPorts(); renderResults(); } }, bar, "Disconnect");
    el("div", { class: "me-error me-live-error hidden" }, body);

    const cols = el("div", { class: "me-live" }, body);
    const side = el("div", { class: "me-live-side" }, cols);
    const table = el("table", {}, side);
    const head = el("tr", {}, el("thead", {}, table));
    for (const h of ["Parameter", "Diagram", "Board"]) el("th", {}, head, h);
    const rows = el("tbody", {}, table);
    t.parameters.forEach((p, k) => {
      const tr = el("tr", { "data-k": k }, rows);
      el("td", { title: p.name }, tr, p.name);
      const input = el("input", { type: "text", spellcheck: "false", "aria-label": p.name }, el("td", {}, tr));
      input.addEventListener("change", () => {
        const v = Number(input.value.trim().replace(",", "."));
        if (input.value.trim() === "" || !Number.isFinite(v)) { input.classList.add("bad"); return; }
        input.classList.remove("bad");
        if (v !== t.poll?.parameters[k].model) putParams([[p, v]]);
      });
      input.addEventListener("keydown", (e) => {
        if (e.key === "Escape") { input.classList.remove("bad"); input.blur(); updateTuning(); }
      });
      el("td", { class: "board" }, tr, "…");
    });
    if (!t.parameters.length) el("div", { class: "hint" }, side, "This diagram has no parameters that can be tuned.");
    const pick = el("details", {}, side);
    el("summary", {}, pick, "Signals to show");
    t.signals.forEach((name, k) => {
      const label = el("label", {}, pick);
      const box = el("input", { type: "checkbox" }, label);
      box.checked = t.watched.includes(k);
      label.append(` ${name}`);
      box.addEventListener("change", async () => {
        const want = box.checked ? [...t.watched, k] : t.watched.filter((x) => x !== k);
        try { await call("tune_watch", { job: t.job, signals: want }); t.watched = want; }
        catch (e) { box.checked = !box.checked; toast(String(e), true); }
      });
    });
    captureForm(side, t);
    el("div", { class: "me-plots" }, cols);
    updateTuning();
  }

  /** A scope on the board: the shown signals at up to every step, after a trigger. */
  function captureForm(side, t) {
    const box = el("details", { class: "me-capture" }, side);
    el("summary", {}, box, "Capture on the board");
    el("div", { class: "hint" }, box, `Records the signals shown (up to ${t.capture_signals}) at up to every step on the board, around a trigger, then fetches them.`);
    const c = (t.captureSettings ||= { depth: 1000, pre: 100, every: 1, edge: "rising", trigger: t.watched[0] ?? 0, level: 0 });
    const num = (label, key, title) => {
      const row = el("label", { class: "row" }, box, label);
      const input = el("input", { type: "text", spellcheck: "false", value: String(c[key]), title }, row);
      input.addEventListener("change", () => { const v = Number(input.value.trim().replace(",", ".")); if (Number.isFinite(v)) c[key] = v; else input.value = String(c[key]); });
    };
    num("Samples", "depth", "samples in all");
    num("Before the trigger", "pre", "samples kept from before the trigger");
    num("Every … steps", "every", "1: every step of the board");
    const trig = el("select", { "aria-label": "Trigger signal" }, el("label", { class: "row" }, box, "Trigger"));
    t.signals.forEach((name, k) => { const o = el("option", { value: k }, trig, name); o.selected = k === c.trigger; });
    trig.addEventListener("change", () => { c.trigger = +trig.value; });
    const edge = el("select", { "aria-label": "Trigger edge" }, el("label", { class: "row" }, box, "Edge"));
    for (const [v, text] of [["rising", "rising through the level"], ["falling", "falling through the level"], ["either", "either way"], ["none", "none: at once"]]) {
      const o = el("option", { value: v }, edge, text); o.selected = v === c.edge;
    }
    edge.addEventListener("change", () => { c.edge = edge.value; });
    num("Level", "level", "the value the trigger signal crosses");
    const go = el("div", { class: "row" }, box);
    el("button", { class: "primary", onclick: async () => {
      const signals = t.watched.slice(0, t.capture_signals);
      if (!signals.length) { toast("Choose signals to show first: the capture records them.", true); return; }
      try { await call("tune_capture", { job: t.job, signals, ...c }); } catch (e) { toast(String(e), true); }
    } }, go, "Capture");
    el("button", { onclick: () => call("tune_capture", { job: t.job, depth: 0 }).catch((e) => toast(String(e), true)) }, go, "Clear");
    el("div", { class: "hint me-capture-status" }, box);
  }

  const CAPTURE_STATUS = {
    arming: "Sending the capture to the board…", armed: "Waiting for the trigger…", triggered: "Triggered; recording…",
    fetching: "Fetching the samples", done: "Captured", refused: "The board refused the capture.",
  };

  /** Without the last digits, where rounding errors show. */
  const plain = (x) => String(+x.toPrecision(12));

  // Refresh the panel in place, so that a field being edited is left alone.
  function updateTuning() {
    const t = st.tune, body = st.root.querySelector(".me-results-body");
    const bar = body.querySelector(".me-live-bar");
    if (!t || st.resultTab !== "live" || !bar) return;
    const p = t.poll;
    const differ = p ? p.parameters.filter((x) => x.board !== null && !x.same && !x.pending).length : 0;
    const status = { connecting: "Connecting…", connected: "Connected", lost: "The board does not answer; trying again…" }[p?.status || "connecting"];
    const note = bar.querySelector(".me-live-note");
    note.textContent = `${status} · ${t.port}${p?.restarts ? ` · the board restarted ${p.restarts === 1 ? "once" : `${p.restarts} times`}` : ""}${differ ? ` · ${differ} value${differ === 1 ? " differs" : "s differ"}` : ""}${p?.fault ? ` · ${p.fault}` : ""}`;
    note.classList.toggle("lost", p?.status === "lost" || !!p?.fault);
    bar.querySelector(".send").classList.toggle("hidden", !differ);
    bar.querySelector(".keep").classList.toggle("hidden", !differ);
    const error = body.querySelector(".me-live-error");
    error.textContent = t.note;
    error.classList.toggle("hidden", !t.note);
    if (!p) return;
    body.querySelectorAll("tr[data-k]").forEach((tr) => {
      const k = +tr.dataset.k, q = p.parameters[k], m = modelParam(t.parameters[k]);
      const input = tr.querySelector("input"), cell = tr.querySelector(".board");
      input.disabled = !m || m.expr !== null;
      input.title = m?.expr ? `Set by the expression ${m.expr}: change it in the block or in the init code` : "";
      if (document.activeElement !== input && !input.classList.contains("bad")) input.value = plain(q.model);
      const there = q.board === null ? "…" : plain(q.board);
      cell.textContent = q.error ? `⚠ ${there}` : q.pending ? "…" : there;
      cell.title = q.error || "";
      cell.className = `board${q.error ? " bad" : q.board !== null && !q.same && !q.pending ? " differs" : ""}`;
    });
    const cap = p.capture, capStatus = body.querySelector(".me-capture-status");
    if (capStatus) capStatus.textContent = cap ? `${CAPTURE_STATUS[cap.status]}${cap.status === "fetching" ? `: ${cap.received} of ${cap.depth}` : ""}` : "";
    const plots = body.querySelector(".me-plots");
    plots.innerHTML = "";
    for (const f of p.capture_figures || []) el("figure", { style: "margin:0" }, plots).innerHTML = f; // Numera's own SVG renderer
    for (const f of p.figures) el("figure", { style: "margin:0" }, plots).innerHTML = f; // Numera's own SVG renderer
    if (!p.figures.length) el("div", { class: "empty" }, plots, t.watched.length ? "Waiting for signals…" : "Choose signals to show.");
  }

  // ------------------------------------------------------------ open / close
  function show(model, path, trust = null) {
    if (!st.root) build();
    stopJob();
    st.model = model;
    st.path = path;
    st.suggested = null;
    st.trust = trust; // { trusted: false, reason } for a file from elsewhere: it runs nothing until trusted
    st.locked = false; // a block of a locked (read-only) library
    st.stack = [];
    st.sel = null;
    st.undo = [];
    st.redo = [];
    st.result = st.code = st.error = st.codeError = st.live = st.values = st.fixed = st.fixedError = null;
    st.dashVals = st.dashWhere = null;
    st.dashPage = 0;
    st.mode = "diagram";
    st.view = { x: 40, y: 30, s: 1 };
    st.chart = null;
    st.root.querySelector(".me-results").classList.add("hidden");
    st.dirty = false;
    st.unfitted = true;
    render();
    reveal();
    loadLibraries();
    loadPhysical();
  }

  // ------------------------------------------------------------ tabs: several diagrams
  // The diagram in view lives in `st`; the others wait in `tabs` as saved states
  // (`tabs[cur]` is the place of the one in view).
  const tabs = [{ s: null }];
  let cur = 0;
  let followGen = 0;
  const TAB_KEYS = [...new Set(["model", "path", "trust", "dirty", "stack", "chart", "chartFn", "chartFlow", "undo", "redo", "code", "codeTab", "codeError", "resultTab", "error", "live", "job", "tune", "result", "view", "sel", "values", "unfitted", "fixed", "fixedError", "mode", "dashVals", "dashWhere", "dashPage"])];
  /** An untouched new diagram, which the next one opened replaces. */
  const pristine = () => !st.dirty && !st.path && !st.undo?.length;
  function captureTab() {
    const s = Object.fromEntries(TAB_KEYS.map((k) => [k, st[k] ?? null]));
    s.resultsShown = !st.root.querySelector(".me-results").classList.contains("hidden");
    st.job = st.tune = null; // their loops end here; the tab picks them up again when shown
    return s;
  }
  function loadTab(s) {
    for (const k of TAB_KEYS) st[k] = s[k] ?? null;
    st.stack ??= [];
    st.undo ??= [];
    st.redo ??= [];
    st.view ??= { x: 40, y: 30, s: 1 };
    st.codeTab ??= 0;
    st.resultTab ??= "plots";
    st.root.querySelector(".me-results").classList.toggle("hidden", !s.resultsShown);
    render();
    if (s.resultsShown) renderResults();
    if (st.tune) followBoard(st.tune);
    if (st.job) follow(st.job);
    else simulateButton();
    if (st.unfitted && isOpen()) { st.unfitted = false; requestAnimationFrame(fit); }
  }
  /** Keep the diagram in view in its tab and make room for another one. */
  function pushTab() {
    if (!st.model) return;
    tabs[cur].s = captureTab();
    tabs.push({ s: null });
    cur = tabs.length - 1;
  }
  function switchTab(i) {
    if (i === cur || !tabs[i]?.s) return;
    tabs[cur].s = captureTab();
    cur = i;
    const s = tabs[i].s;
    tabs[i].s = null;
    loadTab(s);
  }
  const tabState = (i) => (i === cur ? st : tabs[i].s);
  const tabName = (s) => (s.path ? s.path.split(/[\\/]/).pop() : `${s.model?.name || "model"}.nsim`);
  function renderTabs() {
    const bar = st.root?.querySelector(".me-tabs");
    if (!bar) return;
    bar.innerHTML = "";
    tabs.forEach((t, i) => {
      const s = tabState(i);
      if (!s?.model) return;
      const b = el("div", { class: `me-tab${i === cur ? " active" : ""}${s.dirty ? " dirty" : ""}`, role: "tab", "aria-selected": String(i === cur), title: s.path || tabName(s) }, bar);
      b.innerHTML = `${barIcon("diagram")}<span class="nm"></span><button type="button" class="x" title="Close" aria-label="Close">${barIcon("close")}</button>`;
      b.querySelector(".nm").textContent = tabName(s);
      b.addEventListener("click", (e) => {
        switchTab(i);
        if (e.target.closest(".x")) close();
      });
      b.addEventListener("auxclick", (e) => { if (e.button === 1) { switchTab(i); close(); } });
    });
    const add = el("button", { type: "button", class: "me-tab-add", title: "New block diagram", "aria-label": "New block diagram" }, bar);
    add.innerHTML = barIcon("plus");
    add.addEventListener("click", () => create());
  }

  async function open(path) {
    try {
      const r = await call("open_model", { path });
      // open already: show its tab
      const at = r.path ? tabs.findIndex((t, i) => tabState(i)?.path === r.path) : -1;
      if (at >= 0) {
        switchTab(at);
        reveal();
        addRecent(r.path);
        return true;
      }
      if (st.model && !pristine()) pushTab();
      show(r.model, r.path, r.trust);
      st.locked = !!r.locked;
      if (r.imported) {
        // a Modelica model or an FMU, read into a new diagram: unsaved until saved as .nsim
        st.suggested = r.suggested_path;
        setDirty(true);
        addRecent(r.source);
        const more = r.models?.length > 1 ? ` (the file has ${r.models.length} models: ${r.models.join(", ")}; the last one is shown)` : "";
        toast(`Imported ${r.source.split(/[\\/]/).pop()} as a new block diagram${more}. Save it to keep it as a .nsim model.`);
        if (r.warnings?.length) toast(r.warnings.join("\n"), true);
        return true;
      }
      addRecent(r.path);
      if (r.trust?.trusted === false) toast(`Opened a model from outside your folders (${r.trust.reason}). Nothing in it runs until you simulate it and trust it.`);
      // a library that is missing: the model still opens, from the copies it holds
      if (r.warnings?.length) toast(r.warnings.length > 2 ? `${r.warnings.slice(0, 2).join("\n")}\n… and ${r.warnings.length - 2} more` : r.warnings.join("\n"), true);
      return true;
    } catch (e) {
      removeRecent(path); // moved or deleted
      toast(String(e), true);
      return false;
    }
  }

  function create() {
    if (st.model) pushTab(); // a new diagram always gets a tab of its own
    blank();
    setDirty(false); // nothing to lose until the first block
    return true;
  }

  /** An empty sheet to start from. It counts as unchanged until it is edited. */
  function blank() {
    show({ name: "untitled", dt: 0.01, t_end: 10, solver: "rk4", blocks: [], connections: [] }, null);
  }

  /** Stop a running simulation (its polling loop ends when it sees st.job change). */
  function stopJob() {
    stopTuning();
    if (!st.job) return;
    call("simulate_model_stop", { job: st.job }).catch(() => {});
    st.job = null;
    st.live = null;
    simulateButton();
  }

  function close() {
    if (st.dirty && !confirm(`Close ${fileName()} without saving?`)) return;
    stopJob();
    if (tabs.length > 1) {
      tabs.splice(cur, 1);
      cur = Math.min(cur, tabs.length - 1);
      const s = tabs[cur].s;
      tabs[cur].s = null;
      loadTab(s);
      return;
    }
    drop();
    markDirty(nb.dirty); // the window title is the notebook's again
  }

  const isOpen = () => !!st.root && !st.root.classList.contains("hidden");
  const hasModel = () => !!st.model;

  function reveal() {
    st.root.classList.remove("hidden");
    setDirty(st.dirty);
    if (st.unfitted) requestAnimationFrame(fit);
    st.unfitted = false;
  }
  /** Out of view, but still open; a simulation goes on. */
  function hide() {
    st.root.classList.add("hidden");
    changed();
  }
  /** Let go of the model (closed, or moved to another window). */
  function drop() {
    tabs.splice(0, tabs.length, { s: null });
    cur = 0;
    st.model = st.path = st.trust = st.job = st.live = st.tune = null;
    st.dirty = false;
    if (st.root) hide();
  }

  // ------------------------------------------------------------ moving to another window
  const MOVED = ["model", "path", "trust", "dirty", "stack", "chart", "chartFn", "chartFlow", "undo", "redo", "code", "codeTab", "codeError", "resultTab", "error", "live", "job", "tune", "lin", "linError", "linSet", "mode", "dashVals", "dashWhere", "dashPage"];

  /** Everything the editor needs to go on in another window. */
  function stateNow() {
    const s = Object.fromEntries(MOVED.map((k) => [k, st[k] ?? null]));
    // the plots are drawn already: of the signals only the number of points is shown
    s.result = light(st.result);
    s.resultsShown = !st.root.querySelector(".me-results").classList.contains("hidden");
    // the other diagrams go along, each with what it showed
    s.others = tabs.map((t, i) => (i === cur || !t.s ? null : { ...t.s, result: light(t.s.result) })).filter(Boolean);
    st.job = st.tune = null; // the other window follows the simulation and the board now
    return s;
  }
  async function exportState() {
    // the answer to a poll under way may be the final result, which is given only once
    if (st.job && st.poll) await st.poll.then(() => {}, () => {}).then(() => new Promise((r) => setTimeout(r)));
    st.moving = st.job;
    st.movingTune = st.tune;
    return stateNow();
  }
  /** The move failed: follow the simulation here again. */
  function resume() {
    if (st.moving) follow(st.moving);
    if (st.movingTune) followBoard((st.tune = st.movingTune));
    st.moving = st.movingTune = null;
  }
  /** A result without its signals: the plots are drawn already, and of the signals only the number of points is shown. */
  function light(r) {
    return r && { figures: r.figures, figure_ids: r.figure_ids, stats: r.stats, solver: r.solver, values: r.values, charts: r.charts, events: { length: r.events?.length ?? 0 }, t: { length: r.t?.length ?? 0 } };
  }
  function importState(s) {
    if (!st.root) build();
    // diagrams open here already stay, in their tabs
    if (st.model) pushTab();
    for (const o of s.others || []) tabs.push({ s: { ...o, unfitted: true } });
    for (const k of MOVED) st[k] = s[k];
    st.values = s.result?.values || null;
    st.job = null;
    st.result = s.result;
    st.sel = null;
    st.unfitted = true;
    st.root.querySelector(".me-results").classList.toggle("hidden", !s.resultsShown);
    render();
    if (s.resultsShown) renderResults();
    if (s.tune) followBoard(st.tune);
    if (s.job) follow(s.job);
    else simulateButton();
  }

  // ------------------------------------------------------------ changes proposed by the assistant
  // The assistant proposes a change as JSON operations (see chat.js); the chat shows each one,
  // checked against the diagram, and nothing changes until the user clicks Apply. Applying is
  // one undo step.
  const ID_RE = /^[A-Za-z_][A-Za-z0-9_]*$/;
  const FIXED_KEYS = new Set(["id", "type", "pos", "size", "blocks", "connections"]);
  // parameters that hold Numera code, run when the diagram is simulated
  const CODE_KEYS = new Set(["code", "states", "transitions", "init_code"]);
  const showVal = (v) => (typeof v === "string" ? v : JSON.stringify(v));
  const showParams = (p) => Object.entries(p || {}).map(([k, v]) => `${k} = ${v === null ? "(default)" : showVal(v)}`).join(", ");
  const diagramAt = (model, path) => {
    let d = model;
    for (const id of path) {
      d = d?.blocks?.find((b) => b.id === id);
      if (!d || d.type !== "subsystem") return null;
    }
    return d;
  };
  /**
   * Run `edit` = { summary, changes: [op…] } on `model` (changed in place). Returns one line per
   * operation: { text, error?, warn? }, and the ids of removed blocks by subsystem path.
   */
  function runEdit(model, edit) {
    const lines = [];
    const removed = [];
    const placed = []; // [diagram, block, near]
    const ops = Array.isArray(edit?.changes) ? edit.changes : [];
    if (!ops.length) lines.push({ text: "No changes listed.", error: "nothing to apply" });
    for (const op of ops) {
      const line = { text: "" };
      lines.push(line);
      try {
        if (!op || typeof op !== "object") throw new Error("not an operation");
        const path = typeof op.in === "string" && op.in ? op.in.split("/") : [];
        const d = diagramAt(model, path);
        const where = path.length ? ` in ${path.join("/")}` : "";
        if (!d) throw new Error(`no subsystem ${path.join("/")}`);
        const find = (id) => d.blocks.find((b) => b.id === id);
        const need = (id) => { const b = find(id); if (!b) throw new Error(`no block “${id}”${where}`); return b; };
        const params = op.params && typeof op.params === "object" ? op.params : {};
        for (const k of Object.keys(params)) if (FIXED_KEYS.has(k)) throw new Error(`“${k}” cannot be set this way`);
        if (Object.keys(params).some((k) => CODE_KEYS.has(k))) line.warn = "sets Numera code that runs when the diagram is simulated";
        switch (op.op) {
          case "add": {
            const type = String(op.type || "");
            line.text = `Add ${LABEL[type] || type}${op.id ? ` “${op.id}”` : ""}${where}${Object.keys(params).length ? ` (${showParams(params)})` : ""}`;
            if (phys?.has(type)) {
              // a physical component: its parameters, as in the palette
              const c = phys.get(type);
              const id = op.id ? String(op.id) : uniqueId(d, PHYS_ID[type] || type);
              if (!ID_RE.test(id) || id.includes("__")) throw new Error(`“${id}” is not a valid name`);
              if (find(id)) throw new Error(`a block “${id}” exists already`);
              const bad = Object.keys(params).find((k) => !c.params.some((x) => x.name === k));
              if (bad) throw new Error(`a ${type} has no parameter “${bad}” (its parameters: ${c.params.map((x) => x.name).join(", ") || "none"})`);
              const b = { id, type };
              const main = c.params.find((x) => x.name === c.label);
              if (main && main.default !== undefined && main.default !== null) b[main.name] = main.default;
              for (const [k, v] of Object.entries(params)) { if (v === null) delete b[k]; else b[k] = JSON.parse(JSON.stringify(v)); }
              d.blocks.push(b);
              placed.push([d, b, typeof op.near === "string" ? op.near : null]);
              break;
            }
            if (!DEFAULTS[type]) throw new Error(`unknown block type “${type}”`);
            const id = op.id ? String(op.id) : uniqueId(d, PALETTE_ID[type] || type);
            if (!ID_RE.test(id) || id.includes("__")) throw new Error(`“${id}” is not a valid name`);
            if (find(id)) throw new Error(`a block “${id}” exists already`);
            const b = Object.assign({ id, type: PALETTE_TYPE[type] || type }, JSON.parse(JSON.stringify(DEFAULTS[type])), JSON.parse(JSON.stringify(params)));
            for (const k of Object.keys(b)) if (b[k] === null) delete b[k];
            if (type === "script" || type === "chart") line.warn = "runs Numera code when the diagram is simulated";
            d.blocks.push(b);
            placed.push([d, b, typeof op.near === "string" ? op.near : null]);
            break;
          }
          case "remove": {
            const b = need(op.id);
            const wires = d.connections.filter(([s, t]) => parseEnd(s).id === b.id || parseEnd(t).id === b.id).length;
            line.text = `Remove ${LABEL[b.type] || b.type} “${b.id}”${where}${wires ? ` and its ${wires} wire${wires > 1 ? "s" : ""}` : ""}`;
            d.blocks = d.blocks.filter((x) => x !== b);
            d.connections = d.connections.filter(([s, t]) => parseEnd(s).id !== b.id && parseEnd(t).id !== b.id);
            if (d.links) { d.links = d.links.filter(([x, y]) => PH.linkEnd(x).id !== b.id && PH.linkEnd(y).id !== b.id); if (!d.links.length) delete d.links; }
            removed.push([...path, b.id].join("__"));
            break;
          }
          case "set": {
            const b = need(op.id);
            line.text = `Set ${b.id}${where}: ` + Object.entries(params).map(([k, v]) => `${k} = ${b[k] === undefined ? "" : showVal(b[k]) + " → "}${v === null ? "(default)" : showVal(v)}`).join(", ");
            if (!Object.keys(params).length) throw new Error("no parameters given");
            for (const [k, v] of Object.entries(params)) { if (v === null) delete b[k]; else b[k] = JSON.parse(JSON.stringify(v)); }
            break;
          }
          case "connect": {
            const a = parseEnd(String(op.from || "")), t = parseEnd(String(op.to || ""));
            line.text = `Connect ${op.from} → ${op.to}${where}`;
            const sb = need(a.id), tb = need(t.id);
            if (a.port < 1 || a.port > nOutputs(sb)) throw new Error(`“${sb.id}” has ${nOutputs(sb)} output${nOutputs(sb) === 1 ? "" : "s"}`);
            if (t.port < 1 || t.port > nInputs(tb)) throw new Error(`“${tb.id}” has ${nInputs(tb)} input${nInputs(tb) === 1 ? "" : "s"}`);
            const old = d.connections.find(([, x]) => { const e = parseEnd(x); return e.id === tb.id && e.port === t.port; });
            if (old) line.text += ` (instead of ${old[0]})`;
            d.connections = d.connections.filter((c) => c !== old);
            d.connections.push([srcString(sb, a.port), `${tb.id}:${t.port}`]);
            break;
          }
          case "disconnect": {
            const t = parseEnd(String(op.to || ""));
            line.text = `Disconnect ${op.from ? `${op.from} → ` : "the wire into "}${op.to}${where}`;
            const hit = d.connections.filter(([s, x]) => {
              const e = parseEnd(x);
              return e.id === t.id && e.port === t.port && (!op.from || normSig(s) === normSig(String(op.from)) || parseEnd(s).id === String(op.from));
            });
            if (!hit.length) throw new Error("there is no such wire");
            d.connections = d.connections.filter((c) => !hit.includes(c));
            break;
          }
          case "link": {
            const a = String(op.a || ""), t = String(op.b || "");
            line.text = `Link ${a} — ${t}${where}`;
            const dom = (e) => {
              const { id, port } = PH.linkEnd(e), b = need(id), c = comp(b);
              if (!c) throw new Error(`“${id}” is not a physical component`);
              const p = c.ports.find((x) => x.name === port);
              if (!p) throw new Error(`a ${b.type} has no port “${port}” (its ports: ${c.ports.map((x) => x.name).join(", ")})`);
              return p.domain;
            };
            const da = dom(a), dt = dom(t);
            if (da !== dt) throw new Error(`a ${da} port cannot be joined to a ${dt} port`);
            const node = PH.nodes(d.links);
            if (a === t || (node.has(a) && node.get(a) === node.get(t))) throw new Error("these ports are joined already");
            (d.links = d.links || []).push([a, t]);
            break;
          }
          case "unlink": {
            const a = String(op.a || ""), t = String(op.b || "");
            line.text = `Unlink ${a} — ${t}${where}`;
            const hit = (d.links || []).filter(([x, y]) => (x === a && y === t) || (x === t && y === a));
            if (!hit.length) throw new Error("there is no such link");
            d.links = d.links.filter((l) => !hit.includes(l));
            if (!d.links.length) delete d.links;
            break;
          }
          case "rename": {
            const b = need(op.id);
            const to = String(op.to || "");
            line.text = `Rename “${b.id}” to “${to}”${where}`;
            if (!ID_RE.test(to) || to.includes("__")) throw new Error(`“${to}” is not a valid name`);
            if (find(to)) throw new Error(`a block “${to}” exists already`);
            renameBlock(d, b.id, to);
            b.id = to;
            break;
          }
          default:
            line.text = `${op.op ?? "?"}`;
            throw new Error("unknown operation (add, remove, set, connect, disconnect, link, unlink, rename)");
        }
      } catch (e) {
        line.error = e.message;
      }
    }
    // new blocks without a place: next to what they are connected to, else to the right
    for (const [d, b, near] of placed) {
      if (Array.isArray(b.pos)) continue;
      const others = d.blocks.filter((x) => x !== b && Array.isArray(x.pos));
      const into = d.connections.find(([s, t]) => parseEnd(t).id === b.id && others.some((x) => x.id === parseEnd(s).id));
      const from = d.connections.find(([s, t]) => parseEnd(s).id === b.id && others.some((x) => x.id === parseEnd(t).id));
      const nb = near && others.find((x) => x.id === near);
      let x, y;
      if (nb || into) { const o = nb || others.find((q) => q.id === parseEnd(into[0]).id); x = o.pos[0] + blockW(o) + 70; y = o.pos[1]; }
      else if (from) { const o = others.find((q) => q.id === parseEnd(from[1]).id); x = o.pos[0] - blockW(b) - 70; y = o.pos[1]; }
      else { x = others.length ? Math.max(...others.map((q) => q.pos[0] + blockW(q))) + 70 : 40; y = others.length ? Math.min(...others.map((q) => q.pos[1])) : 40; }
      const hits = (yy) => others.some((q) => x < q.pos[0] + blockW(q) + 20 && x + blockW(b) + 20 > q.pos[0] && yy < q.pos[1] + blockH(q) + 20 && yy + blockH(b) + 20 > q.pos[1]);
      while (hits(y)) y += 30;
      b.pos = [Math.round(x / 10) * 10, Math.round(y / 10) * 10];
    }
    return { lines, removed };
  }
  /** The tab of the diagram a proposal was made for: { path } or, unsaved, { name }. */
  function tabFor(target) {
    if (!target) return -1;
    return tabs.findIndex((t, i) => {
      const s = tabState(i);
      return s?.model && (target.path ? s.path === target.path : !s.path && tabName(s) === target.name);
    });
  }
  /** Check a proposal without changing anything. */
  function checkProposal(edit, target) {
    const i = tabFor(target);
    if (i < 0) return { lines: [], error: `“${target?.name || "the diagram"}” is not open any more` };
    const r = runEdit(JSON.parse(JSON.stringify(tabState(i).model)), edit);
    return { lines: r.lines, error: r.lines.some((l) => l.error) ? "fix the marked lines first: ask the assistant again" : null };
  }
  /** Apply a proposal the user accepted: one undo step. */
  function applyProposal(edit, target) {
    const i = tabFor(target);
    if (i < 0) return { error: `“${target?.name || "the diagram"}” is not open any more` };
    switchTab(i);
    const copy = JSON.parse(JSON.stringify(st.model));
    const r = runEdit(copy, edit);
    if (r.lines.some((l) => l.error)) return { error: "the diagram has changed since: ask the assistant again", lines: r.lines };
    reveal();
    mutate(() => {
      st.model = copy;
      // linearization points of removed blocks go too
      const keep = (st.model.linearization || []).filter((p) => !r.removed.some((id) => p.signal.startsWith(id) && /^(:|__|$)/.test(p.signal.slice(id.length))));
      if (keep.length) st.model.linearization = keep; else delete st.model.linearization;
      st.sel = null;
    });
    return { ok: true, lines: r.lines };
  }
  /** Block types and their default parameters, for the assistant. */
  const catalog = () => Object.fromEntries(Object.entries(DEFAULTS).map(([t, p]) => {
    const b = { type: t, ...JSON.parse(JSON.stringify(p)) };
    let ports = {};
    try { ports = { inputs: nInputs(b), outputs: nOutputs(b) }; } catch {}
    return [t, { label: LABEL[t] || t, ...ports, params: p }];
  }).concat([...(phys?.values() || [])].map((c) => [c.name, {
    label: c.doc, inputs: c.inputs.length, outputs: c.outputs.length, ports: c.ports.map((x) => `${x.name} (${x.domain})`),
    params: Object.fromEntries(c.params.map((x) => [x.name, x.default])),
  }])));

  /** For the assistant's tools (chat.js): the open diagrams, read one, simulate one. */
  const assistant = {
    list: () => tabs.map((t, i) => tabState(i)).map((s, i) => s?.model && { name: tabName(s), path: s.path || null, unsaved: !!s.dirty, in_view: i === cur && isOpen(), running: !!s.job }).filter(Boolean),
    /** { path, name } of a diagram by name or path; none given: the one in view. */
    target(ref) {
      const r = ref == null ? "" : String(ref).trim();
      const i = r ? tabs.findIndex((t, k) => { const s = tabState(k); return s?.model && (s.path === r || tabName(s) === r); }) : cur;
      const s = i >= 0 && tabState(i);
      return s?.model ? { path: s.path || null, name: tabName(s) } : null;
    },
    read(target) {
      const i = tabFor(target);
      return i < 0 ? null : JSON.parse(JSON.stringify(tabState(i).model));
    },
    /** Simulate as the Simulate button does and wait for the end: { result } or { error }. */
    async simulate(target) {
      const i = tabFor(target);
      if (i < 0) return { error: `“${target?.name || "the diagram"}” is not open any more` };
      switchTab(i);
      reveal();
      if (st.job) return { error: "a simulation of this diagram is running already: wait for it or press Stop" };
      if (realtime.on && realtime.forever) return { error: "the diagram is set to simulate in real time until stopped: turn real time off to simulate it from here" };
      const s = st;
      await simulate();
      return s.error ? { error: s.error } : s.result ? { result: s.result } : { error: s.live?.stopped ? "the simulation was stopped" : "the simulation gave no result" };
    },
  };

  window.NumeraModelEditor = {
    checkProposal, applyProposal, catalog, assistant,
    open, create, blank, save, close, isOpen, hasModel, reveal, hide, drop,
    exportState, stateNow, importState, resume,
    /** The diagram alone, without undo steps and results: what a lost window leaves behind. */
    copy: () => ({
      model: st.model, path: st.path, trust: st.trust, dirty: st.dirty, stack: [], undo: [], redo: [], codeTab: 0, resultTab: "plots", resultsShown: false,
      others: tabs.map((t, i) => (i === cur || !t.s ? null : { model: t.s.model, path: t.s.path, trust: t.s.trust, dirty: t.s.dirty, stack: [], undo: [], redo: [] })).filter(Boolean),
    }),
    info: () => (st.model ? { name: fileName(), path: st.path, dirty: st.dirty || tabs.some((t, i) => i !== cur && t.s?.dirty), tabs: tabs.length } : null),
    isModelPath: (p) => MODEL_PATH.test(p || ""),
    /** The open diagrams for the Window menu (window-menu.js), and showing one of them. */
    tabList: () => tabs.map((t, i) => ({ i, s: tabState(i) })).filter((t) => t.s?.model).map(({ i, s }) => ({ id: String(i), title: tabName(s), dirty: !!s.dirty, current: i === cur })),
    showTab(i) {
      switchTab(Number(i));
      renderTabs();
    },
    MODEL_EXT,
    reloadLibraries: () => loadLibraries(true),
  };
})();
