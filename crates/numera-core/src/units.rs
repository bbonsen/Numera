//! Physical units: numbers that carry a unit (`5 * unit("km")`), checked by dimension.
//!
//! A [`Unit`] is a product of named units with integer powers (`km¹ h⁻¹`). Each symbol has a
//! dimension (powers of the SI base units m, kg, s, A, K, mol, cd) and a scale to SI. A
//! [`Quantity`] keeps its numbers in its own unit: `3 km/h` stays 3 km/h until converted.
//! See ARCHITECTURE.md §3.4 for the design.
//!
//! - `+`, `-` and comparisons need the same dimension; the right side is converted to the
//!   left side's unit. `*` and `/` multiply units; terms of one dimension merge into the left
//!   one's symbol, and a product with no terms left is a plain number.
//! - [`overload`] lets a few functions keep the unit (`sum`, `max`, `abs`…); every other
//!   function gets a dimensionless quantity as a plain SI number and refuses one with a
//!   dimension.
//! - Temperatures on a scale with an offset (°C, °F) are absolute: conversion adds the offset
//!   (20 °C is 293.15 K and 68 °F), and they stand alone, never in a product. Subtracting two
//!   gives a difference (Δ°C, Δ°F, which convert by the scale alone); a difference or K can be
//!   added to a temperature; two temperatures cannot be added. K counts as absolute when
//!   comparing and converting, and as a difference when added to °C or °F.

use crate::ast::BinOp;
use crate::error::{Error, Result};
use crate::interp::Interpreter;
use crate::matrix::Matrix;
use crate::value::Value;
use std::rc::Rc;

/// Powers of m, kg, s, A, K, mol, cd.
pub type Dims = [i8; 7];

const BASE: [&str; 7] = ["m", "kg", "s", "A", "K", "mol", "cd"];

/// A unit symbol: its dimension and scale to SI, and whether SI prefixes may go before it.
/// A temperature scale with an offset has an SI value of `x * scale + offset`; a difference
/// on such a scale (`Δ°C`) is marked `delta`.
struct Symbol {
    name: &'static str,
    dims: Dims,
    scale: f64,
    prefix: bool,
    offset: f64,
    delta: bool,
}

const fn sym(name: &'static str, dims: Dims, scale: f64, prefix: bool) -> Symbol {
    Symbol { name, dims, scale, prefix, offset: 0.0, delta: false }
}

const TEMP: Dims = [0, 0, 0, 0, 1, 0, 0];
const F_SCALE: f64 = 5.0 / 9.0;

/// An absolute temperature on a scale with an offset.
const fn temp(name: &'static str, scale: f64, offset: f64) -> Symbol {
    Symbol { name, dims: TEMP, scale, prefix: false, offset, delta: false }
}

/// A temperature difference on such a scale.
const fn delta(name: &'static str, scale: f64) -> Symbol {
    Symbol { name, dims: TEMP, scale, prefix: false, offset: 0.0, delta: true }
}

const PI: f64 = std::f64::consts::PI;
const D0: Dims = [0; 7];

static SYMBOLS: &[Symbol] = &[
    sym("m", [1, 0, 0, 0, 0, 0, 0], 1.0, true),
    sym("g", [0, 1, 0, 0, 0, 0, 0], 1e-3, true),
    sym("s", [0, 0, 1, 0, 0, 0, 0], 1.0, true),
    sym("A", [0, 0, 0, 1, 0, 0, 0], 1.0, true),
    sym("K", [0, 0, 0, 0, 1, 0, 0], 1.0, true),
    sym("mol", [0, 0, 0, 0, 0, 1, 0], 1.0, true),
    sym("cd", [0, 0, 0, 0, 0, 0, 1], 1.0, true),
    sym("Hz", [0, 0, -1, 0, 0, 0, 0], 1.0, true),
    sym("N", [1, 1, -2, 0, 0, 0, 0], 1.0, true),
    sym("Pa", [-1, 1, -2, 0, 0, 0, 0], 1.0, true),
    sym("J", [2, 1, -2, 0, 0, 0, 0], 1.0, true),
    sym("W", [2, 1, -3, 0, 0, 0, 0], 1.0, true),
    sym("C", [0, 0, 1, 1, 0, 0, 0], 1.0, true),
    sym("V", [2, 1, -3, -1, 0, 0, 0], 1.0, true),
    sym("Ω", [2, 1, -3, -2, 0, 0, 0], 1.0, true),
    sym("Ohm", [2, 1, -3, -2, 0, 0, 0], 1.0, true),
    sym("ohm", [2, 1, -3, -2, 0, 0, 0], 1.0, true),
    sym("S", [-2, -1, 3, 2, 0, 0, 0], 1.0, true),
    sym("F", [-2, -1, 4, 2, 0, 0, 0], 1.0, true),
    sym("Wb", [2, 1, -2, -1, 0, 0, 0], 1.0, true),
    sym("T", [0, 1, -2, -1, 0, 0, 0], 1.0, true),
    sym("H", [2, 1, -2, -2, 0, 0, 0], 1.0, true),
    sym("rad", D0, 1.0, true),
    sym("sr", D0, 1.0, false),
    sym("deg", D0, PI / 180.0, false),
    sym("°", D0, PI / 180.0, false),
    sym("L", [3, 0, 0, 0, 0, 0, 0], 1e-3, true),
    sym("min", [0, 0, 1, 0, 0, 0, 0], 60.0, false),
    sym("h", [0, 0, 1, 0, 0, 0, 0], 3600.0, false),
    sym("d", [0, 0, 1, 0, 0, 0, 0], 86400.0, false),
    sym("bar", [-1, 1, -2, 0, 0, 0, 0], 1e5, true),
    sym("atm", [-1, 1, -2, 0, 0, 0, 0], 101_325.0, false),
    sym("eV", [2, 1, -2, 0, 0, 0, 0], 1.602_176_634e-19, true),
    sym("Wh", [2, 1, -2, 0, 0, 0, 0], 3600.0, true),
    // revolutions per minute, a revolution being 2π rad (so 1 rpm is 0.1047 rad/s)
    sym("rpm", [0, 0, -1, 0, 0, 0, 0], 2.0 * PI / 60.0, false),
    sym("in", [1, 0, 0, 0, 0, 0, 0], 0.0254, false),
    sym("ft", [1, 0, 0, 0, 0, 0, 0], 0.3048, false),
    sym("mi", [1, 0, 0, 0, 0, 0, 0], 1609.344, false),
    sym("lb", [0, 1, 0, 0, 0, 0, 0], 0.453_592_37, false),
    sym("lbf", [1, 1, -2, 0, 0, 0, 0], 4.448_221_615_260_5, false),
    sym("psi", [-1, 1, -2, 0, 0, 0, 0], 6_894.757_293_168, false),
    temp("°C", 1.0, 273.15),
    temp("degC", 1.0, 273.15),
    temp("℃", 1.0, 273.15),
    temp("°F", F_SCALE, 459.67 * F_SCALE),
    temp("degF", F_SCALE, 459.67 * F_SCALE),
    temp("℉", F_SCALE, 459.67 * F_SCALE),
    delta("Δ°C", 1.0),
    delta("ΔdegC", 1.0),
    delta("Δ°F", F_SCALE),
    delta("ΔdegF", F_SCALE),
];

