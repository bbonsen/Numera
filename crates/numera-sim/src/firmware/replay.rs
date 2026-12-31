//! A recorded run replayed through the generated C.
//!
//! A real-time run recorded to a `.nrec` file ([`crate::record`]) is replayed in the simulator
//! and, step by step, through the model's own C: the C that the board's firmware runs, made the
//! same way as [`super::generate_project`] makes it (hardware blocks as inports and outports,
//! fixed-point subsystems in integers, single precision where the board has it), compiled for
//! this computer. Every step, each input of the C gets the value that the simulator's block gave
//! at that step: a control or `live_in` the recorded value, a CAN or serial receive block its
//! decoded signals and its `new` and `timed_out`, a pin its simulated value. Then every output of
//! the C (outports and the values for the hardware outputs) is compared with the simulator's.
//!
//! So a run measured on a bench can be repeated against the firmware's arithmetic. What this
//! does not cover: the board's drivers (pins, timers, the CAN and serial decoding, which have
//! tests of their own against the same C), and parameter changes during the run (refused).

use super::{fixed, lower, Io};
use crate::codegen::{c_name, generate_versioned_with};
use crate::model::{flatten, split_port, Block, BlockKind, Model, Precision, Vals};
use crate::realtime::{Control, RealTime};
use crate::record::{self, Recording};
use std::fmt::Write as _;
use std::path::Path;
use std::process::Command;

/// The largest difference allowed, relative to the larger of 1 and the simulator's value:
/// double precision.
pub const TOLERANCE_DOUBLE: f64 = 1e-9;
/// … and single precision (the board computes in `float`, the simulator in `double`).
pub const TOLERANCE_SINGLE: f64 = 1e-3;

/// How one output of the C compares with the simulator over the whole run.
#[derive(Clone, Debug, PartialEq)]
pub struct Compared {
    /// The output's name (`speed`, `pwm__duty`, `out[2]`).
    pub name: String,
    /// The largest difference relative to `max(1, |simulator|)`, the step where it is, and the
    /// two values there.
    pub worst: f64,
    pub step: usize,
    pub simulator: f64,
    pub c: f64,
}

/// What a replay through the C found.
#[derive(Clone, Debug, PartialEq)]
pub struct ReplayReport {
    pub model: String,
    pub steps: usize,
    pub dt: f64,
    pub single: bool,
    pub tolerance: f64,
    /// The inputs of the C that the recording fed (by name).
    pub inputs: Vec<String>,
    pub outputs: Vec<Compared>,
    /// The C stopped with a fault (NaN, singular matrix) at this step.
    pub fault: Option<(usize, i32)>,
    pub notes: Vec<String>,
}

impl ReplayReport {
    /// Did every output stay within the tolerance, without a fault?
    pub fn passed(&self) -> bool {
        self.fault.is_none() && self.outputs.iter().all(|o| o.worst <= self.tolerance)
    }

    /// The report as text for the user.
    pub fn text(&self) -> String {
        let mut s = format!(
            "{}: {} steps of {} s replayed through the C ({}), compared with the simulator\n",
            self.model,
            self.steps,
            self.dt,
            if self.single { "single precision, as on the board" } else { "double precision" }
        );
        let _ = writeln!(s, "inputs from the recording: {}", if self.inputs.is_empty() { "none".into() } else { self.inputs.join(", ") });
        for o in &self.outputs {
            let mark = if o.worst <= self.tolerance { "ok  " } else { "DIFF" };
            let _ = writeln!(s, "  {mark} {:<24} largest difference {:.3e} at step {} (t = {}): simulator {}, C {}", o.name, o.worst, o.step, o.step as f64 * self.dt, o.simulator, o.c);
        }
        if let Some((k, f)) = self.fault {
            let _ = writeln!(s, "the C stopped with fault {f} at step {k} (t = {})", k as f64 * self.dt);
        }
        for n in &self.notes {
            let _ = writeln!(s, "note: {n}");
        }
        let _ = writeln!(s, "{} (tolerance {:.0e} of max(1, |value|))", if self.passed() { "the C agrees with the simulator" } else { "the C differs from the simulator" }, self.tolerance);
        s
    }
}

/// One input or output of the C: its place in the C struct and the simulator's signal names
/// (one per element).
struct Port {
    place: String,
    name: String,
    signals: Vec<String>,
}

