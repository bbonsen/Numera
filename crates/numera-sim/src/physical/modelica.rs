//! Modelica (`.mo`) import of a small subset: one `model` built from components of the
//! Modelica Standard Library that Numera has (electrical, translational, rotational and
//! thermal parts, sensors and a few signal sources), joined by `connect` equations, becomes a
//! Numera model (the JSON of a `.nsim` file).
//!
//! What is read: `parameter Real` declarations (they become the model's init code, so the
//! components' modifiers can name them), component declarations with modifiers
//! (`Resistor R1(R = 100)`, `Mass m(m = 2, s(start = 0.1))`), `connect` equations (physical
//! connections become links, signal connections become wires), the `experiment` annotation
//! (stop time and interval) and `Placement` annotations (block positions). `import` clauses
//! for the library's packages are allowed.
//!
//! A file may hold several models (also in packages): the last one that is not partial is
//! read, or the one named. `extends` of a model in the same file copies its declarations and
//! equations, with modifiers (`extends Base(R0 = 5, R1(R = 2))`); `extends Modelica.Icons.…`
//! is ignored. Real variables of the model itself with equations linear in one unknown
//! (`der(x) = -x / tau + sensor.v;`, `C*der(v) = i;`, `y = 2 * x;`, `0 = y - x;`,
//! `source.v = …;`) become a script block and one integrator per state (see
//! [`equations_block`]). Arrays (with `for` loops and ranges in `connect`), records and
//! `when … reinit` are read as described in docs/PHYSICAL-MODELLING.md; anything else — other
//! classes, conditional components, `if`, `algorithm`, systems of equations — is refused with
//! its line.

use serde_json::{json, Map, Value as J};

/// A component of the Standard Library and the Numera block it becomes.
struct Mapping {
    /// The class path from `Modelica.`, e.g. `Electrical.Analog.Basic.Resistor`.
    msl: &'static str,
    /// The Numera block type.
    numera: &'static str,
    /// Parameters: (Modelica name, Numera name); a start value is written `s.start`.
    params: &'static [(&'static str, &'static str)],
    /// Signal inputs and outputs in the order of the Numera block's ports.
    inputs: &'static [&'static str],
    outputs: &'static [&'static str],
    /// Physical ports whose names differ: (Modelica, Numera).
    ports: &'static [(&'static str, &'static str)],
    /// Parameters of the Numera block set whatever the model says (JSON values), e.g. a
    /// sum's signs.
    fixed: &'static [(&'static str, &'static str)],
}

const fn m(
    msl: &'static str,
    numera: &'static str,
    params: &'static [(&'static str, &'static str)],
    inputs: &'static [&'static str],
    outputs: &'static [&'static str],
) -> Mapping {
    Mapping { msl, numera, params, inputs, outputs, ports: &[], fixed: &[] }
}

/// A mapping with renamed ports and fixed parameters. A Numera parameter named `1/x` takes
/// the reciprocal of the Modelica value (`Conductor(G)` → `Resistor(R = 1/G)`).
const fn mx(
    msl: &'static str,
    numera: &'static str,
    params: &'static [(&'static str, &'static str)],
    signals: (&'static [&'static str], &'static [&'static str]),
    ports: &'static [(&'static str, &'static str)],
    fixed: &'static [(&'static str, &'static str)],
) -> Mapping {
    Mapping { msl, numera, params, inputs: signals.0, outputs: signals.1, ports, fixed }
}

const LIBRARY: &[Mapping] = &[
    // electrical
    m("Electrical.Analog.Basic.Ground", "Ground", &[], &[], &[]),
    m("Electrical.Analog.Basic.Resistor", "Resistor", &[("R", "R")], &[], &[]),
    m("Electrical.Analog.Basic.Capacitor", "Capacitor", &[("C", "C"), ("v.start", "v0")], &[], &[]),
    m("Electrical.Analog.Basic.Inductor", "Inductor", &[("L", "L"), ("i.start", "i0")], &[], &[]),
    m("Electrical.Analog.Basic.EMF", "EMF", &[("k", "k")], &[], &[]),
    m("Electrical.Analog.Sources.ConstantVoltage", "ConstantVoltage", &[("V", "V")], &[], &[]),
    m("Electrical.Analog.Sources.SignalVoltage", "SignalVoltage", &[], &["v"], &[]),
    m("Electrical.Analog.Sources.ConstantCurrent", "ConstantCurrent", &[("I", "I")], &[], &[]),
    m("Electrical.Analog.Sources.SignalCurrent", "SignalCurrent", &[], &["i"], &[]),
    m("Electrical.Analog.Sources.SineVoltage", "SineVoltage", &[("V", "V"), ("f", "f"), ("phase", "phase"), ("offset", "offset"), ("startTime", "startTime")], &[], &[]),
    m("Electrical.Analog.Sources.StepVoltage", "StepVoltage", &[("V", "V"), ("offset", "offset"), ("startTime", "startTime")], &[], &[]),
    m("Electrical.Analog.Sources.SineCurrent", "SineCurrent", &[("I", "I"), ("f", "f"), ("phase", "phase"), ("offset", "offset"), ("startTime", "startTime")], &[], &[]),
    m("Electrical.Analog.Sources.StepCurrent", "StepCurrent", &[("I", "I"), ("offset", "offset"), ("startTime", "startTime")], &[], &[]),
    m("Electrical.Analog.Sensors.VoltageSensor", "VoltageSensor", &[], &[], &["v"]),
    m("Electrical.Analog.Sensors.CurrentSensor", "CurrentSensor", &[], &[], &["i"]),
    m("Electrical.Analog.Ideal.IdealDiode", "Diode", &[("Ron", "Ron"), ("Goff", "Goff"), ("Vknee", "Vf")], &[], &[]),
    m("Electrical.Analog.Basic.VariableResistor", "VariableResistor", &[], &["R"], &[]),
    m("Electrical.Analog.Ideal.IdealOpAmp3Pin", "IdealOpAmp", &[], &[], &[]),
    m("Electrical.Analog.Ideal.IdealTransformer", "IdealTransformer", &[("n", "n")], &[], &[]),
    mx("Electrical.Analog.Basic.Conductor", "Resistor", &[("G", "1/R")], (&[], &[]), &[], &[]),
    mx("Electrical.Analog.Basic.HeatingResistor", "HeatingResistor", &[("R_ref", "R"), ("T_ref", "T_ref"), ("alpha", "alpha")], (&[], &[]), &[("heatPort", "heat")], &[]),
    // translational
    m("Mechanics.Translational.Components.Fixed", "Fixed", &[("s0", "s0")], &[], &[]),
    m("Mechanics.Translational.Components.Mass", "Mass", &[("m", "m"), ("s.start", "s0"), ("v.start", "v0")], &[], &[]),
    m("Mechanics.Translational.Components.Spring", "Spring", &[("c", "c"), ("s_rel0", "s_rel0")], &[], &[]),
    m("Mechanics.Translational.Components.Damper", "Damper", &[("d", "d")], &[], &[]),
    m("Mechanics.Translational.Components.SpringDamper", "SpringDamper", &[("c", "c"), ("d", "d"), ("s_rel0", "s_rel0")], &[], &[]),
    m("Mechanics.Translational.Sources.Force", "Force", &[], &["f"], &[]),
    m("Mechanics.Translational.Sources.ForceStep", "StepForce", &[("stepForce", "F"), ("offsetForce", "offset"), ("startTime", "startTime")], &[], &[]),
    m("Mechanics.Translational.Sources.Position", "Position", &[], &["s_ref"], &[]),
    m("Mechanics.Translational.Sources.Speed", "SpeedSource", &[("s.start", "s0"), ("v.start", "v0"), ("f_crit", "f_crit")], &["v_ref"], &[]),
    m("Mechanics.Translational.Sensors.PositionSensor", "PositionSensor", &[], &[], &["s"]),
    m("Mechanics.Translational.Sensors.SpeedSensor", "SpeedSensor", &[], &[], &["v"]),
    m("Mechanics.Translational.Sensors.ForceSensor", "ForceSensor", &[], &[], &["f"]),
    // rotational
    m("Mechanics.Rotational.Components.Fixed", "RotationalFixed", &[("phi0", "phi0")], &[], &[]),
    m("Mechanics.Rotational.Components.Inertia", "Inertia", &[("J", "J"), ("phi.start", "phi0"), ("w.start", "w0")], &[], &[]),
    m("Mechanics.Rotational.Components.Spring", "TorsionSpring", &[("c", "c"), ("phi_rel0", "phi_rel0")], &[], &[]),
    m("Mechanics.Rotational.Components.Damper", "RotationalDamper", &[("d", "d")], &[], &[]),
    m("Mechanics.Rotational.Components.IdealGear", "IdealGear", &[("ratio", "ratio")], &[], &[]),
    m("Mechanics.Rotational.Components.Brake", "Brake", &[("peak", "peak"), ("cgeo", "cgeo"), ("fn_max", "fn_max")], &["f_normalized"], &[]),
    m("Mechanics.Rotational.Components.Clutch", "Clutch", &[("peak", "peak"), ("cgeo", "cgeo"), ("fn_max", "fn_max")], &["f_normalized"], &[]),
    // phi = ratio * s: a pinion of radius 1 / ratio
    mx("Mechanics.Rotational.Components.IdealGearR2T", "RackPinion", &[("ratio", "1/r")], (&[], &[]), &[("flangeR", "flange_a"), ("flangeT", "flange_b")], &[]),
    m("Mechanics.Rotational.Sources.Torque", "Torque", &[], &["tau"], &[]),
    m("Mechanics.Rotational.Sources.TorqueStep", "StepTorque", &[("stepTorque", "tau0"), ("offsetTorque", "offset"), ("startTime", "startTime")], &[], &[]),
    m("Mechanics.Rotational.Sources.Speed", "AngularSpeedSource", &[("phi.start", "phi0"), ("w.start", "w0"), ("f_crit", "f_crit")], &["w_ref"], &[]),
    m("Mechanics.Rotational.Sensors.AngleSensor", "AngleSensor", &[], &[], &["phi"]),
    m("Mechanics.Rotational.Sensors.SpeedSensor", "AngularSpeedSensor", &[], &[], &["w"]),
    m("Mechanics.Rotational.Sensors.TorqueSensor", "TorqueSensor", &[], &[], &["tau"]),
    // thermal
    m("Thermal.HeatTransfer.Components.HeatCapacitor", "HeatCapacitor", &[("C", "C"), ("T.start", "T0")], &[], &[]),
    m("Thermal.HeatTransfer.Components.ThermalConductor", "ThermalConductor", &[("G", "G")], &[], &[]),
    m("Thermal.HeatTransfer.Sources.FixedTemperature", "FixedTemperature", &[("T", "T")], &[], &[]),
    m("Thermal.HeatTransfer.Sources.PrescribedTemperature", "PrescribedTemperature", &[], &["T"], &[]),
    m("Thermal.HeatTransfer.Sources.PrescribedHeatFlow", "Heater", &[], &["Q_flow"], &[]),
    m("Thermal.HeatTransfer.Sensors.TemperatureSensor", "TemperatureSensor", &[], &[], &["T"]),
    m("Thermal.HeatTransfer.Sensors.HeatFlowSensor", "HeatFlowSensor", &[], &[], &["Q_flow"]),
    mx("Thermal.HeatTransfer.Components.ThermalResistor", "ThermalConductor", &[("R", "1/G")], (&[], &[]), &[], &[]),
    // Q = Gr sigma (Ta^4 - Tb^4): Gr is Numera's eps A
    mx("Thermal.HeatTransfer.Components.BodyRadiation", "Radiation", &[("Gr", "A")], (&[], &[]), &[], &[("eps", "1")]),
    // signals
    m("Blocks.Sources.Constant", "constant", &[("k", "value")], &[], &["y"]),
    m("Blocks.Sources.Step", "step", &[("startTime", "time")], &[], &["y"]),
    m("Blocks.Sources.Sine", "sine", &[("amplitude", "amplitude"), ("f", "frequency"), ("phase", "phase"), ("offset", "bias")], &[], &["y"]),
    // offset, then a ramp of `height` over `duration` from `startTime`, then held
    m("Blocks.Sources.Ramp", "signal_builder", &[], &[], &["y"]),
    // [t, y; …] interpolated linearly, extrapolated through the first or last two points
    m("Blocks.Sources.TimeTable", "signal_builder", &[], &[], &["y"]),
    m("Blocks.Math.Gain", "gain", &[("k", "k")], &["u"], &["y"]),
    mx("Blocks.Math.Add", "sum", &[], (&["u1", "u2"], &["y"]), &[], &[("signs", "\"++\"")]),
    mx("Blocks.Math.Feedback", "sum", &[], (&["u1", "u2"], &["y"]), &[], &[("signs", "\"+-\"")]),
    m("Blocks.Math.Product", "product", &[], &["u1", "u2"], &["y"]),
    m("Blocks.Nonlinear.Limiter", "saturation", &[("uMax", "upper"), ("uMin", "lower")], &["u"], &["y"]),
    // k / (T s + 1), from rest
    m("Blocks.Continuous.FirstOrder", "transfer_fn", &[("k", "k"), ("T", "T")], &["u"], &["y"]),
    m("Blocks.Continuous.Integrator", "integrator", &[("y_start", "x0")], &["u"], &["y"]),
    // k w^2 / (s^2 + 2 D w s + w^2), k s / (T s + 1), b(s) / a(s): from rest
    m("Blocks.Continuous.SecondOrder", "transfer_fn", &[("k", "k"), ("w", "w"), ("D", "D")], &["u"], &["y"]),
    m("Blocks.Continuous.Derivative", "transfer_fn", &[("k", "k"), ("T", "T")], &["u"], &["y"]),
    m("Blocks.Continuous.TransferFunction", "transfer_fn", &[], &["u"], &["y"]),
    // k (u + 1/T ∫u); k (u + 1/Ti ∫u + Td s / (1 + s Td/Nd) u)
    m("Blocks.Continuous.PI", "pid", &[("k", "k"), ("T", "T")], &["u"], &["y"]),
    m("Blocks.Continuous.PID", "pid", &[("k", "k"), ("Ti", "Ti"), ("Td", "Td"), ("Nd", "Nd")], &["u"], &["y"]),
    m("Blocks.Math.Abs", "abs", &[], &["u"], &["y"]),
    m("Blocks.Math.Sign", "sign", &[], &["u"], &["y"]),
    m("Blocks.Nonlinear.DeadZone", "dead_zone", &[("uMax", "end"), ("uMin", "start")], &["u"], &["y"]),
    mx("Blocks.Math.Add3", "sum", &[], (&["u1", "u2", "u3"], &["y"]), &[], &[("signs", "\"+++\"")]),
    mx("Blocks.Math.Max", "min_max", &[], (&["u1", "u2"], &["y"]), &[], &[("function", "\"max\""), ("inputs", "2")]),
    mx("Blocks.Math.Min", "min_max", &[], (&["u1", "u2"], &["y"]), &[], &[("function", "\"min\""), ("inputs", "2")]),
    // Falling defaults to -Rising
    m("Blocks.Nonlinear.SlewRateLimiter", "rate_limiter", &[("Rising", "rising"), ("Falling", "falling")], &["u"], &["y"]),
    m("Blocks.Nonlinear.FixedDelay", "transport_delay", &[("delayTime", "delay")], &["u"], &["y"]),
    // outMin defaults to -outMax
    m("Blocks.Continuous.LimIntegrator", "integrator", &[("y_start", "x0"), ("outMax", "upper"), ("outMin", "lower")], &["u"], &["y"]),
    m("Blocks.Sources.Pulse", "pulse", &[("amplitude", "amplitude"), ("period", "period"), ("startTime", "delay")], &[], &["y"]),
];

// ---------------------------------------------------------------- tokens

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Name(String),
    Num(f64, String),
    Str(String),
    Sym(char),
}

struct Lexer {
    toks: Vec<(Tok, usize)>,
    pos: usize,
}

fn lex(src: &str) -> Result<Vec<(Tok, usize)>, String> {
    let cs: Vec<char> = src.chars().collect();
    let (mut i, mut line, mut out) = (0, 1, Vec::new());
    while i < cs.len() {
        let c = cs[i];
        if c == '\n' {
            line += 1;
            i += 1;
        } else if c.is_whitespace() {
            i += 1;
        } else if c == '/' && cs.get(i + 1) == Some(&'/') {
            while i < cs.len() && cs[i] != '\n' {
                i += 1;
            }
        } else if c == '/' && cs.get(i + 1) == Some(&'*') {
            i += 2;
            while i + 1 < cs.len() && !(cs[i] == '*' && cs[i + 1] == '/') {
                line += (cs[i] == '\n') as usize;
                i += 1;
            }
            i += 2;
        } else if c == '"' {
            let mut s = String::new();
            i += 1;
            while i < cs.len() && cs[i] != '"' {
                if cs[i] == '\\' && i + 1 < cs.len() {
                    i += 1;
                }
                line += (cs[i] == '\n') as usize;
                s.push(cs[i]);
                i += 1;
            }
            i += 1;
            out.push((Tok::Str(s), line));
        } else if c.is_ascii_alphabetic() || c == '_' {
            let st = i;
            while i < cs.len() && (cs[i].is_ascii_alphanumeric() || cs[i] == '_' || (cs[i] == '.' && cs.get(i + 1).is_some_and(|n| n.is_ascii_alphabetic() || *n == '_'))) {
                i += 1;
            }
            out.push((Tok::Name(cs[st..i].iter().collect()), line));
        } else if c.is_ascii_digit() || (c == '.' && cs.get(i + 1).is_some_and(char::is_ascii_digit)) {
            let st = i;
            while i < cs.len() && (cs[i].is_ascii_digit() || cs[i] == '.') {
                i += 1;
            }
            if i < cs.len() && (cs[i] == 'e' || cs[i] == 'E') {
                i += 1;
                if i < cs.len() && (cs[i] == '+' || cs[i] == '-') {
                    i += 1;
                }
                while i < cs.len() && cs[i].is_ascii_digit() {
                    i += 1;
                }
            }
            let text: String = cs[st..i].iter().collect();
            let v = text.parse().map_err(|_| format!("line {line}: cannot read the number `{text}`"))?;
            out.push((Tok::Num(v, text), line));
        } else if c == '.' && cs.get(i + 1).is_some_and(|n| matches!(n, '*' | '/' | '^' | '+' | '-')) && cs[i + 2..].iter().find(|c| !c.is_whitespace()) != Some(&';') {
            // element-wise `.*` (not `import P.*;`): the arrays are used element by element,
            // so it is `*`
            i += 1;
        } else {
            out.push((Tok::Sym(c), line));
            i += 1;
        }
    }
    Ok(out)
}

impl Lexer {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.pos).map(|t| &t.0)
    }
    fn line(&self) -> usize {
        self.toks.get(self.pos).or(self.toks.last()).map_or(1, |t| t.1)
    }
    fn next(&mut self) -> Option<Tok> {
        let t = self.toks.get(self.pos).map(|t| t.0.clone());
        self.pos += 1;
        t
    }
    fn err<T>(&self, msg: impl std::fmt::Display) -> Result<T, String> {
        Err(format!("line {}: {msg}", self.line()))
    }
    fn is_name(&self, w: &str) -> bool {
        matches!(self.peek(), Some(Tok::Name(n)) if n == w)
    }
    fn is_sym(&self, c: char) -> bool {
        self.peek() == Some(&Tok::Sym(c))
    }
    fn sym(&mut self, c: char) -> Result<(), String> {
        if self.is_sym(c) {
            self.pos += 1;
            Ok(())
        } else {
            self.err(format!("expected `{c}`"))
        }
    }
    fn name(&mut self) -> Result<String, String> {
        match self.next() {
            Some(Tok::Name(n)) => Ok(n),
            _ => {
                self.pos -= 1;
                self.err("expected a name")
            }
        }
    }
    fn skip_strings(&mut self) {
        while matches!(self.peek(), Some(Tok::Str(_))) {
            self.pos += 1;
        }
    }
    /// The tokens of a balanced `( … )` (the open parenthesis is next), as they were.
    fn group(&mut self) -> Result<Vec<Tok>, String> {
        self.sym('(')?;
        let (mut depth, mut out) = (1, Vec::new());
        while let Some(t) = self.next() {
            match t {
                Tok::Sym('(') => depth += 1,
                Tok::Sym(')') => {
                    depth -= 1;
                    if depth == 0 {
                        return Ok(out);
                    }
                }
                _ => {}
            }
            out.push(t);
        }
        self.err("a `(` is not closed")
    }
}

