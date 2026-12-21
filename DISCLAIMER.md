# Disclaimer

Numera is provided "as is", without warranty of any kind, express or implied, including but not
limited to the warranties of merchantability, fitness for a particular purpose and
non-infringement. In no event shall the authors or copyright holders be liable for any claim,
damages or other liability, whether in an action of contract, tort or otherwise, arising from,
out of or in connection with the software or the use or other dealings in the software. This
restates the warranty and liability terms of the licences ([LICENSE-MIT](LICENSE-MIT),
[LICENSE-APACHE](LICENSE-APACHE)); where they differ, the licence you use Numera under applies.

## Results and generated code

Numera computes numbers, symbolic results, simulations, controller designs and code. All of
these can be wrong: because of a bug in Numera, because of limits of the numerical methods it
uses (round-off, tolerances, step sizes, ill-conditioned problems), or because a model does not
describe the real system well enough.

- Check results that matter by an independent method before you rely on them.
- Code that Numera generates (C code, firmware projects for microcontrollers and single-board
  computers, desktop programs) is yours to review, test and validate before you run it on real
  hardware. Hardware can be damaged, and people can be hurt, by a controller that behaves
  differently from what you expected.
- Numera is not developed, tested or certified for safety-related use, such as medical devices,
  vehicles, aircraft, machinery safety functions or any other application where a failure could
  lead to injury, death, or damage to property or the environment. Do not use it for such
  applications without your own process of verification and certification.

## AI features

The assistant panel sends your prompts, and, if you choose to share them, the open notebook or
diagram, to the AI model you configure: a cloud service under that provider's terms, or a model
that runs on your own computer. Its answers and proposed changes can be wrong; review them before
you apply them. The MCP server lets AI agents that you connect run code on your computer with
your permissions.

## Third-party names

Numera is independent and not affiliated with, sponsored by or endorsed by The MathWorks, Inc.,
GNU Octave, Scilab or any other vendor. See [NOTICE](NOTICE).