/// The difference unit of an absolute temperature unit: °C → Δ°C.
fn delta_name(name: &str) -> String {
    match name {
        "℃" => "Δ°C".into(),
        "℉" => "Δ°F".into(),
        n => format!("Δ{n}"),
    }
}

const PREFIXES: &[(&str, f64)] = &[
    ("da", 1e1),
    ("Y", 1e24),
    ("Z", 1e21),
    ("E", 1e18),
    ("P", 1e15),
    ("T", 1e12),
    ("G", 1e9),
    ("M", 1e6),
    ("k", 1e3),
    ("h", 1e2),
    ("d", 1e-1),
    ("c", 1e-2),
    ("m", 1e-3),
    ("µ", 1e-6),
    ("μ", 1e-6),
    ("u", 1e-6),
    ("n", 1e-9),
    ("p", 1e-12),
    ("f", 1e-15),
    ("a", 1e-18),
];

/// One factor of a unit: a symbol (with its prefix) to an integer power.
#[derive(Clone, Debug, PartialEq)]
pub struct Term {
    pub symbol: String,
    pub power: i8,
    /// Dimension and scale of the symbol to the first power.
    dims: Dims,
    scale: f64,
    /// The SI value of zero on this scale (°C, °F); 0 for every other unit.
    offset: f64,
    /// A temperature difference on a scale with an offset (Δ°C, Δ°F).
    delta: bool,
}

impl Term {
    fn is_angle(&self) -> bool {
        self.dims == D0
    }
}

/// A unit: a product of terms. No terms is a plain number.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Unit {
    pub terms: Vec<Term>,
}

/// A real array with a unit.
#[derive(Clone, Debug, PartialEq)]
pub struct Quantity {
    pub value: Matrix,
    pub unit: Unit,
}

/// A symbol (with any prefix) as a term to the first power.
fn lookup(name: &str) -> Option<Term> {
    let term = |s: &Symbol, f: f64| Term { symbol: name.to_string(), power: 1, dims: s.dims, scale: s.scale * f, offset: s.offset, delta: s.delta };
    if let Some(s) = SYMBOLS.iter().find(|s| s.name == name) {
        return Some(term(s, 1.0));
    }
    for (p, f) in PREFIXES {
        if let Some(rest) = name.strip_prefix(p) {
            if let Some(s) = SYMBOLS.iter().find(|s| s.name == rest && s.prefix) {
                return Some(term(s, *f));
            }
        }
    }
    None
}

impl Unit {
    /// Read unit text such as `km/h`, `kg*m^2/s^2`, `N·m`, `1/s`, `kOhm`.
    pub fn parse(text: &str) -> std::result::Result<Unit, String> {
        let toks = tokens(text)?;
        let mut p = UnitParser { toks: &toks, i: 0 };
        let (u, factor) = p.product()?;
        if p.i < toks.len() {
            return Err(format!("unexpected \"{}\" in the unit \"{text}\"", toks[p.i]));
        }
        if (factor - 1.0).abs() > 1e-12 {
            // a unit that names two symbols of one dimension (`km/m`): not a unit on its own
            return Err(format!("\"{text}\" mixes units of one kind; write it with one of them"));
        }
        if let Some(t) = u.terms.iter().find(|t| t.offset != 0.0) {
            if u.terms.len() > 1 || t.power != 1 {
                return Err(format!(
                    "{} is a temperature on a scale with an offset and cannot be part of \"{text}\"; use a difference ({}) or K",
                    t.symbol,
                    delta_name(&t.symbol)
                ));
            }
        }
        Ok(u)
    }

    /// Whether this is an absolute temperature on a scale with an offset (°C, °F).
    pub fn is_absolute(&self) -> bool {
        self.terms.iter().any(|t| t.offset != 0.0)
    }

    /// The SI value of zero in this unit: 273.15 for °C, 0 for anything but °C and °F.
    fn offset(&self) -> f64 {
        self.terms.iter().map(|t| t.offset).sum()
    }

    /// Whether this unit holds a temperature difference on a scale with an offset (Δ°C).
    fn is_delta(&self) -> bool {
        self.terms.iter().any(|t| t.delta)
    }

    /// The difference unit for an absolute temperature: °C → Δ°C; other units are their own.
    pub fn difference(&self) -> Unit {
        let terms = self
            .terms
            .iter()
            .map(|t| if t.offset != 0.0 { Term { symbol: delta_name(&t.symbol), offset: 0.0, delta: true, ..t.clone() } } else { t.clone() })
            .collect();
        Unit { terms }
    }

    pub fn dims(&self) -> Dims {
        let mut d = D0;
        for t in &self.terms {
            for k in 0..7 {
                d[k] += t.dims[k] * t.power;
            }
        }
        d
    }

    /// The SI value of one of this unit.
    pub fn scale(&self) -> f64 {
        self.terms.iter().map(|t| t.scale.powi(t.power as i32)).product()
    }

    pub fn is_none(&self) -> bool {
        self.terms.is_empty()
    }

    /// Whether this unit could be dropped: no dimension and no angle in it.
    fn collapses(&self) -> bool {
        self.dims() == D0 && !self.terms.iter().any(Term::is_angle)
    }

    /// The product of this unit with `other` to the power `sign` (1 or -1), and the factor
    /// the numbers take: a term of the same dimension as one here is converted into it.
    fn times(&self, other: &Unit, sign: i8) -> (Unit, f64) {
        let mut terms = self.terms.clone();
        let mut factor = 1.0;
        for t in &other.terms {
            let p = t.power * sign;
            if let Some(l) = terms.iter_mut().find(|l| l.symbol == t.symbol) {
                l.power += p;
            } else if let Some(l) = terms.iter_mut().find(|l| l.dims == t.dims && l.is_angle() == t.is_angle()) {
                factor *= (t.scale / l.scale).powi(p as i32);
                l.power += p;
            } else {
                terms.push(Term { power: p, ..t.clone() });
            }
        }
        terms.retain(|t| t.power != 0);
        (Unit { terms }, factor)
    }