/// Tokens back to text (an expression for Numera).
fn text(toks: &[Tok]) -> String {
    let mut s = String::new();
    for t in toks {
        match t {
            Tok::Name(n) => s.push_str(match n.as_str() {
                "Modelica.Constants.pi" | "Constants.pi" => "pi",
                "Modelica.Constants.e" | "Constants.e" => "e",
                n => n,
            }),
            Tok::Num(_, t) => s.push_str(t),
            Tok::Str(x) => s.push_str(&format!("{x:?}")),
            Tok::Sym(c) => s.push(*c),
        }
    }
    s
}

/// A value of a modifier: a number, or an expression of the model's parameters.
fn value(toks: &[Tok]) -> J {
    match toks {
        [Tok::Num(v, _)] => json!(v),
        [Tok::Sym('-'), Tok::Num(v, _)] => json!(-v),
        _ => J::String(text(toks)),
    }
}

/// The elements of `{a, b, …}` (or a single value), split at the top-level commas.
fn split_list(toks: &[Tok]) -> Vec<&[Tok]> {
    let inner = match toks {
        [Tok::Sym('{'), inner @ .., Tok::Sym('}')] => inner,
        t => t,
    };
    let (mut out, mut depth, mut st) = (Vec::new(), 0i32, 0);
    for (k, t) in inner.iter().enumerate() {
        match t {
            Tok::Sym('(' | '{' | '[') => depth += 1,
            Tok::Sym(')' | '}' | ']') => depth -= 1,
            Tok::Sym(',') if depth == 0 => {
                out.push(&inner[st..k]);
                st = k + 1;
            }
            _ => {}
        }
    }
    out.push(&inner[st..]);
    out
}

/// The rows of a matrix `[a, b; c, d]` of numbers.
fn table_rows(toks: &[Tok]) -> Option<Vec<Vec<f64>>> {
    let inner = match toks {
        [Tok::Sym('['), inner @ .., Tok::Sym(']')] => inner,
        _ => return None,
    };
    inner
        .split(|t| *t == Tok::Sym(';'))
        .map(|row| {
            row.split(|t| *t == Tok::Sym(','))
                .map(|x| match value(x) {
                    J::Number(v) => v.as_f64(),
                    _ => None,
                })
                .collect()
        })
        .collect()
}

/// `name = value, sub(start = value), …` → (path, value tokens), e.g. ("v.start", [1.5]).
fn modifiers(toks: &[Tok], prefix: &str, out: &mut Vec<(String, Vec<Tok>)>) -> Result<(), String> {
    let mut i = 0;
    let at = |i: usize| toks.get(i);
    while i < toks.len() {
        while matches!(at(i), Some(Tok::Name(n)) if n == "each" || n == "final") {
            i += 1;
        }
        let Some(Tok::Name(n)) = at(i) else { return Err(format!("cannot read the modifier `{}`", text(&toks[i..]))) };
        let path = if prefix.is_empty() { n.clone() } else { format!("{prefix}.{n}") };
        i += 1;
        match at(i) {
            Some(Tok::Sym('(')) => {
                let (st, mut depth) = (i + 1, 0);
                while i < toks.len() {
                    match toks[i] {
                        Tok::Sym('(') => depth += 1,
                        Tok::Sym(')') => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                    i += 1;
                }
                modifiers(&toks[st..i], &path, out)?;
                i += 1;
                // `x(start = 1) = 2`: a value as well
                if at(i) == Some(&Tok::Sym('=')) {
                    let (v, next) = until_comma(toks, i + 1);
                    out.push((path, v));
                    i = next;
                }
            }
            Some(Tok::Sym('=')) => {
                let (v, next) = until_comma(toks, i + 1);
                out.push((path, v));
                i = next;
            }
            _ => out.push((path, vec![])),
        }
        if at(i) == Some(&Tok::Sym(',')) {
            i += 1;
        }
    }
    Ok(())
}

/// The tokens up to the next top-level comma, and where that comma is.
fn until_comma(toks: &[Tok], mut i: usize) -> (Vec<Tok>, usize) {
    let (st, mut depth) = (i, 0i32);
    while i < toks.len() {
        match toks[i] {
            Tok::Sym('(' | '{' | '[') => depth += 1,
            Tok::Sym(')' | '}' | ']') => depth -= 1,
            Tok::Sym(',') if depth == 0 => break,
            _ => {}
        }
        i += 1;
    }
    // a description string after the value is not part of it
    let v: Vec<Tok> = toks[st..i].iter().filter(|t| !matches!(t, Tok::Str(_))).cloned().collect();
    (v, i)
}

/// The numbers in an annotation's `name(…)`, e.g. `origin={-40,10}` → [-40, 10].
fn numbers_after(toks: &[Tok], key: &str) -> Option<Vec<f64>> {
    let i = toks.iter().position(|t| matches!(t, Tok::Name(n) if n == key))?;
    let mut out = Vec::new();
    let mut depth = 0;
    let mut neg = false;
    for t in &toks[i + 1..] {
        match t {
            Tok::Sym('{') => depth += 1,
            Tok::Sym('}') => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            Tok::Sym('-') => neg = true,
            Tok::Num(v, _) => {
                out.push(if neg { -v } else { *v });
                neg = false;
            }
            Tok::Sym('=') => {}
            _ if depth == 0 => return None,
            _ => {}
        }
    }
    Some(out)
}

/// The value of `key = number` inside annotation tokens.
fn number_of(toks: &[Tok], key: &str) -> Option<f64> {
    let i = toks.iter().position(|t| matches!(t, Tok::Name(n) if n == key))?;
    match (toks.get(i + 1), toks.get(i + 2), toks.get(i + 3)) {
        (Some(Tok::Sym('=')), Some(Tok::Num(v, _)), _) => Some(*v),
        (Some(Tok::Sym('=')), Some(Tok::Sym('-')), Some(Tok::Num(v, _))) => Some(-v),
        _ => None,
    }
}

fn mapping(class: &str, imports: &[(String, String)]) -> Option<&'static Mapping> {
    // `import Modelica.Electrical.Analog.Basic;` lets `Basic.Resistor` name it; `import
    // Modelica.Electrical.Analog.Basic.*;` lets `Resistor`; `import R = …Resistor;` lets `R`
    let mut full = vec![class.to_string()];
    for (alias, path) in imports {
        if alias == "*" {
            full.push(format!("{path}.{class}"));
        } else if class == alias {
            full.push(path.clone());
        } else if let Some(rest) = class.strip_prefix(&format!("{alias}.")) {
            full.push(format!("{path}.{rest}"));
        }
    }
    full.iter().find_map(|c| {
        let c = c.strip_prefix("Modelica.").unwrap_or(c);
        LIBRARY.iter().find(|m| m.msl == c)
    })
}

/// `import A.B;` (B names A.B), `import A.B.*;` or `import X = A.B;` → (alias or `*`, path).
fn import_clause(lx: &mut Lexer) -> Result<(String, String), String> {
    lx.pos += 1;
    let first = lx.name()?;
    let r = if lx.is_sym('=') {
        lx.pos += 1;
        (first, lx.name()?)
    } else if lx.is_sym('.') {
        lx.pos += 1;
        lx.sym('*')?;
        ("*".into(), first)
    } else {
        (first.rsplit('.').next().unwrap_or(&first).to_string(), first.clone())
    };
    lx.sym(';')?;
    Ok(r)
}

/// A component of the model being read.
struct Comp {
    id: String,
    map: &'static Mapping,
}

/// One declaration of a class, as written.
#[derive(Clone)]
enum Item {
    /// `parameter Real a = 2;`
    Param { id: String, val: Vec<Tok> },
    /// `Real x(start = 1);`: a variable given by an equation.
    Var { id: String, start: Option<Vec<Tok>>, line: usize },
    /// `Resistor R1(R = 10) annotation(…);`
    Comp { class: String, id: String, mods: Vec<Tok>, ann: Vec<Tok>, line: usize },
    /// A connector of the model itself (`PositivePin p;`, `RealInput u;`, `input Real u;`):
    /// where a model used as a component is joined to the rest.
    Port { id: String, signal: bool, line: usize },
}

impl Item {
    fn id(&self) -> &str {
        match self {
            Item::Param { id, .. } | Item::Var { id, .. } | Item::Comp { id, .. } | Item::Port { id, .. } => id,
        }
    }
}

/// Whether a class is an interface connector of the Standard Library: `Some(true)` for a
/// signal one (RealInput, RealOutput), `Some(false)` for a physical one.
fn connector_class(class: &str) -> Option<bool> {
    match class.rsplit('.').next().unwrap_or(class) {
        "RealInput" | "RealOutput" => Some(true),
        "Pin" | "PositivePin" | "NegativePin" | "Flange_a" | "Flange_b" | "Flange" | "HeatPort_a" | "HeatPort_b" | "Port_a" | "Port_b" => Some(false),
        _ => None,
    }
}

/// `R[2].p` → `R_2.p`: an element of an array of components by its flattened name.
fn unbracket(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace() && *c != ']').map(|c| if c == '[' { '_' } else { c }).collect()
}

/// A modifier `a.b = v` as tokens: `a(b = v)`.
fn mod_tokens(path: &str, v: &[Tok]) -> Vec<Tok> {
    let parts: Vec<&str> = path.split('.').collect();
    let mut m = Vec::new();
    for (k, part) in parts.iter().enumerate() {
        if k > 0 {
            m.push(Tok::Sym('('));
        }
        m.push(Tok::Name((*part).into()));
    }
    m.push(Tok::Sym('='));
    m.extend(v.iter().cloned());
    m.extend(std::iter::repeat_n(Tok::Sym(')'), parts.len() - 1));
    m
}

/// Modifier pairs back to tokens.
fn mods_tokens(ms: &[(String, Vec<Tok>)]) -> Vec<Tok> {
    let mut out = Vec::new();
    for (path, v) in ms {
        if v.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push(Tok::Sym(','));
        }
        out.extend(mod_tokens(path, v));
    }
    out
}

/// Element k of an array value `{a, b, c}`, or the value itself for all elements.
fn element(v: &[Tok], k: usize) -> Vec<Tok> {
    if v.first() != Some(&Tok::Sym('{')) || v.last() != Some(&Tok::Sym('}')) {
        return v.to_vec();
    }
    let inner = &v[1..v.len() - 1];
    let mut i = 0;
    let mut n = 0;
    while i <= inner.len() {
        let (e, next) = until_comma(inner, i);
        if n == k {
            return e;
        }
        n += 1;
        i = next + 1;
    }
    v.to_vec()
}

/// One equation: `connect(a, b)` or `lhs = rhs`.
#[derive(Clone)]
enum Equation {
    Connect(String, String, usize),
    Plain(Vec<Tok>, Vec<Tok>, usize),
    /// `when a < b then reinit(x, e); … end when;`: the condition's two sides, whether it
    /// fires as `a - b` rises (`>`, `>=`) or falls, and the reinits.
    When { lhs: Vec<Tok>, rhs: Vec<Tok>, rising: bool, reinits: Vec<(String, Vec<Tok>)>, line: usize },
}

/// A `model` of the file, before its `extends` are resolved.
#[derive(Clone, Default)]
struct Class {
    name: String,
    partial: bool,
    /// a `record`: its fields become variables and parameters `r_x` of the model using it
    record: bool,
    /// (base class, modifier tokens, line)
    extends: Vec<(String, Vec<Tok>, usize)>,
    items: Vec<Item>,
    eqs: Vec<Equation>,
    /// `initial equation` section: `x = value;` for a variable or a component's start value.
    init_eqs: Vec<(Vec<Tok>, Vec<Tok>, usize)>,
    /// `der(C.v) = 0` initial equations: the physical networks start in a steady state (the
    /// line of the first).
    steady: Option<usize>,
    t_end: Option<f64>,
    dt: Option<f64>,
}

/// Every `model` of the file (also inside packages), in order, and the file's imports.
/// The import clauses: (alias or `*`, path).
type Imports = Vec<(String, String)>;

fn parse_file(lx: &mut Lexer) -> Result<(Vec<Class>, Imports), String> {
    let (mut classes, mut imports) = (Vec::new(), Vec::new());
    // `within Lib.Circuits;`: the file's classes are named in that package
    let mut within = String::new();
    if lx.is_name("within") {
        lx.pos += 1;
        if let Some(Tok::Name(n)) = lx.peek() {
            within = n.clone();
            lx.pos += 1;
        }
        lx.sym(';')?;
    }
    parse_classes(lx, &mut classes, &mut imports, &within)?;
    if lx.peek().is_some() {
        return lx.err("expected `model` (the import reads models built from Standard Library components)");
    }
    Ok((classes, imports))
}

fn parse_classes(lx: &mut Lexer, classes: &mut Vec<Class>, imports: &mut Vec<(String, String)>, package: &str) -> Result<(), String> {
    loop {
        while lx.is_name("encapsulated") {
            lx.pos += 1;
        }
        if lx.is_name("import") {
            imports.push(import_clause(lx)?);
        } else if lx.is_name("package") {
            lx.pos += 1;
            let name = lx.name()?;
            lx.skip_strings();
            let inner = if package.is_empty() { name.clone() } else { format!("{package}.{name}") };
            parse_classes(lx, classes, imports, &inner)?;
            while lx.is_name("annotation") {
                lx.pos += 1;
                lx.group()?;
                lx.sym(';')?;
            }
            end_of(lx, &name)?;
        } else if lx.is_name("model") || lx.is_name("record") || (lx.is_name("partial") && matches!(lx.toks.get(lx.pos + 1), Some((Tok::Name(n), _)) if n == "model" || n == "record")) {
            let partial = lx.is_name("partial");
            lx.pos += partial as usize;
            let record = lx.is_name("record");
            lx.pos += 1;
            let mut c = parse_class(lx, imports)?;
            c.partial = partial;
            c.record = record;
            if record && !c.eqs.is_empty() {
                return Err(format!("`record {}` has equations; a record holds only declarations", c.name));
            }
            if !package.is_empty() {
                c.name = format!("{package}.{}", c.name);
            }
            classes.push(c);
        } else if lx.is_name("annotation") && !package.is_empty() {
            return Ok(());
        } else if let Some(Tok::Name(w)) = lx.peek() {
            if w == "end" {
                return Ok(());
            }
            let w = w.clone();
            if ["connector", "block", "function", "type", "class", "operator"].contains(&w.as_str()) {
                return lx.err(format!("`{w}` classes are not in the subset that Numera imports (only models and records)"));
            }
            return lx.err(format!("expected `model`, not `{w}`"));
        } else {
            return Ok(());
        }
    }
}

fn end_of(lx: &mut Lexer, name: &str) -> Result<(), String> {
    if !lx.is_name("end") {
        return lx.err(format!("expected `end {name};`"));
    }
    lx.pos += 1;
    let n = lx.name()?;
    if n != name {
        return lx.err(format!("`end {n};` closes `{name}`"));
    }
    lx.sym(';')
}

/// A model's body, after `model`.
fn parse_class(lx: &mut Lexer, imports: &mut Vec<(String, String)>) -> Result<Class, String> {
    let mut c = Class { name: lx.name()?, ..Default::default() };
    lx.skip_strings();
    // declarations
    loop {
        if lx.is_name("equation") || lx.is_name("initial") || lx.is_name("end") || lx.peek().is_none() {
            break;
        }
        if lx.is_name("public") || lx.is_name("protected") {
            lx.pos += 1;
            continue;
        }
        if lx.is_name("import") {
            imports.push(import_clause(lx)?);
            continue;
        }
        if lx.is_name("annotation") {
            lx.pos += 1;
            let a = lx.group()?;
            c.t_end = number_of(&a, "StopTime").or(c.t_end);
            c.dt = number_of(&a, "Interval").or(c.dt);
            lx.sym(';')?;
            continue;
        }
        if lx.is_name("extends") {
            let line = lx.line();
            lx.pos += 1;
            let base = lx.name()?;
            let mods = if lx.is_sym('(') { lx.group()? } else { vec![] };
            if lx.is_name("annotation") {
                lx.pos += 1;
                lx.group()?;
            }
            lx.sym(';')?;
            c.extends.push((base, mods, line));
            continue;
        }
        for word in ["replaceable", "inner", "outer", "connector", "block", "function", "package", "record", "type", "discrete", "flow", "stream"] {
            if lx.is_name(word) {
                return lx.err(format!("`{word}` is not in the subset that Numera imports"));
            }
        }
        let line = lx.line();
        // `input Real u;` / `output Real y;`: signal connectors of the model
        if lx.is_name("input") || lx.is_name("output") {
            lx.pos += 1;
            let class = lx.name()?;
            if class != "Real" {
                return lx.err(format!("only `Real` inputs and outputs are in the subset, not `{class}`"));
            }
            loop {
                let id = lx.name()?;
                if lx.is_sym('(') {
                    lx.group()?;
                }
                lx.skip_strings();
                if lx.is_name("annotation") {
                    lx.pos += 1;
                    lx.group()?;
                }
                c.items.push(Item::Port { id, signal: true, line });
                if lx.is_sym(',') {
                    lx.pos += 1;
                    continue;
                }
                break;
            }
            lx.sym(';')?;
            continue;
        }
        let parameter = lx.is_name("parameter") || lx.is_name("constant");
        if parameter {
            lx.pos += 1;
        }
        let class = lx.name()?;
        // `Real x, y;` declares several
        loop {
            let id = lx.name()?;
            // `Resistor R[3](R = {1, 2, 3})`: three components R_1, R_2, R_3
            let mut count = None;
            if lx.is_sym('[') {
                lx.pos += 1;
                let size = match lx.next() {
                    Some(Tok::Num(n, _)) => Some(n),
                    Some(Tok::Name(p)) => const_of(&c, &p),
                    _ => None,
                };
                match (size, lx.peek()) {
                    (Some(n), Some(Tok::Sym(']'))) if n >= 1.0 && n.fract() == 0.0 && n <= 1000.0 => {
                        lx.pos += 1;
                        count = Some(n as usize);
                    }
                    _ => return Err(format!("line {line}: `{id}`: an array needs a fixed size (`{id}[3]`, or a parameter of the model with a number as its value); other arrays are not in the subset")),
                }
            }
            let mods = if lx.is_sym('(') { lx.group()? } else { vec![] };
            let mut val = None;
            if lx.is_sym('=') {
                lx.pos += 1;
                let (st, mut depth) = (lx.pos, 0i32);
                // up to the `;` or the `,` of the next declaration (not those of `{1, 2}`)
                while !(depth == 0 && (lx.is_sym(';') || lx.is_sym(','))) && !matches!(lx.peek(), Some(Tok::Str(_))) && !lx.is_name("annotation") && lx.peek().is_some() {
                    match lx.peek() {
                        Some(Tok::Sym('(' | '{' | '[')) => depth += 1,
                        Some(Tok::Sym(')' | '}' | ']')) => depth -= 1,
                        _ => {}
                    }
                    lx.pos += 1;
                }
                val = Some(lx.toks[st..lx.pos].iter().map(|t| t.0.clone()).collect::<Vec<_>>());
            }
            if lx.is_name("if") {
                return lx.err(format!("`{id}`: conditional components are not in the subset"));
            }
            lx.skip_strings();
            let mut ann = vec![];
            if lx.is_name("annotation") {
                lx.pos += 1;
                ann = lx.group()?;
            }
            let numeric = matches!(class.as_str(), "Real" | "Integer" | "Boolean") || class.starts_with("Modelica.SIunits.") || class.starts_with("Modelica.Units.SI.") || class.starts_with("SI.");
            if let (Some(n), true) = (count, numeric) {
                // `Real x[3](start = {1, 2, 3})`, `parameter Real k[2] = {1, 2}`: x_1 … x_3
                let mut ms = Vec::new();
                modifiers(&mods, "", &mut ms).map_err(|e| format!("line {line}: {e}"))?;
                let start = ms.into_iter().find(|(p, _)| p == "start").map(|(_, v)| v);
                for k in 0..n {
                    let el = format!("{id}_{}", k + 1);
                    if parameter {
                        let v = val.as_ref().ok_or_else(|| format!("line {line}: the parameter `{id}` needs a value"))?;
                        c.items.push(Item::Param { id: el, val: element(v, k) });
                    } else {
                        if class != "Real" && !class.contains('.') {
                            return Err(format!("line {line}: `{id}`: only Real variables are in the subset"));
                        }
                        if val.is_some() {
                            return Err(format!("line {line}: `{id}`: give the variable its value by equations (under `equation`)"));
                        }
                        c.items.push(Item::Var { id: el, start: start.as_ref().map(|v| element(v, k)), line });
                    }
                }
            } else if let (Some(n), Some(signal)) = (count, connector_class(&class)) {
                for k in 0..n {
                    c.items.push(Item::Port { id: format!("{id}_{}", k + 1), signal, line });
                }
            } else if let Some(n) = count {
                let mut ms = Vec::new();
                modifiers(&mods, "", &mut ms).map_err(|e| format!("line {line}: {e}"))?;
                for k in 0..n {
                    let mk: Vec<(String, Vec<Tok>)> = ms.iter().map(|(p, v)| (p.clone(), element(v, k))).collect();
                    c.items.push(Item::Comp { class: class.clone(), id: format!("{id}_{}", k + 1), mods: mods_tokens(&mk), ann: ann.clone(), line });
                }
            } else if let Some(signal) = connector_class(&class) {
                c.items.push(Item::Port { id, signal, line });
            } else if numeric && parameter {
                let v = val.ok_or_else(|| format!("line {line}: the parameter `{id}` needs a value"))?;
                c.items.push(Item::Param { id, val: v });
            } else if numeric {
                if class != "Real" && !class.contains('.') {
                    return Err(format!("line {line}: `{id}`: only Real variables are in the subset"));
                }
                if val.is_some() {
                    return Err(format!("line {line}: `{id}`: give the variable its value by an equation (`{id} = …;` under `equation`)"));
                }
                let mut ms = Vec::new();
                modifiers(&mods, "", &mut ms)?;
                let start = ms.into_iter().find(|(p, _)| p == "start").map(|(_, v)| v);
                c.items.push(Item::Var { id, start, line });
            } else {
                // `parameter Data d = Data(R = 1)`: the record's constructor, as modifiers
                let mut mods = mods;
                if let Some(v) = val {
                    match v.as_slice() {
                        [Tok::Name(n), Tok::Sym('('), inner @ .., Tok::Sym(')')] if *n == class || n.rsplit('.').next() == class.rsplit('.').next() => {
                            let mut m = inner.to_vec();
                            if !mods.is_empty() && !m.is_empty() {
                                m.push(Tok::Sym(','));
                            }
                            m.extend(mods);
                            mods = m;
                        }
                        _ => return Err(format!("line {line}: `{id} = {}`: a component or record is given by modifiers (`{id}(…)`) or its record constructor (`{class}(…)`)", text(&v))),
                    }
                }
                c.items.push(Item::Comp { class: class.clone(), id, mods, ann, line });
            }
            if lx.is_sym(',') {
                lx.pos += 1;
                continue;
            }
            break;
        }
        lx.sym(';')?;
    }
    // equations (`initial equation` sections give start values) and algorithms
    loop {
        let next_is = |w: &str| matches!(lx.toks.get(lx.pos + 1), Some((Tok::Name(n), _)) if n == w);
        if lx.is_name("algorithm") {
            lx.pos += 1;
            algorithm(lx, &mut c)?;
        } else if lx.is_name("initial") && next_is("algorithm") {
            return lx.err("`initial algorithm` is not in the subset (start values go in an `initial equation` section)");
        } else if lx.is_name("equation") || (lx.is_name("initial") && next_is("equation")) {
            let initial = lx.is_name("initial");
            lx.pos += 1 + initial as usize;
            equations(lx, &mut c, initial)?;
        } else {
            break;
        }
    }
    end_of(lx, &c.name)?;
    Ok(c)
}

