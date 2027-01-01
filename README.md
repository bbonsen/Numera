<p align="center">
  <img src="docs/assets/banner.svg" width="100%" alt="Numera: math, notebooks, simulation and code generation" />
</p>

<p align="center">
  <strong>Open-source math for engineers: a MATLAB-style language, notebooks, symbolic math,
  control design, a block-diagram simulator and C code for microcontrollers. In one app, for
  Windows, macOS and Linux.</strong>
</p>

<p align="center">
  <a href="https://www.bonsenlabs.nl/numera">Website</a> ·
  <a href="#download">Download</a> ·
  <a href="https://bbonsen.github.io/Numera/">Documentation</a> ·
  <a href="examples">Examples</a> ·
  <a href="https://github.com/bbonsen/Numera/releases">Releases</a> ·
  <a href="https://discord.gg/GsVyBTpZK">Discord</a>
</p>

<p align="center">
  <a href="https://github.com/bbonsen/Numera/actions/workflows/ci.yml?query=branch%3Amain"><img src="https://github.com/bbonsen/Numera/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI" /></a>
  <a href="https://github.com/bbonsen/Numera/releases"><img src="https://img.shields.io/github/v/release/bbonsen/Numera?include_prereleases&label=release" alt="Latest release" /></a>
  <a href="https://discord.gg/GsVyBTpZK"><img src="https://img.shields.io/badge/chat-Discord-5865F2?logo=discord&logoColor=white" alt="Chat on Discord" /></a>
  <a href="#licence"><img src="https://img.shields.io/badge/licence-MIT%20OR%20Apache--2.0-67ac09" alt="Licence: MIT OR Apache-2.0" /></a>
</p>

![Numera: a notebook with a regression plot, plots of a 3-D surface, an electric field, the Lorenz attractor and the temperature in a plate, symbolic math typeset in the text, a motor speed loop simulated in the block editor, its generated C code, its Bode diagram, a DC motor built from physical components, and the Numera website](docs/screenshots/demo.gif)

## Download

