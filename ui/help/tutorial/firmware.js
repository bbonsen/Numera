// Tutorial part: From model to firmware. Shown in the help's Tutorial page, in `order`.
//
// html is the part's text, as in the guides of ui/help.js: <p>, <h4>, <ul>, and <pre class="ex">
// for code the reader can run (data-fig="tut-…" when it draws, so the picture is shown). Sample
// files it uses belong in examples/tutorial/. A part with empty html is left out of the page.
(window.NUMERA_TUTORIAL ||= []).push({
  order: 10,
  id: "firmware",
  title: "From model to firmware",
  html: `
<p>This part takes a small speed controller from a design on paper to a program that runs in real time, first on your
own computer and then on a microcontroller board, and changes its gains while it runs. Steps 1 to 6 need no hardware;
step 7 needs a board. The two sample models are in <code>examples/tutorial/</code>.</p>

<h4>1. The controller on paper</h4>
<p>The motor turns a duty cycle between 0 and 1 into a speed, measured as a sensor voltage: 4 V at full duty, with a
time constant of 0.5 s. A PI controller with <i>k</i><sub>p</sub> = 0.4 and <i>k</i><sub>i</sub> = 3 should bring
the speed to its set point. Check the closed loop before drawing anything:</p>
<pre class="ex" data-fig="tut-firmware-design">G = tf(4, [0.5 1]);       % the motor: sensor volts per unit of duty
C = pid(0.4, 3);          % PI controller: kp = 0.4, ki = 3
T = feedback(C*G, 1)      % the closed loop
step(T, 2)
title("closed loop: a step of the set point")</pre>
<p>It settles, with some overshoot. That is good enough to start; step 6 tunes it on the running program.</p>

<h4>2. The model</h4>
<p>Open <code>examples/tutorial/motor_pi.nsim</code> (<b>Open</b>, or drag it onto the window). A <b>step</b> moves
the set point from 1 V to 2 V at 1 s; the subsystem <code>control</code> holds the PI controller (a gain, a discrete
integrator sampled every 10 ms and a saturation that keeps the duty between 0 and 1); <code>motor</code> is the
transfer function from step 1, fed back into the controller. Press <b>Simulate</b>, or from a terminal:</p>
<pre>numera sim examples/tutorial/motor_pi.nsim --plot run.svg</pre>

<h4>3. Choose a board</h4>
<p>Click an empty spot of the diagram to see the model's properties. The solver is RK4 with a fixed step of 1 ms:
generated code needs a fixed step, and the step is also the sample time of the program. <b>Board</b> is set to
<b>Desktop computer</b>, so the whole loop, motor included, becomes a program for your own computer: a test bench
without hardware. <b>Live tuning</b> is on, so the program answers on UDP port 17725. For a microcontroller you pick
the board here (step 7); its number format and serial port appear with it.</p>

<h4>4. Generate the program</h4>
<p>Press <b>More ▸ Generate C</b> and choose a folder, or:</p>
<pre>numera codegen examples/tutorial/motor_pi.nsim -o motor_pi_program
make -C motor_pi_program</pre>
<p>The folder holds the model as C99 (<code>src/motor_pi.c</code>), a real-time loop for macOS, Linux and Windows, a
shared library with a step function, <code>src/user.c</code> for your own code (generating again keeps it) and a
README with every option. On Windows, build it with CMake as the README says.</p>

<h4>5. Run it and compare</h4>
<pre>motor_pi_program/motor_pi --duration 3 --log run.csv</pre>
<p>The program runs the model paced to the clock and logs its outport <code>duty</code> at every step. The numbers
are the simulation's: the code generator and the simulator share their arithmetic, and Numera's own tests compare the
two step by step (software in the loop). Load <code>run.csv</code> with <code>readtable</code> to plot it next to the
simulation.</p>

<h4>6. Tune it live</h4>
<p>Start the program without <code>--duration</code> so it keeps running, then press <b>More ▸ Live tuning</b> above
the diagram and connect to <code>udp://127.0.0.1:17725</code>. The <b>Live</b> tab lists every parameter with the
diagram's value and the program's. Change <code>control/ki.k</code> from 3 to 1.5 in the diagram: the program takes
it at once, between two steps. Under <b>Capture on the board</b>, trigger on the motor's speed rising through 1.5 and
press <b>Capture</b> to record the next set-point step at every millisecond. The same from a terminal:</p>
<pre>numera tune examples/tutorial/motor_pi.nsim --port udp://127.0.0.1:17725 --set control/ki.k=1.5 --watch 5 --csv tuned.csv</pre>
<p>What the change does, on paper:</p>
<pre class="ex" data-fig="tut-firmware-tuning">G = tf(4, [0.5 1]);
for ki = [3 1.5]
  step(feedback(pid(0.4, ki)*G, 1), 2); hold on
end
legend("ki = 3", "ki = 1.5")
title("less integral gain, less overshoot")</pre>
<p>A tuned value lasts until the program restarts. Save the diagram and generate again to keep it. The board refuses
values a block cannot work with (a negative period, a lower limit above the upper one) and a transfer function keeps
its order.</p>

<h4>7. On a real board</h4>
<p><code>examples/tutorial/motor_pi_board.nsim</code> is the same controller for a Nucleo-F446RE: the speed comes in on
the ADC pin <code>PA0</code> (an <b>analog in</b> block) and the duty goes out as 20 kHz PWM on <code>PA8</code> (a
<b>PWM out</b> block) to the motor's driver. The motor stays in the diagram for the simulation (the analog input's
<i>simulated input</i> takes its speed), but it is not part of the firmware. Generate it like before; this time the
folder is a complete CMake project with start-up code, drivers and a linker script:</p>
<pre>numera codegen examples/tutorial/motor_pi_board.nsim -o motor_pi_board
cmake -S motor_pi_board -B motor_pi_board/build
cmake --build motor_pi_board/build --target flash</pre>
<p>Building needs the Arm compiler (<code>arm-none-eabi-gcc</code>) and flashing needs OpenOCD and the board on USB.
Live tuning then goes over the ST-LINK's serial port: choose it in the Live tab, or
<code>numera tune examples/tutorial/motor_pi_board.nsim --port /dev/tty.usbmodem1103</code> (your port's name).
On a chip without a floating-point unit, such as the Raspberry Pi Pico, select the <code>control</code> subsystem and
set <b>Arithmetic in C</b> to <b>fixed point</b>: <b>Show the formats</b> lists the integer format of every signal,
and live tuning still works.</p>

<h4>What needs hardware</h4>
<ul>
  <li>Steps 1 to 6 run on any computer: design, simulation, code, the real-time program, live tuning and capture.</li>
  <li>Step 7 needs the board, its USB cable, the Arm compiler and OpenOCD; a real motor and driver to close the loop.</li>
  <li>The generated board projects are built and run against simulated chips in Numera's tests, and built with the Arm
  compiler in CI, but they have not yet run on every real board: check pin voltages and safe outputs before you
  connect a motor.</li>
</ul>
`,
});
