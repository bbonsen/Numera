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
//! tests of their own against the same C). Parameter changes during the run reach the C as live
//! tuning makes them on the board; changes that live tuning cannot make are refused.

use super::{fixed, lower, Io};
use crate::codegen::{c_name, generate_versioned_with};
use crate::model::{flatten, split_port, Block, BlockKind, DataType, Model, Precision, Vals};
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
    /// The parameter changes that reached the C: the step they applied from and how many values
    /// changed.
    pub changes: Vec<(usize, usize)>,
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
        for (k, n) in &self.changes {
            let _ = writeln!(s, "parameter change before step {k} (t = {}): {n} value(s)", *k as f64 * self.dt);
        }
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

/// How a value of the replay reaches a C input.
#[derive(Clone, Copy)]
enum Conv {
    /// A `real_t` (or `double`) field.
    Real,
    /// A `float` field of a bus.
    Single,
    /// A `boolean` field of a bus: 1 for any value other than 0.
    Boolean,
    /// A whole-number field of a bus: NaN 0, held in range, then truncated by C's conversion
    /// (as the board's `port_int` and the bus types do).
    Int(f64, f64),
}

/// One input or output of the C: its place in the C structs, its name, and the simulator's
/// signal.
struct Port {
    place: String,
    name: String,
    signal: String,
    conv: Conv,
}

