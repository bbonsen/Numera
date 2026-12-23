// Tutorial part: A physical model. Shown in the help's Tutorial page, in `order`.
//
// html is the part's text, as in the guides of ui/help.js: <p>, <h4>, <ul>, and <pre class="ex">
// for code the reader can run (data-fig="tut-…" when it draws, so the picture is shown). Sample
// files it uses belong in examples/tutorial/. A part with empty html is left out of the page.
(window.NUMERA_TUTORIAL ||= []).push({
  order: 9,
  id: "physical",
  title: "A physical model",
  html: `
<p>Physical components — resistors, inductors, capacitors, masses, springs, inertias — are joined by their
<b>ports</b>, not by signals: a link between two ports says they share a node, and Numera writes the equations of the whole
network (Kirchhoff's laws, Newton's) and solves them. This part builds a series RLC circuit, simulates its step response,
checks it against the exact solution, and reads the same circuit from Modelica.</p>

<h4>The circuit</h4>
<p>A 10 V step drives R = 10 Ω, L = 0.1 H and C = 100 µF in series; we look at the capacitor's voltage. Theory says what to expect:
the natural frequency is ω₀ = 1/√(LC) = 316 rad/s (50 Hz) and the damping ratio ζ = (R/2)·√(C/L) = 0.16, so the voltage rings,
overshoots by e<sup>−πζ/√(1−ζ²)</sup> = 61 % to about 16 V, and settles at 10 V within some 0.1 s.</p>

<h4>Build it in the editor</h4>
<ol>
  <li><b>New block diagram</b>. From the palette's <b>Electrical</b> group drag a <b>Resistor</b>, an <b>Inductor</b>, a
  <b>Capacitor</b>, a <b>SignalVoltage</b> (a source whose voltage is an input signal), a <b>VoltageSensor</b> and a
  <b>Ground</b> (one or several: every ground is the same node). From <b>Sources</b> add a <b>Step</b>, from
  <b>Scopes &amp; ports</b> a <b>Scope</b>.</li>
  <li>Set the parameters in each block's properties: R = 10, L = 0.1, C = 1e-4; the step at 0.01 s from 0 to 10.</li>
  <li>Link the ports: drag from a port to a port. Source <code>p</code> → resistor → inductor → capacitor → ground, the source's
  <code>n</code> to ground; the sensor's <code>p</code> on the capacitor's top and its <code>n</code> on ground.
  Ports have no direction: a link is a shared node, and several links on one port are one node too.</li>
  <li>Wire the signals as usual: the step into the source's input, the sensor's output into the scope.</li>
  <li>In the model's settings (click the background) set the stop time to 0.15 s and the solver to <b>Rodas4</b> (a stiff solver suits circuits).
  <b>Run</b>, and the scope shows the ringing step.</li>
</ol>
<p>The finished model is <code>examples/tutorial/rlc.nsim</code>. In the file a component is a block such as
<code>{"id": "L1", "type": "Inductor", "L": 0.1}</code>, and the links are a list of port pairs:</p>
<pre>"links": [["V1.p", "R1.p"], ["R1.n", "L1.p"], ["L1.n", "C1.p"], ["C1.n", "GND2.p"],
          ["V1.n", "GND1.p"], ["Vm1.p", "C1.p"], ["Vm1.n", "GND3.p"]]</pre>

<h4>Simulate it from a script</h4>
<p><code>simulate</code> runs a model file and returns the time, one column per scope and their names. This script writes the
model (so it runs anywhere; with the sample file you would start at <code>simulate</code>), simulates it and compares the result
with the exact step response <i>v</i>(τ) = 10 (1 − e<sup>−ατ</sup>(cos ω<sub>d</sub>τ + α/ω<sub>d</sub> sin ω<sub>d</sub>τ)),
with α = R/2L and ω<sub>d</sub> = √(ω₀² − α²):</p>
<pre class="ex" data-fig="tut-physical-rlc">f = fopen("rlc.nsim", "w");
fprintf(f, '%s\\n', '{"name": "rlc", "dt": 1e-4, "t_end": 0.15, "solver": "rodas4",', ...
  ' "blocks": [{"id": "step", "type": "step", "time": 0.01, "after": 10},', ...
  '  {"id": "V1", "type": "SignalVoltage"}, {"id": "GND1", "type": "Ground"},', ...
  '  {"id": "R1", "type": "Resistor", "R": 10}, {"id": "L1", "type": "Inductor", "L": 0.1},', ...
  '  {"id": "C1", "type": "Capacitor", "C": 1e-4},', ...
  '  {"id": "Vm1", "type": "VoltageSensor"}, {"id": "v_C", "type": "scope"}],', ...
  ' "connections": [["step", "V1"], ["Vm1", "v_C"]],', ...
  ' "links": [["V1.p", "R1.p"], ["R1.n", "L1.p"], ["L1.n", "C1.p"], ["C1.n", "GND1.p"],', ...
  '   ["V1.n", "GND1.p"], ["Vm1.p", "C1.p"], ["Vm1.n", "GND1.p"]]}');
fclose(f);

[t, y] = simulate("rlc.nsim");
R = 10; L = 0.1; C = 1e-4;
a = R / (2*L);  wd = sqrt(1/(L*C) - a^2);
tau = max(t - 0.01, 0);
exact = 10 * (1 - exp(-a*tau) .* (cos(wd*tau) + a/wd * sin(wd*tau)));
plot(t, y, "-", t, exact, ":")
legend("simulated", "exact"); xlabel("t (s)"); ylabel("v_C (V)")
title("Series RLC: step response")
printf("peak %.3f V, largest difference from the exact %.1e V\\n", max(y), max(abs(y - exact)))</pre>
<pre class="out">peak 16.046 V, largest difference from the exact 4.4e-06 V</pre>
<p>With the model file there, <code>linearize</code> gives its linear model between two signals, here from the step to the
sensor; its poles are −α ± iω<sub>d</sub>:</p>
<pre class="ex">sys = linearize("rlc.nsim", "step", "Vm1");
pole(sys)</pre>
<pre class="out">ans =

   -50 + 312.2499i
   -50 - 312.2499i</pre>

<h4>The same circuit in Modelica</h4>
<p>A Modelica model built from Standard Library components reads in as the same kind of block model
(<code>examples/tutorial/rlc.mo</code>): <code>importmodelica</code> writes it as a <code>.nsim</code>, its parameters go into
the model's init code, and the sensor gets a scope. Since R is now a parameter, <code>linearize</code> can sweep it, one model per
value, and <code>step</code> draws them together: less resistance, more ringing.</p>
<pre class="ex" data-fig="tut-physical-modelica">mo = {
  'model RLC "A series RLC circuit driven by a 10 V step"'
  '  parameter Real R = 10, L = 0.1, C = 1e-4;'
  '  Modelica.Blocks.Sources.Step step(height = 10, startTime = 0.01);'
  '  Modelica.Electrical.Analog.Sources.SignalVoltage V;'
  '  Modelica.Electrical.Analog.Basic.Resistor R1(R = R);'
  '  Modelica.Electrical.Analog.Basic.Inductor L1(L = L);'
  '  Modelica.Electrical.Analog.Basic.Capacitor C1(C = C);'
  '  Modelica.Electrical.Analog.Basic.Ground G;'
  '  Modelica.Electrical.Analog.Sensors.VoltageSensor v_C;'
  'equation'
  '  connect(step.y, V.v); connect(V.p, R1.p); connect(R1.n, L1.p);'
  '  connect(L1.n, C1.p); connect(C1.n, G.p); connect(V.n, G.p);'
  '  connect(v_C.p, C1.p); connect(v_C.n, G.p);'
  '  annotation(experiment(StopTime = 0.15, Interval = 1e-4));'
  'end RLC;'};
f = fopen("rlc.mo", "w"); fprintf(f, '%s\\n', mo{:}); fclose(f);
importmodelica("rlc.mo", "rlc_mo.nsim");

io = struct("inputs", "step", "outputs", "v_C");
G = linearize("rlc_mo.nsim", io, 0, "params", struct("R", [5 10 40]));
step(G{1}, G{2}, G{3}, 0.15)
legend("R = 5 Ω", "R = 10 Ω", "R = 40 Ω"); title("Unit step response for three resistances")</pre>
<p>Next: mechanical and thermal components work the same way (flanges and heat ports instead of pins); see
<code>examples/dc_motor.nsim</code>, <code>quarter_car.nsim</code> and <code>heated_room.nsim</code>, and the guide
<b>Physical modelling</b> for the full list of components and what Modelica import reads.</p>
`,
});