/// A parameter of the class whose value is a number.
fn const_of(c: &Class, name: &str) -> Option<f64> {
    c.items.iter().rev().find_map(|i| match i {
        Item::Param { id, val } if id == name => match val.as_slice() {
            [Tok::Num(v, _)] => Some(*v),
            [Tok::Sym('-'), Tok::Num(v, _)] => Some(-*v),
            _ => None,
        },
        _ => None,
    })
}

/// The value of a constant integer expression (numbers, + - * and parentheses).
fn const_int(toks: &[Tok]) -> Option<i64> {
    fn sum(t: &[Tok], i: &mut usize) -> Option<f64> {
        let mut v = prod(t, i)?;
        while let Some(Tok::Sym(c @ ('+' | '-'))) = t.get(*i) {
            *i += 1;
            let r = prod(t, i)?;
            v = if *c == '+' { v + r } else { v - r };
        }
        Some(v)
    }
    fn prod(t: &[Tok], i: &mut usize) -> Option<f64> {
        let mut v = atom(t, i)?;
        while let Some(Tok::Sym('*')) = t.get(*i) {
            *i += 1;
            v *= atom(t, i)?;
        }
        Some(v)
    }
    fn atom(t: &[Tok], i: &mut usize) -> Option<f64> {
        match t.get(*i)? {
            Tok::Num(v, _) => {
                *i += 1;
                Some(*v)
            }
            Tok::Sym('-') => {
                *i += 1;
                atom(t, i).map(|v| -v)
            }
            Tok::Sym('(') => {
                *i += 1;
                let v = sum(t, i)?;
                (t.get(*i) == Some(&Tok::Sym(')'))).then(|| *i += 1)?;
                Some(v)
            }
            _ => None,
        }
    }
    let mut i = 0;
    let v = sum(toks, &mut i)?;
    (i == toks.len() && v.fract() == 0.0).then_some(v as i64)
}

/// `x[2]`, `R[1 + 1].p`, `T[i, j]` with constant indices: the flattened names `x_2`, `R_2.p`,
/// `T_1_2`. An index that is not constant is left as it is.
fn collapse(toks: &[Tok], consts: &dyn Fn(&str) -> Option<f64>) -> Vec<Tok> {
    let mut out: Vec<Tok> = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        if let (Some(Tok::Name(n)), Some(Tok::Sym('['))) = (toks.get(i), toks.get(i + 1)) {
            // the index list up to the matching `]`
            let (mut j, mut depth) = (i + 1, 0);
            while j < toks.len() {
                match toks[j] {
                    Tok::Sym('[') => depth += 1,
                    Tok::Sym(']') => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
                j += 1;
            }
            // parameters of the model that are numbers count as constants
            let inner: Vec<Tok> = toks[i + 2..j.min(toks.len())].iter().map(|t| match t {
                Tok::Name(p) => consts(p).map_or_else(|| t.clone(), |v| Tok::Num(v, v.to_string())),
                t => t.clone(),
            }).collect();
            let idx: Option<Vec<i64>> = inner.split(|t| *t == Tok::Sym(',')).map(const_int).collect();
            if let (Some(idx), true) = (idx, j < toks.len()) {
                let mut name = n.clone();
                for k in idx {
                    name.push_str(&format!("_{k}"));
                }
                i = j + 1;
                // `R[1].p`: the connector of the element
                while let (Some(Tok::Sym('.')), Some(Tok::Name(m))) = (toks.get(i), toks.get(i + 1)) {
                    name.push('.');
                    name.push_str(m);
                    i += 2;
                }
                out.push(Tok::Name(name));
                continue;
            }
        }
        out.push(toks[i].clone());
        i += 1;
    }
    out
}

/// The elements of a reference with ranges in its indices (`R[1:3].p` → `R[1].p`, `R[2].p`,
/// `R[3].p`); itself when it has none; `None` for a range that is not constant.
fn ranges(toks: &[Tok], consts: &dyn Fn(&str) -> Option<f64>) -> Option<Vec<Vec<Tok>>> {
    let mut depth = 0;
    let mut open = None;
    for (i, t) in toks.iter().enumerate() {
        match t {
            Tok::Sym('[') => {
                depth += 1;
                open = Some(i);
            }
            Tok::Sym(']') => depth -= 1,
            Tok::Sym(':') if depth > 0 => {
                let st = open?;
                let end = st + toks[st..].iter().position(|t| *t == Tok::Sym(']'))?;
                let inner = &toks[st + 1..end];
                let num = |t: &[Tok]| -> Option<i64> {
                    let t: Option<Vec<Tok>> = t.iter().map(|x| match x {
                        Tok::Name(p) => consts(p).map(|v| Tok::Num(v, v.to_string())),
                        x => Some(x.clone()),
                    }).collect();
                    const_int(&t?)
                };
                let k = inner.iter().position(|t| *t == Tok::Sym(':'))?;
                let (from, to) = (num(&inner[..k])?, num(&inner[k + 1..])?);
                if to - from > 10_000 {
                    return None;
                }
                let mut out = Vec::new();
                for v in from..=to {
                    let mut el = toks[..=st].to_vec();
                    el.push(Tok::Num(v as f64, v.to_string()));
                    el.extend_from_slice(&toks[end..]);
                    out.extend(ranges(&el, consts)?);
                }
                return Some(out);
            }
            _ => {}
        }
    }
    Some(vec![toks.to_vec()])
}

/// An equation section (or a `for` loop's body), up to `end`, `equation`, `initial equation`
/// or the end of the tokens: connects, `lhs = rhs`, `for` loops (unrolled) and `when` with
/// `reinit`s.
/// Equations `(lhs, rhs, line)`, and the branches of an `if`: (condition, `None` for `else`;
/// its equations or assignments).
type Eqs = Vec<(Vec<Tok>, Vec<Tok>, usize)>;
type Branches = Vec<(Option<Vec<Tok>>, Eqs)>;

/// The tokens up to `then` (consumed), with the model's numeric parameters as they are.
fn condition(lx: &mut Lexer, c: &Class, what: &str) -> Result<Vec<Tok>, String> {
    let line = lx.line();
    let mut cond = Vec::new();
    while !lx.is_name("then") {
        match lx.next() {
            Some(t) => cond.push(t),
            None => return Err(format!("line {line}: the `{what}` has no `then`")),
        }
    }
    lx.pos += 1;
    if cond.is_empty() {
        return Err(format!("line {line}: the `{what}` has no condition"));
    }
    Ok(collapse(&cond, &|n| const_of(c, n)))
}

/// `if c1 then (e1) elseif c2 then (e2) else (e3)` as tokens, in parentheses.
fn if_tokens(branches: &[(Option<Vec<Tok>>, Vec<Tok>)]) -> Vec<Tok> {
    let mut out = vec![Tok::Sym('(')];
    for (k, (c, e)) in branches.iter().enumerate() {
        match c {
            Some(c) => {
                out.push(Tok::Name(if k == 0 { "if" } else { "elseif" }.into()));
                out.push(Tok::Sym('('));
                out.extend(c.iter().cloned());
                out.push(Tok::Sym(')'));
                out.push(Tok::Name("then".into()));
            }
            None => out.push(Tok::Name("else".into())),
        }
        out.push(Tok::Sym('('));
        out.extend(e.iter().cloned());
        out.push(Tok::Sym(')'));
    }
    out.push(Tok::Sym(')'));
    out
}

/// `expect end <word>;`
fn end_word(lx: &mut Lexer, word: &str, line: usize) -> Result<(), String> {
    if !(lx.is_name("end") && matches!(lx.toks.get(lx.pos + 1), Some((Tok::Name(w), _)) if w == word)) {
        return Err(format!("line {line}: the `{word}` has no `end {word};`"));
    }
    lx.pos += 2;
    lx.sym(';')
}

/// An `if` equation (after `if`): each branch gives the same variables, and the result is one
/// equation per variable with an if-expression, `x = if c then a else b`.
fn if_equation(lx: &mut Lexer, c: &Class, line: usize) -> Result<Eqs, String> {
    let mut branches: Branches = Vec::new();
    let mut cond = Some(condition(lx, c, "if")?);
    loop {
        let mut sub = c.clone();
        sub.eqs.clear();
        equations(lx, &mut sub, false)?;
        let mut eqs = Vec::new();
        for e in sub.eqs {
            match e {
                Equation::Plain(l, r, ln) => eqs.push((l, r, ln)),
                _ => return Err(format!("line {line}: inside an `if` equation only equations `x = …;` are in the subset (no `connect` or `when`)")),
            }
        }
        let was_else = cond.is_none();
        branches.push((cond.take(), eqs));
        if was_else {
            break;
        }
        if lx.is_name("elseif") {
            lx.pos += 1;
            cond = Some(condition(lx, c, "elseif")?);
        } else if lx.is_name("else") {
            lx.pos += 1;
        } else {
            return Err(format!("line {line}: an `if` equation needs an `else` branch, so that its variables have an equation either way"));
        }
    }
    end_word(lx, "if", line)?;
    let keys = |eqs: &[(Vec<Tok>, Vec<Tok>, usize)]| {
        let mut k: Vec<String> = eqs.iter().map(|e| text(&e.0)).collect();
        k.sort();
        k
    };
    let first = keys(&branches[0].1);
    for (_, eqs) in &branches {
        let k = keys(eqs);
        if k.windows(2).any(|w| w[0] == w[1]) {
            return Err(format!("line {line}: a branch of the `if` has two equations for the same left side; write each as `x = …`"));
        }
        if k != first {
            return Err(format!("line {line}: the branches of the `if` give different equations ({} in one, {} in another): each branch needs an equation for the same variables", first.join(", "), k.join(", ")));
        }
    }
    let mut out = Vec::new();
    for (lhs, _, ln) in &branches[0].1 {
        let parts: Vec<(Option<Vec<Tok>>, Vec<Tok>)> = branches.iter().map(|(c, eqs)| (c.clone(), eqs.iter().find(|e| e.0 == *lhs).unwrap().1.clone())).collect();
        out.push((lhs.clone(), if_tokens(&parts), *ln));
    }
    Ok(out)
}

/// An `algorithm` section: its assignments run in order, so each variable it assigns gets one
/// equation, its value at the end (`y := 0; if c then y := 1; end if;` → `y = if c then 1 else 0`).
fn algorithm(lx: &mut Lexer, c: &mut Class) -> Result<(), String> {
    let mut vals: Vec<(Vec<Tok>, Vec<Tok>, usize)> = Vec::new();
    let mut early: Vec<(String, usize)> = Vec::new();
    statements(lx, c, &mut vals, &mut early)?;
    for (n, line) in early {
        if vals.iter().any(|v| v.0 == [Tok::Name(n.clone())]) {
            return Err(format!("line {line}: `{n}` is used before the algorithm assigns it (an algorithm runs in order: assign it first)"));
        }
    }
    for (l, r, line) in vals {
        c.eqs.push(Equation::Plain(l, r, line));
    }
    Ok(())
}

/// The statements of an algorithm up to the end of its block, with the values assigned so far
/// in `vals` (later reads use them) and the names read before any assignment in `early`.
fn statements(lx: &mut Lexer, c: &Class, vals: &mut Vec<(Vec<Tok>, Vec<Tok>, usize)>, early: &mut Vec<(String, usize)>) -> Result<(), String> {
    let subst = |toks: &[Tok], vals: &[(Vec<Tok>, Vec<Tok>, usize)], early: &mut Vec<(String, usize)>, line: usize| -> Vec<Tok> {
        let mut out = Vec::new();
        for (k, t) in toks.iter().enumerate() {
            if let Tok::Name(n) = t {
                if let Some(v) = vals.iter().find(|v| v.0.len() == 1 && v.0[0] == *t) {
                    out.push(Tok::Sym('('));
                    out.extend(v.1.iter().cloned());
                    out.push(Tok::Sym(')'));
                    continue;
                }
                if toks.get(k + 1) != Some(&Tok::Sym('(')) && !early.iter().any(|e| e.0 == *n) {
                    early.push((n.clone(), line));
                }
            }
            out.push(t.clone());
        }
        out
    };
    while !["end", "equation", "initial", "algorithm", "else", "elseif", "protected", "public"].iter().any(|w| lx.is_name(w)) && lx.peek().is_some() {
        let line = lx.line();
        if lx.is_name("annotation") {
            lx.pos += 1;
            lx.group()?;
            lx.sym(';')?;
            continue;
        }
        if lx.is_name("if") {
            lx.pos += 1;
            let mut branches: Branches = Vec::new();
            let mut cond = Some(subst(&condition(lx, c, "if")?, vals, early, line));
            loop {
                let mut bv = vals.clone();
                statements(lx, c, &mut bv, early)?;
                let was_else = cond.is_none();
                branches.push((cond.take(), bv));
                if was_else {
                    break;
                }
                if lx.is_name("elseif") {
                    lx.pos += 1;
                    cond = Some(subst(&condition(lx, c, "elseif")?, vals, early, line));
                } else if lx.is_name("else") {
                    lx.pos += 1;
                } else {
                    break;
                }
            }
            end_word(lx, "if", line)?;
            // every variable a branch assigns: its value from each branch, or the one before
            let mut changed: Vec<Vec<Tok>> = Vec::new();
            for (_, bv) in &branches {
                for (k, v, _) in bv {
                    if !vals.iter().any(|o| o.0 == *k && o.1 == *v) && !changed.contains(k) {
                        changed.push(k.clone());
                    }
                }
            }
            for k in changed {
                let before = vals.iter().find(|o| o.0 == k).map(|o| o.1.clone());
                let mut parts: Vec<(Option<Vec<Tok>>, Vec<Tok>)> = Vec::new();
                for (cnd, bv) in &branches {
                    let v = bv.iter().find(|o| o.0 == k).map(|o| o.1.clone()).or_else(|| before.clone());
                    let Some(v) = v else {
                        return Err(format!("line {line}: `{}` is not assigned in every branch of the `if`: give it a value before the `if`", text(&k)));
                    };
                    parts.push((cnd.clone(), v));
                }
                if parts.last().is_some_and(|p| p.0.is_some()) {
                    let Some(b) = before.clone() else {
                        return Err(format!("line {line}: `{}` is assigned in an `if` without `else`: give it a value before the `if`", text(&k)));
                    };
                    parts.push((None, b));
                }
                let v = if_tokens(&parts);
                match vals.iter_mut().find(|o| o.0 == k) {
                    Some(o) => o.1 = v,
                    None => vals.push((k, v, line)),
                }
            }
            continue;
        }
        if lx.is_name("for") {
            // unrolled: the body once for each value of its variable, in order
            lx.pos += 1;
            let (var, from, to, body) = for_loop(lx, c, line)?;
            for k in from..=to {
                let mut sub = Lexer { toks: with_index(&body, &var, k), pos: 0 };
                statements(&mut sub, c, vals, early)?;
                if sub.peek().is_some() {
                    return sub.err("unexpected in the `for` loop");
                }
            }
            continue;
        }
        for w in ["while", "when", "reinit", "assert", "terminate", "return", "break"] {
            if lx.is_name(w) {
                return lx.err(format!("`{w}` in an algorithm is not in the subset (assignments `x := …;`, `if … then … end if;` and `for i in a:b loop … end for;`)"));
            }
        }
        let (mut stmt, mut depth) = (Vec::new(), 0i32);
        while let Some(t) = lx.peek().cloned() {
            match t {
                Tok::Sym(';') if depth == 0 => break,
                Tok::Sym('(' | '[' | '{') => depth += 1,
                Tok::Sym(')' | ']' | '}') => depth -= 1,
                _ => {}
            }
            lx.pos += 1;
            if !matches!(t, Tok::Str(_)) {
                stmt.push(t);
            }
        }
        lx.sym(';')?;
        let at = stmt.windows(2).position(|w| w == [Tok::Sym(':'), Tok::Sym('=')]);
        let Some(at) = at.filter(|&a| a > 0 && a + 2 < stmt.len()) else {
            return Err(format!("line {line}: a statement of an algorithm is `x := expression;`"));
        };
        let (lhs, rhs) = (collapse(&stmt[..at], &|n| const_of(c, n)), collapse(&stmt[at + 2..], &|n| const_of(c, n)));
        if lhs.iter().chain(&rhs).any(|t| *t == Tok::Sym('[')) {
            return Err(format!("line {line}: `{} := …`: an index must be a number, a parameter of the model or a `for` loop's variable", text(&lhs)));
        }
        // a whole array is assigned element by element, all from the values before
        let parts: Vec<_> = expand_arrays(c, &lhs, &rhs, line)?.into_iter().map(|(l, r)| (l, subst(&r, vals, early, line))).collect();
        for (lhs, rhs) in parts {
            match vals.iter_mut().find(|o| o.0 == lhs) {
                Some(o) => o.1 = rhs,
                None => vals.push((lhs, rhs, line)),
            }
        }
    }
    Ok(())
}

