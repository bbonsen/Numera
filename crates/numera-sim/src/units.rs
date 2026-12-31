//! Units on signals: a block's `unit` says what its output is (`"V"`, `"m/s"`, `"°C"`), with
//! the language's unit system ([`numera_core::units`]). Units are carried along the
//! connections and checked where signals meet; a model without units is not checked at all.
//!
//! - A block that declares a unit puts out that unit.
//! - Blocks that pass their input on (sum, saturation, switches, delays, abs, min/max, …, and
//!   the inports and outports of subsystems) put out the unit of their inputs, and their data
//!   inputs must fit one another.
//! - An integrator puts out its input times s, a derivative its input per s, a product the
//!   product of its inputs.
//! - Every other block (a gain, a transfer function, a lookup table…) has no unit unless it
//!   declares one: that is how a model converts (a gain declared `K/s` after a power in W).
//!
//! Units fit when they are the same kind of quantity on the same scale: the simulator adds
//! numbers, so km into m is an error (put a gain of 1000 between them), not a conversion.

use crate::model::{split_port, BlockKind, Model};
use numera_core::units::{describe, Dims, Unit};
use std::collections::HashMap;

/// The unit of a signal.
#[derive(Clone, Debug, PartialEq)]
pub struct SigUnit {
    /// As text, as `unit("…")` reads it.
    pub text: String,
    dims: Dims,
    scale: f64,
    /// A temperature on a scale with an offset (°C, °F).
    absolute: bool,
}

impl SigUnit {
    pub fn parse(text: &str) -> Result<SigUnit, String> {
        let u = Unit::parse(text)?;
        Ok(SigUnit::from_unit(&u, text.trim().to_string()))
    }

    fn from_unit(u: &Unit, text: String) -> SigUnit {
        SigUnit { text, dims: u.dims(), scale: u.scale(), absolute: u.is_absolute() }
    }

    /// The same kind of quantity on the same scale.
    pub fn fits(&self, o: &SigUnit) -> bool {
        self.dims == o.dims && ((self.scale / o.scale) - 1.0).abs() < 1e-9 && self.absolute == o.absolute && (!self.absolute || self.text == o.text)
    }

    /// The product with `o` to the power `sign` (1 or -1); none for a temperature with an
    /// offset (°C·s is no unit).
    fn times(&self, o: &SigUnit, sign: i8) -> Option<SigUnit> {
        if self.absolute || o.absolute {
            return None;
        }
        let mut dims = self.dims;
        for (d, e) in dims.iter_mut().zip(o.dims) {
            *d += sign * e;
        }
        let scale = self.scale * o.scale.powi(sign as i32);
        let text = if sign > 0 { format!("{}*{}", paren(&self.text), paren(&o.text)) } else { format!("{}/{}", paren(&self.text), paren(&o.text)) };
        // the language's own text when it reads back as one unit (m/s*s → m)
        let text = match Unit::parse(&text) {
            Ok(u) if ((u.scale() / scale) - 1.0).abs() < 1e-9 && u.dims() == dims => if u.is_none() { "1".to_string() } else { u.text() },
            _ => text,
        };
        Some(SigUnit { text, dims, scale, absolute: false })
    }

    /// In words for messages: "a speed (m/s)", "a length in km".
    pub fn what(&self) -> String {
        let d = describe(self.dims);
        let kind = d.split(" (").next().unwrap_or(&d);
        let kind = if kind.starts_with("a quantity") { "a quantity" } else { kind };
        format!("{kind} in {}", self.text)
    }
}

fn paren(t: &str) -> String {
    if t.contains(['*', '/', ' ', '·']) {
        format!("({t})")
    } else {
        t.to_string()
    }
}

/// How a block's output unit follows from its inputs.
enum Rule {
    /// The unit of these inputs (1-based), which must fit one another; all outputs.
    Pass(Vec<usize>),
    /// A mux: the unit of its inputs when they all have one that fits, else none (no error).
    Mux(usize),
    /// Input 1 times s (`1`) or per s (`-1`).
    Time(i8),
    /// The product of all inputs.
    Product(usize),
    /// None unless declared.
    Own,
}