/// Replay the recording at `recording` (a `.nrec` file) through the C of `model`, in the
/// folder `dir` (made if needed; the C files, the inputs and the C's outputs stay there).
/// `tolerance` replaces the default for the model's precision.
pub fn check(model: &Model, recording: &str, dir: &Path, tolerance: Option<f64>) -> Result<ReplayReport, String> {
    let info = record::info(recording)?;
    if let Some(n) = info.get("updates").and_then(|u| u.as_u64()).filter(|n| *n > 0) {
        return Err(format!("the recording changes parameters during the run ({n} time(s)): replay through the C takes runs without changes; replay it in the simulator instead"));
    }
    let cc = crate::fmu::export::c_compiler().ok_or("replay through the C needs a C compiler (cc, gcc or clang) on this computer")?;
    let flat = flatten(model)?;
    let single = flat.target.as_ref().is_some_and(|t| t.precision == Precision::Single);

    // the C: the firmware's model, with the dashboard's controls and `live_in` as inputs and
    // `live_out` as outputs
    let mut cm = flat.clone();
    for b in &mut cm.blocks {
        let initial: Option<Vec<f64>> = match &b.kind {
            BlockKind::Knob { value, .. } | BlockKind::Slider { value, .. } => Some(vec![*value]),
            BlockKind::Toggle { value, on, off } => Some(vec![if *value { *on } else { *off }]),
            BlockKind::PushButton { off, .. } => Some(vec![*off]),
            BlockKind::LiveIn { value, .. } => Some(value.as_slice().to_vec()),
            _ => None,
        };
        if let Some(v) = initial {
            b.kind = BlockKind::Inport { value: if v.len() == 1 { Vals::One(v[0]) } else { Vals::Many(v) } };
        } else if matches!(b.kind, BlockKind::LiveOut { .. }) {
            b.kind = BlockKind::Outport;
        }
    }
    if let Some(t) = &mut cm.target {
        t.tuning = false;
    }
    let (m, ios, _) = lower(&cm, true)?;
    if m.blocks.is_empty() {
        return Err("the C would do nothing: the model has no outport or hardware output to compare".into());
    }
    let mut fx = fixed::FixedCodegen::new(&cm)?;
    fx.use_bus_ports();
    let (code, _) = generate_versioned_with(&m, &fx)?;
    let compiled = crate::Compiled::new(&m)?;
    let name = c_name(&m);

    // the simulator: the model as recorded, with an outport on every signal the C takes or gives
    let mut sim = flat.clone();
    let mut taps = 0usize;
    let mut tap = |sim: &mut Model, from: String| -> String {
        let mut id = format!("replay_tap{taps}");
        while flat.blocks.iter().any(|b| b.id == id) {
            id.push('_');
        }
        taps += 1;
        sim.blocks.push(Block::new(&id, BlockKind::Outport));
        sim.connections.push((from, id.clone()));
        id
    };
    let source = |block: &str, port: usize| -> Result<String, String> {
        flat.connections
            .iter()
            .find(|(_, to)| split_port(to).is_ok_and(|(b, p)| b == block && p == port))
            .map(|(from, _)| from.clone())
            .ok_or_else(|| format!("{block}: input {port} is not connected"))
    };
    let io_of = |id: &str| -> Option<(&Io, usize)> { ios.iter().find_map(|io| io.ports.iter().position(|p| p.as_deref() == Some(id)).map(|k| (io, k))) };
    let (mut inputs, mut outputs) = (Vec::new(), Vec::new());
    for (i, b) in compiled.model.blocks.iter().enumerate() {
        let is_in = matches!(b.kind, BlockKind::Inport { .. });
        if !is_in && !matches!(b.kind, BlockKind::Outport) {
            continue;
        }
        if crate::codegen::port_struct(&compiled, i).ok().flatten().is_some() {
            return Err(format!("{}: replay through the C does not take bus ports yet", b.id));
        }
        let w = compiled.width(i);
        let elements = |id: &str| -> Vec<String> { if w == 1 { vec![id.to_string()] } else { (1..=w).map(|k| format!("{id}[{k}]")).collect() } };
        let signals = if is_in {
            // what the block of the recorded model gave
            let from = match io_of(&b.id) {
                Some((io, k)) => format!("{}:{}", io.id, k + 1),
                None => format!("{}:1", b.id),
            };
            elements(&tap(&mut sim, from))
        } else {
            match io_of(&b.id) {
                // what goes to a hardware output (or a `live_out`)
                Some((io, k)) => elements(&tap(&mut sim, source(&io.id, k + 1)?)),
                None if flat.blocks.iter().any(|x| x.id == b.id && matches!(x.kind, BlockKind::LiveOut { .. })) => elements(&tap(&mut sim, source(&b.id, 1)?)),
                None => elements(&b.id),
            }
        };
        let st = if is_in { "U" } else { "Y" };
        for (k, s) in signals.into_iter().enumerate() {
            let place = if w == 1 { format!("{name}_{st}.{}", b.id) } else { format!("{name}_{st}.{}[{k}]", b.id) };
            let port = Port { place, name: if w == 1 { b.id.clone() } else { format!("{}[{}]", b.id, k + 1) }, signals: vec![s] };
            if is_in { inputs.push(port) } else { outputs.push(port) }
        }
    }
    if outputs.is_empty() {
        return Err("the model has no output to compare: add an outport".into());
    }

    // replay in the simulator, keeping every step
    let opts = RealTime { speed: f64::INFINITY, duration: None, keep: 1e12 };
    let (r, _) = record::replay(&sim, Recording::open(recording)?, &opts, &mut |_, _| Control::Go)?;
    // the outports added above make the simulator's model another one: tell only whether the
    // model itself is the one recorded
    let mut notes = Vec::new();
    let recorded = Recording::open(recording)?.header.model_hash;
    if !recorded.is_empty() && recorded != record::model_hash(model) {
        notes.push("the model is not the one recorded (its parameters or blocks changed), so the signals may differ from the recorded run".into());
    }
    let dt = flat.dt;
    // the value of a signal at each step (the last point of a step, if there are several)
    let steps = r.t.last().map_or(0, |t| (t / dt).round() as usize + 1);
    let at_steps = |name: &str| -> Result<Vec<f64>, String> {
        let v = r.signals.get(name).ok_or_else(|| format!("the simulator has no signal `{name}`"))?;
        let mut out = vec![f64::NAN; steps];
        for (t, x) in r.t.iter().zip(v) {
            out[(t / dt).round() as usize] = *x;
        }
        Ok(out)
    };
    let ins: Vec<Vec<f64>> = inputs.iter().map(|p| at_steps(&p.signals[0])).collect::<Result<_, _>>()?;
    let expected: Vec<Vec<f64>> = outputs.iter().map(|p| at_steps(&p.signals[0])).collect::<Result<_, _>>()?;

    // the C, fed the same inputs step by step
    std::fs::create_dir_all(dir).map_err(|e| format!("cannot make {}: {e}", dir.display()))?;
    let write = |f: &str, body: &str| std::fs::write(dir.join(f), body).map_err(|e| format!("cannot write {f}: {e}"));
    let mut sources = Vec::new();
    for (f, body) in &code.files {
        if f.ends_with(".c") && f != "main.c" {
            sources.push(f.clone());
        }
        if f != "main.c" {
            write(f, body)?;
        }
    }
    write("replay_main.c", &replay_main(&name, &inputs, &outputs))?;
    let mut text = String::new();
    for k in 0..steps {
        let row: Vec<String> = ins.iter().map(|v| number(v[k])).collect();
        let _ = writeln!(text, "{}", if row.is_empty() { "-".to_string() } else { row.join(" ") });
    }
    write("inputs.txt", &text)?;
    let exe = dir.join(if cfg!(windows) { "replay.exe" } else { "replay" });
    let mut cmd = Command::new(cc);
    cmd.args(["-std=c99", "-O2", "-ffp-contract=off"]);
    if single {
        cmd.arg("-DREAL_T=float");
    }
    cmd.arg("-I").arg(dir).arg("-o").arg(&exe).arg(dir.join("replay_main.c"));
    for s in &sources {
        cmd.arg(dir.join(s));
    }
    cmd.arg("-lm");
    let built = cmd.output().map_err(|e| format!("cannot run {cc}: {e}"))?;
    if !built.status.success() {
        return Err(format!("the C compiler failed:\n{}", String::from_utf8_lossy(&built.stderr)));
    }
    let ran = Command::new(&exe).arg(dir.join("inputs.txt")).output().map_err(|e| format!("cannot run the replay program: {e}"))?;
    let out = String::from_utf8_lossy(&ran.stdout).to_string();
    write("outputs.txt", &out)?;
    let mut fault = None;
    let mut got: Vec<Vec<f64>> = vec![Vec::new(); outputs.len()];
    for line in out.lines() {
        let mut words = line.split_whitespace();
        match words.next() {
            Some("fault") => {
                let k = words.next().and_then(|w| w.parse().ok()).unwrap_or(0);
                let f = words.next().and_then(|w| w.parse().ok()).unwrap_or(0);
                fault = Some((k, f));
                break;
            }
            Some(_) => {
                for (g, w) in got.iter_mut().zip(words) {
                    g.push(w.parse::<f64>().unwrap_or(f64::NAN));
                }
            }
            None => {}
        }
    }
    if !ran.status.success() && fault.is_none() {
        return Err(format!("the replay program failed: {}", String::from_utf8_lossy(&ran.stderr)));
    }

    // compare, step by step
    let mut compared = Vec::new();
    for ((p, want), have) in outputs.iter().zip(&expected).zip(&got) {
        let mut c = Compared { name: p.name.clone(), worst: 0.0, step: 0, simulator: want.first().copied().unwrap_or(0.0), c: have.first().copied().unwrap_or(0.0) };
        for (k, (s, x)) in want.iter().zip(have).enumerate() {
            let d = if s.is_nan() && x.is_nan() || s == x { 0.0 } else { (x - s).abs() / s.abs().max(1.0) };
            let d = if d.is_nan() { f64::INFINITY } else { d };
            if d > c.worst {
                c = Compared { name: p.name.clone(), worst: d, step: k, simulator: *s, c: *x };
            }
        }
        compared.push(c);
    }
    if fault.is_none() && got.first().is_some_and(|g| g.len() < steps) {
        notes.push(format!("the C gave {} of {steps} steps", got[0].len()));
    }
    Ok(ReplayReport {
        model: flat.name.clone(),
        steps,
        dt,
        single,
        tolerance: tolerance.unwrap_or(if single { TOLERANCE_SINGLE } else { TOLERANCE_DOUBLE }),
        inputs: inputs.iter().map(|p| p.name.clone()).collect(),
        outputs: compared,
        fault,
        notes,
    })
}