    /// This unit to a power; the powers must stay whole numbers.
    pub fn pow(&self, p: f64) -> std::result::Result<Unit, String> {
        if self.is_absolute() && p != 1.0 {
            return Err(format!("a temperature in {} cannot be raised to a power; convert it to K first", self.text()));
        }
        let mut terms = self.terms.clone();
        for t in &mut terms {
            let q = t.power as f64 * p;
            if (q - q.round()).abs() > 1e-9 || q.abs() > 120.0 {
                return Err(format!("{} to the power {p} is not a unit with whole powers", self.text()));
            }
            t.power = q.round() as i8;
        }
        terms.retain(|t| t.power != 0);
        Ok(Unit { terms })
    }

    /// The unit as text that [`Unit::parse`] reads back: `km/h`, `kg*m^2/s^2`, `1/s`.
    pub fn text(&self) -> String {
        let part = |t: &Term, p: i8| if p == 1 { t.symbol.clone() } else { format!("{}^{p}", t.symbol) };
        let num: Vec<String> = self.terms.iter().filter(|t| t.power > 0).map(|t| part(t, t.power)).collect();
        let den: Vec<String> = self.terms.iter().filter(|t| t.power < 0).map(|t| part(t, -t.power)).collect();
        let num = if num.is_empty() { "1".to_string() } else { num.join("*") };
        match den.len() {
            0 => num,
            1 => format!("{num}/{}", den[0]),
            _ => format!("{num}/({})", den.join("*")),
        }
    }

    /// The unit as LaTeX: `\mathrm{km/h}`, `\mathrm{kg\,m^{2}/s^{2}}`, `\Omega`.
    pub fn latex(&self) -> String {
        let part = |t: &Term, p: i8| if p == 1 { symbol_latex(&t.symbol) } else { format!("{}^{{{p}}}", symbol_latex(&t.symbol)) };
        let num: Vec<String> = self.terms.iter().filter(|t| t.power > 0).map(|t| part(t, t.power)).collect();
        let den: Vec<String> = self.terms.iter().filter(|t| t.power < 0).map(|t| part(t, -t.power)).collect();
        let num = if num.is_empty() { "1".to_string() } else { num.join("\\,") };
        let body = match den.len() {
            0 => num,
            1 => format!("{num}/{}", den[0]),
            _ => format!("{num}/({})", den.join("\\,")),
        };
        format!("\\mathrm{{{body}}}")
    }

    /// A single unit without its prefix, and the factor from this unit to it: kΩ → (Ω, 1000).
    /// `None` for products, powers and units that take no prefix.
    pub fn si_base(&self) -> Option<(String, f64)> {
        let [t] = self.terms.as_slice() else { return None };
        if t.power != 1 {
            return None;
        }
        if SYMBOLS.iter().any(|s| s.name == t.symbol && s.prefix) {
            return Some((t.symbol.clone(), 1.0));
        }
        PREFIXES.iter().find_map(|(p, f)| {
            let rest = t.symbol.strip_prefix(p)?;
            SYMBOLS.iter().any(|s| s.name == rest && s.prefix).then(|| (rest.to_string(), *f))
        })
    }

    /// The SI base units of a dimension: `m/s^2`, `kg*m^2/s^2`.
    pub fn si(dims: Dims) -> Unit {
        // kg first, as SI writes it: kg*m^2/s^2
        let terms = [1, 0, 2, 3, 4, 5, 6]
            .into_iter()
            .filter(|&k| dims[k] != 0)
            .map(|k| Term { power: dims[k], ..lookup(BASE[k]).expect("a base unit") })
            .collect();
        Unit { terms }
    }
}

/// A unit symbol for `\\mathrm{…}`: Ω, µ and ° as LaTeX.
fn symbol_latex(s: &str) -> String {
    // Ohm and ohm are typed for Ω
    let s = match s.strip_suffix("Ohm").or_else(|| s.strip_suffix("ohm")) {
        Some(prefix) => format!("{prefix}Ω"),
        None => s.to_string(),
    };
    s.replace('Ω', "\\Omega ")
        .replace(['µ', 'μ'], "\\mu ")
        .replace('℃', "°C")
        .replace('℉', "°F")
        .replace('°', "^{\\circ}")
        .replace('Δ', "\\Delta ")
        .trim_end()
        .to_string()
}

/// A unit in words, for messages: "a length (m)", "a speed in km/h".
pub fn what(u: &Unit) -> String {
    let dims = u.dims();
    let text = u.text();
    if dims == TEMP && u.is_delta() {
        return format!("a temperature difference in {text}");
    }
    if text == Unit::si(dims).text() {
        describe(dims)
    } else {
        let d = describe(dims);
        let d = d.split(" (").next().unwrap_or(&d).to_string();
        let d = if d.starts_with("a quantity") { "a quantity".to_string() } else { d };
        format!("{d} in {text}")
    }
}

/// A dimension in words, for messages: "a length (m)", "a speed (m/s)".
pub fn describe(dims: Dims) -> String {
    const NAMES: &[(Dims, &str)] = &[
        ([1, 0, 0, 0, 0, 0, 0], "a length"),
        ([0, 1, 0, 0, 0, 0, 0], "a mass"),
        ([0, 0, 1, 0, 0, 0, 0], "a time"),
        ([0, 0, 0, 1, 0, 0, 0], "a current"),
        ([0, 0, 0, 0, 1, 0, 0], "a temperature"),
        ([1, 0, -1, 0, 0, 0, 0], "a speed"),
        ([1, 0, -2, 0, 0, 0, 0], "an acceleration"),
        ([1, 1, -2, 0, 0, 0, 0], "a force"),
        ([2, 1, -2, 0, 0, 0, 0], "an energy"),
        ([2, 1, -3, 0, 0, 0, 0], "a power"),
        ([-1, 1, -2, 0, 0, 0, 0], "a pressure"),
        ([2, 1, -3, -1, 0, 0, 0], "a voltage"),
        ([0, 0, -1, 0, 0, 0, 0], "a frequency"),
        ([2, 0, 0, 0, 0, 0, 0], "an area"),
        ([3, 0, 0, 0, 0, 0, 0], "a volume"),
        (D0, "a number"),
    ];
    let si = Unit::si(dims).text();
    match NAMES.iter().find(|(d, _)| *d == dims) {
        Some((_, n)) if dims == D0 => n.to_string(),
        Some((_, n)) => format!("{n} ({si})"),
        None => format!("a quantity in {si}"),
    }
}

