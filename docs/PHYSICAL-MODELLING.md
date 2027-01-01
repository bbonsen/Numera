# Phase 9: physical modelling — plan

Status: M1 (the core), M2 (index reduction and initialization), M3 (the editor), M4 (events),
M5 (analysis), M6 (C code), M7 (hydraulic and thermal) and M8's DAE path (without the optional
exchange formats) are built — see "M1 as built" to "M8 as built" under §5 — and since then
switching states in C, planar mechanics, M9's FMU exchange (see "M9 as built"; checked
against Numera's own FMUs and the Reference FMUs; the FMI 2 exports, Co-Simulation and Model
Exchange, pass the FMU Compliance Checker, and the FMI 3 exports pass fmusim 0.18's validator
and simulate as Numera does) and a small
Modelica import (see "Modelica import as built"). Roadmap row: ARCHITECTURE.md §11,
phase 9.

Decided (2026-12-21): a Modelica-like component language; the first release covers the
electrical, translational and rotational domains; every component is a block type of its own,
drawn as its schematic symbol (a capacitor looks like a capacitor, a spring like a spring).

Physical modelling adds components that are joined by **physical connections** instead of signal
wires: a resistor, a capacitor and a motor are wired as in a schematic, and Numera works out
the equations. It is acausal: a connection has no direction, and which equation computes which
variable is decided by the compiler, not the user. Simulink calls this Simscape, Modelica is the
open standard for it.

## 1. What a user gets

- In the block editor, palette sections per domain (Electrical, Translational, Rotational,
  later Hydraulic and Thermal). Physical ports are drawn differently from signal ports and
  coloured by domain; any two ports of one domain can be wired, a wire can branch, and every
  junction is a node.
- **Bridges** between the two worlds: sources driven by a signal (voltage source, force,
  torque, flow) and sensors that give a signal (voltmeter, ammeter, speed, position, pressure).
  The rest of a model (controllers, scopes, charts, firmware blocks) stays as it is.
- Simulation, scopes, `findop`/`linearize`, real time and generated C work on models with
  physical parts as they do now.
- Users write their own components as equations in a small text language, in a library
  (`.nblock`-like files), with units checked.

## 2. How it fits the current simulator

Facts from the code (crates/numera-sim):

- The engine is causal and explicit: `Compiled::new` (engine.rs) gives every input one source,
  sorts blocks by direct feedthrough, rejects algebraic loops, and the solvers integrate
  x' = f(t, x) (`ode::Rhs`). There is no per-block trait: each block kind is a `match` arm in
  `block_outputs`, `derivatives`, `zc_values`, linearize.rs's `block_lin` and codegen.rs.
- `flatten` inlines subsystems and library blocks; `firmware::lower_for_simulation` already
  shows the pattern of rewriting part of a model before compilation.
- `ode::rodas4_mass_step` solves M x' = f with a constant diagonal, possibly singular M
  (index-1 DAEs), only used by `pdepe`; pdepe.rs has a Newton for consistent initial values and
  a reusable sparse LU on faer.
- numera-sym (differentiation, simplification, solving) is available: numera-sim can depend on
  it directly without a cycle.
- Connections are directed pairs `["src:port", "dst:port"]`; the editor (model-editor.js) only
  wires an output to an input and keeps one source per input. Block port counts live in Rust
  (`n_inputs`/`n_outputs`) and again in JS (`nInputs`/`nOutputs`).
- No units anywhere yet.

**Design choice: lower the physical network to one causal block.** Before `Compiled::new`,
every connected physical network is turned into equations, reduced, sorted and solved for its
derivatives, and replaced by a single new block kind, `PhysicalNetwork`, whose inputs are the
signals into its sources, whose outputs are its sensor signals and whose states are the
network's chosen states. The engine, solvers, scopes, zero crossings and real time then need
no change. This is what Modelica tools call "ODE mode": after index reduction and tearing, the
network is an ODE whose right-hand side solves small algebraic systems by Newton where the
equations do not give a variable directly.

Alternatives considered:

- **Solve the DAE directly** (residual F(t, x, x', y) = 0 with an implicit solver such as
  Rodas4 with a mass matrix or BDF/ode15i). Fewer symbolic steps, but it changes every driver
  (fixed step, adaptive, real time, linearize, codegen) and does not fit microcontroller code.
  Kept as a later fallback for networks the symbolic path cannot reduce (§5, M8).
- **Translate components into ordinary blocks** (gains, integrators, sums): only works for
  networks that happen to be causal, which most are not.

## 3. Pieces

### 3.1 Domains and connections

| Domain | Across | Through |
|---|---|---|
| Electrical | voltage `v` [V] | current `i` [A] |
| Translational | velocity `v` [m/s] | force `f` [N] |
| Rotational | angular velocity `w` [rad/s] | torque `t` [N·m] |
| Hydraulic | pressure `p` [Pa] | volume flow `q` [m³/s] |
| Thermal | temperature `T` [K] | heat flow `Q` [W] |

A node gives: all across variables equal, sum of through variables zero. Each domain has a
reference block (electrical ground, mechanical reference, …); a network without one is an
error with a clear message.

### 3.2 Component language

A small text format that follows Modelica's syntax (a subset of it), so that a later
Modelica import maps onto it:

```
component Resistor "Linear resistor"
  port p, n : electrical
  parameter R = 1 [Ohm] "Resistance"
  variable v [V], i [A]
equations
  v = p.v - n.v
  p.i = i
  n.i = -i
  v = R * i
end
```

- `der(x)` for derivatives, `if … then … else …` for piecewise equations (events, §3.6),
  `initial equations` and `start`/`fixed` values for initialization.
- Parsed by a parser in numera-sim (like cond.rs), into numera-sym expressions.
- Units: a dimension check per equation (SI base dimensions as exponent vectors), with
  parameters given in units (`[mm]`, `[kOhm]`) and scaled to SI. Errors point at the equation.
- The built-in libraries are written in this language, so the compiler is tested by them.
- An `annotation` gives the editor what it needs: the symbol, where each port sits on it, and
  which parameter is shown under it (`annotation(icon = "resistor", ports(p = left, n = right),
  label = R)`). Built-in symbols are named; a user component can give its own SVG.
- Files: the built-in components ship with Numera; users' own components live in a library
  folder (as block libraries do now), one per file or several in one library file. The editor
  gets the components, their ports and symbols from the kernel (as `list_libraries` does), not
  from a hard-coded JS list.

### 3.3 From components to equations

1. **Instantiate**: every component's equations with its variables renamed per instance.
2. **Connect**: node equations from the wiring (across equal, through sum to zero).
3. **Alias elimination**: drop `a = b` and `a = -b`; this removes most connection equations.
4. **Structure**: bipartite matching of equations to variables (Hopcroft–Karp); a model with
   too many or too few equations is reported with the components involved.
5. **Index reduction**: Pantelides' algorithm finds constraints that must be differentiated
   (two capacitors in parallel, two inertias on a rigid shaft); numera-sym differentiates them;
   the dummy-derivative method picks which variables stay states.
6. **Sorting**: Tarjan's strongly connected components give the order (BLT form); a block of
   one equation is solved symbolically for its variable when it is linear in it.
7. **Tearing**: larger blocks (algebraic loops) are torn to few iteration variables, solved by
   Newton at run time with a symbolic Jacobian.
8. **Result**: a function from (t, states, inputs) to (derivatives, outputs), plus its
   Jacobian, kept as numera-sym expressions and evaluated quickly (compiled to a small
   instruction list, not by walking the expression tree).

### 3.4 Initialization

Start values for states (`fixed`) and guesses for the rest, `initial equations`, and a steady
state option (all derivatives zero). Solved by Newton on the initialization system, as pdepe
does, with a message naming the variables when it fails.

### 3.5 In the simulator

- New `BlockKind::PhysicalNetwork` created by a lowering pass next to
  `lower_for_simulation`; `derivatives` and `block_outputs` call its compiled function.
- Stiff networks are common (fast electrical next to slow mechanical parts): the default
  solver for models with physical parts becomes Rodas4, with a hint when an explicit solver
  takes very small steps.
- Scopes can show any network variable (a current, a node voltage) by name, not only sensor
  outputs. As built (M5): a `probe` block names the variable and gives it as a signal.

### 3.6 Events

`if` conditions in equations become zero-crossing functions with frozen modes during a step,
using the existing `Zc` machinery. This covers ideal diodes and switches, hard stops, backlash,
saturation and Coulomb friction (stick–slip needs a mode change of the structure: done by
re-solving the reduced system per mode, cached). As built (M4), components keep one structure in
every mode instead, in the parametric form of the Modelica library; see "M4 as built".

### 3.7 Linearize and findop

The network block gives exact A, B, C, D from its symbolic Jacobian (a `block_lin` arm), and
its states take part in `trim`. Linearizing a physical plant and tuning a controller for it is
the main use, so this comes early.

### 3.8 Code generation

The reduced ODE becomes C: straight-line code for the explicit parts, a fixed number of Newton
iterations with a small dense LU for torn loops. For stiff networks on fixed step, a linearly
implicit (Rosenbrock–Euler) step using the generated Jacobian. Checked by SIL tests against the
simulation, as the other blocks are.

### 3.9 Editor and file format

- **Every component is a block type of its own**, named after the component: a model has
  `{"id": "C1", "type": "Capacitor", "C": "10e-6"}`, not a generic block pointing at a
  library. Built-in and user components are found by name (built-ins first, then the model's
  and the user's library folders); `BlockKind` gets one arm for all of them that holds the name
  and the parameters, and the lowering pass (§3.5) looks the definition up.
- **Drawn as their symbol**, not as a box: zigzag resistor, two plates for a capacitor, coils
  for an inductor, the ground and source symbols of a schematic; a zigzag spring, a dashpot
  damper, a hatched reference wall, a mass block, an inertia disk, meshing gears. Electrical
  symbols follow IEC 60617 (rectangles for resistors as an option in Settings, since US users
  expect the zigzag). Symbols turn and mirror with the block; the parameter value is shown next
  to it (`10 µF`, `k = 2000 N/m`).
- Physical connections are saved apart from signal connections, as undirected links:
  `"links": [["R1.p", "C1.p"], ["C1.n", "GND.p"]]`, with optional route data as wires have.
  Older versions refuse such models; the release notes say so.
- Ports: square, domain colour, any side; wires: domain colour, branch points as dots; no
  arrows. Dragging from a physical port to a port or onto a wire makes or joins a node.
- Palette groups per domain; components from libraries appear the same way.
- **Across subsystems**: a `connection_port` block in a subsystem is a physical port of it.
  Inside, links join it as `P1.p`; outside, the subsystem's port is `sub.P1`; a subsystem keeps
  its own `"links"`. `side` (`left`, `right`) is editor data. `model::flatten` takes the
  subsystems' links along (ids prefixed `sub__`, probe signals too) and joins what meets at a
  connection port, inside and outside, into direct links (`join_ports`), so lowering sees one
  network whatever the levels; connection ports left on the top level are dropped. A network in
  a conditional subsystem is gated with it (round 12): all its components must be in the same
  one, and the network's blocks take the subsystem's condition.

## 4. Libraries (first versions)

- **Electrical:** resistor, capacitor, inductor, ground, voltage and current sources (constant
  and from a signal), voltmeter, ammeter, ideal switch, diode, op-amp (ideal), DC motor
  (electrical and rotational ports), potentiometer.
- **Translational:** mass, spring, damper, spring–damper, reference, force source, position and
  speed sensors, hard stop, friction.
- **Rotational:** inertia, spring, damper, reference, torque source, speed and angle sensors,
  ideal gear, friction, rack and pinion (rotational to translational).
- Electrical, translational and rotational make up the first release; later **hydraulic** (pump, pipe, orifice, valve, cylinder, accumulator) and **thermal** (mass,
  conduction, convection, radiation, heater), and converters between domains.

## 5. Milestones

Each one ends usable and tested, with examples; tests compare with analytic solutions or the
same system built from ordinary blocks.

| | Deliverable | Checked by |
|---|---|---|
| **M1 Core** | Component language, instantiation, alias elimination, matching, BLT, symbolic solving and tearing for index-1 networks; `PhysicalNetwork` block; models with `links` run in `simulate` (written by hand, no editor yet); unit checks. | RC, RLC, mass–spring–damper against exact solutions; error messages for over/under-determined networks. |
| **M2 Index reduction and initialization** | Pantelides + dummy derivatives, consistent initialization, steady-state start. | Capacitors in parallel, rigidly coupled inertias, a Cartesian pendulum (index 3). |
| **M3 Editor and libraries** | Components as block types drawn as their symbols, physical ports and undirected wiring in the editor, palettes per domain, the electrical, translational and rotational libraries, sources and sensors to signals, scopes on network variables. | Example models: RC filter, DC motor speed control with a physical motor, quarter-car suspension. |
| **M4 Events** | `if` equations, diode, switch, hard stop, friction; mode changes. | Buck converter, bouncing mass on a hard stop, stick–slip. |
| **M5 Analysis** | Exact linearization, `findop`/`trim` with network states, real time. | Linearized motor against the transfer function; margin of a loop around a physical plant. |
| **M6 C code** | Generated C for networks (explicit and linearly implicit steps), desktop and firmware targets. | SIL tests against the simulation. |
| **M7 More domains** | Hydraulic and thermal libraries, domain converters. | Hydraulic cylinder with valve; heated room with a thermostat. |
| **M8 Fallback and exchange** | A DAE path (implicit solver on the residual) for networks the symbolic path cannot reduce; it also gives `ode15i` and singular mass matrices in `ode15s` (phase 1b). Optional: Modelica subset import (FMU exchange moved to M9). | Modelica Standard Library examples of the supported subset; FMU cross-checks. |
| **M9 FMU exchange** | FMI 2.0 and 3.0. Import: an FMU block that unzips a `.fmu`, reads `modelDescription.xml` and loads the binary for the platform (or compiles the bundled C sources), with inputs, outputs and parameters as block ports and fields; Co-Simulation FMUs stepped at the block's sample time, Model Exchange FMUs integrated by Numera's solvers with their events. Export: a diagram or physical network as a Co-Simulation FMU (and Model Exchange later) built from the generated C and the desktop target's `step()` library, for Windows, Linux and macOS. | The FMI cross-check suite (Reference FMUs: BouncingBall, VanDerPol, Dahlquist); a Numera model exported, imported back and compared with the simulation; an exported FMU checked with an independent FMI checker. |

M1–M3 is the first release with physical modelling that people can use (0.4.0); M4–M6 make it
practical for power electronics and controllers on a board.

### M1 as built

Code: `crates/numera-sim/src/physical/`. Tests: `crates/numera-sim/tests/physical.rs`.

- `lang.rs` parses the component language: `model`, `partial model`, `connector`, `extends`
  with modifiers (`extends OnePort(v(start = v0))`), `parameter`/`flow`/`input`/`output`
  `Real` declarations with `unit` and `start`, connector instances, `equation` sections with
  `+ - * / ^`, `der()` and the elementary functions, and `annotation(name = value, …)`.
  `if`/`when` are rejected with a message that they come later (M4); `initial equation`
  sections and `fixed = true` are used from M2.
- `units.rs` checks that both sides of every equation have the same SI dimension (prefixes
  such as `kOhm` or `uF` scale parameter values).
- `library.mo` holds the built-in components, written in that language: Ground, Resistor,
  Capacitor, Inductor, Constant/Signal voltage and current sources, voltage and current
  sensors, EMF; Fixed, Mass, Spring, Damper, SpringDamper, Force and position, speed and force
  sensors; RotationalFixed, Inertia, TorsionSpring, RotationalDamper, Torque and angle, speed
  and torque sensors. Each has an `icon` annotation for the editor (M3).
- A block whose type is a component (`{"id": "C1", "type": "Capacitor", "C": 1e-6}`) is
  rewritten by the model loader to `{"type": "physical", "component": …, "params": …}`; the
  model's `links` join ports (`["R1.n", "C1.p"]`). Signal inputs of sources and outputs of
  sensors are wired with ordinary connections.
- `mod.rs` (`physical::lower`, run in `Compiled::new` after flattening) groups linked
  components and replaces each group by one `PhysicalNetwork` block.
- `network.rs` builds the equations (component equations, equal potentials and zero flow sums
  per connection, zero flow on an unconnected port), checks that every circuit has a Ground,
  eliminates aliases (`a = ±b + c`, `a = c`; start values are passed on and joined states must
  start equal), takes the differentiated variables as states, matches equations to unknowns,
  sorts them into blocks (Tarjan) and solves each block: one equation linear in its unknown is
  solved symbolically (numera-sym), a linear block is solved as a linear system at each
  evaluation, a nonlinear block by damped Newton with a symbolic Jacobian (no tearing yet:
  the whole block is the iteration variable).
- `tape.rs` compiles the solved expressions to a small stack machine, so a network is
  evaluated without the symbolic engine and can be shared between threads.
- The engine counts the network's states, gives it real per-input feedthrough (a speed sensor
  in a control loop is not an algebraic loop), and `linearize` takes central differences of
  the network. C code generation reports that networks are not supported yet (M6).

Alias elimination already handles the simplest higher-index cases (capacitors in parallel,
masses joined rigidly, a mass on a fixed point); M2 handles the rest. Not in M1: physical components inside subsystems, `time` in component equations, components
defined by the user (the language and `library::resolve` support them; loading them from files
comes with M3).

### M2 as built

- **Index reduction** (`network.rs`, `Pantelides`): equations are differentiated symbolically
  (`d/dt` of a residual is Σ ∂r/∂v · v′, with derivative symbols `der(v)`, `der2(v)`, …)
  until every equation has a highest derivative of its own. Without index problems nothing is
  differentiated and the result is the M1 one.
- **Dummy derivatives** (`select_columns`): from the most differentiated equations down, as
  many derivatives become algebraic as there are equations at that level, chosen by full
  pivoting of the Jacobian at the start values (by structure if that is singular). A
  derivative order is a state when the next one is not a dummy. For the Cartesian pendulum
  that gives x and vx as states (y from the rod constraint by Newton) when it starts away from
  the horizontal. The choice is fixed for the run: a pendulum that swings through the
  horizontal needs dynamic state selection, which is not done.
- **Initialization**: one system of the equations, the components' `initial equation`s and
  start values, solved with the same matching, sorting and solving as the run. Start values
  are added while they keep the system solvable: `fixed = true` first (an error if it cannot
  hold), then start values that use a parameter set on the block, then defaults, then zero
  for the remaining states. `"steady_start": true` on the model replaces the start values by
  der(state) = 0. Networks driven by signals are initialized again when the simulation
  starts, with their inputs' values then (`Compiled::init_networks`, also used by
  `linearize`).