/// A `when` condition: one comparison `a < b` (its two sides, and whether it fires as
/// `a - b` rises), or comparisons joined by `and`, `or` and `not`, as one function `g` that
/// is positive while the condition holds (`min` for `and`, `max` for `or`): it fires as `g`
/// rises through zero.
fn when_condition(cond: &[Tok], line: usize) -> Result<(Vec<Tok>, Vec<Tok>, bool), String> {
    let bad = cond.iter().any(|t| matches!(t, Tok::Name(n) if matches!(n.as_str(), "sample" | "initial" | "terminal" | "change" | "edge")) || matches!(t, Tok::Sym('{')));
    let compound = cond.iter().any(|t| matches!(t, Tok::Name(n) if matches!(n.as_str(), "and" | "or" | "not")));
    let msg = || format!("line {line}: `when {}`: the condition is a comparison `a < b`, `a <= b`, `a > b` or `a >= b`, or comparisons joined by `and`, `or` and `not`", text(cond));
    if bad {
        return Err(msg());
    }
    if !compound {
        let at = cond.iter().position(|t| matches!(t, Tok::Sym('<' | '>'))).ok_or_else(msg)?;
        if cond.get(at + 1) == Some(&Tok::Sym('>')) || cond.windows(2).any(|w| w == [Tok::Sym('='), Tok::Sym('=')]) {
            return Err(msg());
        }
        let rising = cond[at] == Tok::Sym('>');
        let skip = at + 1 + (cond.get(at + 1) == Some(&Tok::Sym('='))) as usize;
        let (l, r) = (cond[..at].to_vec(), cond[skip..].to_vec());
        if l.is_empty() || r.is_empty() {
            return Err(msg());
        }
        return Ok((l, r, rising));
    }
    let g = guard(cond).ok_or_else(msg)?;
    Ok((g, vec![Tok::Num(0.0, "0".into())], true))
}

/// `t` split at the word `w` outside parentheses.
fn split_word<'a>(t: &'a [Tok], w: &str) -> Vec<&'a [Tok]> {
    let (mut out, mut depth, mut st) = (Vec::new(), 0i32, 0);
    for (k, x) in t.iter().enumerate() {
        match x {
            Tok::Sym('(') => depth += 1,
            Tok::Sym(')') => depth -= 1,
            Tok::Name(n) if depth == 0 && n == w => {
                out.push(&t[st..k]);
                st = k + 1;
            }
            _ => {}
        }
    }
    out.push(&t[st..]);
    out
}

/// A condition of comparisons, `and`, `or` and `not` as a function positive while it holds.
fn guard(t: &[Tok]) -> Option<Vec<Tok>> {
    let call = |f: &str, parts: Vec<Vec<Tok>>| -> Vec<Tok> {
        parts.into_iter().reduce(|a, b| {
            let mut out = vec![Tok::Name(f.into()), Tok::Sym('(')];
            out.extend(a);
            out.push(Tok::Sym(','));
            out.extend(b);
            out.push(Tok::Sym(')'));
            out
        }).unwrap()
    };
    let ors = split_word(t, "or");
    if ors.len() > 1 {
        return Some(call("max", ors.into_iter().map(guard).collect::<Option<_>>()?));
    }
    let ands = split_word(t, "and");
    if ands.len() > 1 {
        return Some(call("min", ands.into_iter().map(guard).collect::<Option<_>>()?));
    }
    if let [Tok::Name(n), rest @ ..] = t {
        if n == "not" {
            let mut out = vec![Tok::Sym('-'), Tok::Sym('(')];
            out.extend(guard(rest)?);
            out.push(Tok::Sym(')'));
            return Some(out);
        }
    }
    // a comparison outside parentheses, or a condition in parentheses
    let mut depth = 0i32;
    let mut at = None;
    for (k, x) in t.iter().enumerate() {
        match x {
            Tok::Sym('(') => depth += 1,
            Tok::Sym(')') => depth -= 1,
            Tok::Sym('<' | '>') if depth == 0 => {
                at = Some(k);
                break;
            }
            _ => {}
        }
    }
    let Some(at) = at else {
        return match t {
            [Tok::Sym('('), inner @ .., Tok::Sym(')')] => guard(inner),
            _ => None,
        };
    };
    if t.get(at + 1) == Some(&Tok::Sym('>')) {
        return None;
    }
    let skip = at + 1 + (t.get(at + 1) == Some(&Tok::Sym('='))) as usize;
    let (l, r) = (&t[..at], &t[skip..]);
    if l.is_empty() || r.is_empty() || r.iter().any(|x| matches!(x, Tok::Sym('<' | '>'))) {
        return None;
    }
    let (a, b) = if t[at] == Tok::Sym('>') { (l, r) } else { (r, l) };
    let mut out = vec![Tok::Sym('(')];
    out.extend(a.iter().cloned());
    out.extend([Tok::Sym(')'), Tok::Sym('-'), Tok::Sym('(')]);
    out.extend(b.iter().cloned());
    out.push(Tok::Sym(')'));
    Some(out)
}

fn equations(lx: &mut Lexer, c: &mut Class, initial: bool) -> Result<(), String> {
    while !["end", "equation", "initial", "algorithm", "else", "elseif"].iter().any(|w| lx.is_name(w)) && lx.peek().is_some() {
        if lx.is_name("annotation") {
            lx.pos += 1;
            let a = lx.group()?;
            c.t_end = number_of(&a, "StopTime").or(c.t_end);
            c.dt = number_of(&a, "Interval").or(c.dt);
            lx.sym(';')?;
            continue;
        }
        let line = lx.line();
        if lx.is_name("if") {
            if initial {
                return lx.err("`if` in an initial equation");
            }
            lx.pos += 1;
            for (l, r, ln) in if_equation(lx, c, line)? {
                c.eqs.push(Equation::Plain(l, r, ln));
            }
            continue;
        }
        if lx.is_name("for") {
            lx.pos += 1;
            let (var, from, to, body) = for_loop(lx, c, line)?;
            for k in from..=to {
                let mut sub = Lexer { toks: with_index(&body, &var, k), pos: 0 };
                equations(&mut sub, c, initial)?;
                if sub.peek().is_some() {
                    return sub.err("unexpected in the `for` loop");
                }
            }
            continue;
        }
        if lx.is_name("when") {
            if initial {
                return lx.err("`when` in an initial equation");
            }
            lx.pos += 1;
            let mut cond = Vec::new();
            while !lx.is_name("then") && lx.peek().is_some() {
                cond.push(lx.next().unwrap());
            }
            lx.pos += 1;
            let (mut l, mut r, mut rising) = when_condition(&collapse(&cond, &|n| const_of(c, n)), line)?;
            let mut reinits = Vec::new();
            let mut wline = line;
            while !lx.is_name("end") && lx.peek().is_some() {
                let l2 = lx.line();
                if lx.is_name("elsewhen") {
                    // a branch of its own: a `when` of the same block, after this one
                    if reinits.is_empty() {
                        return Err(format!("line {wline}: a `when` with nothing to do: inside `when` only `reinit(x, value);` is in the subset"));
                    }
                    c.eqs.push(Equation::When { lhs: l.clone(), rhs: r.clone(), rising, reinits: std::mem::take(&mut reinits), line: wline });
                    lx.pos += 1;
                    let mut cond = Vec::new();
                    while !lx.is_name("then") && lx.peek().is_some() {
                        cond.push(lx.next().unwrap());
                    }
                    lx.pos += 1;
                    (l, r, rising) = when_condition(&collapse(&cond, &|n| const_of(c, n)), l2)?;
                    wline = l2;
                    continue;
                }
                if !lx.is_name("reinit") {
                    return Err(format!("line {l2}: inside `when` only `reinit(x, value);` is in the subset"));
                }
                lx.pos += 1;
                let g = collapse(&lx.group()?, &|n| const_of(c, n));
                lx.sym(';')?;
                let (x, next) = until_comma(&g, 0);
                let v = g.get(next + 1..).map(<[Tok]>::to_vec).unwrap_or_default();
                match x.as_slice() {
                    [Tok::Name(x)] if !v.is_empty() => reinits.push((x.clone(), v)),
                    _ => return Err(format!("line {l2}: `reinit` takes a state and its new value: `reinit(v, -e*pre(v));`")),
                }
            }
            if !(lx.is_name("end") && matches!(lx.toks.get(lx.pos + 1), Some((Tok::Name(w), _)) if w == "when")) {
                return lx.err("the `when` has no `end when;`");
            }
            if reinits.is_empty() {
                return Err(format!("line {wline}: a `when` with nothing to do: inside `when` only `reinit(x, value);` is in the subset"));
            }
            lx.pos += 2;
            lx.sym(';')?;
            c.eqs.push(Equation::When { lhs: l, rhs: r, rising, reinits, line: wline });
            continue;
        }
        if lx.is_name("connect") {
            lx.pos += 1;
            let g = lx.group()?;
            if initial {
                return Err(format!("line {line}: `connect` in an initial equation"));
            }
            if lx.is_name("annotation") {
                lx.pos += 1;
                lx.group()?;
            }
            lx.sym(';')?;
            // the two ends, each with its ranges unrolled (`R[1:n-1].n`)
            let (a, next) = until_comma(&g, 0);
            let b = g.get(next + 1..).map(<[Tok]>::to_vec).unwrap_or_default();
            if a.is_empty() || b.is_empty() || b.contains(&Tok::Sym(',')) && until_comma(&b, 0).1 < b.len() {
                return Err(format!("line {line}: connect needs two connectors"));
            }
            let mut sides = Vec::new();
            for side in [a, b] {
                let els = ranges(&side, &|n| const_of(c, n)).ok_or_else(|| format!("line {line}: `connect({})`: a range is `a:b` with numbers or parameters of the model", text(&g)))?;
                let mut names = Vec::new();
                for el in els {
                    let el = collapse(&el, &|n| const_of(c, n));
                    if el.contains(&Tok::Sym('[')) {
                        return Err(format!("line {line}: `connect({})`: an index must be a number, a range `1:n` or a `for` loop's variable", text(&g)));
                    }
                    names.push(unbracket(&text(&el)));
                }
                sides.push(names);
            }
            if sides[0].len() != sides[1].len() {
                return Err(format!("line {line}: `connect({})`: the two sides have {} and {} elements", text(&g), sides[0].len(), sides[1].len()));
            }
            for (x, y) in sides[0].iter().zip(&sides[1]) {
                c.eqs.push(Equation::Connect(x.clone(), y.clone(), line));
            }
            continue;
        }
        // lhs = rhs;
        let (mut lhs, mut rhs, mut seen, mut depth) = (Vec::new(), Vec::new(), false, 0i32);
        while let Some(t) = lx.peek().cloned() {
            match t {
                Tok::Sym(';') if depth == 0 => break,
                Tok::Sym('(' | '[' | '{') => depth += 1,
                Tok::Sym(')' | ']' | '}') => depth -= 1,
                _ => {}
            }
            lx.pos += 1;
            if t == Tok::Sym('=') && depth == 0 && !seen {
                seen = true;
                continue;
            }
            if matches!(t, Tok::Str(_)) {
                continue;
            }
            if seen { rhs.push(t) } else { lhs.push(t) }
        }
        lx.sym(';')?;
        if !seen || lhs.is_empty() || rhs.is_empty() {
            return Err(format!("line {line}: an equation is `lhs = rhs;`"));
        }
        let (lhs, rhs) = (collapse(&lhs, &|n| const_of(c, n)), collapse(&rhs, &|n| const_of(c, n)));
        if lhs.iter().chain(&rhs).any(|t| *t == Tok::Sym('[')) {
            return Err(format!("line {line}: `{} = …`: an index must be a number, a parameter of the model or a `for` loop's variable", text(&lhs)));
        }
        for (lhs, rhs) in expand_arrays(c, &lhs, &rhs, line)? {
            if initial {
                c.init_eqs.push((lhs, rhs, line));
            } else {
                c.eqs.push(Equation::Plain(lhs, rhs, line));
            }
        }
    }
    Ok(())
}

/// A loop's variable, first and last values, and body.
type ForLoop = (String, i64, i64, Vec<(Tok, usize)>);
/// The two sides of an equation or an assignment.
type Sides = (Vec<Tok>, Vec<Tok>);

/// A `for i in a:b loop … end for;` after the `for`: the variable, the range and the body's
/// tokens (`a` and `b` are numbers or parameters of the model that are numbers).
fn for_loop(lx: &mut Lexer, c: &Class, line: usize) -> Result<ForLoop, String> {
    let var = lx.name()?;
    if !lx.is_name("in") {
        return lx.err("a `for` loop is `for i in 1:n loop … end for;`");
    }
    lx.pos += 1;
    let mut range = Vec::new();
    while !lx.is_name("loop") && lx.peek().is_some() {
        range.push(lx.next().unwrap());
    }
    lx.pos += 1;
    // numbers, and parameters of the model whose values are numbers (`n - 1`)
    let bound = |t: &[Tok]| -> Option<i64> {
        let t: Option<Vec<Tok>> = t.iter().map(|x| match x {
            Tok::Name(p) => const_of(c, p).map(|v| Tok::Num(v, v.to_string())),
            x => Some(x.clone()),
        }).collect();
        const_int(&t?)
    };
    let parts: Vec<&[Tok]> = range.split(|t| *t == Tok::Sym(':')).collect();
    let (from, to) = match parts.as_slice() {
        [a, b] => (bound(a), bound(b)),
        _ => (None, None),
    };
    let (Some(from), Some(to)) = (from, to) else {
        return Err(format!("line {line}: `for {var} in {}`: the range is `a:b` with numbers or parameters of the model that are numbers", text(&range)));
    };
    // the body, up to the matching `end for;`
    let (st, mut depth) = (lx.pos, 1);
    loop {
        match (lx.peek(), lx.toks.get(lx.pos + 1).map(|t| &t.0)) {
            (None, _) => return Err(format!("line {line}: the `for` loop has no `end for;`")),
            (Some(Tok::Name(e)), Some(Tok::Name(f))) if e == "end" && f == "for" => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
                lx.pos += 2;
            }
            (Some(Tok::Name(f)), _) if f == "for" => {
                depth += 1;
                lx.pos += 1;
            }
            _ => lx.pos += 1,
        }
    }
    let body: Vec<(Tok, usize)> = lx.toks[st..lx.pos].to_vec();
    lx.pos += 2;
    lx.sym(';')?;
    if to - from > 10_000 {
        return Err(format!("line {line}: the `for` loop is too long"));
    }
    Ok((var, from, to, body))
}

/// The tokens of a loop body with its variable replaced by `k`.
fn with_index(body: &[(Tok, usize)], var: &str, k: i64) -> Vec<(Tok, usize)> {
    body.iter().map(|(t, l)| (if matches!(t, Tok::Name(n) if n == var) { Tok::Num(k as f64, k.to_string()) } else { t.clone() }, *l)).collect()
}

/// The length of `name` if it is an array of numbers of the class (`Real x[3]` declares
/// x_1 … x_3).
fn array_len(c: &Class, name: &str) -> Option<usize> {
    let has = |id: &str| c.items.iter().any(|it| matches!(it, Item::Var { id: v, .. } | Item::Param { id: v, .. } if v == id));
    if has(name) || !has(&format!("{name}_1")) {
        return None;
    }
    Some((1..).take_while(|k| has(&format!("{name}_{k}"))).count())
}

/// Whole arrays in an equation or an assignment, element by element: `der(x) = -k * x` with
/// `Real x[3]` is three equations, `{1, 2, 3}` gives its k-th element and `sum(x)` is
/// `x_1 + x_2 + x_3`. The sides, unchanged, when there are no arrays.
fn expand_arrays(c: &Class, lhs: &[Tok], rhs: &[Tok], line: usize) -> Result<Vec<Sides>, String> {
    // sum(x)
    let sums = |t: &[Tok]| -> Vec<Tok> {
        let mut out = Vec::new();
        let mut i = 0;
        while i < t.len() {
            if let (Some(Tok::Name(f)), Some(Tok::Sym('(')), Some(Tok::Name(x)), Some(Tok::Sym(')'))) = (t.get(i), t.get(i + 1), t.get(i + 2), t.get(i + 3)) {
                if let (true, Some(n)) = (f == "sum", array_len(c, x)) {
                    out.push(Tok::Sym('('));
                    for k in 1..=n {
                        if k > 1 {
                            out.push(Tok::Sym('+'));
                        }
                        out.push(Tok::Name(format!("{x}_{k}")));
                    }
                    out.push(Tok::Sym(')'));
                    i += 4;
                    continue;
                }
            }
            out.push(t[i].clone());
            i += 1;
        }
        out
    };
    let (lhs, rhs) = (sums(lhs), sums(rhs));
    let mut size: Option<(usize, String)> = None;
    for (k, t) in lhs.iter().chain(&rhs).enumerate() {
        let Tok::Name(n) = t else { continue };
        let next = if k < lhs.len() { lhs.get(k + 1) } else { rhs.get(k - lhs.len() + 1) };
        if next == Some(&Tok::Sym('(')) {
            continue;
        }
        if let Some(len) = array_len(c, n) {
            match &size {
                Some((m, other)) if *m != len => {
                    return Err(format!("line {line}: `{} = {}`: the arrays `{other}` and `{n}` have {m} and {len} elements", text(&lhs), text(&rhs)));
                }
                _ => size = Some((len, n.clone())),
            }
        }
    }
    let Some((n, _)) = size else {
        return Ok(vec![(lhs, rhs)]);
    };
    let el = |t: &[Tok], k: usize| -> Vec<Tok> {
        let mut out = Vec::new();
        let mut i = 0;
        while i < t.len() {
            match &t[i] {
                Tok::Name(x) if t.get(i + 1) != Some(&Tok::Sym('(')) && array_len(c, x).is_some() => out.push(Tok::Name(format!("{x}_{}", k + 1))),
                Tok::Sym('{') => {
                    // the literal up to its matching `}`
                    let (mut j, mut depth) = (i, 0);
                    while j < t.len() {
                        match t[j] {
                            Tok::Sym('{') => depth += 1,
                            Tok::Sym('}') => {
                                depth -= 1;
                                if depth == 0 {
                                    break;
                                }
                            }
                            _ => {}
                        }
                        j += 1;
                    }
                    out.push(Tok::Sym('('));
                    out.extend(element(&t[i..=j.min(t.len() - 1)], k));
                    out.push(Tok::Sym(')'));
                    i = j;
                }
                x => out.push(x.clone()),
            }
            i += 1;
        }
        out
    };
    Ok((0..n).map(|k| (el(&lhs, k), el(&rhs, k))).collect())
}

/// Apply modifiers `(path, value)` to a flattened class: parameters, start values and the
/// modifiers of its components (appended, so that a later one wins). `what` names the place
/// for the messages.
fn apply_mods(c: &mut Class, ms: Vec<(String, Vec<Tok>)>, line: usize, what: &str) -> Result<(), String> {
    let ids: Vec<String> = c.items.iter().map(|i| i.id().to_string()).collect();
    for (path, v) in ms {
        if v.is_empty() {
            continue;
        }
        // into a flattened record or submodel: `d.R` → `d_R`
        let path = resolve(&path, &ids);
        let (head, rest) = path.split_once('.').map_or((path.as_str(), None), |(h, r)| (h, Some(r)));
        let Some(item) = c.items.iter_mut().find(|i| i.id() == head) else {
            return Err(format!("line {line}: {what}: `{}` has no `{head}`", c.name));
        };
        match (item, rest) {
            (Item::Param { val, .. }, None) => *val = v,
            (Item::Var { start, .. }, Some("start")) => *start = Some(v),
            (Item::Comp { mods, .. }, Some(r)) => {
                if !mods.is_empty() {
                    mods.push(Tok::Sym(','));
                }
                mods.extend(mod_tokens(r, &v));
            }
            _ => return Err(format!("line {line}: {what}: `{path} = …` is not in the subset")),
        }
    }
    Ok(())
}

/// A name inside a model used as component `p`, as the flattened model names it: `p_R1.p` for
/// `R1.p` when `R1` is one of its own (`own`), else unchanged.
fn prefixed(n: &str, p: &str, own: &[String]) -> String {
    let (h, rest) = n.split_once('.').map_or((n, None), |(h, r)| (h, Some(r)));
    if own.iter().any(|o| o == h) {
        match rest {
            Some(r) => format!("{p}_{h}.{r}"),
            None => format!("{p}_{h}"),
        }
    } else {
        n.to_string()
    }
}

fn prefix_toks(toks: &[Tok], p: &str, own: &[String]) -> Vec<Tok> {
    toks.iter().map(|t| if let Tok::Name(n) = t { Tok::Name(prefixed(n, p, own)) } else { t.clone() }).collect()
}