/// A number as C's `strtod` reads it back exactly.
fn number(x: f64) -> String {
    if x.is_nan() {
        "nan".into()
    } else if x.is_infinite() {
        (if x > 0.0 { "inf" } else { "-inf" }).into()
    } else {
        format!("{x:?}")
    }
}

/// The program that feeds the C a line of inputs per step and prints its outputs.
fn replay_main(name: &str, inputs: &[Port], outputs: &[Port]) -> String {
    let table = |list: &[Port]| -> String {
        let mut s = String::new();
        for p in list {
            let _ = write!(s, "&{}, ", p.place);
        }
        s + "0"
    };
    format!(
        r#"/* Generated by Numera: replays a recorded run through the model's C (see the README of `numera replay`). */
#include <stdio.h>
#include <stdlib.h>
#include "{name}.h"

static real_t *const INPUTS[] = {{ {inputs} }};
static real_t *const OUTPUTS[] = {{ {outputs} }};

/* One line of numbers (or "-") per step: the inputs. Prints the outputs of each step. */
int main(int argc, char **argv)
{{
    FILE *in;
    unsigned long k;
    unsigned j;
    if (argc < 2 || (in = fopen(argv[1], "r")) == NULL) {{
        fprintf(stderr, "usage: replay INPUTS\n");
        return 1;
    }}
    {name}_init();
    for (k = 0; ; ++k) {{
        int c = fgetc(in);
        if (c == EOF) break;
        ungetc(c, in);
        for (j = 0; INPUTS[j] != 0; ++j) {{
            double x;
            if (fscanf(in, "%lf", &x) != 1) {{
                fprintf(stderr, "bad input at step %lu\n", k);
                return 1;
            }}
            *INPUTS[j] = (real_t)x;
        }}
        while ((c = fgetc(in)) != EOF && c != '\n') {{ }}
        {name}_step();
        if ({name}_fault) {{
            printf("fault %lu %d\n", k, {name}_fault);
            return 0;
        }}
        printf("%lu", k);
        for (j = 0; OUTPUTS[j] != 0; ++j) printf(" %.17g", (double)*OUTPUTS[j]);
        printf("\n");
    }}
    fclose(in);
    return 0;
}}
"#,
        inputs = table(inputs),
        outputs = table(outputs),
    )
}