- A capacitor directly across a signal-driven voltage source needs the input's derivative;
  that gives a message suggesting a resistor in between.

Tests: a loop of three capacitors (C1 and C2 start at 1 V, so C3 at −2 V, and the loop law
holds throughout), two rigidly joined inertias against the exact speed, the Cartesian pendulum
(index 3) against θ″ = −(g/L) sin θ to 1e-8 with no drift of the rod length, a steady start
with a constant and a driven source, `initial equation` and `fixed = true`.

### M3 as built

- **Catalog** (`physical::catalog`, kernel command `physical_components`): per component its
  description, domain, symbol name (`icon` annotation), the parameter shown next to the symbol
  (`label`), its physical ports with their domains, its signal inputs and outputs, and its
  parameters with defaults, units and descriptions. The editor builds its palette, symbols and
  properties from it.
- **Symbols** (`ui/physical.js`, pure functions, tested in Node): each symbol is drawn in its
  own frame with its ports at named places on the edges; `rotation` turns it with its ports,
  texts stay upright. Resistor (zigzag), capacitor, inductor, ground, sources and voltmeter
  upright (p on top) as on a schematic, ammeter, EMF; hatched wall, mass, coil spring, dashpot,
  spring and damper in parallel, force arrow, position source, inertia disk, torque arrow, and
  round sensors marked s, v, f, φ, ω, τ. The value is written beside the symbol with an SI
  prefix where the unit takes one (`10 µF`, `4.7 kΩ`) or as `c = 2000 N/m`; the value and the
  name go on sides without ports.
- **Editor** (`ui/model-editor.js`): a component's type is its capitalized name. Physical ports
  are squares in the domain's colour (electrical blue, translational green, rotational orange),
  signal ports the usual circles. Dragging from a square port to another adds a link; dropping
  on a link joins the nearer end's node; a port of another domain is refused with a message.
  Links are drawn in the domain's colour with a dot where several meet, routed with one or two
  corners around the blocks; they are selected, deleted, renamed with their blocks, copied and
  pasted with them, and undone like wires. Palette groups per domain; the properties panel
  shows each parameter with its unit, description and default; the model panel has the
  physical start (start values or steady state).
- **Assistant**: the block catalog it is given lists the components with their ports, and its
  diagram changes take `link` and `unlink` operations.
- **Library**: `Position` (a flange follows a signal), for driving a mechanism by a prescribed
  motion such as a road profile.
- **Examples**: `examples/rc_filter.nsim` (square wave through R into C), `examples/dc_motor.nsim`
  (PI speed control of a motor built from R, L, EMF, inertia and friction) and
  `examples/quarter_car.nsim` (tyre, wheel, suspension and body over a bump); tests run each
  and check the result (the RC exponentials, the motor at its setpoint, the body's overshoot
  and return).
- Not yet: scopes on network variables by name (a sensor gives any voltage, current, position
  or speed as a signal meanwhile; moved to M5), dragging link routes by hand, components inside
  subsystems, the IEC rectangle for resistors as a setting.

### M4 as built

- **Language** (`lang.rs`): `Boolean` and `Integer` variables (`Boolean off(start = true)`),
  relations `< <= > >= == <>`, `and`, `or`, `not`, `true`/`false`, if-expressions
  (`if … then … elseif … else …`), `pre(x)`, and if-equations (`if c then …; elseif …; else …;
  end if;`, the same number of equations in every branch; each pair of equations becomes one
  residual `if c then a1 - b1 else a2 - b2 = 0`). Units: both branches of an if-expression and
  both sides of a relation in the same unit; the branches of an if-equation are checked one by
  one. `when` is still refused.
- **Modes** (`network.rs`): a `Boolean`/`Integer` variable is a mode, given by its one equation
  (`off = s < 0;`); the condition of an if-expression that is not a mode by name becomes a mode
  of its own (`D1.$c0`, shared by equal conditions in a component). In the equations a mode is a
  symbol like a parameter (its derivative is zero), and `if m then a else b` is `m·a + (1 − m)·b`,
  so the equations have one structure in every mode and go through alias elimination, index
  reduction, matching and BLT once. A block of one equation whose coefficient depends on a mode
  is solved as a 1×1 linear system (an error when it vanishes, not a division by zero).
  Components must therefore be written in parametric form (Modelica's ideal diode:
  `v = s·(if off then 1 else Ron)`, `i = s·(if off then Goff else 1)`); a structure that really
  changes (`if c then a = 0 else f = 0`) gives a singular system in one of the modes.
