//! Fixed-point (Q-format) C for a subsystem, for chips without a floating-point unit (the
//! Cortex-M0+ of the Raspberry Pi Pico, many small controllers).
//!
//! The rest of the model is the subsystem's test bench: [`generate_fixed`] simulates the whole
//! model, logs the smallest and largest value of every signal in the subsystem, and gives each
//! signal a signed format of `word` bits with as many fraction bits as its range (times a
//! margin) leaves. The C then computes in integers only: products in 64 bits, results rounded to
//! the nearest step of their format and saturated to its range, never wrapped around.
//!
//! * A value is `raw / 2^frac`; `frac` may be negative (large values) or above `word` (small ones).
//! * Blocks: inports and outports, `constant`, `gain`, `sum`, `product` (two inputs), `abs`,
//!   `sign`, `saturation`, `switch`, `relational`, `min_max`, `unit_delay` and
//!   `discrete_integrator` (its state keeps 16 more fraction bits, so that small increments
//!   add up), with nested (unconditional) subsystems. Scalar signals; every discrete block at
//!   the model's step `dt`. Anything else is refused with its name.
//! * Arithmetic right shifts of negative numbers are assumed (as every C compiler for these
//!   chips does them).
//!
//! The files: `<prefix>.h` and `<prefix>.c` with `<prefix>_init()`, `<prefix>_step()` and the
//! structs `<prefix>_U` (inputs) and `<prefix>_Y` (outputs) of raw values, and
//! `<prefix>_test.c`, a program that replays the simulated inputs and checks every output
//! against the simulation within the stated tolerance.

use super::super::engine::Compiled;
use crate::model::{flatten, Block, BlockKind, MinMaxFn, Model, PATH_SEP};
use std::collections::HashMap;
use std::fmt::Write;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FixedOptions {
    /// Bits of every signal, sign included: 8 to 32.
    pub word: u32,
    /// The logged ranges are widened by this factor before the formats are chosen.
    pub margin: f64,
}

impl Default for FixedOptions {
    fn default() -> Self {
        FixedOptions { word: 16, margin: 1.25 }
    }
}

/// A signed fixed-point format: value = raw / 2^frac, raw in `word` bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Format {
    pub word: u32,
    pub frac: i32,
}

impl Format {
    pub fn lsb(&self) -> f64 {
        (-self.frac as f64).exp2()
    }
    fn raw_max(&self) -> i64 {
        (1i64 << (self.word - 1)) - 1
    }
    fn raw_min(&self) -> i64 {
        -(1i64 << (self.word - 1))
    }
    /// The nearest raw value of `x`, saturated.
    pub fn raw(&self, x: f64) -> i64 {
        ((x * (self.frac as f64).exp2()).round() as i64).clamp(self.raw_min(), self.raw_max())
    }
    pub fn value(&self, raw: i64) -> f64 {
        raw as f64 * self.lsb()
    }
    /// `Q<integer bits>.<fraction bits>`, as is usual.
    pub fn q(&self) -> String {
        format!("Q{}.{}", self.word as i32 - 1 - self.frac, self.frac)
    }
}

/// A signal of the subsystem with its logged range and its format.
#[derive(Clone, Debug, PartialEq)]
pub struct FixedSignal {
    pub name: String,
    pub range: (f64, f64),
    pub format: Format,
}

/// An input or output of the fixed-point code with its simulated values (one per step).
#[derive(Clone, Debug, PartialEq)]
pub struct FixedPort {
    pub name: String,
    pub format: Format,
    pub values: Vec<f64>,
    /// For an output: the largest difference from the simulation that the test accepts.
    pub tolerance: f64,
    /// For an output that is 0 or 1 (a comparison) or −1, 0, 1 (a sign): the steps at which
    /// it may differ from the simulation, as an input near the threshold can round to its other
    /// side. `None` for other outputs.
    pub flips: Option<usize>,
}

pub struct FixedCode {
    /// Prefix of the files and the C names.
    pub prefix: String,
    pub files: Vec<(String, String)>,
    pub signals: Vec<FixedSignal>,
    pub inputs: Vec<FixedPort>,
    pub outputs: Vec<FixedPort>,
}

/// Fraction bits of a format of `word` bits that holds `range` widened by `margin`.
fn format_for(range: (f64, f64), word: u32, margin: f64) -> Format {
    let m = range.0.abs().max(range.1.abs()) * margin;
    if m == 0.0 || !m.is_finite() {
        return Format { word, frac: word as i32 - 2 };
    }
    // values below 2^bits
    let bits = m.log2().floor() as i32 + 1;
    Format { word, frac: word as i32 - 1 - bits }
}