fn rule(k: &BlockKind) -> Rule {
    let n = k.n_inputs();
    let all = || (1..=n).collect::<Vec<_>>();
    match k {
        BlockKind::Sum { .. }
        | BlockKind::MinMax { .. }
        | BlockKind::Abs
        | BlockKind::Saturation { .. }
        | BlockKind::DeadZone { .. }
        | BlockKind::Quantizer { .. }
        | BlockKind::Backlash { .. }
        | BlockKind::RateLimiter { .. }
        | BlockKind::UnitDelay { .. }
        | BlockKind::Zoh { .. }
        | BlockKind::TransportDelay { .. }
        | BlockKind::Merge { .. }
        | BlockKind::Demux { .. }
        | BlockKind::Outport
        | BlockKind::Scope
        | BlockKind::Display { .. }
        | BlockKind::ToWorkspace { .. } => Rule::Pass(all()),
        BlockKind::VariableDelay { .. } => Rule::Pass(vec![1]),
        BlockKind::Switch { .. } => Rule::Pass(vec![1, 3]),
        BlockKind::MultiportSwitch { inputs } => Rule::Pass((2..=inputs + 1).collect()),
        BlockKind::Mux { inputs } if *inputs == 1 => Rule::Pass(vec![1]),
        BlockKind::Mux { inputs } => Rule::Mux(*inputs),
        BlockKind::Integrator { .. } | BlockKind::DiscreteIntegrator { .. } => Rule::Time(1),
        BlockKind::Derivative { .. } => Rule::Time(-1),
        BlockKind::Product => Rule::Product(n),
        _ => Rule::Own,
    }
}