fn tokens(text: &str) -> std::result::Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut chars = text.trim().chars().peekable();
    while let Some(&c) = chars.peek() {
        if c.is_whitespace() {
            chars.next();
            // a space between two factors multiplies
            if chars.peek().is_some_and(|&n| n.is_alphabetic() || n == '(' || "°℃℉".contains(n)) && out.last().is_some_and(|l: &String| l != "*" && l != "/" && l != "(" && l != "^") {
                out.push("*".into());
            }
            continue;
        }
        if c.is_alphabetic() || "°℃℉".contains(c) {
            let mut s = String::new();
            while let Some(&c) = chars.peek().filter(|c| c.is_alphabetic() || "°℃℉".contains(**c)) {
                s.push(c);
                chars.next();
            }
            out.push(s);
        } else if c.is_ascii_digit() || c == '-' {
            let mut s = String::new();
            s.push(c);
            chars.next();
            while let Some(&c) = chars.peek().filter(|c| c.is_ascii_digit()) {
                s.push(c);
                chars.next();
            }
            out.push(s);
        } else if "*·⋅/^()".contains(c) {
            out.push(if c == '·' || c == '⋅' { "*".into() } else { c.to_string() });
            chars.next();
        } else if let Some(p) = "⁰¹²³⁴⁵⁶⁷⁸⁹".chars().position(|d| d == c) {
            out.push("^".into());
            out.push(p.to_string());
            chars.next();
        } else if c == '⁻' {
            chars.next();
            let d = chars.next().and_then(|d| "⁰¹²³⁴⁵⁶⁷⁸⁹".chars().position(|x| x == d)).ok_or("a ⁻ must come before a digit")?;
            out.push("^".into());
            out.push(format!("-{d}"));
        } else {
            return Err(format!("\"{c}\" cannot be part of a unit"));
        }
    }
    Ok(out)
}

struct UnitParser<'a> {
    toks: &'a [String],
    i: usize,
}

impl UnitParser<'_> {
    fn peek(&self) -> Option<&str> {
        self.toks.get(self.i).map(String::as_str)
    }

    /// factor (('*' | '/') factor)*, with `/` dividing by the next factor only.
    fn product(&mut self) -> std::result::Result<(Unit, f64), String> {
        let (mut u, mut factor) = self.factor()?;
        while let Some(op) = self.peek().filter(|t| *t == "*" || *t == "/") {
            let sign = if op == "/" { -1 } else { 1 };
            self.i += 1;
            let (v, f) = self.factor()?;
            let (w, g) = u.times(&v, sign);
            factor *= g * f.powi(sign as i32);
            u = w;
        }
        Ok((u, factor))
    }

    fn factor(&mut self) -> std::result::Result<(Unit, f64), String> {
        let tok = self.peek().ok_or("a unit is missing")?.to_string();
        self.i += 1;
        let (u, f) = if tok == "(" {
            let r = self.product()?;
            if self.peek() != Some(")") {
                return Err("a ( is not closed in the unit".into());
            }
            self.i += 1;
            r
        } else if tok == "1" {
            (Unit::default(), 1.0)
        } else if tok.chars().next().is_some_and(|c| c.is_alphabetic() || "°℃℉".contains(c)) {
            let t = lookup(&tok).ok_or_else(|| format!("unknown unit \"{tok}\""))?;
            (Unit { terms: vec![t] }, 1.0)
        } else {
            return Err(format!("unexpected \"{tok}\" in a unit"));
        };
        if self.peek() == Some("^") {
            self.i += 1;
            let p: i8 = self.peek().and_then(|t| t.parse().ok()).ok_or("a ^ in a unit needs a whole number after it")?;
            self.i += 1;
            return Ok((u.pow(p as f64)?, f.powi(p as i32)));
        }
        Ok((u, f))
    }
}

// ---------------------------------------------------------------- values

/// A value from numbers and a unit: a plain number when the unit is empty or cancels.
pub fn quantity(value: Matrix, unit: Unit) -> Value {
    if unit.is_none() {
        return Value::Num(value);
    }
    if unit.collapses() {
        let s = unit.scale();
        return Value::Num(if s == 1.0 { value } else { value.map(|x| x * s) });
    }
    Value::Quantity(Rc::new(Quantity { value, unit }))
}

impl Quantity {
    /// The numbers in another unit of the same dimension. Temperatures on scales with an
    /// offset convert with it (20 °C is 68 °F); a difference (Δ°C) converts by the scale
    /// alone and cannot become an absolute temperature, nor one a difference.
    pub fn in_unit(&self, to: &Unit) -> Result<Matrix> {
        if self.unit.dims() != to.dims() {
            return Err(Error::msg(format!("cannot convert {} to {}", what(&self.unit), to.text())));
        }
        if self.unit.is_delta() && to.is_absolute() {
            return Err(Error::msg(format!("a temperature difference in {} cannot become a temperature in {}", self.unit.text(), to.text()))
                .hint(format!("add it to a temperature, or convert it to {}", to.difference().text())));
        }
        if self.unit.is_absolute() && to.is_delta() {
            return Err(Error::msg(format!("a temperature in {} is not a difference; subtract two temperatures to get one", self.unit.text())));
        }
        let f = self.unit.scale() / to.scale();
        let (a, b) = (self.unit.offset(), to.offset());
        if a == 0.0 && b == 0.0 {
            return Ok(if f == 1.0 { self.value.clone() } else { self.value.map(|x| x * f) });
        }
        let (s, t) = (self.unit.scale(), to.scale());
        // offsets such as 459.67 × 5/9 are not exact in binary: round away the last digits,
        // so 20 °C is 68 °F, not 68.00000000000001
        let snap = |x: f64| {
            if x == 0.0 || !x.is_finite() {
                return x;
            }
            let m = 10f64.powi(12 - x.abs().log10().ceil() as i32);
            if m.is_finite() { (x * m).round() / m } else { x }
        };
        Ok(self.value.map(|x| snap((x * s + a - b) / t)))
    }

    /// The numbers in another unit as a difference: by the scale alone, no offset.
    fn diff_in(&self, to: &Unit) -> Matrix {
        let f = self.unit.scale() / to.scale();
        if f == 1.0 { self.value.clone() } else { self.value.map(|x| x * f) }
    }