/// A coefficient as a 32-bit raw number with as many fraction bits as it allows.
fn coefficient(x: f64) -> (i64, i32) {
    if x == 0.0 {
        return (0, 0);
    }
    let f = Format { word: 32, frac: 31 - (x.abs().log2().floor() as i32 + 1) };
    (f.raw(x), f.frac)
}

fn c_ident(s: &str) -> String {
    let mut out: String = s.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    if out.starts_with(|c: char| c.is_ascii_digit()) || out.is_empty() {
        out.insert(0, 'x');
    }
    out
}

/// Fixed-point C for the subsystem `subsystem` (a block at the top of the model), with ranges
/// from a simulation of the whole model.
pub fn generate_fixed(model: &Model, subsystem: &str, options: &FixedOptions) -> Result<FixedCode, String> {
    let word = options.word;
    if !(8..=32).contains(&word) {
        return Err("a fixed-point word has 8 to 32 bits".into());
    }
    if !(options.margin >= 1.0 && options.margin.is_finite()) {
        return Err("the margin of the ranges is 1 or more".into());
    }
    let sub = model.blocks.iter().find(|b| b.id == subsystem).ok_or_else(|| format!("no block `{subsystem}` at the top of the model"))?;
    let BlockKind::Subsystem { blocks: inner, control, trigger, .. } = &sub.kind else {
        return Err(format!("`{subsystem}` is not a subsystem"));
    };
    if control.is_some() || trigger.is_some() {
        return Err(format!("`{subsystem}` is a conditional subsystem; fixed-point code is made for one that runs at every step"));
    }
    let prefix = format!("{}_fx", c_ident(subsystem));
    let pre = format!("{subsystem}{PATH_SEP}");
    let port_ids = |kind: fn(&BlockKind) -> bool| -> Vec<String> { inner.iter().filter(|b| kind(&b.kind)).map(|b| b.id.clone()).collect() };
    let in_ids = port_ids(|k| matches!(k, BlockKind::Inport { .. }));
    let out_ids = port_ids(|k| matches!(k, BlockKind::Outport));
    if out_ids.is_empty() {
        return Err(format!("`{subsystem}` has no outport"));
    }

    // the whole model, with a scope on every signal of the subsystem
    let mut flat = flatten(model)?;
    let members: Vec<String> = flat.blocks.iter().filter(|b| b.id.starts_with(&pre)).map(|b| b.id.clone()).collect();
    for (k, id) in members.iter().enumerate() {
        let scope = format!("nm_range{k}");
        flat.blocks.push(Block::new(&scope, BlockKind::Scope));
        flat.connections.push((id.clone(), scope));
    }
    let c = Compiled::new(&flat)?;
    let index: HashMap<&str, usize> = c.model.blocks.iter().enumerate().map(|(i, b)| (b.id.as_str(), i)).collect();
    // check the blocks before simulating
    for id in &members {
        let i = index[id.as_str()];
        let b = &c.model.blocks[i];
        let what = b.kind.type_name();
        let fine = match &b.kind {
            BlockKind::Mux { inputs: 1 }
            | BlockKind::Constant { .. }
            | BlockKind::Gain { .. }
            | BlockKind::Sum { .. }
            | BlockKind::Abs
            | BlockKind::Sign
            | BlockKind::Saturation { .. }
            | BlockKind::Switch { .. }
            | BlockKind::Relational { .. }
            | BlockKind::MinMax { .. }
            | BlockKind::UnitDelay { .. }
            | BlockKind::DiscreteIntegrator { .. } => true,
            BlockKind::Product => c.inputs[i].len() == 2,
            _ => false,
        };
        if !fine {
            return Err(format!(
                "{}: a `{what}` block has no fixed-point code yet; there are inports, outports, constant, gain, sum, product (two inputs), abs, sign, saturation, switch, relational, min_max, unit_delay and discrete_integrator",
                id.replace(PATH_SEP, "/")
            ));
        }
        if c.width(i) != 1 {
            return Err(format!("{}: fixed-point code takes scalar signals only", id.replace(PATH_SEP, "/")));
        }
        if c.cond[i].is_some() {
            return Err(format!("{}: conditional subsystems have no fixed-point code yet", id.replace(PATH_SEP, "/")));
        }
        if let Some(ts) = c.sample_time[i] {
            if (ts - model.dt).abs() > 1e-12 * model.dt {
                return Err(format!("{}: every discrete block runs at the model's step dt = {} s in fixed-point code", id.replace(PATH_SEP, "/"), model.dt));
            }
        }
    }
    let r = super::super::engine::simulate(&flat)?;
    let n_steps = r.t.len();
    let mut signals = Vec::new();
    let mut format_of: HashMap<usize, Format> = HashMap::new(); // by block
    let mut series: HashMap<usize, &Vec<f64>> = HashMap::new();
    for (k, id) in members.iter().enumerate() {
        let i = index[id.as_str()];
        let v = r.signals.get(&format!("nm_range{k}")).ok_or("the simulation did not log a signal")?;
        if v.iter().any(|x| !x.is_finite()) {
            return Err(format!("{}: the simulation gives a value that is not a finite number", id.replace(PATH_SEP, "/")));
        }
        let range = v.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), x| (lo.min(*x), hi.max(*x)));
        let b = &c.model.blocks[i];
        let format = match &b.kind {
            // 0 or 1, -1 or 1: whole numbers
            BlockKind::Relational { .. } | BlockKind::Sign => Format { word, frac: 0 },
            BlockKind::Constant { value } => format_for((value.as_slice()[0], value.as_slice()[0]), word, 1.0),
            _ => format_for(range, word, options.margin),
        };
        signals.push(FixedSignal { name: id[pre.len()..].replace(PATH_SEP, "/"), range, format });
        format_of.insert(i, format);
        series.insert(i, v);
    }
    // the block that makes each signal
    let mut maker: HashMap<usize, usize> = HashMap::new();
    for (i, outs) in c.outs.iter().enumerate() {
        for s in outs {
            maker.insert(*s, i);
        }
    }
    let input_of = |i: usize, p: usize| -> Result<(usize, Format), String> {
        let m = maker[&c.inputs[i][p]];
        format_of.get(&m).map(|f| (m, *f)).ok_or_else(|| format!("{}: its input comes from outside the subsystem", c.model.blocks[i].id.replace(PATH_SEP, "/")))
    };
    let inport_blocks: Vec<usize> = in_ids.iter().map(|id| index[format!("{pre}{id}").as_str()]).collect();
    let outport_blocks: Vec<usize> = out_ids.iter().map(|id| index[format!("{pre}{id}").as_str()]).collect();

    // the code: S[k] is the raw value of signal k, X the states
    let slot: HashMap<usize, usize> = members.iter().enumerate().map(|(k, id)| (index[id.as_str()], k)).collect();
    let mut step = String::new();
    let mut update = String::new();
    let mut init = String::new();
    let mut states = 0;
    let sat = |e: &str, f: Format| format!("nm_sat({e}, {}, {})", f.raw_min(), f.raw_max());
    let conv = |s: usize, from: Format, to: Format| -> String { format!("nm_shift((int64_t)S[{s}], {})", to.frac - from.frac) };
    for &i in c.order.iter().filter(|i| slot.contains_key(i)) {
        let b = &c.model.blocks[i];
        let o = slot[&i];
        let fo = format_of[&i];
        let name = b.id[pre.len()..].replace(PATH_SEP, "/");
        let _ = write!(step, "    /* {name}: {} */\n    ", fo.q());
        match &b.kind {
            BlockKind::Mux { .. } if inport_blocks.contains(&i) => {
                let _ = writeln!(step, "S[{o}] = {prefix}_U.{};", c_ident(&b.id[pre.len()..]));
            }
            BlockKind::Mux { .. } => {
                let (m, f) = input_of(i, 0)?;
                let _ = writeln!(step, "S[{o}] = {};", sat(&conv(slot[&m], f, fo), fo));
            }
            BlockKind::Constant { value } => {
                let _ = writeln!(step, "S[{o}] = {};", fo.raw(value.as_slice()[0]));
            }
            BlockKind::Gain { k } => {
                let (m, f) = input_of(i, 0)?;
                let (kq, fk) = coefficient(k.as_slice()[0]);
                let _ = writeln!(step, "S[{o}] = {};  /* k = {kq} / 2^{fk} */", sat(&format!("nm_shift((int64_t)S[{}] * {kq}, {})", slot[&m], fo.frac - f.frac - fk), fo));
            }
            BlockKind::Sum { signs } => {
                let signs: Vec<char> = signs.chars().filter(|ch| matches!(ch, '+' | '-')).collect();
                let ins: Vec<(usize, Format)> = (0..c.inputs[i].len()).map(|p| input_of(i, p)).collect::<Result<_, _>>()?;
                // 8 guard bits, as long as no input can overflow 64 bits
                let fa = (fo.frac + 8).min(ins.iter().map(|(_, f)| f.frac).min().unwrap_or(fo.frac) + 30);
                let fa_format = Format { word: 64, frac: fa };
                let terms: Vec<String> = ins
                    .iter()
                    .enumerate()
                    .map(|(p, (m, f))| format!("{} {}", if signs.get(p) == Some(&'-') { "-" } else { "+" }, conv(slot[m], *f, fa_format)))
                    .collect();
                let _ = writeln!(step, "S[{o}] = {};", sat(&format!("nm_shift({}, {})", terms.join(" "), fo.frac - fa), fo));
            }
            BlockKind::Product => {
                let (a, fa) = input_of(i, 0)?;
                let (bb, fb) = input_of(i, 1)?;
                let _ = writeln!(step, "S[{o}] = {};", sat(&format!("nm_shift((int64_t)S[{}] * S[{}], {})", slot[&a], slot[&bb], fo.frac - fa.frac - fb.frac), fo));
            }
            BlockKind::Abs => {
                let (m, f) = input_of(i, 0)?;
                let _ = writeln!(step, "{{ const int64_t x = {}; S[{o}] = {}; }}", conv(slot[&m], f, fo), sat("x < 0 ? -x : x", fo));
            }
            BlockKind::Sign => {
                let (m, _) = input_of(i, 0)?;
                let _ = writeln!(step, "S[{o}] = S[{m}] > 0 ? 1 : (S[{m}] < 0 ? -1 : 0);", m = slot[&m]);
            }
            BlockKind::Saturation { lower, upper } => {
                let (m, f) = input_of(i, 0)?;
                let (lo, hi) = (fo.raw(*lower), fo.raw(*upper));
                let _ = writeln!(step, "{{ const int64_t x = {}; S[{o}] = {}; }}", conv(slot[&m], f, fo), sat(&format!("x < {lo} ? {lo} : (x > {hi} ? {hi} : x)"), fo));
            }
            BlockKind::Switch { threshold } => {
                let (a, fa) = input_of(i, 0)?;
                let (ctl, fc) = input_of(i, 1)?;
                let (bb, fb) = input_of(i, 2)?;
                // the threshold in the control's format, rounded up: x >= threshold exactly as far as raw values go
                let th = (threshold * (fc.frac as f64).exp2()).ceil() as i64;
                let _ = writeln!(step, "S[{o}] = S[{}] >= {th} ? {} : {};", slot[&ctl], sat(&conv(slot[&a], fa, fo), fo), sat(&conv(slot[&bb], fb, fo), fo));
            }
            BlockKind::Relational { op } => {
                let (a, fa) = input_of(i, 0)?;
                let (bb, fb) = input_of(i, 1)?;
                let common = Format { word: 64, frac: fa.frac.max(fb.frac).min(fa.frac.min(fb.frac) + 31) };
                let _ = writeln!(step, "S[{o}] = {} {} {} ? 1 : 0;", conv(slot[&a], fa, common), op.c_op(), conv(slot[&bb], fb, common));
            }
            BlockKind::MinMax { function, .. } => {
                let ins: Vec<(usize, Format)> = (0..c.inputs[i].len()).map(|p| input_of(i, p)).collect::<Result<_, _>>()?;
                let pick = if *function == MinMaxFn::Min { "<" } else { ">" };
                let mut e = conv(slot[&ins[0].0], ins[0].1, fo);
                for (m, f) in &ins[1..] {
                    let x = conv(slot[m], *f, fo);
                    e = format!("nm_pick{}({e}, {x})", if pick == "<" { "min" } else { "max" });
                }
                let _ = writeln!(step, "S[{o}] = {};", sat(&e, fo));
            }
            BlockKind::UnitDelay { x0, .. } => {
                let (m, f) = input_of(i, 0)?;
                let _ = writeln!(step, "S[{o}] = (int32_t)X[{states}];");
                let _ = writeln!(update, "    X[{states}] = {};  /* {name} */", sat(&conv(slot[&m], f, fo), fo));
                let _ = writeln!(init, "    X[{states}] = {};", fo.raw(x0.as_slice().first().copied().unwrap_or(0.0)));
                states += 1;
            }
            BlockKind::DiscreteIntegrator { k, x0, .. } => {
                // the state keeps 16 more fraction bits than the output
                let (m, f) = input_of(i, 0)?;
                let fs = Format { word: (word + 16).min(62), frac: fo.frac + 16 };
                let (kq, fk) = coefficient(k * model.dt);
                let _ = writeln!(step, "S[{o}] = {};", sat(&format!("nm_shift(X[{states}], -16)"), fo));
                let _ = writeln!(
                    update,
                    "    X[{states}] = nm_clamp(X[{states}] + nm_shift((int64_t)S[{}] * {kq}, {}), {}, {});  /* {name}: k dt = {kq} / 2^{fk} */",
                    slot[&m],
                    fs.frac - f.frac - fk,
                    fo.raw_min() * 65536,
                    fo.raw_max() * 65536
                );
                let _ = writeln!(init, "    X[{states}] = {};", (x0.as_slice().first().copied().unwrap_or(0.0) * (fs.frac as f64).exp2()).round() as i64);
                states += 1;
            }
            _ => unreachable!("checked above"),
        }
        if outport_blocks.contains(&i) {
            let _ = writeln!(step, "    {prefix}_Y.{} = S[{o}];", c_ident(&b.id[pre.len()..]));
        }
    }

    // inputs and outputs with their simulated values; the tolerance of an output: its own
    // rounding, and the steps of its format again for every rounding before it, at most 64
    let ports = |ids: &[String], blocks: &[usize], output: bool| -> Vec<FixedPort> {
        ids.iter()
            .zip(blocks)
            .map(|(id, i)| {
                let f = format_of[i];
                let rounding = signals.len().min(64) as f64;
                let range = signals[slot[i]].range;
                let decides = matches!(c.model.blocks[maker[&c.inputs[*i][0]]].kind, BlockKind::Relational { .. } | BlockKind::Sign);
                FixedPort {
                    flips: (output && decides).then(|| (n_steps / 200).max(1)),
                    name: c_ident(id),
                    format: f,
                    values: series[i].clone(),
                    tolerance: if output { f.lsb() * (1.0 + rounding) + (range.1 - range.0).abs() * (2.0f64).powi(-(word as i32) + 4) } else { 0.0 },
                }
            })
            .collect()
    };
    let inputs = ports(&in_ids, &inport_blocks, false);
    let outputs = ports(&out_ids, &outport_blocks, true);

    let up = prefix.to_uppercase();
    let mut h = format!(
        "/* Generated by Numera: subsystem `{subsystem}` of model `{}` in fixed point, {word}-bit words.\n * A value is raw / 2^frac. Formats from a simulation of the model (ranges widened by {}):\n",
        model.name, options.margin
    );
    for s in &signals {
        let _ = writeln!(h, " *   {:<24} {:<8} logged {} .. {}", s.name, s.format.q(), s.range.0, s.range.1);
    }
    let _ = writeln!(h, " */\n#ifndef {up}_H\n#define {up}_H\n\n#include <stdint.h>\n");
    for (what, list) in [("in", &inputs), ("out", &outputs)] {
        let _ = writeln!(h, "typedef struct {{");
        for p in list.iter() {
            let _ = writeln!(h, "    int32_t {};  /* {} */", p.name, p.format.q());
        }
        if list.is_empty() {
            let _ = writeln!(h, "    int32_t unused;");
        }
        let _ = writeln!(h, "}} {prefix}_{what}_t;\n");
        for p in list.iter() {
            let _ = writeln!(h, "#define {up}_{}_{}_FRAC {}", what.to_uppercase(), p.name.to_uppercase(), p.format.frac);
        }
    }
    let _ = writeln!(
        h,
        "\nextern {prefix}_in_t {prefix}_U;\nextern {prefix}_out_t {prefix}_Y;\n\nvoid {prefix}_init(void);\nvoid {prefix}_step(void);\n\n#endif"
    );
    let n_states = states.max(1);
    let cfile = format!(
        r#"/* Generated by Numera: subsystem `{subsystem}` in fixed point, integers only. See {prefix}.h. */
#include "{prefix}.h"

{prefix}_in_t {prefix}_U;
{prefix}_out_t {prefix}_Y;
static int32_t S[{n}];
static int64_t X[{n_states}];

/* x * 2^s, rounded to the nearest (halves up) when s < 0, saturated to 64 bits when s > 0 */
static int64_t nm_shift(int64_t x, int s)
{{
    if (s >= 0) {{
        if (s >= 62) return x == 0 ? 0 : (x > 0 ? INT64_MAX : INT64_MIN);
        if (x > (INT64_MAX >> s)) return INT64_MAX;
        if (x < (INT64_MIN >> s)) return INT64_MIN;
        return x * ((int64_t)1 << s);
    }}
    if (s <= -63) return 0;
    return (x + ((int64_t)1 << (-s - 1))) >> -s;
}}

static int64_t nm_clamp(int64_t x, int64_t lo, int64_t hi)
{{
    return x < lo ? lo : (x > hi ? hi : x);
}}

static int32_t nm_sat(int64_t x, int64_t lo, int64_t hi)
{{
    return (int32_t)nm_clamp(x, lo, hi);
}}

static int64_t nm_pickmin(int64_t a, int64_t b) {{ return a < b ? a : b; }}
static int64_t nm_pickmax(int64_t a, int64_t b) {{ return a > b ? a : b; }}

void {prefix}_init(void)
{{
    unsigned k;
    for (k = 0; k < {n}u; ++k) S[k] = 0;
    for (k = 0; k < {n_states}u; ++k) X[k] = 0;
{init}}}

void {prefix}_step(void)
{{
    (void)nm_pickmin;
    (void)nm_pickmax;
    (void)nm_clamp;
{step}    /* the states for the next step */
{update}}}
"#,
        n = signals.len()
    );

    // the test: the simulated inputs in, the outputs against the simulation
    let mut t = format!("/* Generated by Numera: replays the simulation of `{}` through the fixed-point code of `{subsystem}`. */\n#include \"{prefix}.h\"\n#include <math.h>\n#include <stdio.h>\n\n#define STEPS {n_steps}\n", model.name);
    for p in &inputs {
        let raws: Vec<String> = p.values.iter().map(|x| p.format.raw(*x).to_string()).collect();
        let _ = writeln!(t, "static const int32_t in_{}[STEPS] = {{ {} }};", p.name, raws.join(", "));
    }
    for p in &outputs {
        let vals: Vec<String> = p.values.iter().map(|x| format!("{x:e}")).collect();
        let _ = writeln!(t, "static const double out_{}[STEPS] = {{ {} }};", p.name, vals.join(", "));
    }
    let _ = writeln!(t, "\nint main(void)\n{{\n    int k, bad = 0;");
    for p in &outputs {
        let _ = writeln!(t, "    double err_{} = 0.0;\n    int flips_{} = 0;", p.name, p.name);
    }
    let _ = writeln!(t, "    {prefix}_init();\n    for (k = 0; k < STEPS; ++k) {{");
    for p in &inputs {
        let _ = writeln!(t, "        {prefix}_U.{0} = in_{0}[k];", p.name);
    }
    let _ = writeln!(t, "        {prefix}_step();");
    for p in &outputs {
        let _ = writeln!(
            t,
            "        {{ const double e = fabs(ldexp((double){prefix}_Y.{0}, -({1})) - out_{0}[k]); if (e > 0.5) ++flips_{0}; else if (e > err_{0}) err_{0} = e; }}",
            p.name, p.format.frac
        );
    }
    let _ = writeln!(t, "    }}");
    for p in &outputs {
        let _ = writeln!(
            t,
            "    printf(\"{0}: largest error %g, tolerance %g, other side of its threshold at %d of %d steps (%d allowed)\\n\", err_{0}, {1:e}, flips_{0}, STEPS, {2});\n    if (!(err_{0} <= {1:e}) || flips_{0} > {2}) bad = 1;",
            p.name,
            p.tolerance,
            p.flips.unwrap_or(0)
        );
    }
    let _ = writeln!(t, "    return bad;\n}}");

    Ok(FixedCode {
        files: vec![(format!("{prefix}.h"), h), (format!("{prefix}.c"), cfile), (format!("{prefix}_test.c"), t)],
        prefix,
        signals,
        inputs,
        outputs,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_hold_their_range() {
        let f = format_for((-3.0, 2.0), 16, 1.0);
        assert_eq!(f, Format { word: 16, frac: 13 });
        assert_eq!(f.q(), "Q2.13");
        assert_eq!(f.raw(3.0), 24576);
        assert_eq!(f.raw(5.0), 32767);
        // small values get more fraction bits than the word has
        assert_eq!(format_for((0.0, 0.001), 16, 1.0).frac, 24);
        assert_eq!(format_for((0.0, 4.0), 16, 1.0).frac, 12);
        assert_eq!(coefficient(0.75), (1610612736, 31));
        assert_eq!(coefficient(-3.0), (-1610612736, 29));
    }
}