- **macOS:** [Apple silicon](https://github.com/bbonsen/Numera/releases/latest/download/numera-macos-aarch64.dmg) or [Intel](https://github.com/bbonsen/Numera/releases/latest/download/numera-macos-x86_64.dmg).
- **Windows:** the [installer](https://github.com/bbonsen/Numera/releases/latest/download/numera-windows-x64-setup.exe), or the [MSI package](https://github.com/bbonsen/Numera/releases/latest/download/numera-windows-x64.msi).
- **Linux:** the [AppImage](https://github.com/bbonsen/Numera/releases/latest/download/numera-linux-x86_64.AppImage), a [.deb](https://github.com/bbonsen/Numera/releases/latest/download/numera-linux-amd64.deb) for Debian and Ubuntu, or an [.rpm](https://github.com/bbonsen/Numera/releases/latest/download/numera-linux-x86_64.rpm) for Fedora and openSUSE.
- **Command line only:** the `numera` tool for [macOS (Apple silicon)](https://github.com/bbonsen/Numera/releases/latest/download/numera-cli-aarch64-apple-darwin.tar.gz), [macOS (Intel)](https://github.com/bbonsen/Numera/releases/latest/download/numera-cli-x86_64-apple-darwin.tar.gz), [Windows](https://github.com/bbonsen/Numera/releases/latest/download/numera-cli-x86_64-pc-windows-msvc.zip) and [Linux](https://github.com/bbonsen/Numera/releases/latest/download/numera-cli-x86_64-unknown-linux-gnu.tar.gz).

Earlier versions and the checksums (`SHA256SUMS.txt`) are on the [releases page](https://github.com/bbonsen/Numera/releases).
To check that a download is genuine (checksums, and on macOS its signature and notarization),
see [Verifying a release](docs/RELEASING.md#4-verifying-a-release).
Or build it yourself: see [For developers](#for-developers).

## Features

- **Language:** a MATLAB/Octave-style matrix language with functions, anonymous functions,
  structs, cell arrays, N-D arrays, integer types, sparse matrices, tables, dates and strings,
  and friendly errors that point at the problem. Your own function folders and installable packages.
- **Numerics:** linear algebra on [faer](https://github.com/sarah-quinones/faer-rs), ODE solvers
  (stiff and DAEs too), integration, interpolation and fitting, optimisation (`fzero` to `fmincon`,
  `linprog`, `quadprog`), signal processing and filter design, statistics, and PDEs (`pdepe` in 1-D, finite elements
  on 2-D triangular meshes with a `createpde` model, systems and adaptive refinement, and on tetrahedra in 3-D solids, also imported from STL).
- **Symbolic math:** its own engine for simplification, calculus, solving equations and ODEs,
  Laplace and Z-transforms, matrices and exact arithmetic.
- **Notebooks:** code and text with LaTeX math. Results appear typeset in the text and update
  when you rerun, so a paper writes itself as you work. Export to PDF, ODT or HTML.
- **Plots:** more than 20 kinds in 2-D and 3-D, interactive in the app, saved as PNG, PDF or SVG.
- **Data:** CSV, Excel, MAT (v5 and v7.3), HDF5, Parquet and Arrow files; images in six formats.
- **Control:** transfer functions and state space (MIMO, delays), Bode and Nyquist plots, root
  locus, PID tuning, LQR and Kalman filters, H∞ and μ-synthesis for uncertain systems, system
  identification.
- **Block diagrams:** a graphical simulator with 70 blocks, subsystems, conditional subsystems
  and buses, state machines, block libraries of your own, stiff solvers, live scopes,
  linearisation and a real-time mode.
- **Physical modelling:** circuits, mechanisms, hydraulics and heat built from components, such
  as resistors, springs, valves and heaters, each drawn as its own symbol, in a Modelica-like
  equation language. Mix them with blocks, and simulate, linearise or generate C from the result.
- **Code generation:** C code from a diagram, and complete projects for STM32 and Raspberry Pi
  (GPIO, ADC, PWM, CAN, I²C, SPI, live tuning) or a native program for your computer.
- **AI agents:** a built-in MCP server, and an assistant panel for a cloud or local model that
  can propose changes to your diagrams.
- **Command line:** run scripts, notebooks and simulations, and generate code, without the app.

Every function is in the app's Help (`F1`), which is also [online](https://bbonsen.github.io/Numera/),
and in [NOTES.md](NOTES.md). The [examples](examples)
folder has notebooks, scripts and models to start from.

## For developers

- **Build:** install [Rust](https://rustup.rs) and run `cargo build --release`; the command-line
  tool is `target/release/numera`. The desktop app also needs Node.js: `npm install` and
  `npm run build`. More in [NOTES.md](NOTES.md#build).
- **Try it without installing:** `numera web` opens the same app in your browser.
- **Design and roadmap:** [ARCHITECTURE.md](ARCHITECTURE.md).
- **Releases:** [docs/RELEASING.md](docs/RELEASING.md).
- **Questions, ideas and help:** join the [Numera Discord](https://discord.gg/GsVyBTpZK), or open an
  [issue](https://github.com/bbonsen/Numera/issues).
- **Tests:** `cargo test` (this also compiles the generated C and compares it with the simulation).
- **Contributing and security:** [CONTRIBUTING.md](CONTRIBUTING.md); report vulnerabilities
  privately as described in [SECURITY.md](SECURITY.md).

## Disclaimer

Provided as is, without warranty, liability or indemnity: read [DISCLAIMER.md](DISCLAIMER.md).
In particular, check generated code and simulation results yourself before you rely on them in
hardware, products or anything safety-related.

## Licence

MIT OR Apache-2.0, at your option ([LICENSE-MIT](LICENSE-MIT), [LICENSE-APACHE](LICENSE-APACHE)).
Code that Numera generates for you (for example C firmware from a block diagram) is yours and is
not covered by these licences.

Numera is independent and not affiliated with, sponsored by or endorsed by The MathWorks, Inc. or
any other vendor. MATLAB and Simulink are registered trademarks of The MathWorks, Inc.; other
product names are trademarks of their respective owners, named only to describe compatibility
(see [NOTICE](NOTICE)).
