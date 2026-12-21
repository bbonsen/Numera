# Samples

Three small examples, one of each kind of file Numera opens. Open them from the app's file browser,
or run them from a terminal in this folder.

| File | Kind | What it shows |
|---|---|---|
| `regression.nmd` | Notebook | Read `data/spring_test.csv`, fit a regression line by least squares (`X \ e`), judge the fit with R² and the residuals, plot data and line, and export the plot with `saveas`. |
| `pid_lqr.nm` | Script | Tune a PID controller for a mass on a spring with LQR: add the integral of the error as a state, solve `lqr`, read the I, P and D gains from the feedback, and compare the step response with `pidtune`. |
| `sprung_mass.nmodel.json` | Block diagram | A damped mass on a spring, m x'' + c x' + k x = F, pushed by a step in force at t = 0.5 s; the scope shows the position. Change `m`, `c`, `k` and `F0` in the model's start-up code. |

```bash
numera notebook run regression.nmd
numera run pid_lqr.nm
numera sim sprung_mass.nmodel.json --plot position.svg
```