/// The position in an annotation (its origin, or the middle of its extent).
fn position(ann: &[Tok]) -> Option<(f64, f64)> {
    if let Some(o) = numbers_after(ann, "origin").filter(|o| o.len() == 2) {
        Some((o[0], o[1]))
    } else {
        numbers_after(ann, "extent").filter(|e| e.len() == 4).map(|e| ((e[0] + e[2]) / 2.0, (e[1] + e[3]) / 2.0))
    }
}

fn origin_ann(x: f64, y: f64) -> Vec<Tok> {
    vec![Tok::Name("origin".into()), Tok::Sym('='), Tok::Sym('{'), Tok::Num(x, x.to_string()), Tok::Sym(','), Tok::Num(y, y.to_string()), Tok::Sym('}')]
}

/// A class with its `extends` resolved (the base's declarations and equations first, then its
/// own; `extends Base(p = 2, R1(R = 5))` changes the base's parameters and components), its
/// initial equations made start values, and every component that is a model of the file or
/// its folder replaced by that model's contents, named `sub_…` (a model's connectors become
/// junctions, `sub_p`, resolved when the connections are made).
fn flatten(name: &str, classes: &[Class], imports: &[(String, String)], depth: usize) -> Result<Class, String> {
    let c = find_class(name, classes).ok_or_else(|| format!("there is no model `{name}` in the file or its folder"))?;
    if depth > 20 {
        return Err(format!("`{name}` contains or extends itself"));
    }
    let mut out = Class { name: c.name.clone(), partial: c.partial, ..Default::default() };
    for (base, mods, line) in &c.extends {
        // icons and other library classes without equations change nothing
        if base.starts_with("Modelica.Icons.") || base.starts_with("Icons.") {
            continue;
        }
        if find_class(base, classes).is_none() {
            return Err(format!("line {line}: `extends {base}`: only models of the same file or folder (and Modelica.Icons) can be extended"));
        }
        let mut b = flatten(base, classes, imports, depth + 1)?;
        let mut ms = Vec::new();
        modifiers(mods, "", &mut ms).map_err(|e| format!("line {line}: {e}"))?;
        apply_mods(&mut b, ms, *line, &format!("`extends {base}(…)`"))?;
        out.items.extend(b.items);
        out.eqs.extend(b.eqs);
        out.steady = out.steady.or(b.steady);
        out.t_end = b.t_end.or(out.t_end);
        out.dt = b.dt.or(out.dt);
    }
    for it in &c.items {
        // a redeclared parameter or start value replaces the base's
        if let Some(k) = out.items.iter().position(|i| i.id() == it.id()) {
            out.items[k] = it.clone();
        } else {
            out.items.push(it.clone());
        }
    }
    out.eqs.extend(c.eqs.iter().cloned());
    out.t_end = c.t_end.or(out.t_end);
    out.dt = c.dt.or(out.dt);
    // components that are models: their contents, prefixed
    let mut items = Vec::new();
    let mut subs: Vec<String> = Vec::new();
    for it in std::mem::take(&mut out.items) {
        let Item::Comp { class, id, mods, ann, line } = &it else {
            items.push(it);
            continue;
        };
        if mapping(class, imports).is_some() || find_class(class, classes).is_none() {
            items.push(it);
            continue;
        }
        let mut sub = flatten(class, classes, imports, depth + 1).map_err(|e| format!("{e} (in `{id}`, line {line})"))?;
        let mut ms = Vec::new();
        modifiers(mods, "", &mut ms).map_err(|e| format!("line {line}: {e}"))?;
        apply_mods(&mut sub, ms, *line, &format!("`{id}`"))?;
        let own: Vec<String> = sub.items.iter().map(|i| i.id().to_string()).collect();
        let (ox, oy) = position(ann).unwrap_or((0.0, 0.0));
        for si in sub.items {
            items.push(match si {
                Item::Param { id: pid, val } => Item::Param { id: format!("{id}_{pid}"), val: prefix_toks(&val, id, &own) },
                Item::Var { id: vid, start, line } => Item::Var { id: format!("{id}_{vid}"), start: start.map(|s| prefix_toks(&s, id, &own)), line },
                Item::Port { id: pid, signal, line } => Item::Port { id: format!("{id}_{pid}"), signal, line },
                Item::Comp { class, id: cid, mods, ann: a, line } => {
                    let mut ms = Vec::new();
                    modifiers(&mods, "", &mut ms).map_err(|e| format!("line {line}: {e}"))?;
                    let ms: Vec<(String, Vec<Tok>)> = ms.into_iter().map(|(p, v)| (p, prefix_toks(&v, id, &own))).collect();
                    // the submodel's own layout, moved to the component's place
                    let (ix, iy) = position(&a).unwrap_or((0.0, 0.0));
                    Item::Comp { class, id: format!("{id}_{cid}"), mods: mods_tokens(&ms), ann: origin_ann(ox + ix, oy + iy), line }
                }
            });
        }
        for e in sub.eqs {
            out.eqs.push(match e {
                Equation::Connect(a, b, line) => Equation::Connect(prefixed(&a, id, &own), prefixed(&b, id, &own), line),
                Equation::Plain(l, r, line) => Equation::Plain(prefix_toks(&l, id, &own), prefix_toks(&r, id, &own), line),
                Equation::When { lhs, rhs, rising, reinits, line } => Equation::When {
                    lhs: prefix_toks(&lhs, id, &own),
                    rhs: prefix_toks(&rhs, id, &own),
                    rising,
                    reinits: reinits.into_iter().map(|(x, v)| (prefixed(&x, id, &own), prefix_toks(&v, id, &own))).collect(),
                    line,
                },
            });
        }
        out.steady = out.steady.or(sub.steady);
        subs.push(id.clone());
    }
    out.items = items;
    // the model's own names of the insides of its submodels and records, as flattened
    // (`d.R` → `d_R`, `sub.d.R` → `sub_d_R`, `sub.R1.p` → `sub_R1.p`)
    let ids: Vec<String> = out.items.iter().map(|i| i.id().to_string()).collect();
    let deep = |n: &str| -> String {
        match n.split_once('.') {
            Some((h, _)) if subs.iter().any(|s| s == h) => resolve(n, &ids),
            _ => n.to_string(),
        }
    };
    let deep_toks = |t: &mut Vec<Tok>| {
        for t in t.iter_mut() {
            if let Tok::Name(n) = t {
                *n = deep(n);
            }
        }
    };
    if !subs.is_empty() {
        for it in &mut out.items {
            match it {
                Item::Param { val, .. } => deep_toks(val),
                Item::Var { start: Some(s), .. } => deep_toks(s),
                Item::Comp { mods, .. } => deep_toks(mods),
                _ => {}
            }
        }
    }
    let into_sub = |n: &str, _: &[String]| deep(n);
    if !subs.is_empty() {
        let n = out.eqs.len();
        for e in &mut out.eqs[..n] {
            match e {
                Equation::Connect(a, b, _) => {
                    *a = into_sub(a, &subs);
                    *b = into_sub(b, &subs);
                }
                Equation::Plain(l, r, _) => {
                    for t in l.iter_mut().chain(r.iter_mut()) {
                        if let Tok::Name(n) = t {
                            *n = into_sub(n, &subs);
                        }
                    }
                }
                Equation::When { lhs, rhs, reinits, .. } => {
                    for t in lhs.iter_mut().chain(rhs.iter_mut()).chain(reinits.iter_mut().flat_map(|r| r.1.iter_mut())) {
                        if let Tok::Name(n) = t {
                            *n = into_sub(n, &subs);
                        }
                    }
                    for r in reinits.iter_mut() {
                        r.0 = into_sub(&r.0, &subs);
                    }
                }
            }
        }
    }
    // initial equations: `x = v` or `C1.v = v` (also `sub.C1.v = v`) as start values
    for (lhs, rhs, line) in &c.init_eqs {
        // `der(C1.v) = 0`: a steady start
        if let ([Tok::Name(d), Tok::Sym('('), Tok::Name(x), Tok::Sym(')')], [Tok::Num(z, _)]) = (lhs.as_slice(), rhs.as_slice()) {
            if d == "der" && *z == 0.0 {
                let x = into_sub(&into_sub(x, &subs), &subs);
                if !x.contains('.') {
                    return Err(format!("line {line}: `der({x}) = 0`: a steady start of the model's own equations is not in the subset (it is for the states of components, `der(C1.v) = 0`)"));
                }
                out.steady.get_or_insert(*line);
                continue;
            }
        }
        let target = match lhs.as_slice() {
            [Tok::Name(n)] => into_sub(&into_sub(n, &subs), &subs),
            _ => return Err(format!("line {line}: an initial equation is `x = value;` for a variable or a component's start value (`C1.v = 0;`)")),
        };
        let path = match target.split_once('.') {
            Some((h, r)) => format!("{h}.{r}.start"),
            None => format!("{target}.start"),
        };
        if rhs.iter().any(|t| matches!(t, Tok::Name(n) if n == "der" || n == "time")) {
            return Err(format!("line {line}: initial equations with `der` or `time` on the right are not in the subset (a steady start is `der(C1.v) = 0;`)"));
        }
        apply_mods(&mut out, vec![(path, rhs.clone())], *line, "initial equation")?;
    }
    // `connect(R.n, C.p)` of arrays of components or connectors: element by element
    let mut eqs = Vec::new();
    for e in std::mem::take(&mut out.eqs) {
        let Equation::Connect(a, b, line) = &e else {
            eqs.push(e);
            continue;
        };
        let (ea, eb) = (array_end(a, &out.items), array_end(b, &out.items));
        if ea.len() != eb.len() {
            return Err(format!("line {line}: `connect({a}, {b})`: `{a}` has {} elements and `{b}` {}", ea.len(), eb.len()));
        }
        for (x, y) in ea.into_iter().zip(eb) {
            eqs.push(Equation::Connect(x, y, *line));
        }
    }
    out.eqs = eqs;
    Ok(out)
}

/// A dotted name inside flattened submodels and records: joined by `_` as far as the parts
/// name declarations (`sub.d.R` → `sub_d_R`, `sub.R1.p` → `sub_R1.p`).
fn resolve(n: &str, ids: &[String]) -> String {
    let mut parts = n.split('.');
    let mut cur = parts.next().unwrap_or_default().to_string();
    let rest: Vec<&str> = parts.collect();
    let mut k = 0;
    while k < rest.len() {
        let next = format!("{cur}_{}", rest[k]);
        if ids.iter().any(|i| *i == next || i.starts_with(&format!("{next}_"))) {
            cur = next;
            k += 1;
        } else {
            break;
        }
    }
    std::iter::once(cur).chain(rest[k..].iter().map(|s| s.to_string())).collect::<Vec<_>>().join(".")
}

/// The ends a `connect` end stands for: itself, or the elements of an array of components or
/// connectors (`R.p` → `R_1.p`, `R_2.p`; `p` → `p_1`, `p_2`; `sub.p` → `sub_1_p`, …).
fn array_end(e: &str, items: &[Item]) -> Vec<String> {
    let is = |id: &str, comp: bool| items.iter().any(|i| i.id() == id && (matches!(i, Item::Comp { .. }) == comp));
    let (h, rest) = e.split_once('.').map_or((e, None), |(h, r)| (h, Some(r)));
    if is(e, false) || (rest.is_some() && is(h, true)) {
        return vec![e.to_string()];
    }
    let mut out = Vec::new();
    for k in 1.. {
        let el = match rest {
            None if is(&format!("{h}_{k}"), false) => format!("{h}_{k}"),
            Some(r) if is(&format!("{h}_{k}"), true) => format!("{h}_{k}.{r}"),
            Some(r) if is(&format!("{h}_{k}_{r}"), false) => format!("{h}_{k}_{r}"),
            _ => break,
        };
        out.push(el);
    }
    if out.is_empty() {
        out.push(e.to_string());
    }
    out
}

fn find_class<'a>(name: &str, classes: &'a [Class]) -> Option<&'a Class> {
    classes.iter().rev().find(|c| c.name == name || c.name.rsplit('.').next() == Some(name) || c.name.ends_with(&format!(".{name}")))
}

/// The names of the models in a Modelica file, the one [`import`] reads last.
pub fn models(src: &str) -> Result<Vec<String>, String> {
    let mut lx = Lexer { toks: lex(src)?, pos: 0 };
    let (classes, _) = parse_file(&mut lx)?;
    Ok(classes.iter().filter(|c| !c.partial && !c.record).map(|c| c.name.clone()).collect())
}

/// Import the Modelica model in `src` as the JSON of a Numera model: the last model of the
/// file that is not partial.
pub fn import(src: &str) -> Result<J, String> {
    import_model(src, None)
}

/// Import the model `name` of the file (or the last one that is not partial).
pub fn import_model(src: &str, name: Option<&str>) -> Result<J, String> {
    import_with(src, name, Vec::new(), Vec::new())
}

/// Import a Modelica file: as [`import_model`], with the models of the other `.mo` files in
/// its folder (and of package folders there, `Lib/package.mo` and its files) to use as
/// components or to extend. Those files are read only as far as they parse; a model that is
/// used and missing is an error.
pub fn import_file(path: &std::path::Path, name: Option<&str>) -> Result<J, String> {
    let src = std::fs::read_to_string(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let (mut lib, mut lib_imports, mut skipped) = (Vec::new(), Vec::new(), Vec::new());
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()).or(Some(std::path::Path::new("."))) {
        let me = path.canonicalize().ok();
        library_files(dir, me.as_deref(), &mut lib, &mut lib_imports, &mut skipped, 0);
    }
    // a model that is not found may be in a file that did not parse: say which
    import_with(&src, name, lib, lib_imports).map_err(|e| {
        if skipped.is_empty() || !(e.contains("no counterpart") || e.contains("no model")) {
            return e;
        }
        format!("{e} (not read, as they do not parse: {})", skipped.join("; "))
    })
}

/// The models of the `.mo` files in `dir` (not `skip`), and of its package folders.
fn library_files(dir: &std::path::Path, skip: Option<&std::path::Path>, classes: &mut Vec<Class>, imports: &mut Imports, skipped: &mut Vec<String>, depth: usize) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut paths: Vec<std::path::PathBuf> = entries.filter_map(|e| e.ok().map(|e| e.path())).collect();
    paths.sort();
    for p in paths {
        if p.is_dir() {
            if depth < 4 && p.join("package.mo").is_file() {
                library_files(&p, skip, classes, imports, skipped, depth + 1);
            }
            continue;
        }
        if p.extension().and_then(|e| e.to_str()) != Some("mo") || p.canonicalize().ok().as_deref() == skip {
            continue;
        }
        let Ok(src) = std::fs::read_to_string(&p) else { continue };
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        match lex(&src).and_then(|toks| parse_file(&mut Lexer { toks, pos: 0 })) {
            Ok((cs, im)) => {
                classes.extend(cs);
                imports.extend(im);
            }
            Err(e) => skipped.push(format!("{name}: {e}")),
        }
    }
}