/// The dashboard's controls and `live_in` as inports, `live_out` as outports: the C of the
/// firmware's model with them as inputs and outputs. `tuning`: with the parameters as variables
/// (live tuning), for parameter changes during the run; `base`, the model before the changes,
/// gives the inports' initial values (the controls' own values travel as events).
fn c_model(flat: &Model, base: &Model, tuning: bool) -> Result<Model, String> {
    let mut cm = flat.clone();
    for b in &mut cm.blocks {
        let kind = base.blocks.iter().find(|x| x.id == b.id).map_or(&b.kind, |x| &x.kind);
        let initial: Option<Vec<f64>> = match kind {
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
    match &mut cm.target {
        Some(t) => t.tuning = tuning,
        None if tuning => {
            cm.target = Some(serde_json::from_value(serde_json::json!({ "board": super::desktop::ID, "tuning": true })).map_err(|e| e.to_string())?)
        }
        None => {}
    }
    Ok(cm)
}

/// The lowered C model of `cm`, the number that identifies its code apart from the values of its
/// parameters (as the board's live tuning checks it), and its parameters.
fn lowered(cm: &Model) -> Result<(Model, Vec<Io>, u32, Vec<crate::codegen::Tunable>), String> {
    let (m, ios, _) = lower(cm, true)?;
    let (_, version) = generate_versioned_with(&m, &fixed::FixedCodegen::shape(cm)?)?;
    let params = crate::codegen::tunables(&crate::Compiled::new(&m)?.model);
    Ok((m, ios, version, params))
}

/// Replay the recording at `recording` (a `.nrec` file) through the C of `model`, in the
/// folder `dir` (made if needed; the C files, the inputs and the C's outputs stay there).
/// `tolerance` replaces the default for the model's precision.
///
/// Parameter changes during the run reach the C as live tuning does on the board: the C is made
/// with its parameters as variables, and before the step after a change the values that
/// changed are written into `<name>_P` (then `<name>_params_changed()`, where the C has it). A
/// change that live tuning cannot make (a block or connection, a parameter that is not tunable,
/// the step) is refused.
pub fn check(model: &Model, recording: &str, dir: &Path, tolerance: Option<f64>) -> Result<ReplayReport, String> {
    let cc = crate::fmu::export::c_compiler().ok_or("replay through the C needs a C compiler (cc, gcc or clang) on this computer")?;
    let text = std::fs::read_to_string(recording).map_err(|e| format!("cannot read the recording {recording}: {e}"))?;
    let flat = flatten(model)?;
    let single = flat.target.as_ref().is_some_and(|t| t.precision == Precision::Single);

    // the parameter changes of the run: (step, the model after it, flattened)
    let mut changes: Vec<(u64, Model)> = Vec::new();
    for (n, line) in text.lines().enumerate().skip(1) {
        if !line.contains("\"update\"") {
            continue;
        }
        let v: serde_json::Value = serde_json::from_str(line).map_err(|e| format!("line {} of the recording: {e}", n + 1))?;
        let (Some(k), Some(m)) = (v.get("k").and_then(|k| k.as_u64()), v.get("update")) else { continue };
        let m: Model = serde_json::from_value(m.clone()).map_err(|e| format!("line {} of the recording: the parameter change does not read: {e}", n + 1))?;
        changes.push((k, flatten(&m)?));
    }
    let tuning = !changes.is_empty();
    let mut notes = Vec::new();
    if tuning && !flat.target.as_ref().is_some_and(|t| t.tuning) {
        notes.push("the run changed parameters: the replay's C has live tuning on to take them (the board's program has it off, so it cannot take them while it runs)".into());
    }

    // the C: the firmware's model, with the dashboard's controls and `live_in` as inputs and
    // `live_out` as outputs
    let cm = c_model(&flat, &flat, tuning)?;
    let (m, ios, version, params) = lowered(&cm)?;
    if m.blocks.is_empty() {
        return Err("the C would do nothing: the model has no outport or hardware output to compare".into());
    }
    let mut fx = fixed::FixedCodegen::new(&cm)?;
    fx.use_bus_ports();
    let (code, _) = generate_versioned_with(&m, &fx)?;
    let compiled = crate::Compiled::new(&m)?;
    let name = c_name(&m);

    // each change as writes into the C's parameters: (the step it applies from, [(element, value)])
    let places: Vec<String> = params
        .iter()
        .filter(|_| tuning)
        .flat_map(|p| {
            let (f, w) = (p.field(), p.values.len());
            let name = name.clone();
            (0..w).map(move |k| if w == 1 { format!("{name}_P.{f}") } else { format!("{name}_P.{f}[{k}]") })
        })
        .collect();
    let mut writes: Vec<(u64, Vec<(usize, f64)>)> = Vec::new();
    let mut now: Vec<f64> = params.iter().flat_map(|p| p.values.iter().copied()).collect();
    for (k, changed) in &changes {
        let (_, _, v, p) = lowered(&c_model(changed, &flat, true)?).map_err(|e| format!("the parameter change after step {k}: {e}"))?;
        let same_list = p.len() == params.len() && p.iter().zip(&params).all(|(a, b)| a.block == b.block && a.key == b.key && a.values.len() == b.values.len());
        if v != version || !same_list {
            return Err(format!(
                "the recording changes the model after step {k} in a way that live tuning cannot (a block, a connection, the step, or a parameter that is not tunable): replay through the C takes changes of tunable parameters only; replay it in the simulator instead"
            ));
        }
        let new: Vec<f64> = p.iter().flat_map(|p| p.values.iter().copied()).collect();
        let w: Vec<(usize, f64)> = new.iter().zip(&now).enumerate().filter(|(_, (a, b))| a.to_bits() != b.to_bits()).map(|(j, (a, _))| (j, *a)).collect();
        now = new;
        if !w.is_empty() {
            writes.push((k + 1, w));
        }
    }

    // the simulator: the model as recorded, with an outport on every signal the C takes or gives
    // (and the same outports in the models of the parameter changes, so the run can take them)
    let mut taps: Vec<(String, String)> = Vec::new();
    let mut tap = |from: String| -> String {
        let mut id = format!("replay_tap{}", taps.len());
        while flat.blocks.iter().any(|b| b.id == id) {
            id.push('_');
        }
        taps.push((id.clone(), from));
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
        // the simulator's signal: a tap's, or the outport's own
        let signal = if is_in {
            // what the block of the recorded model gave
            tap(match io_of(&b.id) {
                Some((io, k)) => format!("{}:{}", io.id, k + 1),
                None => format!("{}:1", b.id),
            })
        } else {
            match io_of(&b.id) {
                // what goes to a hardware output (or a `live_out`)
                Some((io, k)) => tap(source(&io.id, k + 1)?),
                None if flat.blocks.iter().any(|x| x.id == b.id && matches!(x.kind, BlockKind::LiveOut { .. })) => tap(source(&b.id, 1)?),
                None => b.id.clone(),
            }
        };
        let st = if is_in { "U" } else { "Y" };
        let mut add = |place: String, name: String, signal: String, conv: Conv| {
            let port = Port { place, name, signal, conv };
            if is_in { inputs.push(port) } else { outputs.push(port) }
        };
        // a nonvirtual bus: a C struct of its type, one value per leaf (named as the simulator
        // names the bus's signals)
        if let Some(leaves) = crate::codegen::port_struct(&compiled, i)? {
            for (field, label, dt) in leaves {
                let conv = match dt {
                    DataType::Double => Conv::Real,
                    DataType::Single => Conv::Single,
                    DataType::Boolean => Conv::Boolean,
                    _ => dt.int_range().map_or(Conv::Real, |(lo, hi)| Conv::Int(lo, hi)),
                };
                add(format!("{name}_{st}.{}{field}", b.id), format!("{}.{label}", b.id), format!("{signal}.{label}"), conv);
            }
            continue;
        }
        let w = compiled.width(i);
        for k in 0..w {
            let (place, n, s) = if w == 1 {
                (format!("{name}_{st}.{}", b.id), b.id.clone(), signal.clone())
            } else {
                (format!("{name}_{st}.{}[{k}]", b.id), format!("{}[{}]", b.id, k + 1), format!("{signal}[{}]", k + 1))
            };
            add(place, n, s, Conv::Real);
        }
    }
    if outputs.is_empty() {
        return Err("the model has no output to compare: add an outport".into());
    }
    let with_taps = |m: &Model| -> Model {
        let mut m = m.clone();
        for (id, from) in &taps {
            m.blocks.push(Block::new(id, BlockKind::Outport));
            m.connections.push((from.clone(), id.clone()));
        }
        m
    };
    let sim = with_taps(&flat);
    // the recording with the taps in its parameter changes too
    let mut replayed = String::with_capacity(text.len());
    for (n, line) in text.lines().enumerate() {
        if tuning && n > 0 && line.contains("\"update\"") {
            let mut v: serde_json::Value = serde_json::from_str(line).map_err(|e| e.to_string())?;
            let m: Model = serde_json::from_value(v["update"].clone()).map_err(|e| e.to_string())?;
            v["update"] = serde_json::to_value(with_taps(&flatten(&m)?)).map_err(|e| e.to_string())?;
            replayed.push_str(&v.to_string());
        } else {
            replayed.push_str(line);
        }
        replayed.push('\n');
    }

    // replay in the simulator, keeping every step
    let opts = RealTime { speed: f64::INFINITY, duration: None, keep: 1e12 };
    let rec = Recording::from_text(replayed)?;
    // the outports added above make the simulator's model another one: tell only whether the
    // model itself is the one recorded
    let recorded = rec.header.model_hash.clone();
    let (r, _) = record::replay(&sim, rec, &opts, &mut |_, _| Control::Go)?;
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
    let ins: Vec<Vec<f64>> = inputs.iter().map(|p| at_steps(&p.signal)).collect::<Result<_, _>>()?;
    let expected: Vec<Vec<f64>> = outputs.iter().map(|p| at_steps(&p.signal)).collect::<Result<_, _>>()?;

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
    write("replay_main.c", &replay_main(&name, &inputs, &outputs, &places))?;
    let mut text = String::new();
    let mut next = writes.iter().peekable();
    for k in 0..steps {
        while let Some((_, w)) = next.next_if(|(at, _)| *at as usize <= k) {
            for (j, x) in w {
                let _ = writeln!(text, "p {j} {}", number(*x));
            }
        }
        let row: Vec<String> = ins.iter().map(|v| number(v[k])).collect();
        let _ = writeln!(text, "s {}", row.join(" "));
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
        changes: writes.iter().map(|(k, w)| (*k as usize, w.len())).collect(),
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

/// The program that feeds the C a line of inputs per step (after the parameter changes due
/// before it) and prints its outputs.
fn replay_main(name: &str, inputs: &[Port], outputs: &[Port], params: &[String]) -> String {
    let up = name.to_uppercase();
    let mut set = String::new();
    for (j, p) in inputs.iter().enumerate() {
        let v = format!("v[{j}]");
        let value = match p.conv {
            Conv::Real => format!("(real_t){v}"),
            Conv::Single => format!("(float){v}"),
            Conv::Boolean => format!("(unsigned char)({v} != 0.0)"),
            Conv::Int(lo, hi) => format!("whole({v}, {lo:?}, {hi:?})"),
        };
        let _ = writeln!(set, "    {} = {value};", p.place);
    }
    let mut get = String::new();
    for (j, p) in outputs.iter().enumerate() {
        let _ = writeln!(get, "    v[{j}] = (double){};", p.place);
    }
    let mut param = String::new();
    for (j, p) in params.iter().enumerate() {
        let _ = writeln!(param, "    case {j}: {p} = (real_t)x; break;");
    }
    let (ni, no) = (inputs.len(), outputs.len());
    format!(
        r#"/* Generated by Numera: replays a recorded run through the model's C (numera replay). */
#include <stdio.h>
#include <stdlib.h>
#include "{name}.h"

#define N_IN {ni}
#define N_OUT {no}

/* A whole number of a bus field: NaN 0, held in range (C's conversion then truncates). */
static double whole(double v, double lo, double hi)
{{
    return v != v ? 0.0 : (v < lo ? lo : (v > hi ? hi : v));
}}

static void set_inputs(const double *v)
{{
    (void)v;
    (void)whole;
{set}}}

static void get_outputs(double *v)
{{
{get}}}

/* Returns 0 for a parameter the C does not have. */
static int set_param(int j, double x)
{{
    switch (j) {{
{param}    default: (void)x; return 0;
    }}
    return 1;
}}

/* Lines "p J X" (parameter element J takes X before the next step) and "s V..." (a step with
 * these inputs). Prints the outputs of each step. */
int main(int argc, char **argv)
{{
    FILE *in;
    unsigned long k = 0;
    int j, changed = 0;
    double v[N_IN + N_OUT + 1];
    char tag[2];
    if (argc < 2 || (in = fopen(argv[1], "r")) == NULL) {{
        fprintf(stderr, "usage: replay INPUTS\n");
        return 1;
    }}
    {name}_init();
    while (fscanf(in, "%1s", tag) == 1) {{
        if (tag[0] == 'p') {{
            double x;
            if (fscanf(in, "%d %lf", &j, &x) != 2 || !set_param(j, x)) {{
                fprintf(stderr, "bad parameter change before step %lu\n", k);
                return 1;
            }}
            changed = 1;
            continue;
        }}
        for (j = 0; j < N_IN; ++j) {{
            if (fscanf(in, "%lf", &v[j]) != 1) {{
                fprintf(stderr, "bad input at step %lu\n", k);
                return 1;
            }}
        }}
#ifdef {up}_PARAMS_CHANGED
        if (changed) {up}_PARAMS_CHANGED();
#endif
        changed = 0;
        set_inputs(v);
        {name}_step();
        if ({name}_fault) {{
            printf("fault %lu %d\n", k, {name}_fault);
            return 0;
        }}
        get_outputs(v);
        printf("%lu", k);
        for (j = 0; j < N_OUT; ++j) printf(" %.17g", v[j]);
        printf("\n");
        ++k;
    }}
    fclose(in);
    return 0;
}}
"#
    )
}
