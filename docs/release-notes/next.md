## What's new

Numera now updates itself. Real-time runs can be recorded and replayed, signals carry units, a model's parameters can be fitted to measured data, and plots can move.

**Automatic updates**
- This is the first version that can update itself. A few seconds after it starts, and from *Help › Check for Updates…*, Numera looks for a newer version and shows what is new. *Install and Restart* downloads it, checks that it is signed with Numera's update key, asks you to save your work and restarts. If a simulation or code is running, it asks first, and a real-time run stops as with its Stop button, so live outputs send their safe values.
- An update that is not signed with that key, or that is signed for another version than the one announced, is never installed. Numera says why in plain words and stays as it was.
- The macOS app, the Windows setup program and MSI, and the Linux AppImage update themselves. Windows may ask you to allow the MSI's installer. A copy installed from the `.deb` or `.rpm` package asks for an administrator's password; if no password prompt appears, install the new package with your package manager. If a release has no update for your kind of installer, Numera says so and points to the download page.
- You can turn off the check at start-up in *Settings › Updates*, which also shows which kind of installer you have.
- **0.9.0 and earlier cannot update themselves: install this version by hand once.** Later versions then come by themselves.

**Simulation**
- Record a real-time run and replay it later without any hardware or network. A replay starts from the controls' settings at the start of the recording. `nrecread` reads a recording as data for fitting and identification.
- Units on signals: give a block's output a unit, and Numera carries it along the connections and points to the block where units don't match.
- *Fit* (in the toolbar) fits the model's parameters to measured data. Choose the parameters and the data, see each iteration, and get the values with their uncertainty, how well each signal fits, and which parameters the data cannot pin down. *Use these values* puts them in the model. From code: `simfit`, also for several experiments at once.
- A *PDE 2-D* block turns a 2-D heat or diffusion model into a small, fast block, with inputs on edges and outputs at points. It simulates, linearizes and generates C like any other block. `examples/heated_plate.nsim` shows it.
- Physical models: a pneumatic library (cylinders, 5/2 and 4/3 valves), a Zener diode, rotational spring-damper and friction, speed-dependent torques, thermal resistors, fixed heat flow and more sensors. Physical networks also work inside triggered subsystems.
- Large models simulate faster, with the same results.
- Quitting Numera during a real-time run stops it as its Stop button does, so live outputs, CAN and serial send their safe values first.

**Dashboards and boards**
- Dashboards have pages, copy and paste, duplicate, a text widget, and widgets made straight from a signal in the diagram.
- Dashboards work with the keyboard (Tab, arrows, Shift+arrows to resize, Delete) and with screen readers.
- Encoder blocks take an index pulse, for homing or for latching the count.
- Live tuning can use a serial port of its own while the serial blocks use another.
- Fixed-point code, fixed: a sum of several 32-bit signals with a much finer output format could overflow and give the wrong sign; it now saturates. The same for the absolute value.
- Fixed-point code, fixed: with fraction bits of their own, *Sign* and *Relational* blocks gave a tiny number instead of 1, so a switch after them could take the wrong input. A format that cannot hold 1 exactly is now refused.
- `numera replay` runs the model's generated C on your computer with a recorded run as input and compares every output with the simulator.

**Plots**
- Animations: `getframe` and `movie` build one figure that plays in the app, and `saveas(gcf, "a.gif")` or `exportgraphics(..., "Append", true)` writes an animated GIF.
- `drawnow` and `pause` show the figure in the app while the code is still running.
- `ginput` and `gtext` wait for clicks in the app.
- Colorbars: a handle (`c = colorbar`), ticks, tick labels, a label, limits, and places inside the plot.
- Categorical data on the axes of `plot`, `scatter`, `bar` and `histogram`; hovering a category shows its name.

**Language and maths**
- Passing a large matrix to a function, or copying it, no longer copies the data until one of them changes.
- Text: sort and compare string arrays. About 40 new functions, among them `erase`, `deblank`, `readlines`, `writelines`, `validateattributes`, `MException`, `getenv` and `dec2base`.
- System identification: `compare`, `predict`, `resid`, `oe`, `armax`, `bj` and `ar`; `tfest` with input delays; a delay for each input-output pair.
- Statistics: five more distributions in `fitdist` and `makedist`, and `ksdensity` of two columns.
- Faster: functions from `matlabFunction` compute shared parts once (up to 9 times faster in our benchmarks, and more with several formulas in one function, `matlabFunction([f g])`), `x.^2` and other small whole powers are up to 20 times faster, and `erf` 4 times.
- `erfc` is accurate for large values: `erfc(10)` gives 2.0885e-45, where it gave 0. `vpa` keeps its digits in sums that nearly cancel, such as `1 - erf(10)`.
- `str2sym` reads sums of any length (a 4.65 MB formula takes about 1.4 s), and large symbolic expressions are built much faster.
- Symbolic: more integrals solved or proved to have no closed form, Fibonacci-type sums, and `iztrans` of positive powers of *z* fixed.
- PDEs: `pdeReduce` turns a linear PDE model into a small state-space model, also for systems of equations and 3-D. STL files with parts that touch become separate cells, fine STL surfaces mesh much better, and `decsg` takes shapes that cross or touch.

**Data**
- Categorical and calendar-duration columns survive a round trip through Excel.
- Lazy tables keep categoricals, and `readtable(..., "TextType", "string")` reads missing text back as missing.

The help has the details.

## Download

| | |
|---|---|
| macOS (Apple silicon) | [numera-macos-aarch64.dmg](https://github.com/bbonsen/Numera/releases/download/vVERSION/numera-macos-aarch64.dmg) |
| macOS (Intel) | [numera-macos-x86_64.dmg](https://github.com/bbonsen/Numera/releases/download/vVERSION/numera-macos-x86_64.dmg) |
| Windows | [installer](https://github.com/bbonsen/Numera/releases/download/vVERSION/numera-windows-x64-setup.exe) · [MSI](https://github.com/bbonsen/Numera/releases/download/vVERSION/numera-windows-x64.msi) |
| Linux | [AppImage](https://github.com/bbonsen/Numera/releases/download/vVERSION/numera-linux-x86_64.AppImage) · [.deb](https://github.com/bbonsen/Numera/releases/download/vVERSION/numera-linux-amd64.deb) · [.rpm](https://github.com/bbonsen/Numera/releases/download/vVERSION/numera-linux-x86_64.rpm) |

The command-line tool for each platform is in the `numera-cli-*` archives below, and `SHA256SUMS.txt` has the checksums. The macOS app is signed and notarized by Apple, so it opens without a warning. The Windows build isn't signed yet: choose *More info → Run anyway*. If you have 0.9.0 or earlier, install this version by hand; from here on Numera updates itself.

**Full changelog:** https://github.com/bbonsen/Numera/compare/v0.9.0...vVERSION