/// The units of a flattened model's signals: for each block with a unit somewhere, one entry
/// per output port (`None`: no unit). Empty when no block declares a unit. An error says
/// where units do not fit.
pub fn check(model: &Model) -> Result<HashMap<String, Vec<Option<SigUnit>>>, String> {
    if !model.blocks.iter().any(|b| b.unit.is_some()) {
        return Ok(HashMap::new());
    }
    // declared units
    let mut declared: HashMap<&str, Vec<Option<SigUnit>>> = HashMap::new();
    for b in &model.blocks {
        let Some(spec) = &b.unit else { continue };
        let n = b.kind.n_outputs().max(1);
        let mut v = Vec::with_capacity(n);
        for port in 1..=n {
            v.push(match spec.of(port) {
                Some(t) => Some(SigUnit::parse(t).map_err(|e| format!("{}: unit: {e}", b.id))?),
                None => None,
            });
        }
        declared.insert(&b.id, v);
    }
    // what feeds each input
    let mut src: HashMap<(&str, usize), (&str, usize)> = HashMap::new();
    for (from, to) in &model.connections {
        let (f, fp) = split_port(from)?;
        let (t, tp) = split_port(to)?;
        src.insert((t, tp), (f, fp));
    }
    let mut units: HashMap<String, Vec<Option<SigUnit>>> = model.blocks.iter().map(|b| (b.id.clone(), declared.get(b.id.as_str()).cloned().unwrap_or_else(|| vec![None; b.kind.n_outputs().max(1)]))).collect();
    let input = |units: &HashMap<String, Vec<Option<SigUnit>>>, b: &str, i: usize| -> Option<SigUnit> {
        let (f, fp) = src.get(&(b, i))?;
        units.get(*f)?.get(fp - 1)?.clone()
    };
    // carry the units along until nothing changes (loops take a few rounds)
    for _ in 0..model.blocks.len() + 2 {
        let mut changed = false;
        for b in &model.blocks {
            let inferred = match rule(&b.kind) {
                Rule::Pass(ins) => ins.iter().find_map(|&i| input(&units, &b.id, i)),
                Rule::Mux(n) => {
                    let us: Vec<Option<SigUnit>> = (1..=n).map(|i| input(&units, &b.id, i)).collect();
                    match us.first().cloned().flatten() {
                        Some(u) if us.iter().all(|x| x.as_ref().is_some_and(|x| x.fits(&u))) => Some(u),
                        _ => None,
                    }
                }
                Rule::Time(sign) => input(&units, &b.id, 1).and_then(|u| u.times(&SigUnit::parse("s").unwrap(), sign)),
                Rule::Product(n) => {
                    let mut acc = input(&units, &b.id, 1);
                    for i in 2..=n {
                        acc = acc.zip(input(&units, &b.id, i)).and_then(|(a, x)| a.times(&x, 1));
                    }
                    acc
                }
                Rule::Own => None,
            };
            let out = units.get_mut(&b.id).unwrap();
            for (port, slot) in out.iter_mut().enumerate() {
                let own = declared.get(b.id.as_str()).and_then(|d| d[port].clone());
                // a pass-through puts out its unit on every port, the others on their first
                let new = own.or_else(|| if port == 0 || matches!(rule(&b.kind), Rule::Pass(_)) { inferred.clone() } else { None });
                if *slot != new {
                    *slot = new;
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
    // where signals meet
    let from = |b: &str, i: usize| src.get(&(b, i)).map(|(f, fp)| if *fp == 1 { format!("`{f}`") } else { format!("`{f}:{fp}`") }).unwrap_or_default();
    for b in &model.blocks {
        let own = declared.get(b.id.as_str()).and_then(|d| d[0].clone());
        match rule(&b.kind) {
            Rule::Pass(ins) => {
                let known: Vec<(usize, SigUnit)> = ins.iter().filter_map(|&i| input(&units, &b.id, i).map(|u| (i, u))).collect();
                if let Some((i, u)) = known.first() {
                    for (j, v) in &known[1..] {
                        if !u.fits(v) {
                            return Err(format!("the inputs of `{}` have units that do not fit: input {i} from {} is {}, input {j} from {} is {}{}", b.id, from(&b.id, *i), u.what(), from(&b.id, *j), v.what(), hint(u, v)));
                        }
                    }
                    if let Some(o) = &own {
                        if !o.fits(u) {
                            return Err(format!("the connection from {} ({}) to `{}` (declared {}) does not fit: {} is not {}{}", from(&b.id, *i), u.text, b.id, o.text, u.what(), o.what(), hint(u, o)));
                        }
                    }
                }
            }
            Rule::Time(_) | Rule::Product(_) => {
                let got = units[&b.id][0].clone();
                // `units` holds the declared unit: compute what the inputs make of it again
                let made = match rule(&b.kind) {
                    Rule::Time(sign) => input(&units, &b.id, 1).and_then(|u| u.times(&SigUnit::parse("s").unwrap(), sign)),
                    Rule::Product(n) => (2..=n).fold(input(&units, &b.id, 1), |acc, i| acc.zip(input(&units, &b.id, i)).and_then(|(a, x)| a.times(&x, 1))),
                    _ => None,
                };
                if let (Some(o), Some(m)) = (&got, &made) {
                    if own.is_some() && !o.fits(m) {
                        return Err(format!("`{}` is declared {} but its inputs make it {}{}", b.id, o.what(), m.what(), hint(m, o)));
                    }
                }
            }
            _ => {}
        }
    }
    Ok(units.into_iter().filter(|(_, v)| v.iter().any(Option::is_some)).collect())
}

/// What to do about two units that do not fit.
fn hint(a: &SigUnit, b: &SigUnit) -> String {
    if a.dims != b.dims {
        return String::new();
    }
    if a.absolute || b.absolute {
        return format!(": {} and {} differ by an offset", a.text, b.text);
    }
    let f = a.scale / b.scale;
    format!(": the same kind of quantity on another scale; put a gain of {} between them", fmt(f))
}

fn fmt(x: f64) -> String {
    let r = format!("{x:.6}");
    let r = r.trim_end_matches('0').trim_end_matches('.').to_string();
    if r == "0" {
        format!("{x:e}")
    } else {
        r
    }
}

/// The units of a model's signals as text, by block (one per output port, `None` for none),
/// for the editor; empty for a model without units.
pub fn of_model(model: &Model) -> Result<HashMap<String, Vec<Option<String>>>, String> {
    let flat = crate::model::flatten(model)?;
    Ok(check(&flat)?.into_iter().map(|(k, v)| (k, v.into_iter().map(|u| u.map(|u| u.text)).collect())).collect())
}
