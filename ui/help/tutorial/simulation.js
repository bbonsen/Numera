// Tutorial part: A simulation model. Shown in the help's Tutorial page, in `order`.
//
// html is the part's text, as in the guides of ui/help.js: <p>, <h4>, <ul>, and <pre class="ex">
// for code the reader can run (data-fig="tut-…" when it draws, so the picture is shown). Sample
// files it uses belong in examples/tutorial/. A part with empty html is left out of the page.
(window.NUMERA_TUTORIAL ||= []).push({
  order: 5,
  id: "simulation",
  title: "A simulation model",
  html: `
<p>A pump fills a water tank, and water runs out at the bottom. A PI controller sets the pump so that the
water level follows a setpoint. This part builds that model as a block diagram, simulates it, tries other
gains and generates C code for it. The finished model is <code>examples/tutorial/tank.nsim</code>.</p>

<h4>1. The tank</h4>
<p>A tank of area A = 2 m² with level h fills at the pump's flow q and empties at 0.5·h:
A·dh/dt = q − 0.5·h. As a transfer function from flow to level that is H(s) = 1 / (2 s + 0.5). The pump
gives between 0 and 1 m³/s. Check the plant in the console first:</p>
<pre class="ex">H = tf(1, [2 0.5]);
dcgain(H)     % a flow of 1 m³/s holds the level at 2 m
pole(H)</pre>
<p>A PI controller with Kp / Ki = 2 / 0.5 puts its zero on the tank's pole, so the closed loop is a plain
lag with a time constant of one second, as long as the pump stays within its limits:</p>
<pre class="ex">C = pid(2, 0.5);
T = minreal(feedback(C*H, 1))</pre>

<h4>2. Draw the diagram</h4>
<ul>
  <li>Click <b>Model</b> in the toolbar for a new block diagram.</li>
  <li>Drag these blocks from the palette and set their properties on the right. <b>Name</b> sets each block's name; use the
  names below, because the scripts further on refer to them:
    <ul>
      <li><b>Step</b> named <code>setpoint</code>: time 1, after 0.8 (the level jumps to 0.8 m at t = 1 s);</li>
      <li><b>Sum</b> named <code>error</code>, signs <code>+-</code>;</li>
      <li><b>PID</b> named <code>controller</code>: kp <code>Kp</code>, ki <code>Ki</code>, kd 0;</li>
      <li><b>Saturation</b> named <code>pump</code>: lower 0, upper 1;</li>
      <li><b>Transfer fn</b> named <code>tank</code>: num <code>[1]</code>, den <code>[2 0.5]</code>;</li>
      <li><b>Mux</b> (2 inputs) and <b>Scope</b> named <code>level</code>, to plot the setpoint and the level together;</li>
      <li><b>Outport</b> named <code>flow</code>, for the pump's flow.</li>
    </ul></li>
  <li>Wire them by dragging from an output port to an input port: setpoint → the sum's + input, error → controller →
  pump → tank, and the tank's output back to the sum's − input. Then wire setpoint and tank into the mux, the mux into the scope,
  and the pump into the outport. An output can feed several inputs.</li>
  <li>Click an empty spot of the canvas to see the model's settings. Set <b>Stop time t_end</b> to 20 and <b>Step size dt</b>
  to 0.01, and type <code>Kp = 2; Ki = 0.5;</code> as the <b>Init code</b>. Parameters can be workspace expressions, and the init
  code sets the variables before each simulation.</li>
  <li>Save with <kbd>⌘</kbd>+<kbd>S</kbd> (<kbd>Ctrl</kbd>+<kbd>S</kbd>) as <code>tank.nsim</code>.</li>
</ul>
<p>Instead of drawing it, you can open <code>examples/tutorial/tank.nsim</code>, which holds the same diagram.</p>

<h4>3. Simulate and read the scope</h4>
<p>Click <b>Simulate</b>. The plots open below the diagram: the <code>level</code> scope shows the setpoint and the level,
and <code>flow</code> the pump. At first the pump runs at its limit of 1 m³/s, so the level rises almost in a straight line
instead of along the lag above. Then it settles at 0.8 m with a flow of 0.4 m³/s, which balances the outflow of 0.5·0.8.
Change <code>Kp</code> in the init code, simulate again and compare.</p>

<h4>4. From a script</h4>
<p><code>simulate</code> runs a model and returns its scopes and outports: one column for each signal, with
<code>names</code> saying which is which.</p>
<pre class="ex">[t, y, names] = simulate("examples/tutorial/tank.nsim");
names
y(end, :)     % flow, setpoint and level at t = 20 s</pre>
<p>Without init code, a model takes its parameters from the workspace, which makes a sweep over a gain a short loop.
The model below is the tank again, written as a file from code (an <code>.nsim</code> file is JSON) without init code and
with the level as an outport:</p>
<pre class="ex" data-fig="tut-sim-gains">fid = fopen("tank_gains.nsim", "w");
fprintf(fid, "%s", ['{"name":"tank_gains","dt":0.01,"t_end":20,"solver":"rk4","blocks":[' ...
  '{"id":"setpoint","type":"step","time":1,"after":0.8},' ...
  '{"id":"error","type":"sum","signs":"+-"},' ...
  '{"id":"controller","type":"pid","kp":"Kp","ki":"Ki","kd":0},' ...
  '{"id":"pump","type":"saturation","lower":0,"upper":1},' ...
  '{"id":"tank","type":"transfer_fn","num":[1],"den":[2,0.5]},' ...
  '{"id":"level","type":"outport"}],"connections":[' ...
  '["setpoint","error:1"],["tank","error:2"],["error","controller"],' ...
  '["controller","pump"],["pump","tank"],["tank","level"]]}']);
fclose(fid);
Ki = 0.5;
hold on
for Kp = [0.5 2 8]
  [t, y] = simulate("tank_gains.nsim");
  plot(t, y, "DisplayName", sprintf("Kp = %g", Kp));
end
hold off; grid on; legend show
xlabel("t [s]"); ylabel("level [m]"); title("Tank level for three gains (Ki = 0.5)")</pre>
<p>A small Kp overshoots and swings. A large one drives the pump to its limit until the level arrives.</p>

<h4>5. Generate C</h4>
<p>Click <b>Generate C</b>. The <b>C code</b> tab shows <code>tank.c</code>, <code>tank.h</code> and a test program
<code>main.c</code>, and <b>Save files…</b> writes them to a folder. The model becomes three functions:
<code>tank_init()</code> resets it, <code>tank_step()</code> advances it by dt = 0.01 s, and <code>tank_Y.flow</code> holds the
outport after each step. Scopes only show in the simulation. From a terminal, the same files come from:</p>
<pre>numera codegen examples/tutorial/tank.nsim -o tank_c
cc -std=c99 -O2 -o tank_c/model_test tank_c/main.c tank_c/tank.c -lm &amp;&amp; tank_c/model_test</pre>
<p>The test program prints the outports as CSV at every step, matching the simulation. To run the model on a microcontroller,
pick a board in the model's settings; see <a href="#" data-goto="guide:simulation">Simulation &amp; C code</a>.</p>
`,
});