fn import_with(src: &str, name: Option<&str>, mut classes: Vec<Class>, mut imports: Imports) -> Result<J, String> {
    let mut lx = Lexer { toks: lex(src)?, pos: 0 };
    let (own, own_imports) = parse_file(&mut lx)?;
    let main = match name {
        Some(n) => find_class(n, &own).or_else(|| find_class(n, &classes)).ok_or_else(|| format!("there is no model `{n}` in the file"))?.name.clone(),
        None => own.iter().rev().find(|c| !c.partial && !c.record).ok_or("the file has no model (that is not partial)")?.name.clone(),
    };
    if find_class(&main, &classes).or_else(|| find_class(&main, &own)).is_some_and(|c| c.record) {
        return Err(format!("`{main}` is a record, not a model"));
    }
    // the file's own models come last, so that they are found first
    classes.extend(own);
    imports.extend(own_imports);
    let c = flatten(&main, &classes, &imports, 0)?;
    let name = c.name.rsplit('.').next().unwrap_or(&c.name).to_string();
    let (mut init, mut blocks, mut comps) = (Vec::<String>::new(), Vec::<J>::new(), Vec::<Comp>::new());
    let mut placed = Vec::new();
    let mut vars: Vec<(String, Option<Vec<Tok>>, usize)> = Vec::new();
    let mut params: Vec<String> = Vec::new();
    let mut ports: Vec<String> = Vec::new();
    for item in &c.items {
        let (class, id, mods, ann, line) = match item {
            Item::Port { id, .. } => {
                // a connector: a junction of the connections (the imported model's own ones
                // join nothing outside it)
                ports.push(id.clone());
                continue;
            }
            Item::Param { id, val } => {
                init.push(format!("{id} = {};", text(val)));
                params.push(id.clone());
                continue;
            }
            Item::Var { id, start, line } => {
                vars.push((id.clone(), start.clone(), *line));
                continue;
            }
            Item::Comp { class, id, mods, ann, line } => (class, id, mods, ann, *line),
        };
        let map = mapping(class, &imports).ok_or_else(|| {
            format!("line {line}: `{id}`: Numera has no counterpart of `{class}` (it imports: {})", LIBRARY.iter().map(|m| m.msl.rsplit('.').next().unwrap_or(m.msl)).collect::<Vec<_>>().join(", "))
        })?;
        let mut b = Map::new();
        b.insert("id".into(), J::String(id.clone()));
        b.insert("type".into(), J::String(map.numera.into()));
        let mut ms = Vec::new();
        modifiers(mods, "", &mut ms).map_err(|e| format!("line {line}: {e}"))?;
        // the step's height and offset become its values before and after
        let (mut height, mut offset) = (json!(1.0), json!(0.0));
        // modifiers a class reads itself, below: start values, a ramp's and a table's
        let class_name = map.msl.rsplit('.').next().unwrap_or("");
        let special = |class: &str, p: &str| match class {
            "Ramp" => matches!(p, "height" | "duration" | "offset" | "startTime"),
            "TimeTable" => matches!(p, "table" | "offset" | "startTime"),
            "FirstOrder" | "SecondOrder" | "Derivative" | "PI" | "PID" | "TransferFunction" => {
                matches!(p, "initType" | "y_start" | "yd_start" | "x_start" | "xi_start" | "xd_start")
            }
            _ => false,
        };
        let mut raw: std::collections::BTreeMap<String, Vec<Tok>> = std::collections::BTreeMap::new();
        for (path, v) in ms {
            if v.is_empty() {
                continue;
            }
            let path = path.strip_suffix(".fixed").map_or(path.clone(), |_| String::new());
            if path.is_empty() {
                continue;
            }
            match (map.numera, path.as_str()) {
                (_, p) if special(class_name, p) => {
                    raw.insert(p.to_string(), v.clone());
                }
                ("step", "height") => height = value(&v),
                ("step", "offset") => offset = value(&v),
                ("transfer_fn", "b" | "a") if map.msl.ends_with("TransferFunction") => {
                    let mut xs = Vec::new();
                    for part in split_list(&v) {
                        match value(part) {
                            J::Number(x) => xs.push(x),
                            _ => return Err(format!("line {line}: `{id}`: the coefficients {path} must be numbers here")),
                        }
                    }
                    b.insert(if path == "b" { "num" } else { "den" }.into(), json!(xs));
                }
                ("pulse", "width") => match value(&v) {
                    J::Number(w) => {
                        b.insert("duty".into(), json!(w.as_f64().unwrap_or(50.0) / 100.0));
                    }
                    _ => return Err(format!("line {line}: `{id}`: the pulse's width must be a number here")),
                },
                ("pulse", "offset" | "nperiod") if !matches!((path.as_str(), value(&v)), ("offset", J::Number(x)) if x.as_f64() == Some(0.0)) && !matches!((path.as_str(), value(&v)), ("nperiod", J::Number(x)) if x.as_f64() == Some(-1.0)) => {
                    return Err(format!("line {line}: `{id}`: a pulse is imported without an offset and repeating for ever; set {path} in Numera"));
                }
                _ => match map.params.iter().find(|(m, _)| *m == path) {
                    Some((_, n)) if n.starts_with("1/") => {
                        let inv = match value(&v) {
                            J::Number(x) if x.as_f64().is_some_and(|x| x != 0.0) => json!(1.0 / x.as_f64().unwrap()),
                            x => J::String(format!("1 / ({})", js(&x))),
                        };
                        b.insert(n[2..].into(), inv);
                    }
                    Some((_, n)) => {
                        b.insert((*n).into(), value(&v));
                    }
                    // `R(displayUnit = …)`, `useHeatPort = false`, … do not change the model
                    None if path.ends_with("displayUnit") || path == "useHeatPort" || path.ends_with(".stateSelect") => {}
                    None => return Err(format!("line {line}: `{id}`: the modifier `{path}` has no counterpart in Numera's {}", map.numera)),
                },
            }
        }
        for (k, v) in map.fixed {
            b.insert((*k).into(), serde_json::from_str(v).unwrap_or(J::Null));
        }
        // the parameters of the continuous blocks, with MSL's defaults
        let num = |b: &mut Map<String, J>, k: &str, d: f64| -> Result<f64, String> {
            match b.remove(k) {
                None => Ok(d),
                Some(J::Number(x)) => Ok(x.as_f64().unwrap_or(d)),
                Some(_) => Err(format!("line {line}: `{id}`: its {k} must be a number here")),
            }
        };
        // a number from the collected modifiers, with MSL's default
        let rawnum = |raw: &std::collections::BTreeMap<String, Vec<Tok>>, k: &str, d: f64| -> Result<f64, String> {
            match raw.get(k).map(|v| value(v)) {
                None => Ok(d),
                Some(J::Number(x)) => Ok(x.as_f64().unwrap_or(d)),
                Some(_) => Err(format!("line {line}: `{id}`: its {k} must be a number here")),
            }
        };
        // start values: the block becomes a state space with them (MSL's equations); without
        // any it is the Numera block from rest, below
        let starts = raw.keys().any(|k| k != "initType") || raw.get("initType").is_some_and(|t| !text(t).ends_with("NoInit"));
        if starts && class_name != "Ramp" && class_name != "TimeTable" {
            let init = raw.get("initType").map(|t| text(t)).unwrap_or_default();
            let init = init.rsplit('.').next().unwrap_or("").to_string();
            if init == "SteadyState" {
                return Err(format!("line {line}: `{id}`: initType = SteadyState depends on the input at the start, which the import does not know; give start values (InitialState)"));
            }
            if init == "InitialOutput" && matches!(class_name, "Derivative" | "PI" | "PID") {
                return Err(format!("line {line}: `{id}`: initType = InitialOutput depends on the input at the start; give the states' start values (InitialState)"));
            }
            if class_name == "TransferFunction" {
                return Err(format!("line {line}: `{id}`: a transfer function is imported starting from rest; set its start values in Numera"));
            }
            // (A, B, C, D, x0) of a single-input single-output state space
            type Ss = (Vec<Vec<f64>>, Vec<f64>, Vec<f64>, f64, Vec<f64>);
            let (a, bm, cm, d, x0): Ss = match class_name {
                "FirstOrder" => {
                    let (k, t) = (num(&mut b, "k", 1.0)?, num(&mut b, "T", 1.0)?);
                    (vec![vec![-1.0 / t]], vec![k / t], vec![1.0], 0.0, vec![rawnum(&raw, "y_start", 0.0)?])
                }
                "SecondOrder" => {
                    let (k, w, dd) = (num(&mut b, "k", 1.0)?, num(&mut b, "w", 1.0)?, num(&mut b, "D", 1.0)?);
                    (vec![vec![0.0, 1.0], vec![-w * w, -2.0 * dd * w]], vec![0.0, k * w * w], vec![1.0, 0.0], 0.0, vec![rawnum(&raw, "y_start", 0.0)?, rawnum(&raw, "yd_start", 0.0)?])
                }
                "Derivative" => {
                    let (k, t) = (num(&mut b, "k", 1.0)?, num(&mut b, "T", 0.01)?);
                    if t <= 0.0 {
                        return Err(format!("line {line}: `{id}`: a derivative block needs T > 0 here (an ideal derivative is not imported)"));
                    }
                    // y = k/T (u - x), der(x) = (u - x)/T
                    (vec![vec![-1.0 / t]], vec![1.0 / t], vec![-k / t], k / t, vec![rawnum(&raw, "x_start", 0.0)?])
                }
                "PI" => {
                    let (k, t) = (num(&mut b, "k", 1.0)?, num(&mut b, "T", 1.0)?);
                    // y = k (x + u), der(x) = u/T
                    (vec![vec![0.0]], vec![1.0 / t], vec![k], k, vec![rawnum(&raw, "x_start", 0.0)?])
                }
                "PID" => {
                    let (k, ti, td, nd) = (num(&mut b, "k", 1.0)?, num(&mut b, "Ti", 0.5)?, num(&mut b, "Td", 0.1)?, num(&mut b, "Nd", 10.0)?);
                    // y = k (u + xi + Td/Tf (u - xd)), der(xi) = u/Ti, der(xd) = (u - xd)/Tf
                    let tf = (td / nd).max(1e-14);
                    (vec![vec![0.0, 0.0], vec![0.0, -1.0 / tf]], vec![1.0 / ti, 1.0 / tf], vec![k, -k * td / tf], k * (1.0 + td / tf), vec![rawnum(&raw, "xi_start", 0.0)?, rawnum(&raw, "xd_start", 0.0)?])
                }
                _ => unreachable!(),
            };
            for k in ["num", "den", "kp", "ki", "kd", "n"] {
                b.remove(k);
            }
            b.insert("type".into(), json!("state_space"));
            b.insert("a".into(), json!(a));
            b.insert("b".into(), json!(bm));
            b.insert("c".into(), json!(cm));
            b.insert("d".into(), json!(d));
            b.insert("x0".into(), json!(x0));
        } else {
        match class_name {
            "Ramp" => {
                let (h, dur, off, st) = (rawnum(&raw, "height", 1.0)?, rawnum(&raw, "duration", 2.0)?, rawnum(&raw, "offset", 0.0)?, rawnum(&raw, "startTime", 0.0)?);
                if dur <= 0.0 {
                    return Err(format!("line {line}: `{id}`: a ramp needs a duration > 0 here (use a Step)"));
                }
                b.insert("time".into(), json!([st, st + dur]));
                b.insert("values".into(), json!([off, off + h]));
            }
            "TimeTable" => {
                let off = rawnum(&raw, "offset", 0.0)?;
                if rawnum(&raw, "startTime", 0.0)? != 0.0 {
                    return Err(format!("line {line}: `{id}`: a time table is imported with startTime = 0; shift its times instead"));
                }
                let rows = raw.get("table").and_then(|t| table_rows(t)).filter(|r| r.len() >= 2 && r.iter().all(|x| x.len() == 2)).ok_or_else(|| {
                    format!("line {line}: `{id}`: the table must be numbers [t1, y1; t2, y2; …] with two columns and at least two rows")
                })?;
                if rows.windows(2).any(|w| w[1][0] <= w[0][0]) {
                    return Err(format!("line {line}: `{id}`: the table's times must increase"));
                }
                b.insert("time".into(), json!(rows.iter().map(|r| r[0]).collect::<Vec<_>>()));
                b.insert("values".into(), json!(rows.iter().map(|r| r[1] + off).collect::<Vec<_>>()));
                b.insert("extrap".into(), json!("linear"));
            }
            "SlewRateLimiter" => {
                if let (Some(r), false) = (b.get("rising").cloned(), b.contains_key("falling")) {
                    let f = match r {
                        J::Number(x) => json!(-x.as_f64().unwrap_or(1.0)),
                        x => J::String(format!("-({})", js(&x))),
                    };
                    b.insert("falling".into(), f);
                }
            }
            "LimIntegrator" => {
                let hi = b.get("upper").cloned().ok_or_else(|| format!("line {line}: `{id}`: a limited integrator needs outMax"))?;
                if !b.contains_key("lower") {
                    let lo = match hi {
                        J::Number(x) => json!(-x.as_f64().unwrap_or(0.0)),
                        x => J::String(format!("-({})", js(&x))),
                    };
                    b.insert("lower".into(), lo);
                }
            }
            "FirstOrder" => {
                let (k, t) = (num(&mut b, "k", 1.0)?, num(&mut b, "T", 1.0)?);
                b.insert("num".into(), json!([k]));
                b.insert("den".into(), json!([t, 1.0]));
            }
            "SecondOrder" => {
                let (k, w, d) = (num(&mut b, "k", 1.0)?, num(&mut b, "w", 1.0)?, num(&mut b, "D", 1.0)?);
                b.insert("num".into(), json!([k * w * w]));
                b.insert("den".into(), json!([1.0, 2.0 * d * w, w * w]));
            }
            "Derivative" => {
                let (k, t) = (num(&mut b, "k", 1.0)?, num(&mut b, "T", 0.01)?);
                if t <= 0.0 {
                    return Err(format!("line {line}: `{id}`: a derivative block needs T > 0 here (an ideal derivative is not imported)"));
                }
                b.insert("num".into(), json!([k, 0.0]));
                b.insert("den".into(), json!([t, 1.0]));
            }
            "TransferFunction" => {
                b.entry("num").or_insert(json!([1.0]));
                b.entry("den").or_insert(json!([1.0]));
            }
            "PI" => {
                let (k, t) = (num(&mut b, "k", 1.0)?, num(&mut b, "T", 1.0)?);
                b.insert("kp".into(), json!(k));
                b.insert("ki".into(), json!(k / t));
            }
            "PID" => {
                let (k, ti, td, nd) = (num(&mut b, "k", 1.0)?, num(&mut b, "Ti", 0.5)?, num(&mut b, "Td", 0.1)?, num(&mut b, "Nd", 10.0)?);
                b.insert("kp".into(), json!(k));
                b.insert("ki".into(), json!(k / ti));
                b.insert("kd".into(), json!(k * td));
                if td > 0.0 {
                    b.insert("n".into(), json!(nd / td));
                }
            }
            "DeadZone" => {
                let hi = num(&mut b, "end", 1.0)?;
                let lo = num(&mut b, "start", -hi)?;
                b.insert("end".into(), json!(hi));
                b.insert("start".into(), json!(lo));
            }
            _ => {}
        }
        }
        if map.numera == "step" {
            let after = match (&height, &offset) {
                (J::Number(h), J::Number(o)) => json!(h.as_f64().unwrap_or(1.0) + o.as_f64().unwrap_or(0.0)),
                _ => J::String(format!("({}) + ({})", js(&offset), js(&height))),
            };
            b.insert("before".into(), offset);
            b.insert("after".into(), after);
        }
        if let Some(o) = numbers_after(ann, "origin").filter(|o| o.len() == 2) {
            placed.push((blocks.len(), o[0], o[1]));
        } else if let Some(e) = numbers_after(ann, "extent").filter(|e| e.len() == 4) {
            placed.push((blocks.len(), (e[0] + e[2]) / 2.0, (e[1] + e[3]) / 2.0));
        }
        comps.push(Comp { id: id.clone(), map });
        blocks.push(J::Object(b));
    }
    // equations: the connections are grouped into nodes (a model's connectors, `sub_p`, are
    // junctions inside them); a node of physical connectors becomes links, a node of signals a
    // wire from its one output to each input
    let (mut links, mut wires) = (Vec::<J>::new(), Vec::<J>::new());
    let mut plain = Vec::new();
    let mut whens: Vec<When> = Vec::new();
    let mut ends: Vec<String> = Vec::new();
    let mut parent: Vec<usize> = Vec::new();
    let mut first_line: Vec<usize> = Vec::new();
    fn root(parent: &mut [usize], mut k: usize) -> usize {
        while parent[k] != k {
            parent[k] = parent[parent[k]];
            k = parent[k];
        }
        k
    }
    for eq in &c.eqs {
        let (e0, e1, line) = match eq {
            Equation::Connect(a, b, line) => (a, b, *line),
            Equation::Plain(l, r, line) => {
                plain.push((l.clone(), r.clone(), *line));
                continue;
            }
            Equation::When { lhs, rhs, rising, reinits, line } => {
                whens.push(When { lhs: lhs.clone(), rhs: rhs.clone(), rising: *rising, reinits: reinits.clone(), line: *line });
                continue;
            }
        };
        let mut node = |e: &str| -> Result<usize, String> {
            if !ports.iter().any(|p| p == e) {
                let (cid, _) = e.split_once('.').ok_or_else(|| format!("line {line}: `{e}` is not a component's connector"))?;
                if !comps.iter().any(|x| x.id == cid) {
                    return Err(format!("line {line}: there is no component `{cid}`"));
                }
            }
            Ok(match ends.iter().position(|x| x == e) {
                Some(k) => k,
                None => {
                    ends.push(e.to_string());
                    parent.push(parent.len());
                    first_line.push(line);
                    ends.len() - 1
                }
            })
        };
        let (a, b) = (node(e0)?, node(e1)?);
        let (ra, rb) = (root(&mut parent, a), root(&mut parent, b));
        if ra != rb {
            parent[rb] = ra;
        }
    }
    let n = ends.len();
    let roots: Vec<usize> = (0..n).map(|k| root(&mut parent, k)).collect();
    // a junction's stand-in in the equations: the node's output, or its first input
    let mut stand_in: Vec<(String, String, Vec<String>)> = Vec::new();
    let mut seen = vec![false; n];
    for k in 0..n {
        let r = roots[k];
        if seen[r] {
            continue;
        }
        seen[r] = true;
        let group: Vec<usize> = (0..n).filter(|&j| roots[j] == r).collect();
        let line = group.iter().map(|&j| first_line[j]).min().unwrap_or(0);
        let real: Vec<(&Comp, String)> = group
            .iter()
            .filter(|&&j| !ports.contains(&ends[j]))
            .map(|&j| {
                let (cid, port) = ends[j].split_once('.').unwrap();
                (comps.iter().find(|x| x.id == cid).unwrap(), port.to_string())
            })
            .collect();
        let out_of = |c: &Comp, p: &str| c.map.outputs.iter().position(|o| *o == p);
        let in_of = |c: &Comp, p: &str| c.map.inputs.iter().position(|o| *o == p);
        let outs: Vec<String> = real.iter().filter_map(|(c, p)| out_of(c, p).map(|o| port_end(c, o, c.map.outputs.len()))).collect();
        let ins: Vec<String> = real.iter().filter_map(|(c, p)| in_of(c, p).map(|i| port_end(c, i, c.map.inputs.len()))).collect();
        let names = || group.iter().map(|&j| ends[j].clone()).collect::<Vec<_>>().join(", ");
        if !outs.is_empty() || !ins.is_empty() {
            if outs.len() + ins.len() != real.len() {
                return Err(format!("line {line}: connect joins a signal to a physical connector ({})", names()));
            }
            if outs.len() > 1 {
                return Err(format!("line {line}: the signal outputs {} are connected to each other", outs.join(" and ")));
            }
            if let Some(o) = outs.first() {
                for i in &ins {
                    wires.push(json!([o, i]));
                }
            }
            let junctions: Vec<String> = group.iter().filter(|&&j| ports.contains(&ends[j])).map(|&j| ends[j].clone()).collect();
            // in equations a junction stands for the signal: its output, or the inputs it drives
            let rep = real.iter().find(|(c, p)| out_of(c, p).is_some()).or_else(|| real.iter().find(|(c, p)| in_of(c, p).is_some())).map(|(c, p)| format!("{}.{p}", c.id));
            if let Some(rep) = rep {
                let driven: Vec<String> = if outs.is_empty() { real.iter().skip(1).map(|(c, p)| format!("{}.{p}", c.id)).collect() } else { Vec::new() };
                for jn in junctions {
                    stand_in.push((jn, rep.clone(), driven.clone()));
                }
            }
        } else {
            let port = |c: &Comp, p: &str| c.map.ports.iter().find(|(m, _)| *m == p).map_or(p.to_string(), |(_, n)| n.to_string());
            let full: Vec<String> = real.iter().map(|(c, p)| format!("{}.{}", c.id, port(c, p))).collect();
            for e in full.iter().skip(1) {
                links.push(json!([full[0], e]));
            }
        }
    }
    // the equations name junctions by what they stand for
    let mut extra_targets: Vec<(String, Vec<String>)> = Vec::new();
    for (l, r, _) in &mut plain {
        for t in l.iter_mut().chain(r.iter_mut()) {
            if let Tok::Name(nm) = t {
                if let Some((_, rep, driven)) = stand_in.iter().find(|(j, _, _)| j == nm) {
                    if !driven.is_empty() {
                        extra_targets.push((rep.clone(), driven.clone()));
                    }
                    *nm = rep.clone();
                }
            }
        }
    }
    if !whens.is_empty() && vars.is_empty() {
        return Err(format!("line {}: `when … reinit(…)` resets a state of the model's own equations (`der(x) = …`)", whens[0].line));
    }
    if !vars.is_empty() || !plain.is_empty() {
        equations_block(&vars, &plain, &whens, &params, &comps, &mut blocks, &mut wires)?;
        // an equation for a junction that drives several inputs: a wire to each
        for (rep, driven) in extra_targets {
            let end_of = |e: &str| -> Option<String> {
                let (cid, p) = e.split_once('.')?;
                let c = comps.iter().find(|x| x.id == cid)?;
                c.map.inputs.iter().position(|i| *i == p).map(|i| port_end(c, i, c.map.inputs.len()))
            };
            let (Some(target), driven) = (end_of(&rep), driven.iter().filter_map(|d| end_of(d)).collect::<Vec<_>>()) else { continue };
            let src = wires.iter().find(|w| w[1] == target.as_str()).map(|w| w[0].clone());
            if let Some(src) = src {
                for d in driven {
                    wires.push(json!([src, d]));
                }
            }
        }
    }
    // positions: Modelica's diagram has y up, in units of about a block's half width
    for (k, x, y) in placed {
        if let Some(b) = blocks[k].as_object_mut() {
            b.insert("pos".into(), json!([((x + 100.0) * 3.0).round(), ((100.0 - y) * 3.0).round()]));
        }
    }
    let mut model = json!({
        "name": name,
        "solver": "rodas4",
        "t_end": c.t_end.unwrap_or(1.0),
        "dt": c.dt.unwrap_or(c.t_end.unwrap_or(1.0) / 500.0),
        "blocks": blocks,
        "connections": wires,
    });
    if !links.is_empty() {
        model["links"] = J::Array(links);
    }
    if !init.is_empty() {
        model["init"] = J::String(init.join("\n"));
    }
    if let Some(line) = c.steady {
        if model.get("links").is_none() {
            return Err(format!("line {line}: `der(…) = 0`: a steady start is for physical components, and the model has none joined"));
        }
        // Numera's steady start is for all the physical states together
        model["steady_start"] = json!(true);
    }
    Ok(model)
}

/// A wire end: the block, with its port number when it has several.
fn port_end(c: &Comp, k: usize, n: usize) -> String {
    if n > 1 { format!("{}:{}", c.id, k + 1) } else { c.id.clone() }
}

/// Functions an equation may call (the same names in Numera).
const FUNCTIONS: &[&str] = &["sin", "cos", "tan", "asin", "acos", "atan", "atan2", "sinh", "cosh", "tanh", "exp", "log", "log10", "sqrt", "abs", "sign", "min", "max", "floor", "ceil"];

/// The model's own equations, solved for their left sides: `der(x) = …` makes `x` a state (an
/// integrator block named `x` with its start value), `y = …` an algebraic variable, and
/// `component.u = …` drives a component's signal input. One script block (`equations`)
/// computes them all from the states, the components' signal outputs (`sensor.v`), the
/// parameters and `time`; the algebraic variables are its outputs as well, to be plotted.
/// A `when` equation of the flattened model.
struct When {
    lhs: Vec<Tok>,
    rhs: Vec<Tok>,
    rising: bool,
    reinits: Vec<(String, Vec<Tok>)>,
    line: usize,
}

/// `pre(x)` → `x`: at an event the reset value is computed from the values just before it.
fn strip_pre(toks: &[Tok]) -> Vec<Tok> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        if let [Tok::Name(p), Tok::Sym('('), Tok::Name(x), Tok::Sym(')'), ..] = &toks[i..] {
            if p == "pre" {
                out.push(Tok::Name(x.clone()));
                i += 4;
                continue;
            }
        }
        out.push(toks[i].clone());
        i += 1;
    }
    out
}

