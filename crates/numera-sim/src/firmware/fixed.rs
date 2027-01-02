//! Fixed-point (Q-format) C for a subsystem, for chips without a floating-point unit (the
//! Cortex-M0+ of the Raspberry Pi Pico, many small controllers).
//!
//! The rest of the model is the subsystem's test bench: [`plan_fixed`] simulates the whole
//! model, logs the smallest and largest value of every signal in the subsystem, and gives each
//! signal a signed format of `word` bits with as many fraction bits as its range (times a
//! margin) leaves. The C then computes in integers only: products in 64 bits, results rounded to
//! the nearest step of their format and saturated to its range, never wrapped around.
//!
//! * A value is `raw / 2^frac`; `frac` may be negative (large values) or above `word` (small
//!   ones). A vector has one format for all its elements.
//! * Blocks: inports and outports, `constant`, `gain`, `sum`, `product` (two inputs), `abs`,
//!   `sign`, `saturation`, `switch`, `relational`, `min_max`, `mux`, `lookup1d`, `lookup2d`, `unit_delay`,
//!   `zoh`, `discrete_integrator` and `discrete_tf` (their states keep 16 more fraction bits, so
//!   that small increments add up), with nested (unconditional) subsystems. Discrete blocks run
//!   at their own sample times (whole multiples of `dt`), with counters instead of a division.
//!   Anything else is refused with its name.
//! * Coefficients are 32-bit numbers with as many fraction bits as they allow; a lookup table's
//!   breakpoints are in its input's format, its values in its output's, and each segment has its
//!   slope as a coefficient. A discrete transfer function is its difference equation (direct
//!   form I): past inputs in the input's format, past outputs with 16 more fraction bits.
//! * A signal may have its own word or fraction bits ([`FixedOptions::signals`]). `sign` and
//!   `relational` write their 1 in it, and refuse a format that has no exact 1.
//! * With live tuning the tunable parameters are variables set from the model's parameter struct
//!   (see [`FixedCodegen`]).
//! * Arithmetic right shifts of negative numbers are assumed (as every C compiler for these
//!   chips does them).
//!
//! Two uses: [`generate_fixed`] writes `<prefix>.h` and `<prefix>.c` with `<prefix>_init()`,
//! `<prefix>_step()` and the structs `<prefix>_U` (inputs) and `<prefix>_Y` (outputs) of raw
//! values, and `<prefix>_test.c`, a program that replays the simulated inputs and checks every
//! output against the simulation within the stated tolerance. A subsystem with `fixed_point`
//! set in the model runs in integers inside the generated C of the whole model and its board
//! projects ([`FixedCodegen`], used by `crate::codegen`).

use super::super::engine::Compiled;
use crate::lookup::{Axis, AxisKind};
use crate::model::{flatten, tf_to_ss, Block, BlockKind, FixedPoint, MinMaxFn, Model, SignalFormat, PATH_SEP};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write;

#[derive(Clone, Debug, PartialEq)]
pub struct FixedOptions {
    /// Bits of every signal, sign included: 8 to 32.
    pub word: u32,
    /// The logged ranges are widened by this factor before the formats are chosen.
    pub margin: f64,
    /// The word or the fraction bits of single signals, by their name in the subsystem.
    pub signals: BTreeMap<String, SignalFormat>,
    /// Live tuning: the parameters of the blocks are variables (`<prefix>_K`) that
    /// `<model>_params_changed()` sets from the model's parameter struct, not constants.
    pub tuning: bool,
}

impl Default for FixedOptions {
    fn default() -> Self {
        FixedOptions { word: 16, margin: 1.25, signals: BTreeMap::new(), tuning: false }
    }
}