    /// The numbers in SI units (an absolute temperature in K).
    pub fn si_value(&self) -> Matrix {
        let (s, o) = (self.unit.scale(), self.unit.offset());
        if s == 1.0 && o == 0.0 { self.value.clone() } else { self.value.map(|x| x * s + o) }
    }
}

/// The message for a quantity that a function or operator cannot take.
pub fn not_a_number(q: &Quantity) -> Error {
    Error::msg(format!("this needs a number, not {}", what(&q.unit)))
        .hint("double(x) gives the number in its unit; convert(x, \"unit\") changes the unit first")
}

/// The numbers of a plain value, or of a dimensionless quantity in SI.
fn plain(v: &Value) -> Result<Matrix> {
    match v {
        Value::Quantity(q) if q.unit.dims() == D0 => Ok(q.si_value()),
        Value::Quantity(q) => Err(not_a_number(q)),
        v => v.to_matrix(),
    }
}

/// Arithmetic and comparisons with quantities. `None` when neither side is one.
pub(crate) fn binary(op: BinOp, a: &Value, b: &Value) -> Option<Result<Value>> {
    let (qa, qb) = (as_q(a), as_q(b));
    if qa.is_none() && qb.is_none() {
        return None;
    }
    if qa.is_some_and(|p| p.unit.is_absolute()) || qb.is_some_and(|q| q.unit.is_absolute()) {
        return Some(temperature(op, a, b, qa, qb));
    }
    Some((|| {
        let num = |m: Matrix| Value::Num(m);
        let numeric = |x: Matrix, y: Matrix| crate::interp::binary(op, &num(x), &num(y));
        match op {
            BinOp::Add | BinOp::Sub | BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                let (x, y, unit) = match (qa, qb) {
                    (Some(p), Some(q)) => {
                        if p.unit.dims() != q.unit.dims() {
                            let verb = if matches!(op, BinOp::Add | BinOp::Sub) { "add or subtract" } else { "compare" };
                            return Err(Error::msg(format!("cannot {verb} {} and {}", what(&p.unit), what(&q.unit))));
                        }
                        (p.value.clone(), q.in_unit(&p.unit)?, p.unit.clone())
                    }
                    // a plain number: with a dimensionless quantity, or zero (`v > 0`, `v + 0`)
                    (Some(p), None) => match b.to_matrix()? {
                        y if p.unit.dims() == D0 => (p.si_value(), y, Unit::default()),
                        y if y.data.iter().all(|&x| x == 0.0) => (p.value.clone(), y, p.unit.clone()),
                        _ => return Err(mixed(op, p)),
                    },
                    (None, Some(q)) => match a.to_matrix()? {
                        x if q.unit.dims() == D0 => (x, q.si_value(), Unit::default()),
                        x if x.data.iter().all(|&v| v == 0.0) => (x, q.value.clone(), q.unit.clone()),
                        _ => return Err(mixed(op, q)),
                    },
                    (None, None) => unreachable!(),
                };
                let r = numeric(x, y)?;
                Ok(match (op, r) {
                    (BinOp::Add | BinOp::Sub, Value::Num(m)) => quantity(m, unit),
                    (_, r) => r,
                })
            }
            BinOp::MatMul | BinOp::ElMul | BinOp::MatDiv | BinOp::ElDiv | BinOp::MatLDiv | BinOp::ElLDiv => {
                let (x, ux) = parts(a)?;
                let (y, uy) = parts(b)?;
                let sign = if matches!(op, BinOp::MatMul | BinOp::ElMul) { 1 } else { -1 };
                // a \ b is b / a: the unit of b over that of a
                let (unit, f) = if matches!(op, BinOp::MatLDiv | BinOp::ElLDiv) { uy.times(&ux, -1) } else { ux.times(&uy, sign) };
                let m = numeric(x, y)?.to_matrix()?;
                Ok(quantity(if f == 1.0 { m } else { m.map(|v| v * f) }, unit))
            }
            BinOp::MatPow | BinOp::ElPow => {
                let y = plain(b)?;
                match qa {
                    None => numeric(a.to_matrix()?, y),
                    Some(p) => {
                        if !y.is_scalar() {
                            return Err(Error::msg("a quantity can only be raised to one power").hint("the unit must be the same for every element"));
                        }
                        let unit = p.unit.pow(y.data[0]).map_err(Error::msg)?;
                        let m = numeric(p.value.clone(), y)?.to_matrix()?;
                        Ok(quantity(m, unit))
                    }
                }
            }
            _ => Err(Error::msg("this operator does not work on quantities with units")),
        }
    })())
}