- **Rules and crossings**: a mode's rule is compiled to a small expression tree. Relations of
  discrete values (`pre(mode) == 0`) are evaluated directly; a relation of real values becomes
  a crossing function `a − b` (a tape over the network's values, through the aliases).
  `Network::update_modes` is the event iteration: evaluate the values with the modes, the
  rules in order (each sees the modes already updated in this round, `pre` the round's start),
  until nothing changes (an error if it does not settle). The initial values are solved the
  same way, with the modes settled at them.
- **Engine**: a network's modes are the block's modes in the run state (start values from the
  settled initial modes); its crossing functions are zero crossings (`ZcKind::Network`) of the
  block, located like those of the other blocks; `major_resets` runs the event iteration after
  every major evaluation (at an event, after a step and at the fixed-step points) and asks for
  another evaluation if a mode changed. During a step the modes are frozen; outputs and
  derivatives take them from the run state. A relation's input does not count as
  feedthrough: the modes update after the evaluation, when every input is known.
- **Library**: `Diode` (ideal: `Ron`, `Goff`, `Vf`), `IdealSwitch` (closed while its control
  signal is above 0.5), `HardStop` (a stiff spring and damper beyond `s_min` or `s_max`) and
  `Friction` (stuck, starting, sliding forward or backward; static force `F_s`, sliding force
  `F_c`, viscous `d`; the starting modes keep it from going back to stuck while the speed is
  still on the wrong side of zero). Symbols for the editor in `ui/physical.js`.
- **Fixed on the way**: the pulse block could skip an edge when the event was located a hair
  after it and `t / period` rounded into the previous period; `pulse_edges` now agrees with the
  zero-crossing function at the edges (a 10 kHz PWM dropped about one edge in thirty).
- **Tests**: a buck converter (12 V, 10 kHz, duty 0.5 and 0.25: output within 50 mV of
  D·12 V, ripple below 50 mV, inductor current never negative; Dormand–Prince and Rodas4), a
  mass dropped on a hard stop (impact time, depth, rebound height from the damping ratio),
  stick–slip (stuck until the spring holds `F_s`, never sliding back, several slips), an
  if-equation in a user component, the error messages, and the three examples
  (`examples/buck_converter.nsim`, `examples/hard_stop.nsim`, `examples/stick_slip.nsim`).
- Not yet: `when` equations and `reinit` (an ideal bouncing ball with a coefficient of
  restitution; the stiff stop stands in for it), rotational friction and clutches, structural
  mode changes, events in generated C (M6).

### M5 as built

- **Exact linearization** (`Network::linearize`): at build time every residual is
  differentiated symbolically by each input, state and unknown it reads, and every output by
  the same; each partial derivative is a tape. At a point the network is solved, the partials
  evaluated, and the unknowns' derivatives follow from implicit differentiation,
  `dz/d(x, u) = −J_z⁻¹ J_(x,u)` (one LU of `J_z`, whose rows are the equations in their matched
  order). That gives A, B, C, D exactly; the `block_lin` arm uses it, and falls back to central
  differences (with a note) only where `J_z` is singular. Modes are taken from the operating
  point. The linearized DC motor is `1000 / (s² + 100.1 s + 110)` to 1e-9.
- **Probes** (`{"type": "probe", "signal": "La.i"}`): any variable of a component (`C1.v`,
  `rotor.w`) or of its ports (`R1.p.v`, `rotor.flange_a.tau`) as a signal. The lowering makes
  it an extra output of the network (through the aliases), with a message listing the
  component's variables when the name is wrong. The catalog lists each component's variables
  (`variables`) and the editor offers those of the diagram in a list.
- **Taps**: an output that follows an input at once (a voltage across a driven source, a
  probe of it) would make the whole network block wait for its inputs and turn every feedback
  loop through a sensor into an algebraic loop. Such outputs now come from a second block,
  `PhysicalTap`, which reads the network's states and modes and is ordered after the inputs;
  the network block itself then has no feedthrough. Linearization covers the tap's outputs in
  the network's own model (the tap adds nothing).
- **Names**: linearization points and `trim` outputs may name a component's signal output or
  a probe (`W`, `vp`); the lowering keeps a table from those names to the network's outputs.
  `trim`/`findop` fix states by a network state's name (`J.w`), or all states of a component
  by its id (`J`, so it works as a field name in the language's spec struct).
- **Trim**: a free network state that nothing reads (the angle of a spinning shaft, whose
  derivative is the speed) cannot stand still: `trim` leaves it out (it keeps its value and its
  derivative is not required to be zero). Found by perturbing it: nothing else changes.
  Limited to network states, so a model's own integrators keep their meaning.
- **Real time**: a new fixed-step solver, ROS2 (Verwer et al., 1999): two stages, one
  Jacobian and one LU per step, L-stable, order 2 for any Jacobian. Stiff physical models
  (a 1 µH inductor at a 1 ms step, where RK4 blows up) run stably at a step fit for real time.
  Real-time runs take it (`euler`, `rk4` or `ros2`); C code generation still needs `euler` or
  `rk4`. Retuning a running physical model compares networks by members, states, outputs and
  modes, so a changed resistance is taken over and a changed probe stops the update.
- **Tests**: the motor from voltage to speed against its transfer function; the margins of a
  speed loop around the motor against those of `Kp · 1000 / (s² + 100.1 s + 110)`; the exact
  Jacobian against central differences; probes against sensors; every offered variable probed
  inside a closed loop; a tap output's direct gain; `trim` by an output and by a state name;
  ROS2 on the motor loop and a stiff RL circuit; a real-time run retuned while running.
  `examples/dc_motor.nsim` now has a probe of the armature current and a loop point at the
  controller output.
- Not yet: trimming modes; a Jacobian reused across ROS2 steps. (Probes inside subsystems came
  with networks across subsystems, below.)

### M6 as built

- **Networks as C** (`network/c.rs`): each network becomes `N<i>_values(u, x, m)` with its steps
  as straight-line code (tapes as C expressions: sums and products left to right, integer
  powers by `nm_powi`, which is the algorithm of Rust's `powi`), linear blocks solved by
  `nm_lu` (the simulator's `lu_solve`, now `ode::lu_solve`, shared), and Newton blocks as the
  same damped iteration with their residuals and Jacobian as small functions. `N<i>_G` keeps
  the guesses Newton starts from, updated as in the simulator, starting from the network's
  guesses when the code was generated. The network's outputs, its tap's outputs and the state
  derivatives are read from `N<i>_V`; the code calls `N<i>_values` where the simulator
  evaluates the network (outputs, tap, derivatives, every stage), so even Newton starts alike.
- **Modes**: the rules become C expressions (`cur`, `pre`, crossing values `g`) in
  `N<i>_next`; `N<i>_update` is the event iteration, run in the step after the major
  evaluation (between the group resets and the integrator resets, as `major_resets`), with
  one more evaluation when a mode changed. The modes live in `M` with the relays'.
- **Start**: networks with inputs get `N<i>_initial` (the initial-equation steps and the mode
  iteration); `init()` runs it twice after evaluating the outputs at t = 0, as
  `init_networks`.
- **ROS2 in C**: the fixed-step linearly implicit step — forward-difference Jacobian of the
  whole model, `W = I − γ dt J`, two solves — written identically in `ode::ros2_step` and the
  generated step, so a stiff network (the ideal diode's default 1e-5 Ω) runs on a board at a
  usable step and still matches the simulation. ROS2 now uses that Jacobian and LU in the
  simulator too (no faer).
- **Roundings**: generated C turns off floating-point contraction under clang
  (`#pragma STDC FP_CONTRACT OFF`): fused multiply-adds made the C differ in the last bits,
  which a finite-difference Jacobian magnifies. The firmware and desktop builds use
  `-std=c99`, where GCC does not fuse.
- **Firmware**: when a firmware project leaves out the simulated plant, linked components
  stay or go together (links count both ways), a probe keeps the component it reads, and the
  links of dropped components are dropped.
- **Tests** (`tests/sil.rs`, `tests/firmware.rs`, `tests/desktop.rs`, `tests/physical.rs`):
  the generated C against the simulator at every step to 1e-9, with and without live tuning —
  the RC filter, the DC motor (RK4 and Euler), the quarter car, a tap output, the hard stop,
  stick–slip, a diode rectifier, and ROS2 on the motor, the hard stop and a stiff rectifier;
  a Newton network against the simulator to 1e-12; the motor drive with a physical motor (the
  plant stays out of the firmware); an RC filter in firmware built for the chip with
  simulated registers (the PWM duty after one time constant); the DC motor as a desktop
  program.
- Not yet: live tuning of component parameters (they are constants in the C), networks in
  single precision checked against the simulation, a Jacobian kept across ROS2 steps.

### M7 as built

- **Connectors**: `FluidPort` (pressure `p` in Pa above the tank, flow `q` in m³/s) and
  `HeatPort` (temperature `T` in K, heat flow `Q` in W), with the domains `hydraulic` and
  `thermal`; units `bar` and `L` for parameters.
- **Hydraulic** (`library.mo`): Tank (the reference), SignalPressure, SignalFlow, Pump, Pipe
  (laminar), Orifice and Valve (turbulent, regularized below `dp_tr` so Newton's method has a
  finite slope at zero: `q = Cd A dp √(2 / (ρ √(dp² + dp_tr²)))`), ProportionalValve (P, A,
  T; the areas follow `(u + |u|)/2` and `(|u| − u)/2`, with a leak), Cylinder (single-acting,
  a compressible chamber `(V0 + A s)/β · dp/dt = q − A ds/dt`), Accumulator, PressureSensor,
  FlowSensor. The liquid is incompressible outside chambers and accumulators; there is no
  cavitation, so a chamber's pressure can go below the tank's if a load pulls on it.
- **Thermal**: HeatCapacitor, ThermalConductor, Convection, Radiation, FixedTemperature,
  PrescribedTemperature, Heater, HeatingResistor (electrical to thermal, with a temperature
  coefficient), TemperatureSensor, HeatFlowSensor.
- **Converters**: Pump (rotational → hydraulic), Cylinder (hydraulic → translational),
  HeatingResistor (electrical → thermal), and the IdealGear and RackPinion (rotational →
  translational) from the §4 list.
- **Editor**: a symbol per component (ISO-like for hydraulics), cyan and red ports and links,
  palette groups Hydraulic and Thermal.
- **Square roots**: a power of ½ in a network is evaluated as `sqrt` (one more tape op), in the
  simulator and in the C: C compilers turn `pow(x, 0.5)` into `sqrt`, which differs from the
  system's `pow` in the last bit, and the orifices made the C drift by that much.
- **Examples**: `hydraulic_cylinder.nsim` (100 bar supply, proportional valve with a 20 ms
  spool lag, cylinder, load on a spring, P control of the position) and `heated_room.nsim`
  (air, a heavy wall, a window, outside air between 0 and 10 °C, a 3 kW heater under a relay
  thermostat).
- **Tests**: a thermal mass cooling, a heating resistor with and without a temperature
  coefficient, radiation against a heater, an accumulator filling through a pipe, an orifice
  in both directions (Newton), a pump loading its shaft, a gear and a rack reflecting inertia,
  a cylinder against a spring, links between domains refused, both examples, and both
  examples in C against the simulation (RK4 and ROS2, bit for bit).
- Not yet (then; round 11 added the double-acting cylinder and the 4/3 valve): fluid
  properties that depend on pressure or temperature, cavitation, thermal–hydraulic coupling,
  °C in parameters.

### M8 as built

The symbolic path turned out to reduce every well-posed network: Pantelides and the dummy
derivatives fail only on networks that are structurally singular, and those get the messages
of M1–M2. What it could not do was keep going when the states it chose at the start stop
being good ones, which is where a residual solver was meant to step in. M8 does both parts:

- **A DAE solver** (`numera-sim/src/dae.rs`): variable-order (1–5), variable-step BDF on the
  residual F(t, y, y′) = 0, in the variable-coefficient form (y′ is the derivative of the
  polynomial through the new point and the last k), Newton on y with the iteration matrix
  ∂F/∂y + c ∂F/∂y′ kept and refactored when c moves by 30 %, the error from the predictor's
  difference, the order chosen from the estimates of k − 1, k and k + 1. `decic` finds
  consistent initial values by minimum-norm Gauss–Newton steps on the free components.
- **In the language**: `ode15i(f, tspan, y0, yp0, options)` with f(t, y, yp), events on
  (t, y, yp), `deval`, `MaxOrder` and a Jacobian `{dfdy, dfdyp}` or function; `decic`; and
  `ode15s` with a singular `Mass` (constant or a function of t or (t, y), or `MassSingular`
  set), which solves M y′ − f = 0 on the same solver after correcting the algebraic components
  of y0 (the zero columns of M). `ode45` and the others still refuse a singular mass and point
  to `ode15s`.
- **Dynamic state selection** for networks (`network.rs`): when the pivot block of the
  highest differentiated equations depends on the variables (a pendulum's 2x and 2y), every
  valid choice of dummy derivatives is compiled as a variant of the network, with the same
  inputs, outputs and modes. An extra mode says which variant runs, and an extra crossing
  function compares |det| of its pivot block with the best of the others (it must keep half
  of it); at that event the values are moved by name into the better variant's states and
  guesses. Linear constraints (capacitor loops, gears) keep a single variant, so models built
  so far are unchanged.
- **Tests**: the DAE solver on decay (order up to 5), the Robertson kinetics as a DAE, `decic`;
  in the language, `ode15s` with a singular mass (an inconsistent start corrected, Robertson
  with the conservation law), `ode15i` on a pendulum with its rod force as an algebraic
  unknown against `ode45`, events and `deval`, the messages; a Cartesian pendulum released at
  2 rad, through the horizontal and the bottom, by hand (4 switches, error 4e-13) and in the
  engine with Rodas4 and Dormand–Prince. Without the switch the same pendulum loses its
  solution at the bottom.
- Not yet (then): generated C for networks that switch their states and planar mechanics —
  both built since, below; `ode15i` for index 2 and up. The optional exchange part moved to M9;
  a small Modelica import is built since (below).

### Switching states in C as built

- `network/c.rs`: a network with variants gets the functions of each variant (`N<i>_0_…`,
  `N<i>_1_…`) and dispatchers under `N<i>` that pass each call to the variant the selection mode
  names (`N<i>_values`, `N<i>_initial`); outputs and derivatives are read through `N<i>_y(k)`
  and `N<i>_dx(k)`. `N<i>_update` runs the variant's event iteration (or, without modes, the one
  evaluation the simulator's does), evaluates every choice's pivot determinant with the same
  partial pivoting as `det`, and when the current one loses (below half the best) moves the
  values by name into the better variant's guesses and states, as `Network::update_modes`.
  `codegen.rs` only lost its refusal and resets the guesses through `Network::c_reset`.
- Tests (`tests/sil.rs`): the Cartesian pendulum released at 2 rad, through the horizontal and
  the bottom, against the simulator at every step to 1e-9 — RK4, Euler, ROS2, and driven by a
  signal (a network with inputs, so with `N<i>_initial`), each with and without live tuning.

### Planar mechanics as built

- **Connector** `Frame`: `x`, `y` (m), `phi` (rad), and the flows `fx`, `fy` (N, world axes)
  and `tau` (N·m); the domain `planar`, purple in the editor.
- **Library** (`library.mo`): PlanarFixed, Body (mass and inertia at its frame, the centre of
  mass; gravity `g` along −y), FixedTranslation (a massless rigid bar, offset `(rx, ry)` in
  frame_a's axes), Revolute (angle, speed, acceleration, damping `d`), Prismatic (travel along
  `(ex, ey)`, damping), PlanarSpringDamper (along the line between two points, length `L0`),
  WorldForce (three signals), FrameSensor and FrameSpeedSensor. Round 2: PlanarDamper (a force
  `d` times the relative velocity and a torque `dr` times the relative angular speed of two
  frames, the moment of the force pair balanced at frame_a) and RollingWheel (radius `R`, on
  straight ground at the angle `alpha`: the centre at travel `s` along the ground and `R` above
  it, `v = −R φ'` with no slip; the ground's friction `ft` and normal force `fn` are its
  unknowns, so `fn < 0` shows where a real wheel would lift off).
- **State preference**: `Real phi(stateSelect = StateSelect.prefer)` (also `always`; `default`,
  `avoid` and `never` are accepted and change nothing). The dummy derivatives are chosen by full
  pivoting among the variables not preferred first, and a preferred one only where nothing else
  can be; alias elimination keeps a preferred variable. The joints prefer their coordinates, so
  a chain runs in joint angles (the double pendulum's states are `j1.phi`, `j1.w`, `j2.phi`,
  `j2.w`), and a closed loop keeps one joint and solves the loop by Newton.
- **Dynamic selection only where it matters**: a network now gets variants only when the
  pivot block of the *chosen* dummies depends on the variables (before: of any candidate). A
  choice whose block is constant (joint coordinates, capacitor loops) never turns bad.
- **Editor**: symbols for every component (a pin joint, a slide in a sleeve, a bar, a body with
  its centre of mass), palette group *Planar mechanics*.
- **Examples and tests** (`tests/planar.rs`, `tests/sil.rs`): a pendulum against
  `(m L² + J) φ'' = −m g L cos φ` to 1e-6 and its position against the angle;
  `examples/double_pendulum.nsim` (energy at the start equal to the start angles' potential
  energy to 1e-9, drifting less than 1e-5 J over 5 s; the tip, on an XY scope, where the angles
  place it); `examples/slider_crank.nsim` (a motor torque, a flywheel, crank, rod and slider on
  a guide against a spring; the slider's travel `r cos θ + √(l² − r² sin² θ)` to 1e-7); both in
  C against the simulation (the slider-crank's loop by Newton in every step). A wheel rolling
  down a slope against `s'' = −g sin α / (1 + J / (m R²))`, its normal force `m g cos α` and its
  angle `−Δs / R`, all to 1e-6; a body held by a PlanarDamper alone against the exponential
  decay of its speeds; `examples/rolling_wheel.nsim` (a braked wheel on a slope).
- Not yet: bodies with their frame away from the centre of mass (use a FixedTranslation), a
  joint driven by a rotational flange (use WorldForce's torque), contact and friction between
  bodies (the wheel never slips or lifts off), 3-D mechanics.

### M9 as built

FMU exchange, FMI 2.0 and 3.0, in `crates/numera-sim/src/fmu/` (no new crates: `zip` and
`quick-xml` were already in the workspace; shared libraries are opened with `dlopen` /
`LoadLibraryW` directly).

- **Reading** (`desc.rs`): `modelDescription.xml` of both versions — the interfaces with their
  model identifiers and (FMI 2) source files, the variables (Real/Float64 ones are used; others
  are listed), causality, start values, derivatives, outputs with their dependencies, event
  indicators, the default experiment.
- **Export** (`export.rs`): `fmu::export(model, opts)` → the bytes of a `.fmu`. The model's
  generated C (fixed-step solver; its inports and outputs are the FMU's inputs and outputs,
  scalars and vector elements `u[1]`…; bus ports refused) is wrapped by `fmi2.c` or `fmi3.c`,
  which `#include` it: value references are the inputs, then the outputs, then (Model
  Exchange) the states and their derivatives. The model runs on its own grid of steps `dt` from
  t = 0 (`fixedInternalStepSize` in FMI 3); a co-simulation step of any length takes every
  model step up to its end (since round 9; before, one that was not a whole number of model
  steps was refused); at a communication point between two model steps the outputs are those
  of a shorter step by the model's own method (Euler, RK4 or ROS2) from a copy of the states,
  so the model itself stays on its grid and sampled blocks on theirs. Outputs read after a
  step are the outputs at the communication time (`{name}_output_at`, added to the generated C, evaluates
  them without stepping). Model Exchange is offered only for models without sample times,
  modes, events or discrete states: the importer sets time, states and inputs and reads the
  derivatives (`outputs` + `derivatives` of the generated C). The generated C keeps its state
  in statics, so the FMU says `canBeInstantiatedOnlyOncePerProcess`. The zip holds
  `modelDescription.xml`, `sources/` (plus `buildDescription.xml` for FMI 3) and, when a C
  compiler is found, `binaries/<platform>/<id>.<dylib|so|dll>` for this computer. Entry points:
  `numera fmu model.nsim [-o out.fmu] [--fmi 2|3] [--me] [--no-binary]` and
  `fmuexport("model.nsim", "out.fmu", "FMI", 3, "ModelExchange", true)`.
- **Import** (`import.rs`, `mod.rs`): `fmu::get(path)` unpacks an FMU once per file version
  (cached by path and modification time); the binary for this computer is used, or the C
  sources are compiled the first time an instance needs them (reading the ports never
  compiles). Each `Instance` loads its own copy of the binary, so FMUs that keep statics (as
  Numera's do) run as several blocks and in several simulations at once. Callbacks: a logger
  that collects error messages (FMI 2's variadic logger is taken with its format string),
  `calloc`/`free`.
- **The FMU block** (`BlockKind::Fmu { file, interface, params, ts }`): its ports are the FMU's
  Real, Integer and Boolean inputs and outputs (scalar; an Integer input is rounded, a Boolean
  one is true above 0.5, a Boolean output is 0 or 1). Co-Simulation (default when the FMU has it) is a sampled
  block at `ts` (default the FMU's step size, else `dt`): at a hit it steps the FMU to the hit
  time and holds the outputs; the inputs are set at the hit for the next step, so it has no
  direct feedthrough. Model Exchange gives the FMU's states to the model's solver (initial
  values from the FMU after initialization); outputs and derivatives are evaluated at the
  solver's points, feedthrough from the FMU's output dependencies. Model Exchange events
  (`Instance::major_point`, called from `major_resets` at every major time point): the FMU's
  event indicators and its next time event are zero-crossing functions (`ZcKind::Fmu`), so the
  adaptive solvers locate state events by bisection and land on time events; at each major
  point `CompletedIntegratorStep` is called, and when an indicator changed sign, the time event
  is reached, the FMU asks for one, or an Integer/Boolean input changed (those are set only in
  event mode), the block enters event mode, iterates `NewDiscreteStates` /
  `UpdateDiscreteStates`, and writes states the FMU changed back into the solver's.
  `terminateSimulation` ends the run with an error. Refused: FMU blocks in conditional
  subsystems, in generated C and in `linearize`. Instances live in the run's `Runtime`
  (beside the script interpreter).
- **Editor**: the FMU block under Custom; its ports and the FMU's name, version, interfaces
  and parameters come from the kernel's `fmu_info`; fields for the file, interface, `ts` and
  parameters (`name = value`). Wires to an FMU's ports are kept while its file is being read or
  missing.
- **Tests** (`tests/fmu.rs`): an exported FMU (both versions) stepped directly against the
  exact first-order response; a plant with a physical network and a transfer function exported,
  imported back into a host model and compared with the plant run directly — Co-Simulation with
  a constant input to 1e-9 (the same solver steps), with a longer communication step, and with a
  sine (off by the half-step lag of the held input), Model Exchange with a sine to 1e-9; an
  FMU with only sources, two blocks of one FMU side by side; the exported files and description
  read back; the error messages. `tests/fmu_events.rs`: a bouncing ball written by hand in C
  (`tests/fmu_ball/ball.c`, FMI 2 and 3 from one source) with a state event, time events and
  Integer/Boolean inputs, outputs and parameters — Model Exchange bounces within 1e-7 of the
  exact times, ticks exactly on time, height within 1e-6 of the exact one; an Integer input
  changed by a step taken at its event; a Boolean input, an Integer parameter; Co-Simulation
  with the same variables. Examples: `fmu_plant.nsim`, `fmu_host.nsim`,
  `fmu_roundtrip.nm`.
- **Not yet** (then; the FMI 3 exports have since been checked with fmusim, see below): String, Int64 and other variable types; event modes in Co-Simulation (FMI 3
  `eventModeUsed`), clocks; FMU state get/set (so no rollback, no
  `snapshot` linearization of an FMU); export of models with buses; several instances of one
  exported FMU in another tool's process.

### Modelica import as built

M8's optional exchange part, a small subset: `physical/modelica.rs` reads a `model` built from
Standard Library components that Numera has and writes the JSON of a `.nsim` model.

- **Read**: `within` and `import` clauses (a package, `.*` or an alias); `parameter Real`
  declarations, which become the model's init code so that modifiers can name them;
  component declarations with modifiers, nested ones for start values (`Mass m(m = 1,
  s(start = 0.1))`), `displayUnit`/`fixed`/`stateSelect` ignored; `connect` equations —
  between physical connectors they become links, between a signal output and input wires
  (`step.y` to `V.v`); `Placement` annotations as block positions; `experiment(StopTime,
  Interval)` as `t_end` and `dt`. The solver is Rodas4.
- **Components**: electrical (Ground, Resistor, Capacitor, Inductor, EMF, constant and signal
  voltage and current sources, voltage and current sensors, IdealDiode), translational (Fixed,
  Mass, Spring, Damper, SpringDamper, Force, Position, position/speed/force sensors),
  rotational (Fixed, Inertia, Spring, Damper, IdealGear, Torque, angle/speed/torque sensors),
  thermal (HeatCapacitor, ThermalConductor, FixedTemperature, PrescribedTemperature,
  PrescribedHeatFlow, TemperatureSensor) and signals (Constant, Step, Sine, Ramp with its
  defaults, Gain, Integrator), in `LIBRARY` with their parameter names.
- **Several models, `extends`** (round 2): a file is parsed into its models (also in
  `package`s, `partial` ones included); the last model that is not partial is imported, or the
  one named (`import_model(src, Some("Base"))`; `models(src)` lists them). `extends` of a model
  of the same file copies its declarations and equations first; its modifiers change the base's
  parameters (`extends Base(R0 = 2000)`), start values and components' modifiers (`V(V = 10)`,
  appended so they win); a redeclared parameter replaces the base's. `extends Modelica.Icons.…`
  is ignored.
- **Equations** (round 2): `Real` variables of the model itself and equations solved for one
  unknown: `der(x) = …` (a state: an integrator block named `x`, `start` its initial value),
  `y = …` (an algebraic variable) and `component.u = …` (a signal input of a component, e.g. a
  SignalVoltage's `v`). The right sides use `+ − * / ^`, the elementary functions, `time`, the
  parameters, the variables and the components' signal outputs (`sensor.v`). They become one
  script block `equations` (inputs: the states, then the outputs used; outputs: the driven
  inputs and the derivatives in equation order, then the algebraic variables, so they can be
  plotted); the algebraic variables are computed first, each after those it uses.
- **Refused, with the line**: other classes and components (the message lists what is
  imported), modifiers without a counterpart, implicit equations (`x * x = 1`, `G.p.v = 0`), a
  variable with no or two equations, algebraic loops, `if`/`when`/`for`/`algorithm`/`pre`,
  arrays, conditional components, `input`/`output`/`flow` declarations, `extends` of classes
  outside the file.
- **Entry points**: `importmodelica("m.mo", "m.nsim")`, `numera modelica m.mo [-o m.nsim]`, and
  in the app the kernel's `import_model {path, model?}` (also what `open_model` does for a `.mo`
  or `.fmu` path). It returns `{model, path: null, imported: true, source, suggested_path,
  models, trust, warnings}` and writes nothing; the editor shows it as a new unsaved diagram and
  offers `suggested_path` (the `.nsim` beside the source) on Save. An `.fmu` opens as a host
  model (`fmu::host_model`): the FMU block (its absolute path), a constant at each input's start
  value, a scope on each output, the FMU's step size and stop time. The Open dialog lists `.mo`
  and `.fmu`; the desktop's file associations can call `open_model` with the path.
- **Tests** (`tests/modelica.rs`): an RC circuit (imports, parameters, a sensor into a gain)
  against its exact response, a mass–spring–damper from start values against the exact damped
  oscillation, a step through a signal voltage into a DC motor (final speed V/k), the messages;
  `extends` with modifiers in a package against the exact RC response; equations beside
  components (a filter state driven by a sensor, two algebraic variables out of order, a signal
  voltage given by an equation, a plain ODE) against their exact solutions to 1e-5. Kernel:
  `open_model` of `modelica_motor.mo` simulates; an exported FMU opens as a host model.
- **Not yet**: the rest of the Standard Library, models whose components are models of the file
  (hierarchy), implicit and conditional equations, `when`/`reinit`, arrays.

### Modelica import, round 3, and more 1-D components as built

- **Initial equations.** `initial equation` sections are parsed; `x = value` for a variable,
  `C1.v = value` (or `sub.C1.v` through the hierarchy) for a component's start value, become
  the same start modifiers as `C1(v(start = …))`. `der(x) = 0` and other steady-state
  conditions (a `der` or `time` on the right) are refused with their line.
- **Hierarchy.** A component whose class is a model (not a Standard Library class Numera maps)
  is flattened into the model: its parameters, variables and components are named
  `sub_name`, its equations rewritten to those names, its modifiers (`Stage s2(R0 = 2000,
  C(v(start = 0)))`) applied like those of `extends`. Its components keep the submodel's own layout,
  moved to the component's placement (they may need moving apart from their neighbours). The model's connectors (`Pin`, `PositivePin`,
  `NegativePin`, `Flange_a/b`, `HeatPort_a/b`, `Port_a/b`, `RealInput`, `RealOutput`,
  `input/output Real`) are junctions: the connections are grouped into nodes by union-find, a
  physical node becomes links from its first connector to the others, a signal node a wire
  from its one output to each input (two outputs are an error naming both). In an equation a
  signal junction stands for its output.
- **Other files.** `import_file(path, name)` (kernel `import_model`/`open_model` on a `.mo`,
  `importmodelica`, `numera modelica`) also reads the other `.mo` files of the folder and
  of package folders under it (`Lib/package.mo` and its files, to depth 4). `within P;`
  names a file's classes `P.Class`; `import P.Class;` and `import P.*;` work as before. A file
  that does not parse is passed over; a model that is used and is nowhere is an error at its
  line. The kernel API is unchanged.
- **Arrays of components.** `Resistor R[3](R = {1, 2, 3})` becomes `R_1 … R_3`, each with its
  element of an array modifier (a scalar applies to all); `connect(R[1].n, R[2].p)` names them
  so. Arrays of variables or connectors, and sizes that are not a literal, are refused.
- **New components.** The thermal and hydraulic basics were already there, so the gaps filled
  are electrical and drives: `VariableResistor` (resistance a signal), `IdealOpAmp` (in_p,
  in_n, out; no input current, no input voltage — the nullor, so a network needs feedback to
  be well posed; the ARCHITECTURE promised an op-amp), `IdealTransformer` (`v1 = n v2`,
  `i2 = −n i1`), `SpeedSource` and `AngularSpeedSource`. A speed source cannot set a flange's
  speed exactly — the load's acceleration would need the derivative of the input signal (the
  index error names this) — so, as in the Standard Library's `Speed(exact = false)`, it
  follows the signal through a first-order filter of cut-off `f_crit` (50 Hz). Symbols are on
  the grid; Modelica mappings: `Basic.VariableResistor`, `Ideal.IdealOpAmp3Pin`,
  `Ideal.IdealTransformer`, `Translational.Sources.Speed`, `Rotational.Sources.Speed`.
- **Tests** (exact answers): an RC ladder of two `Stage`s from another file, with a start value
  through an initial equation, against the ladder's ODEs integrated finely; submodels with
  signal connectors from a package folder (z = 4 sin + 1, x = 2 e^(−t)); a series of an array of
  resistors (current and the middle voltage); an inverting amplifier (−R2/R1) and an op-amp
  integrator (−t/RC); a 2:1 transformer (v2 and i1); a stepped variable resistor; speed
  sources against the filter's exact solution (position, force m a, torque J α); and an op-amp
  with a transformer imported from Modelica.
- **FMU export** of a Numera model has been there since M9's first round (FMI 2 and 3,
  Co-Simulation and Model Exchange, from the generated C: `numera fmu`, the Simulation menu).

### Reference FMUs as checked

With the user's OK the Modelica Association's Reference FMUs (release v0.0.42,
`Reference-FMUs.zip`, its SHA-256 as published) were run through the FMU block.
`crates/numera-sim/tests/reference_fmus.rs` reads them from `NUMERA_REFERENCE_FMUS` (the
unpacked release) and passes without checking anything when it is not set; the FMUs are not
in the repository.

- **Co-Simulation** (FMI 2 and 3: BouncingBall, Dahlquist, VanDerPol, Stair, Feedthrough,
  Resource) equals the results shipped in each FMU (`extra/org.fmi-standard.fmi-ls-ref/*_out.csv`,
  the default experiment) to 1e-9 of the signal's size; in practice to round-off.
- **Model Exchange**: the shipped results are the FMUs' own fixed-step Euler, so ME is checked
  against the equations: Dahlquist e^(−t) to 1e-8, Van der Pol against a fine RK4 to 1e-6, the
  bouncing ball against its flights (h to 1e-6, v to 1e-5, the ball coming to rest); Stair,
  Feedthrough and Resource equal the shipped results.
- **Refused by name**: StateSpace (FMI 3 array variables). Clocks (Scheduled Execution) was
  refused here until round 10; since then the FMU block runs it (the sim session's FMI 3
  clocks), and `tests/fmu_clocks.rs` checks its partitions' final counts exactly, so
  `reference_fmus.rs` no longer expects it refused.
  Roberts is compared since round 4 (see below).
- **Fixed**: an FMI 2 FMU for Apple silicon keeps its binary in `binaries/aarch64-darwin`, not
  FMI 2's `darwin64`: both are looked in. An FMU that asks to end the simulation
  (terminateSimulation; FMI 2 co-simulation: `fmi2Discard`, then `fmi2GetBooleanStatus(
  fmi2Terminated)`) is no longer an error: its outputs at the end are read once, then it is not
  called again and they hold. Discrete Real inputs (`variability="discrete"`) of a
  Model Exchange FMU are set only in event mode, like Integer and Boolean ones (a change is an
  event). FMI 3 arrays and Scheduled Execution get clear messages.
- **FMU Compliance Checker** (round 9, with the user's OK): modelica-tools' FMUChecker 2.0.4
  (FMI 1 and 2) built from source with the FMI Library 2.0.3 (its GitHub tag, put where the
  checker's build expects its old Subversion checkout) and cmake 3.31.7 (the official macOS
  archive, its SHA-256 as published), all outside the repository. Built twice, for the
  `darwin64` folder Numera's FMI 2 export uses and for `aarch64-darwin`. The Reference FMUs
  (FMI 2: BouncingBall, Dahlquist, VanDerPol, Feedthrough, Stair, Resource; ME and CS) pass
  with no warning or error, so the checker works. FMUs exported by Numera (FMI 2) from
  eleven examples — rc_filter, dc_motor, quarter_car, buck_converter, bouncing_ball,
  heated_room, motor_speed, hydraulic_cylinder, fmu_plant, rolling_wheel, servo; Co-Simulation,
  and Model Exchange where the model allows it (fmu_plant, rolling_wheel) — pass with no
  warning or error at their own step size (`-h` = the DefaultExperiment's `stepSize`).
- **Found by the checker, and fixed**: with its default step (the stop time / 500), four of
  them stopped at the first step: Numera's co-simulation FMU refused a communication step that
  was not a whole number of the model's steps, although it declares
  `canHandleVariableCommunicationStepSize="true"`. Now it takes every model step up to the end
  of the communication step, and the outputs there come from a shorter step of the model's
  own method from a copy of the states (`nm_do_step` and `nm_lookahead` in
  `fmu/common.c.in`): the model stays on its grid, sampled blocks on theirs. All eleven pass
  at the checker's default step and at an uneven 0.7 ms; a test steps the exported lag
  (10 ms steps) to 13.7, 15, 33.3, 50, 73.1, 73.2 and 90 ms against its exact solution, with
  RK4 to 1e-8, Euler and ROS2 within their own error (FMI 2 and 3).
- **Round 10, on 0.7.0**: the eleven exports again (Co-Simulation, and Model Exchange for
  fmu_plant and rolling_wheel; 26 runs at the default step and at 0.7 ms) pass with no
  warning or error, and so does the FMU of an imported Modelica model with an if-expression
  and a linear system.
- **FMI 3, round 11: fmusim 0.18.0** (modelica/fmusim, the prebuilt macOS arm64 binary, kept
  in a scratch folder). Its `validate` checks the zip, the description against the schema
  and its semantics, and `buildDescription.xml`. Its `simulate` runs Co-Simulation and,
  with CVODE or Euler, Model Exchange. The eleven example exports were run as Co-Simulation,
  and fmu_plant and rolling_wheel also as Model Exchange. Each was run as it is, and as a
  copy with an outport on every scope signal and its inports at 1, so there is something to
  compare. The values were compared with Numera's own simulation of the same model. Found
  and fixed:
  - **The Model Exchange FMUs failed the semantic check.** FMI 3 lists every
    `initial="calculated"` variable among the `InitialUnknown`s, and the states were
    missing; FMI 2 had them. Now outputs, states and derivatives are listed (`export.rs`).
  - **A reset at a communication point showed a step late.** At a bounce of the bouncing
    ball (t = 1.428 s), the Co-Simulation FMU gave the speed from before the reset (−14.0)
    where the simulation gives the speed after it (+11.2). The generated step applies resets
    and mode changes at its start, so the FMU read its outputs before the next step had
    applied them. Now the generated C has these in `events()`, called by the step and by
    `<model>_events_now()`, and `nm_do_step` calls that after its steps. The next step
    finds them done, because the triggers' previous values are already up to date.
    `tests/fmu.rs` hosts the exported ball (FMI 2 and 3) against the simulation, to 1e-12
    over two bounces, and fails without the fix (25.2).
  After the fixes, all 13 FMUs pass `validate`, and so do the nine FMI 3 Reference FMUs.
  Co-Simulation matches the simulation bit for bit, at the bounces too, also for the
  switching buck converter. Model Exchange under CVODE at a tolerance of 1e-10 is within
  2e-8 (fmu_plant, RK4) and 1e-6 (rolling_wheel, ROS2) of Numera's fixed-step result: that
  is the method's own error. With fmusim's Euler it is within 1e-2, as expected for first
  order. fmusim stops at the stop time × (1 − 1e-4) (172 783 of 172 800 steps for
  heated_room), with every call returning OK: that is fmusim's own loop, not the FMU. The FMI 2
  checker gives 0 warnings and 0 errors on all 13 again after the changes.

### Modelica import, round 4, and output at given times as built

- **Arrays of variables, parameters and connectors.** `Real x[3](start = {1, 2, 3})`,
  `Real x[n](each start = 0)`, `parameter Real k[2] = {1, 2}` and `Pin p[2]` become
  elements `x_1 …`, `k_1 …`, `p_1 …`; a size is a number or a parameter of the model whose
  value is a number. Arrays are used element by element: `x[2]`, `R[i + 1].p` with constant
  indices become those names; a whole-array equation (`der(x) = -x`) is refused.
- **`for` loops** in equation sections (also around `connect`) are unrolled: `for i in a:b
  loop … end for;` with bounds made of numbers and the model's numeric parameters (`2:n`,
  `1:n - 1`), nested loops included.
- **`when` and `reinit`.** `when a < b then reinit(x, e); … end when;` (also `<=`, `>`, `>=`)
  resets states of the model's own equations: the equations block gets an output
  `when_k = a - b` and `reinit_x = e` (with `pre(y)` read as `y`, the value just before the
  event), and the integrator of `x` gets Numera's reset (falling for `<`, rising for `>`) on
  those two inputs, so the adaptive solvers locate the event. One `when` per state; compound
  conditions, `elsewhen`, `sample`, discrete assignments in a `when` are refused by line.
- **Steady start.** `initial equation der(C.v) = 0;` for a component's state sets the model's
  steady start, which puts all physical states in a steady state together (Numera has no
  per-state steady start). For a state of the model's own equations it is refused.
- **Sibling files that do not parse** are named in the error when a model is not found, with
  their own error.
- **`output_times`** (engine, agreed with the simulator session): a model may list the times to
  record at; the adaptive solvers record there instead of every `dt` (events still recorded),
  fixed-step solvers refuse it, the times must increase within [0, t_end]. The block editor's
  model panel has an "Output times" field (numbers, `logspace(a, b, n)`, `linspace`).
- **Roberts** (Reference FMU, stiff, 1e-5 … 1e8) now runs through Model Exchange with Rodas4 at
  the shipped result's times. The shipped result was computed at tolerance 1e-4 from t = 1e-5:
  after t = 0.01 Numera is within 0.5 % of it; before, its y2 and y3 are percents off where
  Numera agrees with a fine RK4 to 9 digits, and at t = 40 Numera matches the accurate
  solution (Hairer and Wanner) to 2e-6.
- **Tests**: a bouncing ball written with `when … reinit` against its flights, a chain of lags
  (`x[n]`, `for`) against the exact solution, a series of resistors built by a `for` loop of
  `connect`s through an array of connectors, a steady start (constant output), output at
  log-spaced times (e^(−t)), and Roberts.

### Modelica import, round 9, as built

- **Equations linear in one unknown** are solved for it (a small expression parser,
  `parse_ex`, and `linear`/`solve_for` in `modelica.rs`): an equation with one derivative
  `der(x)` defines it (`m*der(v) + d*v + k*s = 0`, `v = der(s)`, `der(x) + k*x = 0`); the others
  are solved for their one variable that is neither a state nor given by another equation, in
  turn (`0 = y - 2*s`, then `z/3 + y = 1`; Roberts' `y1 + y2 + y3 = 1` for `y3`). The code
  reads as written by hand: `der_i = ( 1 - 2 * i ) / L;`. A derivative of an expression of one
  variable with constant coefficients becomes `k * der(x)` (`der(L*i)`). Refused by line:
  nonlinear in the unknown (`x*y*y = 1`), two derivatives in one equation, and systems
  (equations that share two unknowns).
- **Records**: `record` classes of parameters and variables, used as components
  (`parameter Data d(R = 200)`, `parameter Data e = Data(C = 2e-3)`, `Point q(x(start = 1))`);
  their fields become `d_R`, `q_x`, named `d.R`, `q.x` in equations and modifiers, also through
  a model used as a component (`s.d.tau`, modified by `Stage s(d(R = 200))`). Records with
  equations, and a record as the model to import, are refused.
- **`connect` on arrays**: whole arrays element by element (`connect(P.n, Q.p)`, an array of
  connectors to an array of components, `connect(p, R.p)`, also inside a model used as a
  component), and ranges (`connect(R[1:n-1].n, R[2:n].p)`); different sizes are refused.
- **More of the Standard Library**: `Conductor` (a resistor of 1/G), `HeatingResistor`,
  `IdealGearR2T` (a rack and pinion of radius 1/ratio), `HeatFlowSensor`, `ThermalResistor`
  (a conductor of 1/R), `BodyRadiation` (Numera's radiation with ε = 1, A = Gr), and the signal
  blocks `Add`, `Feedback`, `Product`, `Limiter` and `FirstOrder` (from rest). A mapping may
  now rename ports, fix parameters and take a reciprocal.
- **Reference FMUs, compared further**: Dahlquist (written implicitly), Van der Pol, the
  bouncing ball (`when … reinit`) and Roberts (as the FMU has it, a DAE with
  `y1 + y2 + y3 = 1`) written in Modelica, imported and simulated, equal the Reference FMUs run
  through Model Exchange with the same solver: to 1e-13 (FMI 2 and 3), Roberts to 2e-8
  relative at its log-spaced times.
- **Tests**: the implicit equations against a damped oscillator, an RL current and the
  algebraic variables exactly; records through a submodel against an RC exponential; the
  currents of networks connected by whole arrays and ranges; the heating resistor warming a
  capacitor (heat flow, temperature), radiation between two temperatures, a rack driven
  through a gear, a first-order loop with Add, Product and Limiter, all exact.
- Not yet (then; round 10 added `if`, `algorithm`, compound `when` conditions, `elsewhen` and
  linear systems): systems of equations (a whole-array equation like `der(x) = -x` included),
  user-defined connectors,
  `Modelica.Blocks` beyond these, MSL hydraulics (Modelica.Fluid differs from Numera's
  incompressible ports).

### Modelica import, round 10, as built

- **If-expressions** `if c then a elseif d then b else e` on the right side of an equation
  `x = …` or `der(x) = …`, nested and inside larger expressions. Each becomes an
  `if … elseif … else … end` in the equations block's code that computes a temporary
  `nm_ifK` (`lift_ifs`), so a branch is evaluated only when it is taken (`if x > 0 then
  sqrt(x) else 0` is safe). Conditions are comparisons (`<`, `<=`, `>`, `>=`, `==`, `<>`)
  joined by `and`, `or` and `not`, and `true`/`false` (`logic_toks`). `noEvent(e)` and
  `smooth(n, e)` are read as `e`. The switching makes no events: it happens where the
  solver evaluates the equations, as with `noEvent`.
- **If-equations** `if c then … elseif … else … end if;`. Every branch gives an equation for
  the same left sides, and an `else` is needed. Each variable gets one equation with an
  if-expression (`if_equation`).
- **`algorithm` sections** of assignments `x := e;` and `if … then … elseif … else … end
  if;`. They run in order: a later assignment reads the earlier value, and each variable
  ends with one equation for its value at the end (`y := 0; if c then y := 1; end if;`
  becomes `y = if c then 1 else 0`; `statements`). A variable used before the algorithm
  assigns it, and one assigned in an `if` without `else` and without a value before it,
  are refused, as are `for`, `while`, `when` and the other statements.
- **`when` conditions** of comparisons joined by `and`, `or` and `not` (`when h <= 0 and
  v < 0 then`) become one function that is positive while the condition holds: `min` for
  `and`, `max` for `or`, the negative for `not` (`guard`). The `when` fires as that function
  rises through zero. `elsewhen` branches are `when`s of their own. Several `when`s may now
  reset the same state: its integrator's trigger is the largest of their rising triggers,
  and the value is that of the `when` whose trigger it is.
- **Systems of linear equations.** Equations that are linear in several unknowns are now
  solved together:
  - given implicitly (`a + b = x; a - k*b = time;`), or
  - as explicit equations in an algebraic loop (`c = d/2 + 1; d = c - e;`). The loop's core
    is found by dropping the equations that only use it.
  The coefficients may depend on states, parameters and time (`linear_system`). The code is
  Gaussian elimination with partial pivoting, unrolled in scalars (`system_code`), so
  generated C and exported FMUs have it too. Nonlinear systems and too few or too many
  equations are refused with the counts.
- **Tests** (`tests/modelica.rs`):
  - a model that switches its input by if-expressions, with an if-equation and an algorithm,
    against what they compute (to 1e-12 away from the switching times);
  - a point bouncing between a floor and a ceiling (`and`, `or`, `not`, `elsewhen`, two
    resets of one state) against the exact triangle wave;
  - two linear systems (implicit, and an algebraic loop) against their exact solutions;
  - the errors.
  The generated C of a model with an if-expression and a system matches the simulation step
  by step, and its FMU passes the checker.
- Not yet (then; round 11 added whole-array equations and `for` in algorithms): nonlinear
  systems, `while` in algorithms, events at the switching of if-expressions, user-defined
  connectors.

### Round 11 as built: arrays, more blocks, two hydraulic components

- **Whole arrays** (`expand_arrays`): an equation or an assignment that names arrays of the
  model without an index is one per element: `der(x) = -k .* x` with `Real x[3]` and
  `parameter Real k[3]` is `der(x_i) = -k_i * x_i`. An array literal `{10, 20, 30}` gives its
  i-th element, and `sum(x)` is `x_1 + x_2 + x_3`. The element-wise operators `.*`, `./`,
  `.^`, `.+` and `.-` are the plain ones, since everything is used element by element.
  Arrays of different lengths in one equation are refused, naming both. Matrices and `*` of
  two vectors (a dot product in Modelica) are not in the subset. The arrays known are the
  model's own declarations, not inherited ones.
- **`for` in algorithms**: unrolled in order, like `for` in equations (the header and body
  are read by `for_loop`), so `s := s + i * x[i]` sums as it goes. `while` is still refused.
- **A fix**: a declaration's value with commas, `parameter Real k[3] = {1, 2, 4};`, was cut
  at its first comma.
- **More of `Modelica.Blocks`**: `SecondOrder` (`k w² / (s² + 2 D w s + w²)`), `Derivative`
  (`k s / (T s + 1)`; T = 0 is refused), `TransferFunction` (`b`, `a`), `PI` and `PID` (as
  Numera's pid: `kp = k`, `ki = k/Ti`, `kd = k Td`, filter `N = Nd/Td`), `Abs`, `Sign`,
  `DeadZone` and `Pulse` (`width` in percent; an offset or a limited `nperiod` is refused).
  All of these start from rest, as Numera's blocks do; a start value is refused by name
  (round 12 imports them).
- **Hydraulic**: `DoubleActingCylinder` has two compressible chambers:
  `(V0 + A_a s)/β ṗ_a = q_a − A_a ṡ`, `(V0 + A_b (L − s))/β ṗ_b = q_b + A_b ṡ`, and the force
  `p_b A_b − p_a A_a` on the flange. `DirectionalValve` is a 4/3 valve with a closed centre,
  four turbulent paths whose areas follow `(u + |u|)/2` and `(|u| − u)/2`, with a leak. Both
  have editor symbols.
- **Tests**:
  - `tests/modelica.rs`: three exponentials, their sum, an algorithm's running sum and
    product, and arrays of different lengths, against the exact values (1e-8). Every new
    block is checked against its exact step or sine response.
  - `tests/physical.rs`: a double-acting cylinder at the force balance of its two chambers
    against a spring (0.08 m), and a 4/3 valve driving one out at the orifice limit
    (≈ 0.107 m/s), back in, and stopping at the closed centre.

### Round 16 as built: time, sources, Brake and Clutch, single precision, messages

- **`time` in component equations.** `Ex::Name("time")` (when the component has no variable of
  that name) becomes the symbol `time`, one more input of the network after the components' own
  (`Network::uses_time`). The model feeds it from a hidden Ramp block, slope 1 from 0
  (`<network>_time`), which is exactly t in the simulator and in C, so the Jacobians, events and
  generated C need nothing new. A comparison with `time` is a mode crossing like any other, and
  the engine's bisection lands on it to rounding (within 4 ε of the step time, as for the Step
  block). In a triggered subsystem a network's inputs are held between the triggers, and time
  must not be, so a network there that reads `time` is refused with the component named.
- **Sources.** SineVoltage, SineCurrent (`offset + V sin(2π f (time − startTime) + phase)` from
  `startTime`, the offset before), StepVoltage, StepCurrent (`offset`, then `offset + V`), and the
  same for force (`F`, one flange) and torque (`tau0`). Electrical.Analog.Sources.SineVoltage,
  StepVoltage, SineCurrent, StepCurrent and Translational.Sources.ForceStep and
  Rotational.Sources.TorqueStep are imported. `tests/time_sources.rs`: an RC stepped between
  output points (all four variable-step solvers land on the step), a sine across a resistor to
  1e-12, sine and step currents charging a capacitor, forces on a mass, torques on an inertia, a
  fixed-step solver taking the step at its step, the triggered refusal and the import; in
  generated C (`sil.rs`).
- **Stick/slip that stays sound at zero force.** The curve parameter `sa` was a fraction of the
  break-away force while stuck (`f = F_s sa`), which leaves the stuck equations without `sa` when
  `F_s` is 0. Now, as in the MSL, `sa` is the friction force itself while stuck (`f = sa unit_f`)
  and the acceleration while sliding (`a = sa unit_a`); it breaks away when `sa unit_f` exceeds
  `F_s`, and a starting mode returns to stuck when `sa < 0`. `unit_f` and `unit_a` are
  `constant`s, a new declaration: a parameter with a fixed value that is not listed or set.
  Friction and RotationalFriction use it (with `F_s = F_c = 0` a mass is simply free).
- **Brake and Clutch** (MSL names and parameters: `mu`, `peak`, `cgeo`, `fn_max`, input
  `f_normalized`; `mu` is a constant rather than the MSL's table over speed). `fn = fn_max
  f_normalized`; `free = fn <= 0` is a mode of its own (3): no torque, the acceleration free. Held
  until `|sa| unit_tau > peak mu cgeo fn`, slipping against `mu cgeo fn`; leaving free it is held
  or slipping as its speed says. The Brake is a rigid shaft (flange_a, flange_b) against the
  housing; the Clutch is between two shafts. `tests/brake.rs`: stopping a shaft (−10 rad/s²,
  held from 1 s), free at zero and negative force (turning, and speeding up at τ/J from rest),
  break-away above 5.5 N·m and not below, applied while turning, released while held, a clutch
  bringing two shafts together at 5 rad/s and open with no force, friction of zero; brake and
  clutch pulsed on and off in generated C.
- **Single precision.** The firmware session makes float C really float (`FloatScope`,
  `c_real`, `c_math`, `c_float_text` in codegen.rs, with small changes in tape.rs and
  network/c.rs), and the network solver follows it. `tests/physical_float.rs` runs this round's
  networks in C with `REAL_T=float` against the simulator: time sources 8e-7 of their largest
  values, brake and clutch 3.5e-3 (their switching times move by rounding), the round-15 library
  2e-7 to 1.3e-3, except a temperature difference: a heat capacitor near 300 K, where float
  resolves 3e-5 K, gains 5e-5 K a step at 0.5 ms and loses most of each increment (23 % of the
  small difference after 3 s). No solver fixes that; on a float board take a reference near the
  operating point, a longer step, or double.
- **Messages when a network cannot be solved.** Alias elimination keeps what each equation was
  made of. A contradiction (an equation left with parameters only) follows the aliases back to
  the equations that fix a variable to parameters alone (the sources) and names those
  components, what they fix twice (the potential, or the flow through a branch, in the domain's
  words) and the fix: remove one, or put a resistor, spring, torsion spring or thermal conductor
  between them (across one, for flows). An ideal op amp named there gets a note that it needs
  feedback. Start values that cannot all hold name the parameters they come from (`C1.v0`), and
  "no initial value" and "fixed = true but determined" say what to change. At run time a network
  that cannot be solved (`Network::why_unsolved`) re-runs its steps, finds the first block that
  fails, and finds a combination of its equations that adds up to zero (elimination with the
  row operations kept). It names those equations, the modes of their components, and any zero
  parameter among them (`S1.Ron = 0`: give it 1e-5 Ω, or put a resistor in the loop), and it
  does so at the event where the switches close. A Newton iteration that fails on a regular
  matrix says so and lists its equations. `tests/start_values.rs`: two voltage sources in
  parallel (agreeing or not), two current sources in series, no ground, a loop of closed ideal
  switches, a current source against an open one, a mass fixed at two places, two fixed
  temperatures joined, capacitors in parallel with different start values, an op amp without
  feedback.
- **Runs that repeat.** A network starts its Newton iterations from its latest solution. That
  guess now goes back to the one it was built with at the start of every run
  (`Network::reset`, called from `init_networks`), so the same compiled model simulated twice
  gives the same numbers. The slider crank differed by whole turns of its angle and by 2e-7 in
  its signals (`tests/planar.rs`).
- **simfit and recordings** (for the UI session's Fit dialog): NaN samples are missing and left
  out of the residual and the fit percentage, while infinity is still refused. A column named
  after a top-level knob, slider, toggle or push button replaces it with a From Workspace block
  holding those values (interpolation `previous`), so a live run in which the controls were
  moved can be fitted. "Poorly determined" compares the standard deviation with the value or the
  parameter's scale (start or bounds), so a parameter fitted to 0 with a tiny deviation is no
  longer flagged.
- Not done: a start value the user set that a source overrides (a capacitor with `v0 = 1` across
  5 V) is still dropped without a word, as Modelica's non-fixed start values are. A warning
  would need a channel for warnings from the network build. Time in float C is a `real_t`
  input, so it loses resolution after 2^24 steps like any float signal; keeping it double is
  for the firmware session's `c_time`.

### Round 15 as built: simfit for real use, pneumatic heat and 4/3 valve, triggered networks, more MSL

- **`simfit` with several experiments** (`fit.rs`): `data` may be a cell array; each experiment
  is a struct or table with `t` and its measured columns, and a struct's field `vars` holds
  workspace values set for that run only and restored afterwards (the input a From Workspace
  block reads, say). A parameter is `[start lower upper]` or a struct with `start`, `lower`,
  `upper` and `each`; with `each` it has one entry per experiment in the optimizer's vector, which
  fits initial conditions (any model parameter, such as an Inertia's `w0`). `opts.outputs` maps
  model signals to data columns (`struct("w", "speed")`), `opts.weights` weighs signals. The
  residual is the experiments' normalized errors one after the other, so the sum of squares is
  still Σ w² (1 − fit/100)² with `compare`'s fit. `info.fit` has a row per signal over the
  experiments, `info.sim` a cell per experiment, and `std`, `ci95` and `determined` a value per
  experiment for an `each` parameter; notes name them `w0(2)`. The single-experiment call is
  unchanged. Checked: two runs of the motor with different voltages, the second starting at
  100 rad/s, give J, b and both initial speeds.
- **simfit's uncertainty from its own Jacobian**: lsqnonlin's Jacobian (forward differences
  of about 1e-8) is swamped by an adaptive solver's error, and the UI session found that two
  inertias on one shaft were told apart or not depending on the start value. At the optimum
  simfit now takes central differences of 1e-4 in the optimizer's units (one-sided at a bound),
  adaptive solvers at tolerances 100 times tighter. A parameter whose column moves the outputs
  by less than 1% of their variation is undetermined; so are those in a direction where the
  Gram matrix of the unit-normalized columns has an eigenvalue below 1e-6 (a correlation of
  their effects independent of their scales); the covariance is the pseudo-inverse over the
  rest. `info.notes` is always a cell array. Recordings read with the sim session's `nrecread`
  are data as they are; a column `block_j` matches the model's `block[j]`.
- **Pneumatics**: GasCylinder has heat ports `heat_a` and `heat_b` (the chambers' energy
  balances get `+ heat.Q`; open ports keep them adiabatic). Checked: a clamped cylinder's chamber
  A cools through a wall as `300 + 50 e^(−t/τ)` with `τ = cv m / G` and its pressure follows,
  while B (open port) stays put. **GasValve43**: a closed-centre 4/3 valve with four orifice paths
  (P–A, B–E for u > 0; P–B, A–E for u < 0; each `A_max |u|` plus `A_leak`). The exhaust port is
  `E`, as `R` is the gas constant. Checked: choked filling at the textbook mass flow, the venting
  chamber expanding isentropically (`p/p0 = (T/T0)^(γ/(γ−1))` to 1e-6), the reverse direction,
  and only leakage at u = 0. Both in generated C (SIL, a sine-driven valve and a heated chamber).
- **Networks in triggered subsystems**: the refusals in `physical/mod.rs` and `engine.rs` are
  gone. The engine already treats continuous states in a triggered subsystem as integrating all
  the time with inputs held from the latest trigger and outputs taken at the triggers (as for
  integrators and Model Exchange FMUs); a network's inputs come from held signals there, so it
  follows. Checked: an RC driven by a ramp equals the same RC as a transfer function in the same
  subsystem, and (adaptive solvers) the exact zero-order-hold discretization `v(k+1) = u(k) +
  (v(k) − u(k)) e^(−T/τ)` to 1e-8; in generated C with a rectifier whose diode switches between
  triggers. No codegen change.
- **More of the MSL** (chosen as the most used components still missing that need no new
  language feature): Electrical **ZDiode** (three regions with a mode, as Friction; the curve
  parameter is the current beyond the knee in breakdown), **Conductor**, **PotentialSensor**,
  **PowerSensor** (MSL's four pins). Mechanical **RotationalSpringDamper**,
  **RotationalFriction** (MSL BearingFriction between two flanges, Friction's stick/slip modes),
  **LinearSpeedDependentTorque** and **QuadraticSpeedDependentTorque** (MSL sign convention:
  `tau_nominal < 0` is a load). Thermal **ThermalResistor**, **FixedHeatFlow**,
  **RelativeTemperatureSensor** (PrescribedHeatFlow is the existing Heater). Each against a hand
  calculation (`tests/msl.rs`) and all together in generated C. Friction and RotationalFriction
  now leave the stuck mode when the slip speed exceeds `v_small`/`w_small` (1e-6): they started
  stuck before, so an inertia set spinning against friction never slowed. Not done then (round
  16 added them): SineVoltage and StepVoltage (component equations could not use `time`) and
  Brake (friction scaled by a normal-force signal, singular at zero force with that stick/slip
  formulation).

### Round 14 as built: pneumatics and fitting parameters

- **The gas port** (`GasPort`, domain `pneumatic`): across variables the absolute pressure `p` and
  the temperature `T`, flows the mass flow `mdot` and the enthalpy flow `H`, both positive into
  the component. A node's temperature is the temperature of the gas there; what flows out of a
  node carries cp T of that node.
- **Volumes and chambers** hold mass `m = p V / (R T)` and internal energy `cv m T = cv p V / R`:
  `V/R (ṗ/T − p Ṫ/T²) = ṁ` and `cv/R V ṗ = H + Q` (Q from the heat port, 0 when it is left
  open). The cylinder's chambers add the moving piston: `(ṗ V + p A ṡ)/T − p V Ṫ/T² = R ṁ` and
  `cv/R (ṗ V + p A ṡ) = H − p A ṡ`; the rod's area sees the ambient pressure.
- **Orifices** (the orifice, the valve and the four paths of the 5/2 valve) are isenthalpic,
  `H = cp T_up ṁ`, with the compressible flow of a nozzle
  `ṁ = Cd A p_up √(2 cp / (R² T_up)) F(r)`, `F(r) = r^(2/γ) − r^((γ+1)/γ)` under the square root,
  `r = max(p_dn/p_up, r_cr)` and `r_cr = (2/(γ+1))^(γ/(γ−1))` (choked below it). Near equal
  pressures `√F` is replaced by `F / (F² + F_tr²)^¼` with `F_tr = F(pr_lam)`, so the flow is
  linear in the pressure drop there (no infinite slope at zero flow) and off by about
  `(F_tr/F)²/4` elsewhere (5e-6 at choking with the default `pr_lam = 0.999`). The direction
  comes from `sign((p_a − p_b)/p_up)`, which multiplies a flow that is zero where it switches.
- **Units**: `sign` takes a number without a unit and a square root needs whole powers, which is
  why the formulas divide by `p_up` and gather `cp`, `R` and `T` under one root.
- **Editor**: grey ports and links, a Pneumatic palette group and ISO 1219-style symbols (open
  triangles for air).
- **A fix in the generated C**: `nm_sign` was defined twice (the network's helper and the
  scripts') when a network called `sign`; each helper is now taken once (`codegen::insert_helpers`).
- **`simfit(model, data, params, opts)`** (`fit.rs`): the parameters are workspace variables set
  after the model's `init` code (as `load_model_setting` does for sweeps); the model runs to the
  last sample, recording at the samples under an adaptive solver (else interpolated linearly).
  The residual of each output is `(ŷ − y) / ‖y − mean(y)‖`, so the sum of squares is
  `Σ (1 − fit/100)²` with `compare`'s fit `100 (1 − ‖y − ŷ‖/‖y − mean(y)‖)`. It calls the
  existing `lsqnonlin` (Levenberg–Marquardt with bounds) through a residual function registered
  for the fit, on parameters divided by their start values. At the optimum, from lsqnonlin's
  Jacobian: `cov = σ² (JᵀJ)⁺` with `σ² = ‖r‖² / (N − n)`, standard deviations, 95% intervals
  (±1.96 σ) and correlations; a direction of JᵀJ with eigenvalue below 1e-4 (moving the
  parameters along it by their whole size changes the outputs by less than 1% of their
  variation) is not determined, and the parameters in it are named. Notes also say when a
  parameter is poorly determined (σ above half its value), strongly correlated with another,
  at a bound, or when the optimizer did not converge.
- **Tests**: `tests/pneumatic.rs` (filling a tank: the choked mass flow, the linear pressure rise
  γ R T0 ṁ / V while choked, the subsonic flow after, and the temperature from the energy
  balance at every instant; two tanks keeping their mass and energy and ending at the hand
  calculated pressure; a sealed tank cooling with τ = cv m / G; a sealed cylinder as an
  isentropic gas spring keeping p V^γ, T V^(γ−1) and its total energy), `tests/sil.rs` (the
  pneumatic example in generated C), `tests/fit.rs` (a motor's inertia and friction from its
  speed, exact without noise and within the reported uncertainty with 1% noise; two inertias
  on one shaft reported as not separable, their sum and the friction found; an unused
  parameter reported; mistakes explained).

### Round 12 as built: networks in conditional subsystems, library ports, start values

- **Networks in conditional subsystems**: `lower` no longer refuses components with a `cond`.
  A network's components must all share one condition (one conditional subsystem, or none);
  otherwise the message names a component inside and one outside. The `PhysicalNetwork` block
  and its `PhysicalTap` take that condition, so the engine's gating applies as for any block:
  while the subsystem is off the network's states are frozen and its outputs held; on enable
  they continue, or with `reset_states` start again from their start values (the network's
  `x0`, consistent with them). Generated C gates the network the same way. No engine or
  codegen changes were needed. (Round 15: a triggered subsystem takes a network too, sampled at
  its triggers; see "Round 15 as built".)
- **Connection ports on library blocks**: the editor reads a library block's ports from its
  copy (`portDiagram`), so connection ports in the definition are drawn as square ports on the
  symbol, in the domain colour of what they reach, and links attach to `inst.port`. *Save as
  library block* keeps the subsystem's `links`. `unknown_keys` knows a connection port's `side`.
- **Modelica start values**: FirstOrder, SecondOrder, Derivative, PI and PID with `y_start`,
  `yd_start`, `x_start`, `xi_start`, `xd_start` or `initType = InitialState`/`InitialOutput`
  become a `state_space` block with MSL's own states and equations (PI: `y = k (x + u)`,
  `ẋ = u/T`; PID: `y = k (u + xi + Td/Tf (u − xd))`, `ẋi = u/Ti`, `ẋd = (u − xd)/Tf`,
  `Tf = Td/Nd`; Derivative: `y = k/T (u − x)`, `ẋ = (u − x)/T`). Without start values they stay
  Numera's own blocks. `SteadyState`, `InitialOutput` for blocks whose output depends on the
  input, and TransferFunction start values are refused by name.
- **More of `Modelica.Blocks`**: `Ramp` with all its parameters and `TimeTable` (`[t, y; …]`,
  linear, extrapolated through the end points; `startTime` must be 0) as signal builders,
  `Add3`, `Max`, `Min`, `SlewRateLimiter` (Falling = −Rising by default), `FixedDelay` and
  `LimIntegrator` (outMin = −outMax by default).
- **Tests**: an RC network in an enabled subsystem against the same circuit as blocks and its
  exact solution, held and reset, under rk4, dopri45 and rodas4; the generated C against the
  simulation for an enabled RC and an enabled half-wave rectifier, held and reset (SIL); a
  library block with connection ports against the exact current; every new Modelica block and
  start value against its exact response, and the refusals.

### Networks across subsystems as built

- **Simulator**: `BlockKind::ConnectionPort` and `links` on `Subsystem` (and on library blocks,
  whose expansion keeps them); `flatten` joins the links through the ports (§3.9); `lower` no
  longer refuses components inside subsystems, shows their paths with `/` in messages, and
  refused those in conditional subsystems (until round 12).
- **Editor**: the Connection port block; a subsystem's block shows its connection ports as
  square ports after its signal ports, named, in the domain colour of what they reach inside.
  *Make subsystem* gives each link across the edge a connection port, on the side of what it
  leads to; *Expand subsystem* joins the links through them again; components paste into
  subsystems. Renaming or deleting a connection port renames or drops the links to it outside.
- **Tests**: a series RLC over three levels (a capacitor two levels down, with a probe beside
  it) against the exact step response, as one network; its transfer function from `linearize`;
  the generated C against the simulation (SIL, with and without tunable parameters); the
  messages for a missing port, a conditional subsystem and a wrong port name; in the editor
  tests, expanding through connection ports and grouping then expanding back.

## 6. Risks

- **Index reduction and tearing correctness** on real models: start with the textbook cases
  above, add every reported model as a test.
- **Initialization** is where acausal tools most often fail: clear messages that name variables
  and equations, a steady-state option, start values in the component dialogs.
- **Stiffness and speed**: compiled expression evaluation, symbolic Jacobians, Rodas4 by default;
  measure on a model with a few hundred components before 0.4.0.
- **Symbolic engine limits**: numera-sym must solve and differentiate quickly on large systems;
  the hash-consed DAG helps, but simplification may need limits per equation.
- **Editor complexity**: undirected wires and nodes are a new kind of interaction in
  model-editor.js; keep it apart from signal wiring code.
- **File compatibility**: models with physical parts need the version that added them.

## 7. Decisions

1. **Component language:** Modelica-like (a subset of Modelica's syntax), as in §3.2.
2. **First release:** electrical, translational and rotational; hydraulic and thermal follow
   (M7).
3. **In the editor:** each component is its own block type, drawn as its schematic symbol
   (§3.9), not a generic library block.