impl FixedOptions {
    /// The options of a subsystem's `fixed_point` setting.
    pub fn of(fx: &FixedPoint, tuning: bool) -> FixedOptions {
        FixedOptions { word: fx.word, margin: fx.margin, signals: fx.signals.clone(), tuning }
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
    /// The nearest raw value of `x`, not saturated (in 62 bits).
    fn wide(&self, x: f64) -> i64 {
        ((x * (self.frac as f64).exp2()).round()).clamp(-(2f64.powi(62)), 2f64.powi(62)) as i64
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
    /// The block that makes it, inside the subsystem (`inner/block` for nested subsystems).
    pub name: String,
    pub width: usize,
    pub range: (f64, f64),
    pub format: Format,
    /// For a nonvirtual bus: each element's name (`name.a`, `name.v[0]`), range and format, in
    /// signal order (each has its own format). Empty for other signals.
    pub elements: Vec<(String, (f64, f64), Format)>,
}

/// An input or output of the fixed-point code with its simulated values.
#[derive(Clone, Debug, PartialEq)]
pub struct FixedPort {
    pub name: String,
    pub width: usize,
    pub format: Format,
    /// One value per step and element, step after step.
    pub values: Vec<f64>,
    /// For an output: the largest difference from the simulation that the test accepts.
    pub tolerance: f64,
    /// For an output that jumps (a comparison, a sign, a staircase or nearest lookup): the
    /// steps at which it may differ from the simulation by more than the tolerance, as an input
    /// near a threshold can round to its other side. `None` for other outputs.
    pub flips: Option<usize>,
    /// For a port with a nonvirtual bus: the C type of its raw struct, and its members (one per
    /// element, in signal order). The stand-alone code's `<prefix>_U`/`<prefix>_Y` use it.
    pub bus: Option<(String, Vec<String>)>,
    /// Each element's format and tolerance (all `format` and `tolerance`, except for a
    /// nonvirtual bus, whose `format` is then the block's and `tolerance` the largest).
    pub formats: Vec<Format>,
    pub tolerances: Vec<f64>,
}

/// An input of a block: the slot of its signal, its width and format.
#[derive(Clone, Debug)]
struct Inp {
    slot: usize,
    width: usize,
    format: Format,
    /// For a nonvirtual bus: each element's format.
    formats: Option<Vec<Format>>,
}

impl Inp {
    /// The format of element `k`.
    fn at(&self, k: usize) -> Format {
        self.formats.as_ref().map_or(self.format, |v| v[if self.width == 1 { 0 } else { k }])
    }
}

#[derive(Clone, Debug)]
struct FxBlock {
    /// Its id in the flattened model.
    id: String,
    name: String,
    width: usize,
    slot: usize,
    /// Each element's format (one for all, except for a nonvirtual bus).
    formats: Vec<Format>,
    /// Steps between its samples (discrete blocks), else 0.
    div: u64,
    /// The step of its first sample (its sample-time offset), less than `div`.
    off: u64,
    /// Inport or outport of the subsystem: its number.
    port_in: Option<usize>,
    port_out: Option<usize>,
    /// The C that computes its raw output (with `@HIT@` for its sample hit), that updates its
    /// states at a sample hit, and their initial values.
    out: String,
    update: String,
    init: Vec<(usize, i64)>,
    /// Its output is a nonvirtual bus: the model's C fills the bus's struct from its
    /// floating-point signals, so they are always written.
    bus: bool,
    /// Initial values of members of struct-typed states (`<prefix>_D<slot>.<member>`).
    struct_init: Vec<(String, i64)>,
    /// Raw start values of its held outputs (slot, value): a unit delay puts out x0 until its
    /// first sample hit, which with a sample-time offset comes after t = 0.
    out_init: Vec<(usize, i64)>,
}

/// An inport or outport of a fixed-point subsystem that carries a nonvirtual bus: a C function
/// ([`FixedCodegen::bus_port_c`]) converts between the model's struct of the bus and the raw
/// values, `void <function>(const <Bus> *b)` for an input (once per major step, in place of the
/// conversion of its numbers) and `void <function>(<Bus> *b)` for an output (fills the struct).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct FxBusPort {
    pub input: bool,
    /// The subsystem's port, from 1.
    pub port: usize,
    pub function: String,
    /// The C type of the model's struct.
    pub bus_type: String,
}

/// A tunable parameter of a block in fixed point: `<prefix>_K[k]` is set from the field of the
/// model's parameter struct, times `scale`, rounded (up for a threshold) and saturated.
#[derive(Clone, Debug)]
struct FxParam {
    field: String,
    /// The field that the value is divided by (the leading coefficient of a transfer function's
    /// denominator).
    over: Option<String>,
    scale: f64,
    up: bool,
    lo: i64,
    hi: i64,
}

/// The fixed-point code of a subsystem: its formats and the C of each block.
pub struct FixedPlan {
    pub subsystem: String,
    /// Prefix of the files and the C names.
    pub prefix: String,
    pub word: u32,
    pub signals: Vec<FixedSignal>,
    pub inputs: Vec<FixedPort>,
    pub outputs: Vec<FixedPort>,
    /// The number of simulated steps.
    pub steps: usize,
    blocks: Vec<FxBlock>,
    slots: usize,
    states: usize,
    /// Tables of lookups (static const arrays).
    data: String,
    /// Tunable parameters (with live tuning).
    params: Vec<FxParam>,
    /// Copy every signal to the model's floating-point signals (with live tuning, which watches them).
    mirror: bool,
    /// Its ports with a nonvirtual bus (by the flattened id of the port's block), and the C of
    /// their conversions.
    bus_ports: Vec<(String, FxBusPort)>,
    bus_c: String,
    /// The typedefs of its raw bus structs.
    types: String,
}

pub struct FixedCode {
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
    if x == 0.0 || !x.is_finite() {
        return (0, 0);
    }
    let f = Format { word: 32, frac: 31 - (x.abs().log2().floor() as i32 + 1) };
    (f.raw(x), f.frac)
}

/// Fraction bits of a tunable coefficient: room for 16 times its value (and at least ±2).
fn coefficient_room(x: f64) -> i32 {
    let m = (x.abs() * 16.0).max(2.0);
    31 - (m.log2().floor() as i32 + 1)
}

/// Fraction bits of a sum's 64-bit accumulator: 8 guard bits more than the output's `frac`, and
/// fewer where the terms could overflow. `terms` are the fraction bits of every term. Each raw
/// value may be any 32-bit number (that is how signals are stored), so the partial sums, in any
/// order and with any signs, stay within 2^62; the rest is room to round.
///
/// Fewer bits cost no accuracy that the inputs have: they are still at least 2^20 times finer
/// than a step of the coarsest input, for up to 1024 terms.
fn accumulator_frac(frac: i32, terms: &[i32]) -> i32 {
    let fits = |fa: i32| {
        // (a term shifted right is rounded, by one step at most)
        let size = |f: i32| (31.0 + (fa - f) as f64).exp2() + if fa < f { 1.0 } else { 0.0 };
        terms.iter().map(|f| size(*f)).sum::<f64>() <= 62f64.exp2()
    };
    let mut fa = (frac + 8).min(terms.iter().copied().min().unwrap_or(frac) + 30);
    while !fits(fa) {
        fa -= 1;
    }
    fa
}

fn c_ident(s: &str) -> String {
    let mut out: String = s.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    if out.starts_with(|c: char| c.is_ascii_digit()) || out.is_empty() {
        out.insert(0, 'x');
    }
    out
}

/// The helpers of the fixed-point C, each a `static` function named `nm_fx_…`, in the order of
/// their dependencies (a helper uses only those before it).
pub const C_HELPERS: &str = r#"/* x * 2^s, rounded to the nearest (halves up) when s < 0, saturated to 64 bits when s > 0 */
static int64_t nm_fx_shift(int64_t x, int s)
{
    if (s >= 0) {
        if (s >= 62) return x == 0 ? 0 : (x > 0 ? INT64_MAX : INT64_MIN);
        if (x > (INT64_MAX >> s)) return INT64_MAX;
        if (x < (INT64_MIN >> s)) return INT64_MIN;
        return x * ((int64_t)1 << s);
    }
    if (s <= -63) return 0;
    return (x + ((int64_t)1 << (-s - 1))) >> -s;
}
static int64_t nm_fx_clamp(int64_t x, int64_t lo, int64_t hi)
{
    return x < lo ? lo : (x > hi ? hi : x);
}
static int32_t nm_fx_sat(int64_t x, int64_t lo, int64_t hi)
{
    return (int32_t)nm_fx_clamp(x, lo, hi);
}
static int64_t nm_fx_add(int64_t a, int64_t b)
{
    if (b > 0 && a > INT64_MAX - b) return INT64_MAX;
    if (b < 0 && a < INT64_MIN - b) return INT64_MIN;
    return a + b;
}
/* x * c * 2^s, rounded: x of up to 48 bits, c of up to 32 */
static int64_t nm_fx_mul(int64_t x, int64_t c, int s)
{
    if (x >= -2147483647 - 1 && x <= 2147483647) return nm_fx_shift(x * c, s);
    return nm_fx_add(nm_fx_shift((x >> 16) * c, s + 16), nm_fx_shift((x & 0xFFFF) * c, s));
}
static int64_t nm_fx_min(int64_t a, int64_t b)
{
    return a < b ? a : b;
}
static int64_t nm_fx_max(int64_t a, int64_t b)
{
    return a > b ? a : b;
}
/* a scaled value, rounded to the nearest and saturated */
static int32_t nm_fx_from(double v, int64_t lo, int64_t hi)
{
    if (!(v == v)) return 0;
    if (v >= (double)hi) return (int32_t)hi;
    if (v <= (double)lo) return (int32_t)lo;
    return (int32_t)(v < 0.0 ? -(int64_t)(0.5 - v) : (int64_t)(v + 0.5));
}
/* a scaled value, rounded up and saturated */
static int32_t nm_fx_from_up(double v, int64_t lo, int64_t hi)
{
    int64_t r;
    if (!(v == v)) return 0;
    if (v >= (double)hi) return (int32_t)hi;
    if (v <= (double)lo) return (int32_t)lo;
    r = (int64_t)v;  /* towards 0 */
    if ((double)r < v) ++r;
    return (int32_t)r;
}
"#;

/// The helpers that `code` uses, with what they use.
fn used_helpers(code: &str) -> String {
    let all: Vec<(String, String)> = C_HELPERS
        .split("\nstatic ")
        .map(|f| if f.starts_with("/*") || f.starts_with("static ") { f.to_string() } else { format!("static {f}") })
        .filter_map(|f| {
            let head = f.lines().find(|l| l.starts_with("static "))?.to_string();
            let name = head.split('(').next()?.split_whitespace().last()?.to_string();
            Some((name, f.trim_end().to_string() + "\n"))
        })
        .collect();
    let mut used = vec![false; all.len()];
    let mut text = code.to_string();
    for j in (0..all.len()).rev() {
        if text.contains(&format!("{}(", all[j].0)) {
            used[j] = true;
            text.push_str(&all[j].1);
        }
    }
    all.iter().zip(&used).filter(|(_, u)| **u).map(|((_, f), _)| format!("{f}\n")).collect()
}

/// Blocks that only show or keep a signal: not part of the fixed-point code.
fn sink(k: &BlockKind) -> bool {
    matches!(
        k,
        BlockKind::Scope | BlockKind::XyScope | BlockKind::Terminator | BlockKind::ToWorkspace { .. } | BlockKind::ToFile { .. } | BlockKind::Display { .. } | BlockKind::Led { .. }
    )
}

const BLOCKS: &str = "inports, outports, constant, gain, sum, product (two inputs), abs, sign, saturation, switch, relational, min_max, mux, lookup1d, lookup2d, unit_delay, zoh, discrete_integrator and discrete_tf";

/// The fixed-point plan of the subsystem `subsystem` (a block at the top of the model), with
/// ranges from a simulation of the whole model.
pub fn plan_fixed(model: &Model, subsystem: &str, options: &FixedOptions) -> Result<FixedPlan, String> {
    let word = options.word;
    if !(8..=32).contains(&word) {
        return Err("a fixed-point word has 8 to 32 bits".into());
    }
    if !(options.margin >= 1.0 && options.margin.is_finite()) {
        return Err("the margin of the ranges is 1 or more".into());
    }
    for (name, f) in &options.signals {
        if f.word.is_some_and(|w| !(8..=32).contains(&w)) {
            return Err(format!("signal `{name}`: a fixed-point word has 8 to 32 bits"));
        }
        if f.frac.is_some_and(|f| !(-64..=96).contains(&f)) {
            return Err(format!("signal `{name}`: fraction bits from -64 to 96"));
        }
    }
    if !model.solver.has_c() {
        return Err("fixed-point code needs a fixed-step solver (euler, rk4 or ros2)".into());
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
    let shown = |id: &str| id.replace(PATH_SEP, "/");

    // the whole model, with a scope on every signal of the subsystem
    let mut flat = flatten(model)?;
    let members: Vec<String> = flat.blocks.iter().filter(|b| b.id.starts_with(&pre) && !sink(&b.kind)).map(|b| b.id.clone()).collect();
    for (k, id) in members.iter().enumerate() {
        let scope = format!("nm_range{k}");
        flat.blocks.push(Block::new(&scope, BlockKind::Scope));
        flat.connections.push((id.clone(), scope));
    }
    let c = Compiled::new(&flat)?;
    let div = c.step_divisors()?;
    let doff = c.step_offsets()?;
    let index: HashMap<&str, usize> = c.model.blocks.iter().enumerate().map(|(i, b)| (b.id.as_str(), i)).collect();
    // check the blocks before simulating
    for id in &members {
        let i = index[id.as_str()];
        let b = &c.model.blocks[i];
        let what = b.kind.type_name();
        let nin = c.inputs[i].len();
        let fine = match &b.kind {
            BlockKind::Mux { .. }
            | BlockKind::Constant { .. }
            | BlockKind::Gain { .. }
            | BlockKind::Sum { .. }
            | BlockKind::Abs
            | BlockKind::Sign
            | BlockKind::Saturation { .. }
            | BlockKind::Switch { .. }
            | BlockKind::Relational { .. }
            | BlockKind::MinMax { .. }
            | BlockKind::Lookup1d { .. }
            | BlockKind::Lookup2d { .. }
            | BlockKind::UnitDelay { .. }
            | BlockKind::Zoh { .. }
            | BlockKind::DiscreteIntegrator { .. }
            | BlockKind::DiscreteTf { .. } => true,
            BlockKind::Product => nin == 2,
            _ => false,
        };
        if !fine {
            return Err(format!("{}: a `{what}` block has no fixed-point code yet; there are {BLOCKS}", shown(id)));
        }
        if c.outs[i].len() != 1 {
            return Err(format!("{}: fixed-point code takes blocks with one output", shown(id)));
        }
        if c.cond[i].is_some() {
            return Err(format!("{}: conditional subsystems have no fixed-point code yet", shown(id)));
        }
        if c.trigger_of(i).is_some() {
            return Err(format!("{}: triggered subsystems have no fixed-point code yet", shown(id)));
        }
        if matches!(b.kind, BlockKind::DiscreteTf { .. }) && c.width(i) != 1 {
            return Err(format!("{}: a discrete transfer function takes a scalar signal in fixed-point code", shown(id)));
        }
        if matches!(b.kind, BlockKind::UnitDelay { .. } | BlockKind::Zoh { .. } | BlockKind::DiscreteIntegrator { .. } | BlockKind::DiscreteTf { .. }) && div[i] == 0 {
            return Err(format!("{}: its sample time is not a whole number of steps dt", shown(id)));
        }
    }
    let r = super::super::engine::simulate(&flat)?;
    let steps = r.t.len();
    // a nonvirtual bus of a bus type: its type, and the C path and data type of each value
    type BusOf = (String, Vec<String>, Vec<crate::model::DataType>);
    let bus_of = |i: usize| -> Result<Option<BusOf>, String> {
        let Some(bus) = c.outs[i].first().and_then(|&sg| c.bus[sg].as_ref()).filter(|b| b.nonvirtual) else { return Ok(None) };
        let Some(ty) = bus.type_name.clone() else { return Ok(None) };
        let mut paths = Vec::new();
        crate::codegen::struct_leaves(bus, "", &mut paths)?;
        let mut types = Vec::new();
        bus.dtypes(&mut types);
        Ok((paths.len() == c.width(i)).then_some((ty, paths, types)))
    };
    // each element of a nonvirtual bus has a format of its own: its type's for an integer type
    // (whole numbers), else from its own range; by block
    let mut elem_of: HashMap<usize, Vec<Format>> = HashMap::new();
    let mut signals = Vec::new();
    let mut format_of: HashMap<usize, Format> = HashMap::new(); // by block
    let mut series: HashMap<usize, Vec<f64>> = HashMap::new(); // step after step, all elements
    for (k, id) in members.iter().enumerate() {
        let i = index[id.as_str()];
        let w = c.width(i);
        let name = format!("nm_range{k}");
        // a bus is logged by its elements' names (`name.a`), in the order of its elements
        let logged: Vec<String> = match c.outs[i].first().and_then(|&sg| c.bus[sg].as_ref()) {
            Some(bus) => {
                let mut v = Vec::new();
                super::super::engine::bus_leaves(bus, &name, &mut v);
                v
            }
            None if w == 1 => vec![name.clone()],
            None => (1..=w).map(|j| format!("{name}[{j}]")).collect(),
        };
        let columns: Vec<&Vec<f64>> = logged.iter().map(|n| r.signals.get(n).ok_or("the simulation did not log a signal")).collect::<Result<_, _>>()?;
        if columns.len() != w {
            return Err(format!("{}: the simulation logged {} of its {w} elements", shown(id), columns.len()));
        }
        let v: Vec<f64> = (0..steps).flat_map(|t| columns.iter().map(move |col| col[t])).collect();
        if v.iter().any(|x| !x.is_finite()) {
            return Err(format!("{}: the simulation gives a value that is not a finite number", shown(id)));
        }
        let range = v.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), x| (lo.min(*x), hi.max(*x)));
        let b = &c.model.blocks[i];
        let name = shown(&id[pre.len()..]);
        let given = options.signals.get(&name).copied().unwrap_or_default();
        let word = given.word.unwrap_or(word);
        let format = match (&b.kind, given.frac) {
            (_, Some(frac)) => Format { word, frac },
            // 0 or 1, -1 or 1: whole numbers
            (BlockKind::Relational { .. } | BlockKind::Sign, _) => Format { word, frac: 0 },
            // a constant needs no room, unless it is tuned
            (BlockKind::Constant { value }, _) => {
                let vals = value.as_slice();
                let m = if options.tuning { options.margin } else { 1.0 };
                format_for((vals.iter().copied().fold(f64::INFINITY, f64::min), vals.iter().copied().fold(f64::NEG_INFINITY, f64::max)), word, m)
            }
            _ => format_for(range, word, options.margin),
        };
        // the levels of a comparison or a sign must be exact: blocks compare and count with them
        if matches!(b.kind, BlockKind::Relational { .. } | BlockKind::Sign) && !(0..=word as i32 - 2).contains(&format.frac) {
            return Err(format!(
                "signal `{name}`: a `{}` block gives {}, and a {word}-bit word with {} fraction bits has no exact 1; it takes 0 to {} fraction bits",
                b.kind.type_name(),
                if matches!(b.kind, BlockKind::Sign) { "-1, 0 or 1" } else { "0 or 1" },
                format.frac,
                word - 2
            ));
        }
        let mut elements = Vec::new();
        if let Some((_, paths, types)) = bus_of(i)? {
            for (k, (path, dt)) in paths.iter().zip(&types).enumerate() {
                let leaf = format!("{name}{path}");
                let col = columns[k];
                let r = col.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), x| (lo.min(*x), hi.max(*x)));
                let own = options.signals.get(&leaf).copied().unwrap_or_default();
                let wk = own.word.unwrap_or(word);
                let f = match (own.frac.or(given.frac), dt.int_range()) {
                    (Some(frac), _) => Format { word: wk, frac },
                    // whole numbers: the type's own range in a word of its own (one bit more
                    // for an unsigned type, at most 32)
                    (None, Some((lo, hi))) => Format { word: own.word.unwrap_or_else(|| (((hi - lo + 1.0).log2().round() as u32) + u32::from(lo == 0.0)).min(32)), frac: 0 },
                    (None, None) if *dt == crate::model::DataType::Boolean => Format { word: own.word.unwrap_or(8), frac: 0 },
                    (None, None) => format_for(r, wk, options.margin),
                };
                elements.push((leaf, r, f));
            }
            elem_of.insert(i, elements.iter().map(|e| e.2).collect());
        }
        signals.push(FixedSignal { name, width: w, range, format, elements });
        format_of.insert(i, format);
        series.insert(i, v);
    }
    if let Some(name) = options.signals.keys().find(|n| !signals.iter().any(|s| &s.name == *n || s.elements.iter().any(|e| &e.0 == *n))) {
        return Err(format!("there is no signal `{name}` in `{subsystem}` for its fixed-point format"));
    }
    let min_word = signals.iter().map(|s| s.format.word).min().unwrap_or(word);
    // the block that makes each signal
    let mut maker: HashMap<usize, usize> = HashMap::new();
    for (i, outs) in c.outs.iter().enumerate() {
        for s in outs {
            maker.insert(*s, i);
        }
    }
    let slot_of: HashMap<usize, usize> = {
        let mut at = 0;
        members
            .iter()
            .map(|id| {
                let i = index[id.as_str()];
                let s = at;
                at += c.width(i);
                (i, s)
            })
            .collect()
    };
    let slots: usize = members.iter().map(|id| c.width(index[id.as_str()])).sum();
    let input_of = |i: usize, p: usize| -> Result<Inp, String> {
        let s = c.inputs[i][p];
        let m = maker[&s];
        match format_of.get(&m) {
            Some(f) => Ok(Inp { slot: slot_of[&m], width: c.sig_w[s], format: *f, formats: elem_of.get(&m).cloned() }),
            None => Err(format!("{}: its input comes from outside the subsystem", shown(&c.model.blocks[i].id))),
        }
    };
    let inport_blocks: Vec<usize> = in_ids.iter().map(|id| index[format!("{pre}{id}").as_str()]).collect();
    let outport_blocks: Vec<usize> = out_ids.iter().map(|id| index[format!("{pre}{id}").as_str()]).collect();

    // the code: S[k] is the raw value of element k of the signals, X the states
    let sv = format!("{prefix}_S");
    let xv = format!("{prefix}_X");
    let el = |a: &Inp, k: usize| format!("{sv}[{}]", a.slot + if a.width == 1 { 0 } else { k });
    let conv = |e: String, from: Format, to: Format| -> String {
        if from.frac == to.frac {
            format!("(int64_t){e}")
        } else {
            format!("nm_fx_shift((int64_t){e}, {})", to.frac - from.frac)
        }
    };
    let sat = |e: &str, f: Format| format!("nm_fx_sat({e}, {}, {})", f.raw_min(), f.raw_max());
    let mut blocks = Vec::new();
    let mut data = String::new();
    let mut states = 0usize;
    let params: std::cell::RefCell<Vec<FxParam>> = Default::default();
    let kv = format!("{prefix}_K");
    // a parameter of a block: its raw value, or with live tuning the variable that holds it
    let param = |block: &str, key: &str, element: Option<usize>, value: f64, scale: f64, up: bool, lo: i64, hi: i64| -> String {
        if !options.tuning {
            let v = value * scale;
            return (if up { v.ceil() } else { v.round() }).clamp(lo as f64, hi as f64).to_string();
        }
        let field = format!("{block}{PATH_SEP}{key}{}", element.map(|k| format!("[{k}]")).unwrap_or_default());
        let mut params = params.borrow_mut();
        params.push(FxParam { field, over: None, scale, up, lo, hi });
        format!("{kv}[{}]", params.len() - 1)
    };
    let (i32_lo, i32_hi) = (i32::MIN as i64, i32::MAX as i64);
    // the raw struct of a bus type: a member per value, named by its path, as wide as the widest
    // format of that element in any block
    let mut widest: HashMap<String, Vec<u32>> = HashMap::new();
    for (i, fs) in &elem_of {
        if let Some((ty, _, _)) = bus_of(*i)? {
            let v = widest.entry(ty).or_insert_with(|| vec![0; fs.len()]);
            for (w, f) in v.iter_mut().zip(fs) {
                *w = (*w).max(f.word);
            }
        }
    }
    let c_int = |word: u32| match word {
        0..=8 => "int8_t",
        9..=16 => "int16_t",
        _ => "int32_t",
    };
    let member = |path: &str| path.trim_start_matches('.').replace(['.', '['], "_").replace(']', "");
    let mut raw_types: BTreeSet<String> = BTreeSet::new();
    let mut types = String::new();
    let mut raw_type = |data: &mut String, ty: &str, paths: &[String]| -> String {
        let name = format!("{prefix}_{}_q", c_ident(ty));
        if raw_types.insert(name.clone()) {
            let _ = writeln!(data, "typedef struct {{  /* bus {ty} in raw values */");
            for (k, p) in paths.iter().enumerate() {
                let _ = writeln!(data, "    {} {};", c_int(widest.get(ty).map_or(32, |v| v[k])), member(p));
            }
            let _ = writeln!(data, "}} {name};");
        }
        name
    };
    for &i in c.order.iter().filter(|i| slot_of.contains_key(i)) {
        let b = &c.model.blocks[i];
        let o = slot_of[&i];
        let fo = format_of[&i];
        let w = c.width(i);
        let nin = c.inputs[i].len();
        let port_in = inport_blocks.iter().position(|&j| j == i);
        let port_out = outport_blocks.iter().position(|&j| j == i);
        let ins: Vec<Inp> = if port_in.is_some() { Vec::new() } else { (0..nin).map(|p| input_of(i, p)).collect::<Result<_, _>>()? };
        let name = shown(&b.id[pre.len()..]);
        let mut out = format!("/* {name}: {}{} */\n", fo.q(), if w > 1 { format!(" x{w}") } else { String::new() });
        let mut update = String::new();
        let mut init = Vec::new();
        let mut struct_init = Vec::new();
        let mut out_init = Vec::new();
        let bus = bus_of(i)?;
        // the format of element k of its output: its own for a bus
        let fos: Vec<Format> = elem_of.get(&i).cloned().unwrap_or_else(|| vec![fo; w]);
        let fok = |k: usize| fos[k];
        // a bus goes through ports, delays, holds and switches, element by element; arithmetic
        // would need one format for all its elements
        // (and element-wise arithmetic reads each element in its format)
        let routes = matches!(
            b.kind,
            BlockKind::Mux { .. }
                | BlockKind::UnitDelay { .. }
                | BlockKind::Zoh { .. }
                | BlockKind::Switch { .. }
                | BlockKind::Gain { .. }
                | BlockKind::Sum { .. }
                | BlockKind::Product
                | BlockKind::Abs
                | BlockKind::Sign
                | BlockKind::Saturation { .. }
                | BlockKind::Relational { .. }
                | BlockKind::MinMax { .. }
        );
        // only the routing blocks put a bus out (each element in its own format)
        let routing = matches!(b.kind, BlockKind::Mux { .. } | BlockKind::UnitDelay { .. } | BlockKind::Zoh { .. } | BlockKind::Switch { .. });
        let bus_in = ins.iter().enumerate().any(|(p, a)| a.formats.is_some() && !(matches!(b.kind, BlockKind::Switch { .. }) && p == 1));
        if !routes && bus_in || !routing && elem_of.contains_key(&i) || matches!(b.kind, BlockKind::Switch { .. }) && ins.get(1).is_some_and(|a| a.formats.is_some()) {
            return Err(format!(
                "{name}: in fixed-point code a nonvirtual bus goes through ports, unit delays, holds, switches (as data) and element-wise arithmetic, each element in its own format; a `{}` block cannot take one",
                b.kind.type_name()
            ));
        }
        let s = |k: usize| format!("{sv}[{}]", o + k);
        let mut line = |text: String| {
            out.push_str(&text);
            out.push('\n');
        };
        match &b.kind {
            _ if port_in.is_some() => {}
            BlockKind::Mux { .. } => {
                // the elements of its inputs one after the other
                let mut k = 0;
                for a in &ins {
                    for j in 0..a.width {
                        line(format!("{} = {};", s(k), sat(&conv(el(a, j), a.at(j), fok(k)), fok(k))));
                        k += 1;
                    }
                }
            }
            BlockKind::Constant { value } => {
                let many = value.len() > 1;
                for k in 0..w {
                    let v = param(&b.id, "value", many.then_some(k), value.get(k), (fo.frac as f64).exp2(), false, fo.raw_min(), fo.raw_max());
                    line(format!("{} = {v};", s(k)));
                }
            }
            BlockKind::Gain { k: g } => {
                let a = &ins[0];
                let many = g.len() > 1;
                for k in 0..w {
                    let (kq, fk) = if options.tuning { (0, coefficient_room(g.get(k))) } else { coefficient(g.get(k)) };
                    let kq = if options.tuning { param(&b.id, "k", many.then_some(k), g.get(k), (fk as f64).exp2(), false, i32_lo, i32_hi) } else { kq.to_string() };
                    line(format!("{} = {};  /* k = {kq} / 2^{fk} */", s(k), sat(&format!("nm_fx_mul({}, {kq}, {})", el(a, k), fo.frac - a.at(k).frac - fk), fo)));
                }
            }
            BlockKind::Sum { signs } => {
                let signs: Vec<char> = signs.chars().filter(|ch| matches!(ch, '+' | '-')).collect();
                let acc_of = |terms: Vec<i32>| Format { word: 64, frac: accumulator_frac(fo.frac, &terms) };
                if nin == 1 && ins[0].width > 1 && w == 1 {
                    let a = &ins[0];
                    let acc = acc_of((0..a.width).map(|j| a.at(j).frac).collect());
                    let terms: Vec<String> = (0..a.width).map(|j| conv(el(a, j), a.at(j), acc)).collect();
                    let neg = if signs.contains(&'-') { "-" } else { "" };
                    line(format!("{} = {};", s(0), sat(&format!("nm_fx_shift({neg}({}), {})", terms.join(" + "), fo.frac - acc.frac), fo)));
                } else {
                    for k in 0..w {
                        let acc = acc_of(ins.iter().map(|a| a.at(k).frac).collect());
                        let terms: Vec<String> =
                            ins.iter().enumerate().map(|(p, a)| format!("{} {}", if signs.get(p) == Some(&'-') { "-" } else { "+" }, conv(el(a, k), a.at(k), acc))).collect();
                        line(format!("{} = {};", s(k), sat(&format!("nm_fx_shift({}, {})", terms.join(" "), fo.frac - acc.frac), fo)));
                    }
                }
            }
            BlockKind::Product => {
                let (a, bb) = (&ins[0], &ins[1]);
                for k in 0..w {
                    line(format!("{} = {};", s(k), sat(&format!("nm_fx_mul({}, {}, {})", el(a, k), el(bb, k), fo.frac - a.at(k).frac - bb.at(k).frac), fo)));
                }
            }
            BlockKind::Abs => {
                let a = &ins[0];
                for k in 0..w {
                    // (a shift of 33 bits or more can saturate at INT64_MIN, which has no negative)
                    let v = conv(el(a, k), a.at(k), fo);
                    let v = if fo.frac - a.at(k).frac > 32 { format!("nm_fx_max({v}, -INT64_MAX)") } else { v };
                    line(format!("{{ const int64_t fv = {v}; {} = {}; }}", s(k), sat("fv < 0 ? -fv : fv", fo)));
                }
            }
            BlockKind::Sign => {
                let a = &ins[0];
                for k in 0..w {
                    line(format!("{} = {x} > 0 ? {one} : ({x} < 0 ? -{one} : 0);", s(k), x = el(a, k), one = fo.raw(1.0)));
                }
            }
            BlockKind::Saturation { lower, upper } => {
                let a = &ins[0];
                let scale = (fo.frac as f64).exp2();
                let lo = param(&b.id, "lower", None, *lower, scale, false, fo.raw_min(), fo.raw_max());
                let hi = param(&b.id, "upper", None, *upper, scale, false, fo.raw_min(), fo.raw_max());
                for k in 0..w {
                    line(format!("{{ const int64_t fv = {}; {} = {}; }}", conv(el(a, k), a.at(k), fo), s(k), sat(&format!("fv < {lo} ? {lo} : (fv > {hi} ? {hi} : fv)"), fo)));
                }
            }
            BlockKind::Switch { threshold } => {
                let (a, ctl, bb) = (&ins[0], &ins[1], &ins[2]);
                // the threshold in the control's format, rounded up: x >= threshold exactly as far as raw values go
                let th = param(&b.id, "threshold", None, *threshold, (ctl.format.frac as f64).exp2(), true, i32_lo, i32_hi);
                for k in 0..w {
                    line(format!(
                        "{} = {} >= {th} ? {} : {};",
                        s(k),
                        el(ctl, k),
                        sat(&conv(el(a, k), a.at(k), fok(k)), fok(k)),
                        sat(&conv(el(bb, k), bb.at(k), fok(k)), fok(k))
                    ));
                }
            }
            BlockKind::Relational { op } => {
                let (a, bb) = (&ins[0], &ins[1]);
                for k in 0..w {
                    let (fa, fb) = (a.at(k), bb.at(k));
                    let common = Format { word: 64, frac: fa.frac.max(fb.frac).min(fa.frac.min(fb.frac) + 31) };
                    line(format!("{} = {} {} {} ? {} : 0;", s(k), conv(el(a, k), fa, common), op.c_op(), conv(el(bb, k), fb, common), fo.raw(1.0)));
                }
            }
            BlockKind::MinMax { function, .. } => {
                let f = if *function == MinMaxFn::Min { "nm_fx_min" } else { "nm_fx_max" };
                // one vector input: over its elements; else element by element
                let terms: Vec<Vec<String>> = if nin == 1 && ins[0].width > 1 && w == 1 {
                    vec![(0..ins[0].width).map(|j| conv(el(&ins[0], j), ins[0].at(j), fo)).collect()]
                } else {
                    (0..w).map(|k| ins.iter().map(|a| conv(el(a, k), a.at(k), fo)).collect()).collect()
                };
                for (k, t) in terms.iter().enumerate() {
                    let e = t[1..].iter().fold(t[0].clone(), |e, x| format!("{f}({e}, {x})"));
                    line(format!("{} = {};", s(k), sat(&e, fo)));
                }
            }
            BlockKind::Lookup1d { breakpoints, table, interp, extrap } => {
                let a = &ins[0];
                let fi = a.format;
                let ax = Axis::new(breakpoints, *interp, *extrap, "breakpoints").map_err(|e| format!("{name}: {e}"))?;
                let t = format!("{prefix}_L{o}");
                let n = breakpoints.len();
                let ints = |v: Vec<i64>| v.iter().map(|x| format!("{x}")).collect::<Vec<_>>().join(", ");
                let bounds: Vec<i64> = ax.bounds.iter().map(|x| ((x * (fi.frac as f64).exp2()).ceil()).clamp(-(2f64.powi(62)), 2f64.powi(62)) as i64).collect();
                let _ = writeln!(data, "/* {name}: breakpoints in {}, values in {} */", fi.q(), fo.q());
                if !bounds.is_empty() {
                    let _ = writeln!(data, "static const int64_t {t}_B[{}] = {{ {} }};", bounds.len(), ints(bounds.clone()));
                }
                let _ = writeln!(data, "static const int64_t {t}_T[{n}] = {{ {} }};", ints(table.iter().map(|v| fo.wide(*v)).collect()));
                let linear = matches!(ax.kind, AxisKind::LinearClip | AxisKind::LinearExtrap);
                if linear {
                    let slopes: Vec<(i64, i32)> = (0..n - 1).map(|j| coefficient((table[j + 1] - table[j]) / (breakpoints[j + 1] - breakpoints[j]))).collect();
                    let _ = writeln!(data, "static const int64_t {t}_P[{n}] = {{ {} }};", ints(breakpoints.iter().map(|v| fi.wide(*v)).collect()));
                    let _ = writeln!(data, "static const int64_t {t}_Q[{}] = {{ {} }};", n - 1, ints(slopes.iter().map(|q| q.0).collect()));
                    let _ = writeln!(data, "static const int {t}_F[{}] = {{ {} }};", n - 1, ints(slopes.iter().map(|q| (fo.frac - fi.frac - q.1) as i64).collect()));
                }
                let seg = |j: &str| sat(&format!("nm_fx_add({t}_T[{j}], nm_fx_mul(fv - {t}_P[{j}], {t}_Q[{j}], {t}_F[{j}]))"), fo);
                for k in 0..w {
                    let region = if bounds.is_empty() { String::new() } else { format!(" while (r < {}u && fv >= {t}_B[r]) ++r;", ax.bounds.len()) };
                    let value = match ax.kind {
                        AxisKind::LinearClip => format!("r == 0u ? {} : (r == {n}u ? {} : {})", sat(&format!("{t}_T[0]"), fo), sat(&format!("{t}_T[{}]", n - 1), fo), seg("r - 1u")),
                        AxisKind::LinearExtrap => seg("r"),
                        AxisKind::Nearest | AxisKind::Previous => sat(&format!("{t}_T[r]"), fo),
                    };
                    let x_used = if linear || !bounds.is_empty() { "" } else { " (void)fv;" };
                    line(format!("{{ const int64_t fv = {}; unsigned r = 0u;{region}{x_used} {} = {value}; }}", el(a, k), s(k)));
                }
            }
            BlockKind::Lookup2d { row_breakpoints, col_breakpoints, table, interp, extrap } => {
                // per axis: the region among its bounds, then the two indices and a weight in Q30
                // ((x - breakpoint) times the inverse of the segment's length, a coefficient); then
                // the value between the columns in both rows, and between the rows
                let t = format!("{prefix}_L{o}");
                let nc = col_breakpoints.len();
                let ints = |v: &[i64]| v.iter().map(|x| format!("{x}")).collect::<Vec<_>>().join(", ");
                let mut axis = |tag: &str, bp: &[f64], a: &Inp, what: &str| -> Result<(String, String, String), String> {
                    let ax = Axis::new(bp, *interp, *extrap, what).map_err(|e| format!("{name}: {e}"))?;
                    let fi = a.format;
                    let n = bp.len();
                    let bounds: Vec<i64> = ax.bounds.iter().map(|x| ((x * (fi.frac as f64).exp2()).ceil()).clamp(-(2f64.powi(62)), 2f64.powi(62)) as i64).collect();
                    if !bounds.is_empty() {
                        let _ = writeln!(data, "static const int64_t {t}_B{tag}[{}] = {{ {} }};", bounds.len(), ints(&bounds));
                    }
                    let linear = matches!(ax.kind, AxisKind::LinearClip | AxisKind::LinearExtrap);
                    if linear {
                        let inv: Vec<(i64, i32)> = bp.windows(2).map(|w| coefficient(1.0 / (w[1] - w[0]))).collect();
                        let _ = writeln!(data, "static const int64_t {t}_P{tag}[{n}] = {{ {} }};", ints(&bp.iter().map(|v| fi.wide(*v)).collect::<Vec<_>>()));
                        let _ = writeln!(data, "static const int64_t {t}_I{tag}[{}] = {{ {} }};", n - 1, ints(&inv.iter().map(|q| q.0).collect::<Vec<_>>()));
                        let _ = writeln!(data, "static const int {t}_F{tag}[{}] = {{ {} }};", n - 1, ints(&inv.iter().map(|q| (30 - fi.frac - q.1) as i64).collect::<Vec<_>>()));
                    }
                    let v = |x: &str| format!("q{x}{}", tag.to_lowercase());
                    let (r, j0, j1, wt, fv) = (v("r"), v("j0"), v("j1"), v("w"), v("x"));
                    let region = if bounds.is_empty() { String::new() } else { format!("while ({r} < {}u && {fv} >= {t}_B{tag}[{r}]) ++{r}; ", bounds.len()) };
                    let weight = |j: &str| format!("{wt} = nm_fx_clamp(nm_fx_mul({fv} - {t}_P{tag}[{j}], {t}_I{tag}[{j}], {t}_F{tag}[{j}]), -70368744177664, 70368744177664);");
                    let pick = match ax.kind {
                        AxisKind::LinearClip => format!(
                            "if ({r} == 0u) {{ {j0} = {j1} = 0u; {wt} = 0; }} else if ({r} == {n}u) {{ {j0} = {j1} = {}u; {wt} = 0; }} else {{ {j0} = {r} - 1u; {j1} = {r}; {} }}",
                            n - 1,
                            weight(&j0)
                        ),
                        AxisKind::LinearExtrap => format!("{j0} = {r}; {j1} = {r} + 1u; {}", weight(&j0)),
                        AxisKind::Nearest | AxisKind::Previous => format!("{j0} = {j1} = {r}; {wt} = 0;"),
                    };
                    let unused = if linear || !bounds.is_empty() { "" } else { " (void)" };
                    let unused = if unused.is_empty() { String::new() } else { format!("{unused}{fv};") };
                    Ok((format!("unsigned {r} = 0u, {j0}, {j1}; int64_t {wt};"), format!("{region}{pick}{unused}"), fv))
                };
                let (ar, ac) = (&ins[0], &ins[1]);
                let (decl_r, code_r, xr) = axis("R", row_breakpoints, ar, "row breakpoints")?;
                let (decl_c, code_c, xc) = axis("C", col_breakpoints, ac, "column breakpoints")?;
                let flat: Vec<i64> = table.iter().flat_map(|row| row.iter().map(|v| fo.wide(*v))).collect();
                let _ = writeln!(data, "/* {name}: rows in {}, columns in {}, values in {} */", ar.format.q(), ac.format.q(), fo.q());
                let _ = writeln!(data, "static const int64_t {t}_T[{}] = {{ {} }};", flat.len(), ints(&flat));
                let at = |r: &str, cc: &str| format!("{t}_T[{r} * {nc}u + {cc}]");
                let between = |a: String, bb: String, w: &str| format!("nm_fx_add({a}, nm_fx_mul({w}, nm_fx_clamp({bb} - {a}, -2147483647 - 1, 2147483647), -30))");
                for k in 0..w {
                    let v0 = between(at("qj0r", "qj0c"), at("qj0r", "qj1c"), "qwc");
                    let v1 = between(at("qj1r", "qj0c"), at("qj1r", "qj1c"), "qwc");
                    line(format!(
                        "{{ const int64_t {xr} = {}, {xc} = {}; {decl_r} {decl_c} int64_t qv0, qv1; {code_r} {code_c} qv0 = {v0}; qv1 = {v1}; {} = {}; }}",
                        el(ar, k),
                        el(ac, k),
                        s(k),
                        sat(&between("qv0".into(), "qv1".into(), "qwr"), fo)
                    ));
                }
            }
            BlockKind::UnitDelay { x0, .. } if bus.is_some() => {
                // a nonvirtual bus: its state is a struct of raw values
                let (ty, paths, _) = bus.as_ref().expect("a bus");
                let a = &ins[0];
                let q = raw_type(&mut types, ty, paths);
                let d = format!("{prefix}_D{o}");
                let _ = writeln!(data, "static {q} {d};  /* {name}: its state */");
                let reads: Vec<String> = paths.iter().enumerate().map(|(k, p)| format!("{} = {d}.{};", s(k), member(p))).collect();
                line(format!("if (@HIT@) {{ {} }}", reads.join(" ")));
                for (k, p) in paths.iter().enumerate() {
                    let _ = write!(update, "{d}.{} = ({}){}; ", member(p), c_int(widest.get(ty).map_or(32, |v| v[k])), sat(&conv(el(a, k), a.at(k), fok(k)), fok(k)));
                    struct_init.push((format!("{d}.{}", member(p)), fok(k).raw(x0.get(k))));
                    out_init.push((o + k, fok(k).raw(x0.get(k))));
                }
                update.push('\n');
            }
            BlockKind::UnitDelay { x0, .. } => {
                let a = &ins[0];
                for k in 0..w {
                    line(format!("if (@HIT@) {} = (int32_t){xv}[{}];", s(k), states + k));
                    let _ = writeln!(update, "{xv}[{}] = {};", states + k, sat(&conv(el(a, k), a.at(k), fok(k)), fok(k)));
                    init.push((states + k, fok(k).raw(x0.get(k))));
                    out_init.push((o + k, fok(k).raw(x0.get(k))));
                }
                states += w;
            }
            BlockKind::Zoh { .. } => {
                let a = &ins[0];
                for k in 0..w {
                    line(format!("if (@HIT@) {} = {};", s(k), sat(&conv(el(a, k), a.at(k), fok(k)), fok(k))));
                }
            }
            BlockKind::DiscreteIntegrator { k: g, x0, .. } => {
                // the state keeps 16 more fraction bits than the output
                let a = &ins[0];
                let fs = fo.frac + 16;
                let ts = c.sample_time[i].unwrap_or(model.dt);
                let (kq, fk) = if options.tuning { (0, coefficient_room(g * ts)) } else { coefficient(g * ts) };
                let kq = if options.tuning { param(&b.id, "k", None, *g, ts * (fk as f64).exp2(), false, i32_lo, i32_hi) } else { kq.to_string() };
                for k in 0..w {
                    line(format!("if (@HIT@) {} = {};", s(k), sat(&format!("nm_fx_shift({xv}[{}], -16)", states + k), fo)));
                    let _ = writeln!(
                        update,
                        "{xv}[{st}] = nm_fx_clamp(nm_fx_add({xv}[{st}], nm_fx_mul({}, {kq}, {})), {}, {});  /* k ts = {kq} / 2^{fk} */",
                        el(a, k),
                        fs - a.format.frac - fk,
                        fo.raw_min() * 65536,
                        fo.raw_max() * 65536,
                        st = states + k
                    );
                    out_init.push((o + k, fok(k).raw(x0.get(k))));
                    init.push((states + k, ((x0.get(k) * (fs as f64).exp2()).round() as i64).clamp(fo.raw_min() * 65536, fo.raw_max() * 65536)));
                }
                states += w;
            }
            BlockKind::DiscreteTf { num, den, .. } => {
                // y[k] = b0 u[k] + b1 u[k-1] + … - a1 y[k-1] - …; past inputs in the input's
                // format, past outputs and the sum with 16 more fraction bits
                let a = &ins[0];
                let ss = tf_to_ss(num, den).map_err(|e| format!("{name}: {e}"))?;
                let n = ss.n();
                let d: Vec<f64> = den.iter().copied().skip_while(|v| *v == 0.0).collect();
                let nm: Vec<f64> = num.iter().copied().skip_while(|v| *v == 0.0).collect();
                let an: Vec<f64> = d.iter().map(|v| v / d[0]).collect();
                let mut bn = vec![0.0; n + 1 - nm.len()];
                bn.extend(nm.iter().map(|v| v / d[0]));
                let fa = fo.frac + 16;
                let (uh, yh, cur) = (states, states + n, states + 2 * n);
                // with live tuning every coefficient the realization uses is a parameter, with
                // room for 16 times its value: num[k] / den[lead] and -den[lead + j] / den[lead]
                let layout = crate::codegen::TfLayout::new(num, den).ok_or_else(|| format!("{name}: the transfer function is improper"))?;
                let field = |key: &str, len: usize, k: usize| format!("{}{PATH_SEP}{key}{}", b.id, if len > 1 { format!("[{k}]") } else { String::new() });
                let tuned = |value: f64, key: &str, len: usize, k: usize, sign: f64| -> (String, i32) {
                    let f = coefficient_room(value);
                    let mut params = params.borrow_mut();
                    let over = Some(field("den", den.len(), layout.lead));
                    params.push(FxParam { field: field(key, len, k), over, scale: sign * (f as f64).exp2(), up: false, lo: i32_lo, hi: i32_hi });
                    (format!("{kv}[{}]", params.len() - 1), f)
                };
                let mut terms = Vec::new();
                for (j, bj) in bn.iter().enumerate() {
                    let at = layout.num_at(j);
                    if *bj == 0.0 && !(options.tuning && at.is_some()) {
                        continue;
                    }
                    let (q, f) = match at.filter(|_| options.tuning) {
                        Some(k) => tuned(*bj, "num", num.len(), k, 1.0),
                        None => {
                            let (q, f) = coefficient(*bj);
                            (q.to_string(), f)
                        }
                    };
                    let x = if j == 0 { el(a, 0) } else { format!("{xv}[{}]", uh + j - 1) };
                    terms.push(format!("nm_fx_mul({x}, {q}, {})", fa - a.format.frac - f));
                }
                for (j, aj) in an.iter().enumerate().skip(1) {
                    if *aj == 0.0 && !options.tuning {
                        continue;
                    }
                    let (q, f) = if options.tuning {
                        tuned(-aj, "den", den.len(), layout.lead + j, -1.0)
                    } else {
                        let (q, f) = coefficient(-aj);
                        (q.to_string(), f)
                    };
                    terms.push(format!("nm_fx_mul({xv}[{}], {q}, {})", yh + j - 1, -f));
                }
                let sum = terms.iter().skip(1).fold(terms.first().cloned().unwrap_or("0".into()), |e, t| format!("nm_fx_add({e}, {t})"));
                line(format!(
                    "if (@HIT@) {{ {xv}[{cur}] = nm_fx_clamp({sum}, {}, {}); {} = {}; }}",
                    fo.raw_min() * 65536,
                    fo.raw_max() * 65536,
                    s(0),
                    sat(&format!("nm_fx_shift({xv}[{cur}], -16)"), fo)
                ));
                for j in (1..n).rev() {
                    let _ = write!(update, "{xv}[{}] = {xv}[{}]; {xv}[{}] = {xv}[{}]; ", uh + j, uh + j - 1, yh + j, yh + j - 1);
                }
                if n > 0 {
                    let _ = writeln!(update, "{xv}[{uh}] = {}; {xv}[{yh}] = {xv}[{cur}];", el(a, 0));
                }
                states += 2 * n + 1;
            }
            _ => unreachable!("checked above"),
        }
        blocks.push(FxBlock {
            id: b.id.clone(),
            name,
            width: w,
            slot: o,
            formats: fos.clone(),
            div: div[i],
            off: doff[i],
            port_in,
            port_out,
            out,
            update,
            init,
            bus: c.outs[i].first().is_some_and(|&sg| c.bus[sg].as_ref().is_some_and(|b| b.nonvirtual)),
            struct_init,
            out_init,
        });
    }

    // the ports with a nonvirtual bus: conversions between the model's struct and raw values
    let mut bus_ports = Vec::new();
    let mut bus_c = String::new();
    for b in &blocks {
        let (input, port) = match (b.port_in, b.port_out) {
            (Some(k), _) => (true, k + 1),
            (None, Some(k)) => (false, k + 1),
            _ => continue,
        };
        let Some((ty, paths, types)) = bus_of(index[b.id.as_str()])? else { continue };
        let function = format!("{prefix}_{}{port}", if input { "in" } else { "out" });
        // its formats, one per element
        let qs: Vec<String> = b.formats.iter().map(Format::q).collect();
        let qs = if qs.iter().all(|x| *x == qs[0]) { qs[0].clone() } else { qs.join(", ") };
        if input {
            let _ = writeln!(bus_c, "/* {}: input {port} of `{subsystem}`, the bus {ty} in raw values ({}) */
static void {function}(const {ty} *b)
{{", b.name, qs);
            for (k, (p, f)) in paths.iter().zip(&b.formats).enumerate() {
                let _ = writeln!(bus_c, "    {sv}[{}] = nm_fx_from((double)b->{} * {:e}, {}, {});", b.slot + k, p.trim_start_matches('.'), (f.frac as f64).exp2(), f.raw_min(), f.raw_max());
            }
        } else {
            let _ = writeln!(bus_c, "/* {}: output {port} of `{subsystem}`, the bus {ty} from raw values ({}) */
static void {function}({ty} *b)
{{", b.name, qs);
            for (k, ((p, dt), f)) in paths.iter().zip(&types).zip(&b.formats).enumerate() {
                let _ = writeln!(bus_c, "    b->{} = ({})((double){sv}[{}] * {:e});", p.trim_start_matches('.'), dt.c_type(), b.slot + k, f.lsb());
            }
        }
        bus_c.push_str("}\n\n");
        bus_ports.push((b.id.clone(), FxBusPort { input, port, function, bus_type: ty }));
    }

    // the raw structs of the ports with a bus
    let mut port_bus: HashMap<usize, (String, Vec<String>)> = HashMap::new();
    for i in inport_blocks.iter().chain(&outport_blocks) {
        if let Some((ty, paths, _)) = bus_of(*i)? {
            let q = raw_type(&mut types, &ty, &paths);
            port_bus.insert(*i, (q, paths.iter().map(|p| member(p)).collect()));
        }
    }
    // inputs and outputs with their simulated values; the tolerance of an output: its own
    // rounding, and the steps of its format again for every rounding before it, at most 64
    let ports = |ids: &[String], list: &[usize], output: bool| -> Vec<FixedPort> {
        ids.iter()
            .zip(list)
            .map(|(id, i)| {
                let f = format_of[i];
                let rounding = slots.min(64) as f64;
                let k = members.iter().position(|m| index[m.as_str()] == *i).unwrap();
                let range = signals[k].range;
                // outputs that jump: a comparison, a sign, a staircase
                let decides = matches!(
                    c.model.blocks[maker[&c.inputs[*i][0]]].kind,
                    BlockKind::Relational { .. }
                        | BlockKind::Sign
                        | BlockKind::Lookup1d { interp: crate::model::Interp::Nearest | crate::model::Interp::Previous, .. }
                        | BlockKind::Lookup2d { interp: crate::model::Interp::Nearest | crate::model::Interp::Previous, .. }
                );
                let tol = |f: Format, range: (f64, f64)| if output { f.lsb() * (1.0 + rounding) + (range.1 - range.0).abs() * (2.0f64).powi(-(min_word as i32) + 4) } else { 0.0 };
                let w = c.width(*i);
                // each element of a bus with its own format and range
                let (formats, tolerances): (Vec<Format>, Vec<f64>) = match signals[k].elements.as_slice() {
                    [] => (vec![f; w], vec![tol(f, range); w]),
                    elements => elements.iter().map(|(_, r, f)| (*f, tol(*f, *r))).unzip(),
                };
                FixedPort {
                    name: c_ident(id),
                    width: w,
                    format: f,
                    values: series[i].clone(),
                    tolerance: tolerances.iter().copied().fold(0.0, f64::max),
                    formats,
                    tolerances,
                    flips: (output && decides).then(|| (steps / 200).max(1)),
                    bus: port_bus.get(i).cloned(),
                }
            })
            .collect()
    };
    let inputs = ports(&in_ids, &inport_blocks, false);
    let outputs = ports(&out_ids, &outport_blocks, true);
    Ok(FixedPlan { subsystem: subsystem.to_string(), prefix, word, signals, inputs, outputs, steps, blocks, slots, states, data, params: params.into_inner(), mirror: options.tuning, bus_ports, bus_c, types })
}

impl FixedPlan {
    /// The C of a block's output, with `hit` for its sample hit.
    fn block_out(&self, b: &FxBlock, hit: &str) -> String {
        b.out.replace("@HIT@", hit)
    }

    /// The static data: signals, states, tunable parameters and tables.
    fn data_c(&self) -> String {
        format!("{}{}", self.types, self.state_c())
    }

    /// [`FixedPlan::data_c`] without the typedefs (the stand-alone code has them in its header).
    fn state_c(&self) -> String {
        let p = &self.prefix;
        let k = if self.params.is_empty() { String::new() } else { format!("static int32_t {p}_K[{}];  /* its parameters, raw: see params_changed() */\n", self.params.len()) };
        format!(
            "static int32_t {p}_S[{}];  /* {}: raw values of its signals */\nstatic int64_t {p}_X[{}];  /* its states */\n{k}{}",
            self.slots.max(1),
            self.subsystem,
            self.states.max(1),
            self.data
        )
    }

    /// Statements that set the raw parameters from the parameter struct of model `name`.
    fn params_c(&self, name: &str) -> String {
        let p = &self.prefix;
        self.params
            .iter()
            .enumerate()
            .map(|(k, q)| {
                let over = q.over.as_ref().map(|f| format!(" / (double){name}_P.{f}")).unwrap_or_default();
                format!("    {p}_K[{k}] = nm_fx_from{}((double){name}_P.{}{over} * {:e}, {}, {});\n", if q.up { "_up" } else { "" }, q.field, q.scale, q.lo, q.hi)
            })
            .collect()
    }

    /// The statements that start the states again.
    fn init_c(&self, indent: &str) -> String {
        let p = &self.prefix;
        let mut s = format!("{indent}{{ unsigned k; for (k = 0u; k < {}u; ++k) {p}_S[k] = 0; for (k = 0u; k < {}u; ++k) {p}_X[k] = 0; }}\n", self.slots.max(1), self.states.max(1));
        for b in &self.blocks {
            for (k, v) in &b.init {
                let _ = writeln!(s, "{indent}{p}_X[{k}] = {v};");
            }
            // held outputs before the first sample hit
            for (k, v) in &b.out_init {
                let _ = writeln!(s, "{indent}{p}_S[{k}] = {v};");
            }
            for (m, v) in &b.struct_init {
                let _ = writeln!(s, "{indent}{m} = {v};");
            }
        }
        s
    }

    /// The header comment: the format of every signal.
    fn formats_comment(&self, margin: Option<f64>) -> String {
        let mut h = format!("/* `{}` in fixed point, {}-bit words; a value is raw / 2^frac. Formats from a simulation of the model", self.subsystem, self.word);
        if let Some(m) = margin {
            let _ = write!(h, " (ranges widened by {m})");
        }
        h.push_str(":\n");
        for s in &self.signals {
            if s.elements.is_empty() {
                let _ = writeln!(h, " *   {:<24} {:<8} logged {} .. {}", s.name, s.format.q(), s.range.0, s.range.1);
            }
            // a bus: each element in its own format
            for (n, r, f) in &s.elements {
                let _ = writeln!(h, " *   {:<24} {:<8} logged {} .. {}", n, f.q(), r.0, r.1);
            }
        }
        h.push_str(" */\n");
        h
    }
}

/// Fixed-point C for the subsystem `subsystem` (a block at the top of the model), with ranges
/// from a simulation of the whole model, as its own files with a replay test.
pub fn generate_fixed(model: &Model, subsystem: &str, options: &FixedOptions) -> Result<FixedCode, String> {
    // on its own there is no parameter struct to tune
    let plan = plan_fixed(model, subsystem, &FixedOptions { tuning: false, ..options.clone() })?;
    let prefix = plan.prefix.clone();
    let up = prefix.to_uppercase();
    let mut h = format!("/* Generated by Numera from model `{}`.\n", model.name);
    h.push_str(&plan.formats_comment(Some(options.margin))[2..]);
    let _ = writeln!(h, "#ifndef {up}_H\n#define {up}_H\n\n#include <stdint.h>\n");
    let field = |p: &FixedPort| match &p.bus {
        Some((q, _)) => format!("{q} {};", p.name),
        None if p.width == 1 => format!("int32_t {};", p.name),
        None => format!("int32_t {}[{}];", p.name, p.width),
    };
    h.push_str(&plan.types);
    if !plan.types.is_empty() {
        h.push('\n');
    }
    for (what, list) in [("in", &plan.inputs), ("out", &plan.outputs)] {
        let _ = writeln!(h, "typedef struct {{");
        for p in list.iter() {
            let qs: Vec<String> = p.formats.iter().map(Format::q).collect();
            let q = if qs.iter().all(|x| *x == qs[0]) { qs[0].clone() } else { qs.join(", ") };
            let _ = writeln!(h, "    {}  /* {q} */", field(p));
        }
        if list.is_empty() {
            let _ = writeln!(h, "    int32_t unused;");
        }
        let _ = writeln!(h, "}} {prefix}_{what}_t;\n");
        for p in list.iter() {
            match &p.bus {
                // a bus: the fraction bits of each member
                Some((_, members)) => {
                    for (m, f) in members.iter().zip(&p.formats) {
                        let _ = writeln!(h, "#define {up}_{}_{}_{}_FRAC {}", what.to_uppercase(), p.name.to_uppercase(), m.to_uppercase(), f.frac);
                    }
                }
                None => {
                    let _ = writeln!(h, "#define {up}_{}_{}_FRAC {}", what.to_uppercase(), p.name.to_uppercase(), p.format.frac);
                }
            }
        }
    }
    let _ = writeln!(h, "\nextern {prefix}_in_t {prefix}_U;\nextern {prefix}_out_t {prefix}_Y;\n\nvoid {prefix}_init(void);\nvoid {prefix}_step(void);\n\n#endif");

    // the step: counters for the sample hits of the slower blocks
    // (one for each rate and offset, which starts so that it reaches 0 at the first hit)
    let rates: BTreeSet<(u64, u64)> = plan.blocks.iter().map(|b| (b.div, b.off)).filter(|r| r.0 > 1).collect();
    let counter = |d: u64, off: u64| if off > 0 { format!("{prefix}_R{d}_{off}") } else { format!("{prefix}_R{d}") };
    let hit = |b: &FxBlock| if b.div > 1 { format!("{} == 0u", counter(b.div, b.off)) } else { "1".to_string() };
    let elem = |name: &str, w: usize, k: usize| if w == 1 { name.to_string() } else { format!("{name}[{k}]") };
    // an element of a port: by its member for a bus
    let pelem = |p: &FixedPort, k: usize| match &p.bus {
        Some((_, members)) => format!("{}.{}", p.name, members[k]),
        None => elem(&p.name, p.width, k),
    };
    let mut step = String::new();
    let mut update = String::new();
    for b in &plan.blocks {
        let mut out = plan.block_out(b, &hit(b));
        if let Some(p) = b.port_in {
            let port = &plan.inputs[p];
            for k in 0..b.width {
                let _ = writeln!(out, "{prefix}_S[{}] = {prefix}_U.{};", b.slot + k, pelem(port, k));
            }
        }
        if let Some(p) = b.port_out {
            let port = &plan.outputs[p];
            for k in 0..b.width {
                let _ = writeln!(out, "{prefix}_Y.{} = {prefix}_S[{}];", pelem(port, k), b.slot + k);
            }
        }
        for l in out.lines() {
            let _ = writeln!(step, "    {l}");
        }
        if !b.update.is_empty() {
            let _ = writeln!(update, "    if ({}) {{  /* {} */", hit(b), b.name);
            for l in b.update.lines() {
                let _ = writeln!(update, "        {l}");
            }
            let _ = writeln!(update, "    }}");
        }
    }
    for (d, off) in &rates {
        let r = counter(*d, *off);
        let _ = writeln!(update, "    if (++{r} == {d}u) {r} = 0u;");
    }
    let counters: String = rates
        .iter()
        .map(|(d, off)| {
            let from = if *off > 0 { format!(", from step {off}") } else { String::new() };
            format!("static uint32_t {};  /* steps since the last sample of the blocks every {d} steps{from} */\n", counter(*d, *off))
        })
        .collect();
    let counters_init: String = rates.iter().map(|(d, off)| format!("    {} = {}u;\n", counter(*d, *off), (d - off) % d)).collect();
    let body = format!(
        "{prefix}_in_t {prefix}_U;\n{prefix}_out_t {prefix}_Y;\n{}{counters}\n@HELPERS@void {prefix}_init(void)\n{{\n{}{counters_init}}}\n\nvoid {prefix}_step(void)\n{{\n{step}    /* the states for the next step */\n{update}}}\n",
        plan.state_c(),
        plan.init_c("    ")
    );
    let cfile = format!(
        "/* Generated by Numera: subsystem `{subsystem}` in fixed point, integers only. See {prefix}.h. */\n#include \"{prefix}.h\"\n\n{}",
        body.replace("@HELPERS@", &used_helpers(&body))
    );

    // the test: the simulated inputs in, the outputs against the simulation
    let mut t = format!(
        "/* Generated by Numera: replays the simulation of `{}` through the fixed-point code of `{subsystem}`. */\n#include \"{prefix}.h\"\n#include <math.h>\n#include <stdio.h>\n\n#define STEPS {}\n",
        model.name, plan.steps
    );
    for p in &plan.inputs {
        let raws: Vec<String> = p.values.iter().enumerate().map(|(n, x)| p.formats[n % p.width].raw(*x).to_string()).collect();
        let _ = writeln!(t, "static const int32_t in_{}[STEPS * {}] = {{ {} }};", p.name, p.width, raws.join(", "));
    }
    for p in &plan.outputs {
        let vals: Vec<String> = p.values.iter().map(|x| format!("{x:e}")).collect();
        let _ = writeln!(t, "static const double out_{}[STEPS * {}] = {{ {} }};", p.name, p.width, vals.join(", "));
    }
    let _ = writeln!(t, "\nint main(void)\n{{\n    int k, bad = 0;");
    for p in &plan.outputs {
        let _ = writeln!(t, "    double err_{0} = 0.0;\n    int flips_{0} = 0;", p.name);
    }
    let _ = writeln!(t, "    {prefix}_init();\n    for (k = 0; k < STEPS; ++k) {{");
    for p in &plan.inputs {
        for j in 0..p.width {
            let _ = writeln!(t, "        {prefix}_U.{} = in_{}[k * {} + {j}];", pelem(p, j), p.name, p.width);
        }
    }
    let _ = writeln!(t, "        {prefix}_step();");
    for p in &plan.outputs {
        for j in 0..p.width {
            let _ = writeln!(
                t,
                "        {{ const double e = fabs(ldexp((double){prefix}_Y.{}, -({})) - out_{n}[k * {} + {j}]); if (e > {tol:e}) ++flips_{n}; else if (e > err_{n}) err_{n} = e; }}",
                pelem(p, j),
                p.formats[j].frac,
                p.width,
                n = p.name,
                tol = p.tolerances[j]
            );
        }
    }
    let _ = writeln!(t, "    }}");
    for p in &plan.outputs {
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
        signals: plan.signals,
        inputs: plan.inputs,
        outputs: plan.outputs,
    })
}

/// The subsystems of a model with `fixed_point` set, as the C generator of the whole model uses
/// them: each block of such a subsystem gets the integer code of its plan instead of its
/// floating-point code.
///
/// The version of the code (for live tuning) must not change with the values of the parameters,
/// but the formats do, as they come from a simulation. So the version is that of the same code
/// with the *shape* of the fixed-point code ([`FixedCodegen::shape`]): which blocks are in which
/// subsystem, without formats; it needs no simulation.
pub(crate) struct FixedCodegen {
    plans: Vec<FixedPlan>,
    /// Flattened block id: plan and block.
    by_id: HashMap<String, (usize, usize)>,
    /// The subsystems and the flattened ids of their blocks.
    members: Vec<(String, Vec<String>)>,
    /// Only the shape (for the version).
    shape: bool,
    /// The model's C converts the ports with a nonvirtual bus with [`FixedCodegen::bus_port_c`]:
    /// `output` then leaves their numbers out ([`FixedCodegen::use_bus_ports`]).
    bus_ports_on: bool,
}

/// The subsystems of a model with `fixed_point` set, with the flattened ids of their blocks.
/// A fixed-point subsystem: its id, its setting and the flattened ids of its blocks.
type Members<'a> = (String, &'a FixedPoint, Vec<String>);

fn fixed_members(model: &Model) -> Result<Vec<Members<'_>>, String> {
    // fixed point set on a subsystem further down
    fn nested(blocks: &[Block], top: bool) -> Option<String> {
        blocks.iter().find_map(|b| match &b.kind {
            BlockKind::Subsystem { fixed_point: Some(_), .. } if !top => Some(b.id.clone()),
            BlockKind::Subsystem { blocks, .. } => nested(blocks, false),
            _ => None,
        })
    }
    if let Some(id) = nested(&model.blocks, true) {
        return Err(format!("{id}: fixed point is set on a subsystem at the top of the model"));
    }
    let subs: Vec<(&str, &FixedPoint)> = model
        .blocks
        .iter()
        .filter_map(|b| match &b.kind {
            BlockKind::Subsystem { fixed_point: Some(fx), .. } => Some((b.id.as_str(), fx)),
            _ => None,
        })
        .collect();
    if subs.is_empty() {
        return Ok(Vec::new());
    }
    let flat = flatten(model)?;
    Ok(subs
        .into_iter()
        .map(|(id, fx)| {
            let pre = format!("{id}{PATH_SEP}");
            (id.to_string(), fx, flat.blocks.iter().filter(|b| b.id.starts_with(&pre) && !sink(&b.kind)).map(|b| b.id.clone()).collect())
        })
        .collect())
}

impl FixedCodegen {
    pub fn new(model: &Model) -> Result<FixedCodegen, String> {
        let tuning = model.target.as_ref().is_some_and(|t| t.tuning);
        let members = fixed_members(model)?;
        let mut plans = Vec::new();
        for (id, fx, _) in &members {
            plans.push(plan_fixed(model, id, &FixedOptions::of(fx, tuning)).map_err(|e| format!("{id} (fixed point): {e}"))?);
        }
        let by_id = plans.iter().enumerate().flat_map(|(p, plan)| plan.blocks.iter().enumerate().map(move |(k, b)| (b.id.clone(), (p, k)))).collect();
        Ok(FixedCodegen { plans, by_id, members: members.into_iter().map(|(id, _, m)| (id, m)).collect(), shape: false, bus_ports_on: false })
    }

    /// Only the shape of the fixed-point code of `model`, for the version of its code.
    pub fn shape(model: &Model) -> Result<FixedCodegen, String> {
        let members = fixed_members(model)?.into_iter().map(|(id, _, m)| (id, m)).collect();
        Ok(FixedCodegen { plans: Vec::new(), by_id: HashMap::new(), members, shape: true, bus_ports_on: false })
    }

    /// The shape of this code: see [`FixedCodegen::shape`]. `None` when it is a shape already
    /// or there is no fixed-point code.
    pub fn shape_of(&self) -> Option<FixedCodegen> {
        (!self.shape && !self.is_empty()).then(|| FixedCodegen { plans: Vec::new(), by_id: HashMap::new(), members: self.members.clone(), shape: true, bus_ports_on: self.bus_ports_on })
    }

    pub fn is_empty(&self) -> bool {
        self.members.is_empty()
    }

    /// Is block `id` (flattened) part of a fixed-point subsystem?
    pub fn contains(&self, id: &str) -> bool {
        if self.shape {
            return self.members.iter().any(|(_, m)| m.iter().any(|x| x == id));
        }
        self.by_id.contains_key(id)
    }

    /// Declarations at file scope: signals, states and tables of every plan.
    pub fn data_c(&self) -> String {
        if self.shape {
            return self.members.iter().map(|(id, _)| format!("/* {id}: fixed point */\n")).collect();
        }
        self.plans.iter().map(|p| format!("{}{}", p.formats_comment(None), p.data_c())).collect()
    }

    /// Statements of the init function.
    pub fn init_c(&self) -> String {
        self.plans.iter().map(|p| p.init_c("    ")).collect()
    }

    /// The body of `<name>_params_changed()`: the raw parameters from the parameter struct.
    pub fn params_c(&self, name: &str) -> String {
        self.plans.iter().map(|p| p.params_c(name)).collect()
    }

    /// The C of block `id` in the outputs of a step: what runs once per step (`hit` is its
    /// sample hit), and what runs at every evaluation (the value of an outport of the
    /// subsystem, and with live tuning of every block, in its floating-point signal, which
    /// `y_out(k)` names). `u_in(k)` is the floating-point value of element k of an inport's input.
    pub fn output(&self, id: &str, hit: &str, u_in: &dyn Fn(usize) -> String, y_out: &dyn Fn(usize) -> String) -> Option<(String, String)> {
        if self.shape {
            return self.contains(id).then(|| (format!("/* {id}: fixed point */\n"), String::new()));
        }
        let &(p, k) = self.by_id.get(id)?;
        let plan = &self.plans[p];
        let b = &plan.blocks[k];
        let mut once = plan.block_out(b, hit);
        // a port with a nonvirtual bus goes through its function instead
        let by_function = self.bus_ports_on && plan.bus_ports.iter().any(|(x, _)| *x == b.id);
        if b.port_in.is_some() && !by_function {
            for (k, f) in b.formats.iter().enumerate() {
                let _ = writeln!(once, "{}_S[{}] = nm_fx_from((double){} * {:e}, {}, {});", plan.prefix, b.slot + k, u_in(k), (f.frac as f64).exp2(), f.raw_min(), f.raw_max());
            }
        }
        let mut always = String::new();
        // (live tuning watches every signal, so they are still written then)
        if (b.port_out.is_some() && !by_function) || plan.mirror || (b.bus && !by_function) {
            for (k, f) in b.formats.iter().enumerate() {
                let _ = writeln!(always, "{} = (real_t)((double){}_S[{}] * {:e});", y_out(k), plan.prefix, b.slot + k, f.lsb());
            }
        }
        Some((once, always))
    }

    /// The port of a fixed-point subsystem that block `id` (flattened) is, when it carries a
    /// nonvirtual bus: the function that converts it.
    pub fn bus_port(&self, id: &str) -> Option<&FxBusPort> {
        self.plans.iter().flat_map(|p| &p.bus_ports).find(|(b, _)| b == id).map(|(_, f)| f)
    }

    /// From now on the model's C converts the ports with a nonvirtual bus by their functions
    /// ([`FixedCodegen::bus_port_c`]): [`FixedCodegen::output`] no longer converts an input's
    /// numbers or writes an output's numbers into y for them (with live tuning it still writes
    /// them, as it watches every signal). An input's function only sets raw values, so it can
    /// be called in the model's init too, after [`FixedCodegen::init_c`] (which clears them).
    pub fn use_bus_ports(&mut self) {
        self.bus_ports_on = true;
    }

    /// The C functions of [`FixedCodegen::bus_port`], after [`FixedCodegen::data_c`] and the
    /// model's bus types; only for a model that calls them all (they are static).
    pub fn bus_port_c(&self) -> String {
        self.plans.iter().map(|p| p.bus_c.as_str()).collect()
    }

    /// The C of block `id` at its sample hits, after the outputs of a step.
    pub fn update(&self, id: &str) -> Option<String> {
        if self.shape {
            return self.contains(id).then(String::new);
        }
        let &(p, k) = self.by_id.get(id)?;
        Some(self.plans[p].blocks[k].update.clone())
    }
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

    /// A bus through a fixed-point subsystem: its delay keeps a struct of raw values, and the
    /// ports convert the model's struct directly (`bus_port_c`, which codegen.rs's hook calls).
    #[test]
    fn buses_are_structs_of_raw_values_at_the_ports_and_in_the_state() {
        let model = crate::parse_model(
            r#"{"name":"busq","dt":0.01,"t_end":1,"solver":"rk4",
            "bus_types":{"Pair":[{"name":"a"},{"name":"n","type":"int8"}]},
            "blocks":[{"id":"s","type":"sine","frequency":0.5,"amplitude":3},{"id":"r","type":"ramp","slope":20},
            {"id":"bc","type":"bus_creator","inputs":2,"bus_type":"Pair","nonvirtual":true},
            {"id":"fx","type":"subsystem","fixed_point":{"word":16},"blocks":[
              {"id":"u","type":"inport"},{"id":"d","type":"unit_delay","x0":[0.5,2]},{"id":"y","type":"outport"}],
             "connections":[["u","d"],["d","y"]]},
            {"id":"sel","type":"bus_selector","select":["a","n"]},{"id":"oa","type":"outport"},{"id":"on","type":"outport"}],
            "connections":[["s","bc:1"],["r","bc:2"],["bc","fx"],["fx","sel"],["sel:1","oa"],["sel:2","on"]]}"#,
        )
        .unwrap();
        let fx = FixedCodegen::new(&model).unwrap();
        let input = fx.bus_port(&format!("fx{PATH_SEP}u")).unwrap();
        assert_eq!(input, &FxBusPort { input: true, port: 1, function: "fx_fx_in1".into(), bus_type: "Pair".into() });
        let output = fx.bus_port(&format!("fx{PATH_SEP}y")).unwrap();
        assert_eq!((output.input, output.port, output.function.as_str()), (false, 1, "fx_fx_out1"));
        assert!(fx.bus_port(&format!("fx{PATH_SEP}d")).is_none());
        let data = fx.data_c();
        assert!(data.contains("} fx_fx_Pair_q;") && data.contains("static fx_fx_Pair_q fx_fx_D"), "{data}");
        // x0 [0.5, 2], each element in its own format: `a` in Q2.13 (the sine reaches 3), the
        // int8 `n` in whole numbers, in a member of its own width
        assert!(fx.init_c().contains(".a = 4096;") && fx.init_c().contains(".n = 2;"), "{}", fx.init_c());
        assert!(data.contains("int16_t a;") && data.contains("int8_t n;"), "{data}");
        // the delay's held output is x0 until its first hit too (slots 2 and 3)
        assert!(fx.init_c().contains("fx_fx_S[2] = 4096;") && fx.init_c().contains("fx_fx_S[3] = 2;"), "{}", fx.init_c());
        // once the model's C uses the functions, the ports' numbers stay out of y
        let (u_in, y_out) = (|k: usize| format!("u{k}"), |k: usize| format!("y[{k}]"));
        let (once, _) = fx.output(&format!("fx{PATH_SEP}u"), "1", &u_in, &y_out).unwrap();
        assert!(once.contains("nm_fx_from((double)u0"), "{once}");
        let (_, always) = fx.output(&format!("fx{PATH_SEP}y"), "1", &u_in, &y_out).unwrap();
        assert!(always.contains("y[0] ="), "{always}");
        let mut fx = fx;
        fx.use_bus_ports();
        let (once, _) = fx.output(&format!("fx{PATH_SEP}u"), "1", &u_in, &y_out).unwrap();
        assert!(!once.contains("nm_fx_from"), "{once}");
        let (_, always) = fx.output(&format!("fx{PATH_SEP}y"), "1", &u_in, &y_out).unwrap();
        assert!(always.is_empty(), "{always}");
        let c = fx.bus_port_c();
        assert!(c.contains("static void fx_fx_in1(const Pair *b)") && c.contains("(double)b->n * "), "{c}");
        assert!(c.contains("static void fx_fx_out1(Pair *b)") && c.contains("b->n = (int8_t)("), "{c}");
        // they compile with the model's C, and a value goes in and comes out again: u, d and y
        // are all Q5.10, in slots 0-1, 2-3 and 4-5
        let Some(cc) = ["cc", "gcc", "clang"].into_iter().find(|c| std::process::Command::new(c).arg("--version").output().is_ok()) else { return };
        let d = std::env::temp_dir().join(format!("numera_busq_{}", std::process::id()));
        crate::generate(&model).unwrap().write_to(&d).unwrap();
        // (with codegen.rs's hook the model's C has the functions already)
        let model_c = std::fs::read_to_string(d.join("busq.c")).unwrap();
        let has = model_c.contains("static void fx_fx_in1(");
        let body = model_c
            + if has { "" } else { &c }
            + "int busq_round_trip(void);\nint busq_round_trip(void)\n{\n    Pair p = { 1.25, 7 }, q = { 0.0, 0 };\n    fx_fx_in1(&p);\n    fx_fx_S[4] = fx_fx_S[0];\n    fx_fx_S[5] = fx_fx_S[1];\n    fx_fx_out1(&q);\n    return q.a == 1.25 && q.n == 7;\n}\n";
        std::fs::write(d.join("busq.c"), body).unwrap();
        std::fs::write(d.join("t.c"), "#include <stdio.h>\nint busq_round_trip(void);\nint main(void) { printf(\"%d\\n\", busq_round_trip()); return 0; }\n").unwrap();
        let out = std::process::Command::new(cc)
            .args(["-std=c99", "-Wall", "-Wextra", "-Werror", "-o"])
            .arg(d.join("t"))
            .arg(d.join("busq.c"))
            .arg(d.join("t.c"))
            .arg("-lm")
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let run = std::process::Command::new(d.join("t")).output().unwrap();
        // (Windows ends the line with \r\n)
        assert_eq!(String::from_utf8_lossy(&run.stdout).trim_end(), "1");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn only_the_helpers_in_use_and_theirs() {
        let h = used_helpers("x = nm_fx_mul(a, b, 3);");
        assert!(h.contains("nm_fx_mul(") && h.contains("nm_fx_shift(") && h.contains("nm_fx_add("));
        assert!(!h.contains("nm_fx_min(") && !h.contains("nm_fx_from("));
        // dependencies first
        assert!(h.find("nm_fx_shift(").unwrap() < h.find("nm_fx_mul(").unwrap());
    }
}