/// Arithmetic with an absolute temperature on a scale with an offset (°C, °F) on one side.
fn temperature(op: BinOp, a: &Value, b: &Value, qa: Option<&Quantity>, qb: Option<&Quantity>) -> Result<Value> {
    let num = |m: Matrix| Value::Num(m);
    let numeric = |x: Matrix, y: Matrix| crate::interp::binary(op, &num(x), &num(y));
    let cmp = matches!(op, BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge);
    let abs = |q: &Quantity| q.unit.is_absolute();
    match op {
        BinOp::Add | BinOp::Sub | BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => match (qa, qb) {
            (Some(p), Some(q)) => {
                if p.unit.dims() != q.unit.dims() {
                    let verb = if cmp { "compare" } else { "add or subtract" };
                    return Err(Error::msg(format!("cannot {verb} {} and {}", what(&p.unit), what(&q.unit))));
                }
                match (abs(p), abs(q)) {
                    // two temperatures: a difference, or a comparison
                    (true, true) if op == BinOp::Add => Err(Error::msg(format!("cannot add two temperatures in {} and {}", p.unit.text(), q.unit.text()))
                        .hint(format!("subtract them for a difference, add a difference ({}) to a temperature, or convert both to K", p.unit.difference().text()))),
                    (true, true) => {
                        let r = numeric(p.value.clone(), q.in_unit(&p.unit)?)?;
                        Ok(if cmp { r } else { quantity(r.to_matrix()?, p.unit.difference()) })
                    }
                    // K is absolute in a comparison
                    (true, false) if cmp && !q.unit.is_delta() => numeric(p.value.clone(), q.in_unit(&p.unit)?),
                    (false, true) if cmp && !p.unit.is_delta() => numeric(p.in_unit(&q.unit)?, q.value.clone()),
                    _ if cmp => Err(Error::msg(format!("cannot compare a temperature with a temperature difference ({} and {})", p.unit.text(), q.unit.text()))),
                    // a temperature and a difference
                    (true, false) => Ok(quantity(numeric(p.value.clone(), q.diff_in(&p.unit))?.to_matrix()?, p.unit.clone())),
                    (false, true) if op == BinOp::Add => Ok(quantity(numeric(p.diff_in(&q.unit), q.value.clone())?.to_matrix()?, q.unit.clone())),
                    (false, true) => Err(Error::msg(format!("cannot subtract a temperature in {} from a difference", q.unit.text()))
                        .hint("subtract the difference from the temperature instead")),
                    (false, false) => unreachable!("one side is absolute"),
                }
            }
            // zero is zero in any unit: T > 0 is above 0 °C, T + 0 is T
            (Some(p), None) => match b.to_matrix()? {
                y if y.data.iter().all(|&x| x == 0.0) => {
                    let r = numeric(p.value.clone(), y)?;
                    Ok(if cmp { r } else { quantity(r.to_matrix()?, p.unit.clone()) })
                }
                _ => Err(temperature_number(op, p)),
            },
            (None, Some(q)) => match a.to_matrix()? {
                x if x.data.iter().all(|&v| v == 0.0) && cmp => numeric(x, q.value.clone()),
                _ => Err(temperature_number(op, q)),
            },
            (None, None) => unreachable!(),
        },
        BinOp::MatMul | BinOp::ElMul | BinOp::MatDiv | BinOp::ElDiv => {
            // a number times a temperature keeps its unit (that is how 20 * unit("°C") is made)
            let scaled = |q: &Quantity, k: &Value, k_first: bool| -> Result<Value> {
                let m = if k_first { numeric(k.to_matrix()?, q.value.clone()) } else { numeric(q.value.clone(), k.to_matrix()?) }?;
                Ok(quantity(m.to_matrix()?, q.unit.clone()))
            };
            match (qa, qb) {
                (Some(p), None) => scaled(p, b, false),
                (None, Some(q)) if matches!(op, BinOp::MatMul | BinOp::ElMul) => scaled(q, a, true),
                _ => {
                    let t = qa.filter(|p| abs(p)).or(qb).expect("an absolute temperature");
                    Err(Error::msg(format!("a temperature in {} cannot be multiplied or divided by a unit", t.unit.text()))
                        .hint(format!("use a temperature difference ({}) or convert to K first: convert(T, \"K\")", t.unit.difference().text())))
                }
            }
        }
        _ => {
            let t = qa.filter(|p| abs(p)).or(qb).expect("an absolute temperature");
            Err(Error::msg(format!("this operator does not work on a temperature in {}", t.unit.text())).hint("convert it to K first: convert(T, \"K\")"))
        }
    }
}

/// A plain number added to, or compared with, a temperature.
fn temperature_number(op: BinOp, q: &Quantity) -> Error {
    let verb = if matches!(op, BinOp::Add | BinOp::Sub) { "add a plain number to" } else { "compare a plain number with" };
    Error::msg(format!("cannot {verb} a temperature in {}", q.unit.text())).hint(format!(
        "give the number a unit: x * unit(\"{}\") for a difference, x * unit(\"{}\") for a temperature",
        q.unit.difference().text(),
        q.unit.text()
    ))
}

/// A plain number added to or compared with a quantity that has a dimension.
fn mixed(op: BinOp, q: &Quantity) -> Error {
    let verb = if matches!(op, BinOp::Add | BinOp::Sub) { "add a plain number to" } else { "compare a plain number with" };
    Error::msg(format!("cannot {verb} {}", what(&q.unit))).hint(format!("give the number a unit: x * unit(\"{}\")", q.unit.text()))
}

fn as_q(v: &Value) -> Option<&Quantity> {
    match v {
        Value::Quantity(q) => Some(q),
        _ => None,
    }
}

/// Numbers and unit of a quantity or a plain number.
fn parts(v: &Value) -> Result<(Matrix, Unit)> {
    match v {
        Value::Quantity(q) => Ok((q.value.clone(), q.unit.clone())),
        v => Ok((v.to_matrix()?, Unit::default())),
    }
}

/// `[a b; c d]` with quantities: all of one dimension, in the first one's unit.
pub(crate) fn concat(vals: &[Vec<Value>]) -> Option<Result<Value>> {
    let first = vals.iter().flatten().find_map(as_q)?.clone();
    Some((|| {
        let mut rows = Vec::new();
        for row in vals {
            let mut mats = Vec::new();
            for v in row {
                match v {
                    Value::Quantity(q) => mats.push(q.in_unit(&first.unit)?),
                    Value::Num(m) if m.is_empty() => {}
                    other => {
                        return Err(Error::msg(format!("cannot put {} and a {} in one array", what(&first.unit), other.type_name()))
                            .hint(format!("give the numbers a unit: x * unit(\"{}\")", first.unit.text())))
                    }
                }
            }
            if !mats.is_empty() {
                rows.push(crate::interp::hcat(&mats)?);
            }
        }
        let m = if rows.len() == 1 { rows.pop().expect("one") } else { crate::interp::vcat(&rows)? };
        Ok(quantity(m, first.unit.clone()))
    })())
}

impl Interpreter {
    /// `q(idx)`: index the numbers.
    pub(crate) fn index_quantity(&mut self, q: &Quantity, args: &[crate::ast::Expr]) -> Result<Value> {
        let picked = self.index_value(&Value::Num(q.value.clone()), args)?.to_matrix()?;
        Ok(Value::Quantity(Rc::new(Quantity { value: picked, unit: q.unit.clone() })))
    }

    /// `q(idx) = v`: the value must have the same dimension (it is converted), or be `[]`.
    pub(crate) fn assign_quantity(&mut self, cur: Option<&Quantity>, args: &[crate::ast::Expr], rhs: &Value) -> Result<Value> {
        let unit = match (cur, rhs) {
            (Some(c), _) => c.unit.clone(),
            (None, Value::Quantity(r)) => r.unit.clone(),
            _ => unreachable!("a quantity side"),
        };
        let rhs = match rhs {
            Value::Quantity(r) => Value::Num(r.in_unit(&unit)?),
            Value::Num(m) if m.is_empty() => rhs.clone(),
            other => {
                return Err(Error::msg(format!("cannot store a {} in {}", other.type_name(), what(&unit)))
                    .hint(format!("give it a unit: x * unit(\"{}\")", unit.text())))
            }
        };
        let old = cur.map(|c| Value::Num(c.value.clone()));
        let m = self.assign_index(old, args, rhs)?.to_matrix()?;
        Ok(Value::Quantity(Rc::new(Quantity { value: m, unit })))
    }
}