fn equations_block(vars: &[(String, Option<Vec<Tok>>, usize)], eqs: &[(Vec<Tok>, Vec<Tok>, usize)], whens: &[When], params: &[String], comps: &[Comp], blocks: &mut Vec<J>, wires: &mut Vec<J>) -> Result<(), String> {
    enum Lhs {
        Der(String),
        Alg(String),
        Input(usize, usize),
        /// equations linear in several unknowns, solved together
        System(Vec<String>, Vec<(Ex, Ex)>),
    }
    let is_var = |n: &str| vars.iter().any(|v| v.0 == n);
    fn comp_port<'a>(comps: &[Comp], n: &'a str) -> Option<(usize, &'a str)> {
        let (c, p) = n.split_once('.')?;
        comps.iter().position(|x| x.id == c).map(|k| (k, p))
    }

    let mut solved: Vec<(Lhs, Vec<Tok>, usize)> = Vec::new();
    // equations not solved for their left side, parsed: solved below for their unknown
    let mut implicit: Vec<(Ex, Ex, &Vec<Tok>, usize)> = Vec::new();
    let has_der = |t: &[Tok]| t.iter().any(|t| matches!(t, Tok::Name(d) if d == "der"));
    let is_const = |n: &str| params.iter().any(|p| p == n) || matches!(n, "pi" | "Modelica.Constants.pi" | "Constants.pi");
    for (lhs, rhs, line) in eqs {
        let l = match lhs.as_slice() {
            [Tok::Name(d), Tok::Sym('('), Tok::Name(x), Tok::Sym(')')] if d == "der" && is_var(x) && !has_der(rhs) => Lhs::Der(x.clone()),
            [Tok::Name(x)] if is_var(x) && !has_der(rhs) => Lhs::Alg(x.clone()),
            [Tok::Name(n)] if !has_der(rhs) && comp_port(comps, n).is_some_and(|(k, p)| comps[k].map.inputs.contains(&p)) => {
                let (k, p) = comp_port(comps, n).unwrap();
                Lhs::Input(k, comps[k].map.inputs.iter().position(|i| *i == p).unwrap())
            }
            _ => {
                let (Some(l), Some(r)) = (parse_ex(lhs), parse_ex(rhs)) else {
                    return Err(format!(
                        "line {line}: `{} = {}`: only equations linear in one unknown are in the subset — `der(x) = …`, `C*der(v) = i`, `x = …` or `0 = x - 2*y` for variables of the model, or `component.u = …` for a signal input",
                        text(lhs),
                        text(rhs)
                    ));
                };
                let (l, r) = (der_of_expressions(l, &is_var, &is_const), der_of_expressions(r, &is_var, &is_const));
                let (l, r) = (l.map_err(|e| format!("line {line}: {e}"))?, r.map_err(|e| format!("line {line}: {e}"))?);
                implicit.push((l, r, lhs, *line));
                continue;
            }
        };
        solved.push((l, rhs.clone(), *line));
    }
    // an equation with one derivative `der(x)` is solved for it (`m*der(v) = f`, `v = der(s)`)
    let mut algebraic = Vec::new();
    for (l, r, lhs, line) in implicit {
        let mut ders = Vec::new();
        for e in [&l, &r] {
            collect_ders(e, &mut ders);
        }
        ders.retain(|x| is_var(x));
        ders.sort();
        ders.dedup();
        match ders.as_slice() {
            [] => algebraic.push((l, r, lhs, line)),
            [x] => {
                let x = x.clone();
                let u = Ex::Call("der".into(), vec![Ex::Name(x.clone())]);
                let e = solve_for(&l, &r, &|e| *e == u).map_err(|why| format!("line {line}: `{} = …` cannot be solved for `der({x})`: {why}", text(lhs)))?;
                let mut toks = Vec::new();
                e.toks(&mut toks);
                solved.push((Lhs::Der(x), toks, line));
            }
            _ => return Err(format!("line {line}: `{} = …` has the derivatives of {}: one per equation is in the subset", text(lhs), ders.iter().map(|x| format!("`{x}`")).collect::<Vec<_>>().join(" and "))),
        }
    }
    // the others for their one variable that is neither a state nor given by another equation
    let mut left = algebraic;
    while !left.is_empty() {
        let known: Vec<String> = solved.iter().flat_map(|(l, _, _)| match l {
            Lhs::Der(x) | Lhs::Alg(x) => vec![x.clone()],
            Lhs::System(us, _) => us.clone(),
            Lhs::Input(..) => vec![],
        }).collect();
        let before = left.len();
        let mut rest = Vec::new();
        for (l, r, lhs, line) in left {
            let mut names = Vec::new();
            l.names(&mut names);
            r.names(&mut names);
            names.retain(|n| is_var(n) && !known.contains(n));
            names.sort();
            names.dedup();
            match names.as_slice() {
                [] => {
                    let mut any = Vec::new();
                    l.names(&mut any);
                    r.names(&mut any);
                    return Err(if any.iter().any(|n| is_var(n)) {
                        format!("line {line}: `{} = …` has no unknown left: each of its variables already has its equation", text(lhs))
                    } else {
                        format!("line {line}: `{} = …`: only equations in one unknown variable of the model are in the subset (or `component.u = …` for a signal input)", text(lhs))
                    });
                }
                [x] => {
                    let x = x.clone();
                    let e = solve_for(&l, &r, &|e| *e == Ex::Name(x.clone())).map_err(|why| format!("line {line}: `{} = …` cannot be solved for `{x}`: {why}", text(lhs)))?;
                    let mut toks = Vec::new();
                    e.toks(&mut toks);
                    solved.push((Lhs::Alg(x), toks, line));
                }
                _ => rest.push((l, r, lhs, line)),
            }
        }
        if rest.len() == before {
            // a system of equations in several unknowns: linear in them, solved together
            let line = rest[0].3;
            let mut us: Vec<String> = Vec::new();
            for (l, r, _, _) in &rest {
                let mut names = Vec::new();
                l.names(&mut names);
                r.names(&mut names);
                for n in names {
                    if is_var(&n) && !known.contains(&n) && !us.contains(&n) {
                        us.push(n);
                    }
                }
            }
            if us.len() != rest.len() {
                return Err(format!("line {line}: `{} = …` and the equations with it are {} equations in {} unknowns ({})", text(rest[0].2), rest.len(), us.len(), us.join(", ")));
            }
            let eqs: Vec<(Ex, Ex)> = rest.into_iter().map(|(l, r, _, _)| (l, r)).collect();
            linear_system(&us, &eqs).map_err(|why| format!("line {line}: the system of {}: {why}", us.join(", ")))?;
            solved.push((Lhs::System(us, eqs), Vec::new(), line));
            break;
        }
        left = rest;
    }
    // each variable has one equation
    for (v, _, line) in vars {
        let n = solved.iter().filter(|(l, _, _)| match l {
            Lhs::Der(x) | Lhs::Alg(x) => x == v,
            Lhs::System(us, _) => us.contains(v),
            Lhs::Input(..) => false,
        }).count();
        if n != 1 {
            return Err(format!("line {line}: the variable `{v}` has {n} equations (it needs one: `der({v}) = …` or `{v} = …`)"));
        }
    }
    let states: Vec<&str> = solved.iter().filter_map(|(l, _, _)| if let Lhs::Der(x) = l { Some(x.as_str()) } else { None }).collect();
    let alg: Vec<&str> = solved.iter().flat_map(|(l, _, _)| match l {
        Lhs::Alg(x) => vec![x.as_str()],
        Lhs::System(us, _) => us.iter().map(String::as_str).collect(),
        _ => vec![],
    }).collect();
    for s in &states {
        if comps.iter().any(|c| c.id == *s) {
            return Err(format!("the state `{s}` has the name of a component"));
        }
    }
    // translate the right sides; inputs: the states, then the components' outputs used
    let mut inputs: Vec<String> = states.iter().map(|s| s.to_string()).collect();
    let mut sources: Vec<(usize, usize)> = Vec::new();
    let mut used_params: Vec<String> = Vec::new();
    let mut code_of = |rhs: &[Tok], line: usize, deps: &mut Vec<String>| -> Result<String, String> {
        let mut s = String::new();
        for (k, t) in rhs.iter().enumerate() {
            match t {
                Tok::Name(n) => {
                    let call = rhs.get(k + 1) == Some(&Tok::Sym('('));
                    let word = match n.as_str() {
                        "time" => "t".to_string(),
                        "Modelica.Constants.pi" | "Constants.pi" | "pi" => "pi".into(),
                        n if call && FUNCTIONS.contains(&n.strip_prefix("Modelica.Math.").unwrap_or(n)) => n.strip_prefix("Modelica.Math.").unwrap_or(n).to_string(),
                        op @ ("<" | ">" | "<=" | ">=" | "==" | "~=" | "&&" | "||" | "~" | "true" | "false") => op.to_string(),
                        n if n.starts_with("nm_if") && n[5..].chars().all(|c| c.is_ascii_digit()) => n.to_string(),
                        "der" | "pre" | "if" | "then" | "else" | "elseif" | "and" | "or" | "not" | "noEvent" | "smooth" | "sample" | "initial" | "terminal" => {
                            return Err(format!("line {line}: `{n}` is not in the subset of the right side (arithmetic, {} and `time`)", FUNCTIONS.join(", ")))
                        }
                        n if call => return Err(format!("line {line}: the function `{n}` is not in the subset ({})", FUNCTIONS.join(", "))),
                        n if is_var(n) => {
                            deps.push(n.to_string());
                            n.to_string()
                        }
                        n if params.iter().any(|p| p == n) => {
                            if !used_params.iter().any(|p| p == n) {
                                used_params.push(n.to_string());
                            }
                            n.to_string()
                        }
                        n => match comp_port(comps, n) {
                            Some((c, p)) if comps[c].map.outputs.contains(&p) => {
                                let o = comps[c].map.outputs.iter().position(|x| *x == p).unwrap();
                                let name = n.replace('.', "_");
                                if !sources.contains(&(c, o)) {
                                    sources.push((c, o));
                                    inputs.push(name.clone());
                                }
                                name
                            }
                            _ => return Err(format!("line {line}: `{n}` is not a variable, parameter or signal output of the model")),
                        },
                    };
                    s.push_str(&word);
                }
                Tok::Num(_, t) => s.push_str(t),
                Tok::Sym(c @ ('+' | '-' | '*' | '/' | '^' | '(' | ')' | ',')) => s.push(*c),
                Tok::Sym(c) => return Err(format!("line {line}: `{c}` is not in the subset of the right side")),
                Tok::Str(_) => {}
            }
            s.push(' ');
        }
        Ok(s.trim_end().to_string())
    };
    // an expression with if-expressions and comparisons: the lines that compute its
    // if-expressions (`nm_if1`, …) and the expression
    let mut n_if = 0usize;
    let mut gen = |rhs: &[Tok], line: usize, deps: &mut Vec<String>| -> Result<(String, String), String> {
        let mut temps = Vec::new();
        let t = lift_ifs(&logic_toks(rhs), &mut temps, &mut n_if).map_err(|e| format!("line {line}: {e}"))?;
        let mut pre = String::new();
        for (name, branches, other) in temps {
            for (k, (c, v)) in branches.iter().enumerate() {
                let c = code_of(c, line, deps)?;
                let v = code_of(v, line, deps)?;
                pre.push_str(&format!("{} {c}\n    {name} = {v};\n", if k == 0 { "if" } else { "elseif" }));
            }
            let v = code_of(&other, line, deps)?;
            pre.push_str(&format!("else\n    {name} = {v};\nend\n"));
        }
        Ok((pre, code_of(&t, line, deps)?))
    };
    let mut code = Vec::new();
    // (variable, its lines, the variables they use, line); a system's lines are with its first unknown
    let mut alg_code: Vec<(String, String, Vec<String>, usize)> = Vec::new();
    let mut alg_src: Vec<Option<Vec<Tok>>> = Vec::new();
    let mut outputs = Vec::new();
    let mut out_wires: Vec<(usize, J)> = Vec::new();
    let mut n_sys = 0usize;
    for (l, rhs, line) in &solved {
        let mut deps = Vec::new();
        if let Lhs::System(us, eqs) = l {
            let (text, deps) = system_code(us, eqs, *line, &mut n_sys, &mut gen)?;
            for (k, u) in us.iter().enumerate() {
                alg_code.push((u.clone(), if k == 0 { text.clone() } else { String::new() }, if k == 0 { deps.clone() } else { vec![us[0].clone()] }, *line));
                alg_src.push(None);
            }
            continue;
        }
        let (pre, e) = gen(rhs, *line, &mut deps)?;
        match l {
            Lhs::Alg(x) => {
                alg_code.push((x.clone(), format!("{pre}{x} = {e};"), deps, *line));
                alg_src.push(Some(rhs.clone()));
            }
            Lhs::Der(x) => {
                code.push(format!("{pre}der_{x} = {e};"));
                outputs.push(format!("der_{x}"));
                out_wires.push((outputs.len(), json!(x)));
            }
            Lhs::Input(c, i) => {
                let name = format!("{}_{}", comps[*c].id, comps[*c].map.inputs[*i]);
                code.push(format!("{pre}{name} = {e};"));
                outputs.push(name);
                out_wires.push((outputs.len(), json!(port_end(&comps[*c], *i, comps[*c].map.inputs.len()))));
            }
            Lhs::System(..) => unreachable!(),
        }
    }
    // `when`: the trigger `lhs - rhs` and each reset value are outputs; the state's integrator
    // resets when the trigger crosses zero (falling for `<`, rising for `>`)
    // several `when`s that reset one state (`elsewhen` included): its trigger is the largest
    // of theirs, each made to rise, and its value that of the `when` whose trigger it is
    let mut resets: Vec<(String, bool, usize, usize, usize)> = Vec::new();
    // (state, its `when`s: index, rising trigger, lines before, value)
    #[allow(clippy::type_complexity)]
    let mut by_state: Vec<(String, Vec<(usize, String, String, String)>)> = Vec::new();
    let mut trig_out: Vec<usize> = Vec::new();
    for (k, w) in whens.iter().enumerate() {
        let mut deps = Vec::new();
        let (pl, l) = gen(&strip_pre(&w.lhs), w.line, &mut deps)?;
        let (pr, r) = gen(&strip_pre(&w.rhs), w.line, &mut deps)?;
        let trig = format!("when_{}", k + 1);
        code.push(format!("{pl}{pr}{trig} = ({l}) - ({r});"));
        outputs.push(trig.clone());
        trig_out.push(outputs.len());
        for (x, v) in &w.reinits {
            if !states.contains(&x.as_str()) {
                return Err(format!("line {}: `reinit({x}, …)`: `{x}` is not a state of the model's equations (`der({x}) = …`)", w.line));
            }
            let (pv, e) = gen(&strip_pre(v), w.line, &mut deps)?;
            let g = if w.rising { trig.clone() } else { format!("-{trig}") };
            match by_state.iter_mut().find(|s| s.0 == *x) {
                Some(s) => s.1.push((k, g, pv, e)),
                None => by_state.push((x.clone(), vec![(k, g, pv, e)])),
            }
        }
    }
    for (x, ws) in &by_state {
        let name = format!("reinit_{x}");
        if let [(k, _, pv, e)] = ws.as_slice() {
            code.push(format!("{pv}{name} = {e};"));
            outputs.push(name);
            resets.push((x.clone(), whens[*k].rising, trig_out[*k], outputs.len(), whens[*k].line));
            continue;
        }
        let trig = format!("reset_{x}");
        let gs: Vec<&str> = ws.iter().map(|w| w.1.as_str()).collect();
        code.push(format!("{trig} = max([{}]);", gs.join(", ")));
        outputs.push(trig.clone());
        let t_out = outputs.len();
        let mut s = String::new();
        for (j, (_, g, pv, e)) in ws.iter().enumerate() {
            if j + 1 < ws.len() {
                s.push_str(&format!("{} {g} >= {trig}\n    {}{name} = {e};\n", if j == 0 { "if" } else { "elseif" }, pv.replace('\n', "\n    ")));
            } else {
                s.push_str(&format!("else\n    {}{name} = {e};\nend", pv.replace('\n', "\n    ")));
            }
        }
        code.push(s);
        outputs.push(name);
        resets.push((x.clone(), true, t_out, outputs.len(), whens[ws[0].0].line));
    }
    // the algebraic variables first, each after those it uses
    let mut ordered: Vec<String> = Vec::new();
    let mut at = 0;
    while ordered.len() < alg_code.len() {
        let before = ordered.len();
        for (x, e, deps, _) in &alg_code {
            if !ordered.contains(x) && deps.iter().all(|d| !alg.contains(&d.as_str()) || ordered.contains(d)) {
                ordered.push(x.clone());
                if !e.is_empty() {
                    code.insert(at, e.clone());
                    at += 1;
                }
            }
        }
        if ordered.len() == before {
            // an algebraic loop: the explicit equations in it, linear in its variables, are
            // solved together (those that only use the loop come after it)
            let mut core: Vec<usize> = (0..alg_code.len()).filter(|&k| !ordered.contains(&alg_code[k].0)).collect();
            loop {
                let used = |k: usize, core: &[usize]| core.iter().any(|&j| j != k && alg_code[j].2.contains(&alg_code[k].0));
                let n = core.len();
                core = core.iter().copied().filter(|&k| used(k, &core)).collect();
                if core.len() == n {
                    break;
                }
            }
            let line = alg_code.iter().find(|a| !ordered.contains(&a.0)).map_or(0, |a| a.3);
            let names: Vec<String> = core.iter().map(|&k| alg_code[k].0.clone()).collect();
            let looped = || format!("line {line}: the equations of {} form an algebraic loop that is not linear in them", names.join(", "));
            let mut eqs = Vec::new();
            for &k in &core {
                let src = alg_src[k].as_ref().filter(|t| !t.iter().any(|t| matches!(t, Tok::Name(n) if n == "if"))).ok_or_else(looped)?;
                eqs.push((Ex::Name(alg_code[k].0.clone()), parse_ex(src).ok_or_else(looped)?));
            }
            if core.is_empty() {
                return Err(looped());
            }
            linear_system(&names, &eqs).map_err(|_| looped())?;
            let (text, deps) = system_code(&names, &eqs, line, &mut n_sys, &mut gen)?;
            for (j, &k) in core.iter().enumerate() {
                alg_code[k].1 = if j == 0 { text.clone() } else { String::new() };
                alg_code[k].2 = if j == 0 { deps.clone() } else { vec![names[0].clone()] };
            }
        }
    }
    for x in &alg {
        outputs.push(x.to_string());
    }
    let id = if comps.iter().any(|c| c.id == "equations") || vars.iter().any(|v| v.0 == "equations") { "equations_" } else { "equations" };
    let mut b = Map::new();
    b.insert("id".into(), json!(id));
    b.insert("type".into(), json!("script"));
    b.insert("inputs".into(), json!(inputs));
    b.insert("outputs".into(), json!(outputs));
    b.insert("code".into(), json!(code.join("\n")));
    if !used_params.is_empty() {
        b.insert("params".into(), J::Object(used_params.iter().map(|p| (p.clone(), json!(p))).collect()));
    }
    let n_out = outputs.len();
    let n_in = inputs.len();
    let end = |k: usize, n: usize| if n > 1 { format!("{id}:{k}") } else { id.to_string() };
    for (k, to) in out_wires {
        // an integrator with a reset takes the derivative at its first input
        let to = match to.as_str() {
            Some(x) if resets.iter().any(|r| r.0 == x) => json!(format!("{x}:1")),
            _ => to,
        };
        wires.push(json!([end(k, n_out), to]));
    }
    for (k, s) in states.iter().enumerate() {
        let start = vars.iter().find(|v| v.0 == *s).and_then(|v| v.1.clone());
        let mut b = json!({ "id": s, "type": "integrator", "x0": start.map_or(json!(0.0), |v| value(&v)) });
        if let Some((_, rising, t, v, _)) = resets.iter().find(|r| r.0 == *s) {
            b["reset"] = json!(if *rising { "rising" } else { "falling" });
            wires.push(json!([end(*t, n_out), format!("{s}:2")]));
            wires.push(json!([end(*v, n_out), format!("{s}:3")]));
        }
        blocks.push(b);
        wires.push(json!([s, end(k + 1, n_in)]));
    }
    for (j, &(c, o)) in sources.iter().enumerate() {
        wires.push(json!([port_end(&comps[c], o, comps[c].map.outputs.len()), end(states.len() + j + 1, n_in)]));
    }
    blocks.push(J::Object(b));
    Ok(())
}

/// The coefficients `A` and right side `b` of equations linear in the unknowns `us`
/// (`A x = b`), or why not.
#[allow(clippy::type_complexity)]
fn linear_system(us: &[String], eqs: &[(Ex, Ex)]) -> Result<(Vec<Vec<Option<Ex>>>, Vec<Ex>), String> {
    let is_any = |e: &Ex| matches!(e, Ex::Name(n) if us.contains(n));
    let (mut a, mut b) = (Vec::new(), Vec::new());
    for (l, r) in eqs {
        let mut e = Ex::Bin('-', Box::new(l.clone()), Box::new(r.clone()));
        let mut row = Vec::new();
        for u in us {
            let (c, rest) = linear(&e, &|x| *x == Ex::Name(u.clone())).map_err(|_| format!("it is not linear in `{u}`"))?;
            if c.as_ref().is_some_and(|c| c.any(&is_any)) {
                return Err(format!("it is not linear in its unknowns (a product with `{u}`)"));
            }
            row.push(c);
            e = rest.unwrap_or(Ex::Num(0.0, "0".into()));
        }
        a.push(row);
        b.push(neg(Some(e)).unwrap());
    }
    Ok((a, b))
}