// ---------------------------------------------------------------- display

/// `v = 25 km/h`, or for an array `v (km/h) =` and the numbers.
pub fn display(q: &Quantity, name: &str) -> String {
    let unit = q.unit.text();
    if q.value.is_scalar() {
        let n = Value::Num(q.value.clone()).display(name);
        return format!("{} {unit}\n", n.trim_end());
    }
    let body = Value::Num(q.value.clone()).display(name);
    match body.split_once('=') {
        Some((head, rest)) => format!("{} ({unit}) ={rest}", head.trim_end()),
        None => body,
    }
}

/// `disp(q)`: the value and its unit without a name.
pub fn disp(q: &Quantity) -> String {
    if q.value.is_scalar() {
        return format!("{} {}\n", crate::value::fmt_num(q.value.data[0]), q.unit.text());
    }
    let body = Value::Num(q.value.clone()).display("x");
    let rows = body.split_once('\n').map_or(body.as_str(), |(_, r)| r).trim_start_matches('\n');
    format!("{}  ({})\n", rows.trim_end(), q.unit.text())
}

/// The value as LaTeX in a number format: `25\,\mathrm{km/h}`. A format with a unit converts
/// to it (`.1f m/s`); `si` puts an SI prefix before a single unit (4.7 kΩ).
pub fn latex(q: &Quantity, fmt: &crate::notebook::values::NumFmt, number_matrix: impl Fn(&Matrix, &dyn Fn(f64) -> String) -> std::result::Result<String, String>) -> std::result::Result<String, String> {
    use crate::notebook::values::{NumFmt, Style};
    let (value, unit) = match &fmt.unit {
        Some(t) => {
            let u = Unit::parse(t)?;
            (q.in_unit(&u).map_err(|e| e.message)?, u)
        }
        None => (q.value.clone(), q.unit.clone()),
    };
    if let Style::Si(p) = fmt.style {
        if let Some((symbol, factor)) = unit.si_base() {
            let f = NumFmt { style: fmt.style, unit: Some(symbol_latex(&symbol)) };
            return number_matrix(&value.map(|x| x * factor), &|x| f.number(x));
        }
        let f = NumFmt { style: Style::Eng(p), unit: None };
        return Ok(format!("{}\\,{}", number_matrix(&value, &|x| f.number(x))?, unit.latex()));
    }
    let f = NumFmt { style: fmt.style, unit: None };
    Ok(format!("{}\\,{}", number_matrix(&value, &|x| f.number(x))?, unit.latex()))
}

/// One line about a quantity, for summaries: `25 km/h`, `1×3 in m/s`.
pub fn summary(q: &Quantity) -> String {
    if q.value.is_scalar() {
        format!("{} {}", crate::value::fmt_num(q.value.data[0]), q.unit.text())
    } else {
        format!("{}×{} in {}", q.value.rows, q.value.cols, q.unit.text())
    }
}

// ---------------------------------------------------------------- builtins

/// Functions with quantities: a few keep the unit (`sum`, `max`, `abs`…, `sqrt` halves the
/// powers); every other one gets a dimensionless quantity as a plain number (an angle in
/// radians) and refuses one with a dimension. Called before the builtins.
pub(crate) fn overload(it: &mut Interpreter, name: &str, a: &[Value], nargout: usize) -> Option<Result<Vec<Value>>> {
    let first = a.iter().find_map(as_q)?.clone();
    const SAME: &[&str] = &[
        "abs", "sum", "cumsum", "diff", "min", "max", "mean", "median", "sort", "round", "floor", "ceil", "fix", "std", "reshape", "repmat", "flip",
        "fliplr", "flipud", "circshift", "linspace", "squeeze", "transpose", "ctranspose", "horzcat", "vertcat", "cat", "unique", "cummin", "cummax",
        "real", "range", "mode", "trapz",
    ];
    // shape and type questions see the numbers
    const SHAPE: &[&str] = &["size", "numel", "length", "isempty", "ndims", "isrow", "iscolumn", "isvector", "isscalar", "ismatrix", "isnan", "isinf", "isfinite", "isreal", "sign", "find", "any", "all", "nnz"];
    if matches!(name, "unit" | "convert" | "unitof" | "isquantity" | "disp" | "display" | "class" | "latex" | "show" | "isequal" | "isa" | "whos" | "sprintf" | "fprintf") {
        return None;
    }
    // these take quantities themselves: plots put the unit on the axis, tables keep it
    if matches!(name, "plot" | "scatter" | "bar" | "stairs" | "area" | "stem" | "semilogx" | "semilogy" | "loglog" | "xlim" | "ylim" | "xline" | "yline" | "xregion" | "yregion" | "text" | "table" | "timetable" | "addvars" | "retime") {
        return None;
    }
    // temperatures in °C or °F cannot be summed; their spread is a difference
    if first.unit.is_absolute() && matches!(name, "sum" | "cumsum" | "trapz") {
        return Some(Err(Error::msg(format!("{name}: temperatures in {} cannot be added up", first.unit.text()))
            .hint("convert them to K first (convert(T, \"K\")), or work with differences")));
    }
    if matches!(name, "num2str" | "string") && a.len() == 1 && first.value.is_scalar() {
        // the number as num2str writes it, then the unit
        return Some(it.call_named("num2str", vec![Value::Num(first.value.clone())], 1).and_then(|mut out| {
            let n = out.remove(0);
            let text = format!("{} {}", n.as_str()?, first.unit.text());
            Ok(vec![if name == "string" { Value::Str(text) } else { Value::Char(text) }])
        }));
    }
    if name == "double" && a.len() == 1 {
        return Some(Ok(vec![Value::Num(first.value.clone())]));
    }
    let numbers = |a: &[Value], unit: &Unit| -> Result<Vec<Value>> {
        a.iter().map(|v| match v {
            Value::Quantity(q) => Ok(Value::Num(q.in_unit(unit)?)),
            v => Ok(v.clone()),
        }).collect()
    };
    if SHAPE.contains(&name) {
        return Some(numbers(a, &first.unit).and_then(|args| it.call_named(name, args, nargout)));
    }
    if SAME.contains(&name) {
        return Some((|| {
            // trapz(x, y) is y times x: the product of both units
            let unit = if name == "trapz" && a.len() == 2 {
                let (_, ux) = parts(&a[0])?;
                let (_, uy) = parts(&a[1])?;
                let (u, f) = uy.times(&ux, 1);
                let args = vec![Value::Num(parts(&a[0])?.0), Value::Num(parts(&a[1])?.0)];
                let out = it.call_named(name, args, nargout)?;
                return Ok(out.into_iter().enumerate().map(|(k, v)| if k == 0 { v.to_matrix().map(|m| quantity(m.map(|x| x * f), u.clone())).unwrap_or(v) } else { v }).collect());
            } else {
                first.unit.clone()
            };
            // max(q, 5): the 5 would silently get q's unit
            if matches!(name, "min" | "max") && a.len() == 2 && matches!(&a[1], Value::Num(m) if !m.is_empty()) {
                return Err(Error::msg(format!("{name}: give both values a unit, as {}", describe(unit.dims()))));
            }
            let args = numbers(a, &unit)?;
            let mut out = it.call_named(name, args, nargout)?;
            // the spread of temperatures in °C is a difference, in Δ°C
            let unit = if matches!(name, "diff" | "std" | "range") { unit.difference() } else { unit };
            if let Some(v) = out.first_mut() {
                if let Value::Num(m) = v {
                    *v = quantity(m.clone(), unit);
                }
            }
            Ok(out)
        })());
    }
    if name == "sqrt" {
        return Some((|| {
            let unit = first.unit.pow(0.5).map_err(Error::msg)?;
            let m = it.call_named("sqrt", vec![Value::Num(first.value.clone())], 1)?.remove(0).to_matrix()?;
            Ok(vec![quantity(m, unit)])
        })());
    }
    // any other function: plain numbers for dimensionless quantities, else an error
    Some((|| {
        let args = a
            .iter()
            .map(|v| match v {
                Value::Quantity(q) if q.unit.dims() == D0 => Ok(Value::Num(q.si_value())),
                Value::Quantity(q) => Err(Error::msg(format!("{name} does not take {}", what(&q.unit)))
                    .hint("double(x) gives the number in its unit; convert(x, \"unit\") changes the unit first")),
                v => Ok(v.clone()),
            })
            .collect::<Result<Vec<_>>>()?;
        it.call_named(name, args, nargout)
    })())
}

fn unit_arg(v: &Value, what: &str) -> Result<Unit> {
    let text = match v {
        Value::Str(s) | Value::Char(s) => s.clone(),
        _ => return Err(Error::msg(format!("{what} must be text, such as \"km/h\""))),
    };
    Unit::parse(&text).map_err(|e| Error::msg(e).hint("e.g. \"m/s\", \"kg*m^2\", \"kN\", \"km/h\", \"1/s\""))
}

pub(crate) fn register(it: &mut Interpreter) {
    it.register(
        "unit",
        "unit(\"km/h\") — one of a unit, to multiply numbers with: v = 90 * unit(\"km/h\"), R = 4.7 * unit(\"kΩ\").\n  Arithmetic checks the units; convert(v, \"m/s\") changes the unit, double(v) gives the number",
        |_, a, _| {
            let u = unit_arg(a.first().ok_or_else(|| Error::msg("give a unit, e.g. unit(\"m/s\")"))?, "the unit")?;
            Ok(vec![quantity(Matrix::scalar(1.0), u)])
        },
    );
    it.register(
        "convert",
        "convert(x, \"km/h\") — the same quantity in another unit of its dimension; convert(x, \"SI\") in SI base units",
        |_, a, _| {
            crate::arity::at_most("convert", 2, a.len())?;
            let q = match a.first() {
                Some(Value::Quantity(q)) => q.clone(),
                Some(v) => return Err(Error::msg(format!("convert needs a quantity with a unit, got a {}", v.type_name())).hint("make one with x * unit(\"m\")")),
                None => return Err(Error::msg("give a quantity and a unit: convert(x, \"km/h\")")),
            };
            let target = match a.get(1) {
                Some(Value::Str(s) | Value::Char(s)) if s.eq_ignore_ascii_case("si") => Unit::si(q.unit.dims()),
                Some(v) => unit_arg(v, "the unit")?,
                None => return Err(Error::msg("give the unit to convert to, e.g. convert(x, \"m/s\")")),
            };
            let m = q.in_unit(&target)?;
            Ok(vec![if target.is_none() { Value::Num(m) } else { Value::Quantity(Rc::new(Quantity { value: m, unit: target })) }])
        },
    );
    it.register("unitof", "unitof(x) — the unit of a quantity as text (\"km/h\"); \"\" for a plain number", |_, a, _| {
        Ok(vec![Value::Str(match a.first() {
            Some(Value::Quantity(q)) => q.unit.text(),
            _ => String::new(),
        })])
    });
    it.register("isquantity", "isquantity(x) — true for a number with a unit", |_, a, _| {
        Ok(vec![Value::Bool(Matrix::scalar(matches!(a.first(), Some(Value::Quantity(_))) as u8 as f64))])
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_units() {
        let u = Unit::parse("km/h").unwrap();
        assert_eq!(u.dims(), [1, 0, -1, 0, 0, 0, 0]);
        assert!((u.scale() - 1000.0 / 3600.0).abs() < 1e-12);
        assert_eq!(u.text(), "km/h");
        assert_eq!(Unit::parse("kg*m^2/s^2").unwrap().dims(), Unit::parse("J").unwrap().dims());
        assert_eq!(Unit::parse("kg m² s⁻²").unwrap().text(), "kg*m^2/s^2");
        assert_eq!(Unit::parse("N·m").unwrap().text(), "N*m");
        assert_eq!(Unit::parse("1/s").unwrap().text(), "1/s");
        assert_eq!(Unit::parse("m/(s*s)").unwrap().text(), "m/s^2");
        assert_eq!(Unit::parse("kOhm").unwrap().scale(), 1e3);
        assert_eq!(Unit::parse("µs").unwrap().scale(), 1e-6);
        assert_eq!(Unit::parse("min").unwrap().scale(), 60.0);
        assert_eq!(Unit::parse("mm").unwrap().scale(), 1e-3);
        assert!(Unit::parse("furlong").unwrap_err().contains("unknown unit"));
        assert!(Unit::parse("km/m").is_err());
        assert_eq!(Unit::parse("kΩ").unwrap().latex(), "\\mathrm{k\\Omega}");
        assert_eq!(Unit::parse("m/s^2").unwrap().latex(), "\\mathrm{m/s^{2}}");
        assert_eq!(describe(Unit::parse("km/h").unwrap().dims()), "a speed (m/s)");
    }
}