/// The lines that solve a linear system (Gaussian elimination, unrolled) and the variables they use.
#[allow(clippy::type_complexity)]
fn system_code(us: &[String], eqs: &[(Ex, Ex)], line: usize, n: &mut usize, gen: &mut dyn FnMut(&[Tok], usize, &mut Vec<String>) -> Result<(String, String), String>) -> Result<(String, Vec<String>), String> {
    let (a, b) = linear_system(us, eqs).map_err(|why| format!("line {line}: {why}"))?;
    *n += 1;
    let k = *n;
    let mut deps = Vec::new();
    let mut pre = String::new();
    let mut el = |e: &Ex, deps: &mut Vec<String>, pre: &mut String| -> Result<String, String> {
        let mut t = Vec::new();
        e.toks(&mut t);
        let (p, c) = gen(&t, line, deps)?;
        pre.push_str(&p);
        Ok(format!("({c})"))
    };
    // scalar Gaussian elimination with partial pivoting, unrolled (so that generated C has it
    // too): nm_s{k}_{i}_{j} is A(i, j), j = n + 1 the right side
    let n = us.len();
    let zero = Ex::Num(0.0, "0".into());
    let m = |i: usize, j: usize| format!("nm_s{k}_{}_{}", i + 1, j + 1);
    let mut lines = Vec::new();
    for (i, row) in a.iter().enumerate() {
        for (j, c) in row.iter().enumerate() {
            lines.push(format!("{} = {};", m(i, j), el(c.as_ref().unwrap_or(&zero), &mut deps, &mut pre)?));
        }
        lines.push(format!("{} = {};", m(i, n), el(&b[i], &mut deps, &mut pre)?));
    }
    for c in 0..n {
        for r in c + 1..n {
            let mut swap = format!("if abs({}) > abs({})", m(r, c), m(c, c));
            for j in c..=n {
                swap.push_str(&format!("\n    nm_t = {}; {} = {}; {} = nm_t;", m(c, j), m(c, j), m(r, j), m(r, j)));
            }
            lines.push(swap + "\nend");
        }
        for r in c + 1..n {
            lines.push(format!("nm_f = {} / {};", m(r, c), m(c, c)));
            for j in c + 1..=n {
                lines.push(format!("{} = {} - nm_f * {};", m(r, j), m(r, j), m(c, j)));
            }
        }
    }
    for i in (0..n).rev() {
        let mut e = m(i, n);
        for (j, u) in us.iter().enumerate().skip(i + 1) {
            e = format!("{e} - {} * {u}", m(i, j));
        }
        lines.push(format!("{} = ({e}) / {};", us[i], m(i, i)));
    }
    let text = format!("{pre}{}", lines.join("\n"));
    deps.retain(|d| !us.contains(d));
    Ok((text, deps))
}

/// Comparisons and logic as Numera writes them (`<=`, `==`, `~=`, `&&`, `||`, `~`), as single
/// tokens; `noEvent(e)` and `smooth(n, e)` as `(e)`.
fn logic_toks(t: &[Tok]) -> Vec<Tok> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < t.len() {
        let next = t.get(i + 1);
        let two = |c: char| next == Some(&Tok::Sym(c));
        let op = match &t[i] {
            Tok::Sym('<') if two('=') => Some("<="),
            Tok::Sym('>') if two('=') => Some(">="),
            Tok::Sym('<') if two('>') => Some("~="),
            Tok::Sym('=') if two('=') => Some("=="),
            Tok::Sym('<') => Some("<"),
            Tok::Sym('>') => Some(">"),
            Tok::Name(n) if n == "and" => Some("&&"),
            Tok::Name(n) if n == "or" => Some("||"),
            Tok::Name(n) if n == "not" => Some("~"),
            _ => None,
        };
        if let Some(op) = op {
            out.push(Tok::Name(op.into()));
            i += if op.len() == 2 && !matches!(op, "&&" | "||") { 2 } else { 1 };
            continue;
        }
        match &t[i] {
            Tok::Name(n) if n == "noEvent" && two('(') => {}
            Tok::Name(n) if n == "smooth" && two('(') => {
                // drop `smooth(n,`, keep the parenthesis
                let (mut j, mut depth) = (i + 2, 0i32);
                while j < t.len() && !(depth == 0 && t[j] == Tok::Sym(',')) {
                    match t[j] {
                        Tok::Sym('(') => depth += 1,
                        Tok::Sym(')') => depth -= 1,
                        _ => {}
                    }
                    j += 1;
                }
                out.push(Tok::Sym('('));
                i = j;
            }
            x => out.push(x.clone()),
        }
        i += 1;
    }
    out
}

type IfTemp = (String, Vec<(Vec<Tok>, Vec<Tok>)>, Vec<Tok>);

/// Each if-expression `if c then a elseif … else b` in `t` replaced by a name `nm_ifK` that
/// lines before it compute (innermost first, so an inner one is computed before the outer).
fn lift_ifs(t: &[Tok], temps: &mut Vec<IfTemp>, n: &mut usize) -> Result<Vec<Tok>, String> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < t.len() {
        if t[i] != Tok::Name("if".into()) {
            out.push(t[i].clone());
            i += 1;
            continue;
        }
        // the if-expression reaches to the `)` or `,` that ends what holds it
        let (mut j, mut depth) = (i + 1, 0i32);
        while j < t.len() {
            match t[j] {
                Tok::Sym('(') => depth += 1,
                Tok::Sym(')') if depth == 0 => break,
                Tok::Sym(')') => depth -= 1,
                Tok::Sym(',') if depth == 0 => break,
                _ => {}
            }
            j += 1;
        }
        // its parts at its own level: cond then value (elseif cond then value)* else value
        let (mut parts, mut kinds, mut st, mut depth, mut inner) = (Vec::new(), Vec::new(), i + 1, 0i32, 0);
        for k in i + 1..j {
            match &t[k] {
                Tok::Sym('(') => depth += 1,
                Tok::Sym(')') => depth -= 1,
                Tok::Name(w) if depth == 0 && w == "if" => inner += 1,
                Tok::Name(w) if depth == 0 && w == "else" && inner > 0 => inner -= 1,
                Tok::Name(w) if depth == 0 && inner == 0 && matches!(w.as_str(), "then" | "elseif" | "else") => {
                    parts.push(t[st..k].to_vec());
                    kinds.push(w.clone());
                    st = k + 1;
                }
                _ => {}
            }
        }
        parts.push(t[st..j].to_vec());
        let ok = kinds.len() >= 2 && kinds.len() % 2 == 0 && kinds.last().is_some_and(|k| k == "else")
            && kinds[..kinds.len() - 1].chunks(2).enumerate().all(|(q, c)| c[0] == "then" && (c.len() == 1 || c[1] == if q + 1 < kinds.len() / 2 { "elseif" } else { "else" }));
        if !ok || parts.iter().any(Vec::is_empty) {
            return Err(format!("`{}`: an if-expression is `if c then a elseif d then b else e`", text(&t[i..j])));
        }
        let mut branches = Vec::new();
        for q in 0..parts.len() / 2 {
            let c = lift_ifs(&parts[2 * q], temps, n)?;
            let v = lift_ifs(&parts[2 * q + 1], temps, n)?;
            branches.push((c, v));
        }
        let other = lift_ifs(parts.last().unwrap(), temps, n)?;
        *n += 1;
        let name = format!("nm_if{n}");
        temps.push((name.clone(), branches, other));
        out.push(Tok::Name(name));
        i = j;
    }
    Ok(out)
}

fn js(v: &J) -> String {
    match v {
        J::String(s) => s.clone(),
        v => v.to_string(),
    }
}

// ---------------------------------------------------------------- equations linear in an unknown

/// An expression of an equation, parsed: to solve an equation that is linear in its unknown
/// (`C*der(v) = i`, `der(x) + x/tau = u`, `0 = y - 2*x`) for it.
#[derive(Clone, Debug, PartialEq)]
enum Ex {
    Num(f64, String),
    Name(String),
    Neg(Box<Ex>),
    /// `+ - * / ^`
    Bin(char, Box<Ex>, Box<Ex>),
    Call(String, Vec<Ex>),
}

/// Parse arithmetic with calls; `None` for anything else (comparisons, `if`, arrays).
fn parse_ex(toks: &[Tok]) -> Option<Ex> {
    fn sum(t: &[Tok], i: &mut usize) -> Option<Ex> {
        let mut a = prod(t, i)?;
        while let Some(Tok::Sym(c @ ('+' | '-'))) = t.get(*i) {
            *i += 1;
            a = Ex::Bin(*c, Box::new(a), Box::new(prod(t, i)?));
        }
        Some(a)
    }
    fn prod(t: &[Tok], i: &mut usize) -> Option<Ex> {
        let mut a = unary(t, i)?;
        while let Some(Tok::Sym(c @ ('*' | '/'))) = t.get(*i) {
            *i += 1;
            a = Ex::Bin(*c, Box::new(a), Box::new(unary(t, i)?));
        }
        Some(a)
    }
    fn unary(t: &[Tok], i: &mut usize) -> Option<Ex> {
        match t.get(*i) {
            Some(Tok::Sym('-')) => {
                *i += 1;
                Some(Ex::Neg(Box::new(unary(t, i)?)))
            }
            Some(Tok::Sym('+')) => {
                *i += 1;
                unary(t, i)
            }
            _ => {
                let a = atom(t, i)?;
                if t.get(*i) == Some(&Tok::Sym('^')) {
                    *i += 1;
                    return Some(Ex::Bin('^', Box::new(a), Box::new(unary(t, i)?)));
                }
                Some(a)
            }
        }
    }
    fn atom(t: &[Tok], i: &mut usize) -> Option<Ex> {
        let tok = t.get(*i)?.clone();
        *i += 1;
        match tok {
            Tok::Num(v, s) => Some(Ex::Num(v, s)),
            Tok::Name(n) if matches!(n.as_str(), "if" | "then" | "else" | "and" | "or" | "not") => None,
            Tok::Name(n) if t.get(*i) == Some(&Tok::Sym('(')) => {
                *i += 1;
                let mut args = Vec::new();
                if t.get(*i) != Some(&Tok::Sym(')')) {
                    loop {
                        args.push(sum(t, i)?);
                        match t.get(*i) {
                            Some(Tok::Sym(',')) => *i += 1,
                            _ => break,
                        }
                    }
                }
                (t.get(*i) == Some(&Tok::Sym(')'))).then(|| *i += 1)?;
                Some(Ex::Call(n, args))
            }
            Tok::Name(n) => Some(Ex::Name(n)),
            Tok::Sym('(') => {
                let a = sum(t, i)?;
                (t.get(*i) == Some(&Tok::Sym(')'))).then(|| *i += 1)?;
                Some(a)
            }
            _ => None,
        }
    }
    let toks: Vec<Tok> = toks.iter().filter(|t| !matches!(t, Tok::Str(_))).cloned().collect();
    let mut i = 0;
    let e = sum(&toks, &mut i)?;
    (i == toks.len()).then_some(e)
}

impl Ex {
    fn binding(&self) -> u8 {
        match self {
            Ex::Bin('+' | '-', ..) => 1,
            Ex::Bin('*' | '/', ..) => 2,
            Ex::Neg(_) => 3,
            Ex::Bin(..) => 4,
            _ => 5,
        }
    }
    /// Back to tokens, with the parentheses it needs.
    fn toks(&self, out: &mut Vec<Tok>) {
        let sub = |e: &Ex, min: u8, out: &mut Vec<Tok>| {
            if e.binding() < min {
                out.push(Tok::Sym('('));
                e.toks(out);
                out.push(Tok::Sym(')'));
            } else {
                e.toks(out);
            }
        };
        match self {
            Ex::Num(v, s) => out.push(Tok::Num(*v, s.clone())),
            Ex::Name(n) => out.push(Tok::Name(n.clone())),
            Ex::Neg(a) => {
                out.push(Tok::Sym('-'));
                sub(a, 4, out);
            }
            Ex::Bin(op, a, b) => {
                let (l, r) = match op {
                    '+' => (1, 2),
                    '-' => (1, 2),
                    '*' => (2, 4),
                    '/' => (2, 4),
                    _ => (5, 4),
                };
                sub(a, l, out);
                out.push(Tok::Sym(*op));
                sub(b, r, out);
            }
            Ex::Call(n, args) => {
                out.push(Tok::Name(n.clone()));
                out.push(Tok::Sym('('));
                for (k, a) in args.iter().enumerate() {
                    if k > 0 {
                        out.push(Tok::Sym(','));
                    }
                    a.toks(out);
                }
                out.push(Tok::Sym(')'));
            }
        }
    }
    fn any(&self, f: &dyn Fn(&Ex) -> bool) -> bool {
        f(self)
            || match self {
                Ex::Neg(a) => a.any(f),
                Ex::Bin(_, a, b) => a.any(f) || b.any(f),
                Ex::Call(_, args) => args.iter().any(|a| a.any(f)),
                _ => false,
            }
    }
    /// Every name in it (not the functions called).
    fn names(&self, out: &mut Vec<String>) {
        match self {
            Ex::Name(n) => out.push(n.clone()),
            Ex::Neg(a) => a.names(out),
            Ex::Bin(_, a, b) => {
                a.names(out);
                b.names(out);
            }
            Ex::Call(_, args) => args.iter().for_each(|a| a.names(out)),
            Ex::Num(..) => {}
        }
    }
    /// `der(x)` of the variable `x`, if this is one.
    fn der_of(&self) -> Option<&str> {
        match self {
            Ex::Call(d, a) if d == "der" => match a.as_slice() {
                [Ex::Name(x)] => Some(x),
                _ => None,
            },
            _ => None,
        }
    }
}

fn one() -> Ex {
    Ex::Num(1.0, "1".into())
}
fn neg(a: Option<Ex>) -> Option<Ex> {
    a.map(|a| match a {
        Ex::Neg(b) => *b,
        a => Ex::Neg(Box::new(a)),
    })
}
fn add(a: Option<Ex>, b: Option<Ex>, op: char) -> Option<Ex> {
    match (a, b) {
        (a, None) => a,
        (None, b) => if op == '-' { neg(b) } else { b },
        (Some(a), Some(Ex::Neg(b))) => Some(Ex::Bin(if op == '-' { '+' } else { '-' }, Box::new(a), b)),
        (Some(a), Some(b)) => Some(Ex::Bin(op, Box::new(a), Box::new(b))),
    }
}
fn mul(a: Option<Ex>, b: Option<Ex>, op: char) -> Option<Ex> {
    let (a, b) = (a?, b?);
    match (a, b) {
        (a, b) if b == one() => Some(a),
        (a, b) if a == one() && op == '*' => Some(b),
        (Ex::Neg(a), Ex::Neg(b)) => mul(Some(*a), Some(*b), op),
        // `a / (1/k)` → `a * k`
        (a, Ex::Bin('/', n, k)) if op == '/' && *n == one() => Some(Ex::Bin('*', Box::new(a), k)),
        (a, b) => Some(Ex::Bin(op, Box::new(a), Box::new(b))),
    }
}

/// `e` as `coef * u + rest` (`None` for zero), where `u` is what `is_u` picks; `Err` when `e`
/// is not linear in it.
#[allow(clippy::type_complexity)]
fn linear(e: &Ex, is_u: &dyn Fn(&Ex) -> bool) -> Result<(Option<Ex>, Option<Ex>), ()> {
    if is_u(e) {
        return Ok((Some(one()), None));
    }
    if !e.any(is_u) {
        return Ok((None, if matches!(e, Ex::Num(v, _) if *v == 0.0) { None } else { Some(e.clone()) }));
    }
    match e {
        Ex::Neg(a) => {
            let (c, r) = linear(a, is_u)?;
            Ok((neg(c), neg(r)))
        }
        Ex::Bin(op @ ('+' | '-'), a, b) => {
            let ((ca, ra), (cb, rb)) = (linear(a, is_u)?, linear(b, is_u)?);
            Ok((add(ca, cb, *op), add(ra, rb, *op)))
        }
        Ex::Bin('*', a, b) if !b.any(is_u) => {
            let (c, r) = linear(a, is_u)?;
            Ok((mul(c, Some((**b).clone()), '*'), mul(r, Some((**b).clone()), '*')))
        }
        Ex::Bin('*', a, b) if !a.any(is_u) => {
            let (c, r) = linear(b, is_u)?;
            Ok((mul(Some((**a).clone()), c, '*'), mul(Some((**a).clone()), r, '*')))
        }
        Ex::Bin('/', a, b) if !b.any(is_u) => {
            let (c, r) = linear(a, is_u)?;
            Ok((mul(c, Some((**b).clone()), '/'), mul(r, Some((**b).clone()), '/')))
        }
        _ => Err(()),
    }
}

/// Solve `lhs = rhs` for the unknown `is_u` picks: its value, or why not.
fn solve_for(lhs: &Ex, rhs: &Ex, is_u: &dyn Fn(&Ex) -> bool) -> Result<Ex, &'static str> {
    let (cl, rl) = linear(lhs, is_u).map_err(|_| "it is not linear in its unknown")?;
    let (cr, rr) = linear(rhs, is_u).map_err(|_| "it is not linear in its unknown")?;
    let coef = add(cl, cr, '-').ok_or("its unknown cancels")?;
    let rest = add(rr, rl, '-').unwrap_or(Ex::Num(0.0, "0".into()));
    Ok(mul(Some(rest), Some(coef), '/').unwrap())
}

/// `der(e)` of an expression linear in one variable with constant coefficients (numbers and
/// parameters): `k * der(x)`.
fn der_of_expressions(e: Ex, is_var: &dyn Fn(&str) -> bool, is_const: &dyn Fn(&str) -> bool) -> Result<Ex, String> {
    Ok(match e {
        Ex::Call(d, args) if d == "der" && args.len() == 1 && !matches!(args[0], Ex::Name(_)) => {
            let arg = &args[0];
            let mut names = Vec::new();
            arg.names(&mut names);
            names.sort();
            names.dedup();
            let vars: Vec<&String> = names.iter().filter(|n| is_var(n)).collect();
            let mut back = Vec::new();
            arg.toks(&mut back);
            let [x] = vars.as_slice() else {
                return Err(format!("`der({})`: a derivative of an expression is in the subset for an expression of one variable (`der(L*i)`)", text(&back)));
            };
            let x = (*x).clone();
            let (k, r) = linear(arg, &|e| *e == Ex::Name(x.clone())).map_err(|_| format!("`der({})` is not linear in `{x}`", text(&back)))?;
            let constant = |e: &Option<Ex>| {
                let mut ns = Vec::new();
                if let Some(e) = e {
                    e.names(&mut ns);
                }
                ns.iter().all(|n| is_const(n))
            };
            if !constant(&k) || !constant(&r) {
                return Err(format!("`der({})`: its coefficients must be numbers or parameters", text(&back)));
            }
            mul(k, Some(Ex::Call("der".into(), vec![Ex::Name(x)])), '*').unwrap_or(Ex::Num(0.0, "0".into()))
        }
        Ex::Neg(a) => Ex::Neg(Box::new(der_of_expressions(*a, is_var, is_const)?)),
        Ex::Bin(op, a, b) => Ex::Bin(op, Box::new(der_of_expressions(*a, is_var, is_const)?), Box::new(der_of_expressions(*b, is_var, is_const)?)),
        Ex::Call(n, args) => Ex::Call(n, args.into_iter().map(|a| der_of_expressions(a, is_var, is_const)).collect::<Result<_, _>>()?),
        e => e,
    })
}

/// The variables `x` of the `der(x)` in an expression.
fn collect_ders(e: &Ex, out: &mut Vec<String>) {
    if let Some(x) = e.der_of() {
        out.push(x.to_string());
        return;
    }
    match e {
        Ex::Neg(a) => collect_ders(a, out),
        Ex::Bin(_, a, b) => {
            collect_ders(a, out);
            collect_ders(b, out);
        }
        Ex::Call(_, args) => args.iter().for_each(|a| collect_ders(a, out)),
        _ => {}
    }
}
