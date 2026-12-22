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
//! for the library's packages are allowed. Anything else — equations other than `connect`,
//! other classes, arrays, `extends`, conditional components — is refused with its line.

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
}

const fn m(
    msl: &'static str,
    numera: &'static str,
    params: &'static [(&'static str, &'static str)],
    inputs: &'static [&'static str],
    outputs: &'static [&'static str],
) -> Mapping {
    Mapping { msl, numera, params, inputs, outputs, ports: &[] }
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
    m("Electrical.Analog.Sensors.VoltageSensor", "VoltageSensor", &[], &[], &["v"]),
    m("Electrical.Analog.Sensors.CurrentSensor", "CurrentSensor", &[], &[], &["i"]),
    m("Electrical.Analog.Ideal.IdealDiode", "Diode", &[("Ron", "Ron"), ("Goff", "Goff"), ("Vknee", "Vf")], &[], &[]),
    // translational
    m("Mechanics.Translational.Components.Fixed", "Fixed", &[("s0", "s0")], &[], &[]),
    m("Mechanics.Translational.Components.Mass", "Mass", &[("m", "m"), ("s.start", "s0"), ("v.start", "v0")], &[], &[]),
    m("Mechanics.Translational.Components.Spring", "Spring", &[("c", "c"), ("s_rel0", "s_rel0")], &[], &[]),
    m("Mechanics.Translational.Components.Damper", "Damper", &[("d", "d")], &[], &[]),
    m("Mechanics.Translational.Components.SpringDamper", "SpringDamper", &[("c", "c"), ("d", "d"), ("s_rel0", "s_rel0")], &[], &[]),
    m("Mechanics.Translational.Sources.Force", "Force", &[], &["f"], &[]),
    m("Mechanics.Translational.Sources.Position", "Position", &[], &["s_ref"], &[]),
    m("Mechanics.Translational.Sensors.PositionSensor", "PositionSensor", &[], &[], &["s"]),
    m("Mechanics.Translational.Sensors.SpeedSensor", "SpeedSensor", &[], &[], &["v"]),
    m("Mechanics.Translational.Sensors.ForceSensor", "ForceSensor", &[], &[], &["f"]),
    // rotational
    m("Mechanics.Rotational.Components.Fixed", "RotationalFixed", &[("phi0", "phi0")], &[], &[]),
    m("Mechanics.Rotational.Components.Inertia", "Inertia", &[("J", "J"), ("phi.start", "phi0"), ("w.start", "w0")], &[], &[]),
    m("Mechanics.Rotational.Components.Spring", "TorsionSpring", &[("c", "c"), ("phi_rel0", "phi_rel0")], &[], &[]),
    m("Mechanics.Rotational.Components.Damper", "RotationalDamper", &[("d", "d")], &[], &[]),
    m("Mechanics.Rotational.Components.IdealGear", "IdealGear", &[("ratio", "ratio")], &[], &[]),
    m("Mechanics.Rotational.Sources.Torque", "Torque", &[], &["tau"], &[]),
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
    // signals
    m("Blocks.Sources.Constant", "constant", &[("k", "value")], &[], &["y"]),
    m("Blocks.Sources.Step", "step", &[("startTime", "time")], &[], &["y"]),
    m("Blocks.Sources.Sine", "sine", &[("amplitude", "amplitude"), ("f", "frequency"), ("phase", "phase"), ("offset", "bias")], &[], &["y"]),
    m("Blocks.Sources.Ramp", "ramp", &[], &[], &["y"]),
    m("Blocks.Math.Gain", "gain", &[("k", "k")], &["u"], &["y"]),
    m("Blocks.Continuous.Integrator", "integrator", &[("y_start", "x0")], &["u"], &["y"]),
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

/// Import the Modelica model in `src` as the JSON of a Numera model.
pub fn import(src: &str) -> Result<J, String> {
    let mut lx = Lexer { toks: lex(src)?, pos: 0 };
    if lx.is_name("within") {
        while !lx.is_sym(';') && lx.peek().is_some() {
            lx.pos += 1;
        }
        lx.sym(';')?;
    }
    let mut imports: Vec<(String, String)> = Vec::new();
    while lx.is_name("import") {
        imports.push(import_clause(&mut lx)?);
    }
    if !lx.is_name("model") {
        return lx.err("expected `model` (the import reads one model built from Standard Library components)");
    }
    lx.pos += 1;
    let name = lx.name()?;
    lx.skip_strings();
    let (mut init, mut blocks, mut comps) = (Vec::<String>::new(), Vec::<J>::new(), Vec::<Comp>::new());
    let mut placed = Vec::new();
    let (mut t_end, mut dt) = (None, None);
    // declarations
    loop {
        if lx.is_name("equation") || lx.is_name("end") || lx.peek().is_none() {
            break;
        }
        if lx.is_name("import") {
            imports.push(import_clause(&mut lx)?);
            continue;
        }
        if lx.is_name("annotation") {
            lx.pos += 1;
            let a = lx.group()?;
            t_end = number_of(&a, "StopTime").or(t_end);
            dt = number_of(&a, "Interval").or(dt);
            lx.sym(';')?;
            continue;
        }
        for word in ["extends", "replaceable", "inner", "outer", "connector", "block", "function", "package", "record", "type"] {
            if lx.is_name(word) {
                return lx.err(format!("`{word}` is not in the subset that Numera imports"));
            }
        }
        let parameter = lx.is_name("parameter");
        if parameter || lx.is_name("constant") {
            lx.pos += 1;
        }
        let class = lx.name()?;
        let id = lx.name()?;
        if lx.is_sym('[') {
            return lx.err(format!("`{id}`: arrays of components are not in the subset"));
        }
        let mods = if lx.is_sym('(') { lx.group()? } else { vec![] };
        let mut val = None;
        if lx.is_sym('=') {
            lx.pos += 1;
            let st = lx.pos;
            while !lx.is_sym(';') && !matches!(lx.peek(), Some(Tok::Str(_))) && !lx.is_name("annotation") && lx.peek().is_some() {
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
        lx.sym(';')?;
        if matches!(class.as_str(), "Real" | "Modelica.SIunits.Time" | "Integer" | "Boolean") || class.starts_with("Modelica.SIunits.") || class.starts_with("Modelica.Units.SI.") || class.starts_with("SI.") {
            if !parameter {
                return Err(format!("`{id}`: variables and equations of the model itself are not in the subset; only parameters (`parameter Real {id} = …;`)"));
            }
            let v = val.ok_or_else(|| format!("the parameter `{id}` needs a value"))?;
            init.push(format!("{id} = {};", text(&v)));
            continue;
        }
        let map = mapping(&class, &imports).ok_or_else(|| {
            format!("`{id}`: Numera has no counterpart of `{class}` (it imports: {})", LIBRARY.iter().map(|m| m.msl.rsplit('.').next().unwrap_or(m.msl)).collect::<Vec<_>>().join(", "))
        })?;
        let mut b = Map::new();
        b.insert("id".into(), J::String(id.clone()));
        b.insert("type".into(), J::String(map.numera.into()));
        let mut ms = Vec::new();
        modifiers(&mods, "", &mut ms)?;
        // the step's height and offset become its values before and after
        let (mut height, mut offset) = (json!(1.0), json!(0.0));
        for (path, v) in ms {
            if v.is_empty() {
                continue;
            }
            let path = path.strip_suffix(".fixed").map_or(path.clone(), |_| String::new());
            if path.is_empty() {
                continue;
            }
            match (map.numera, path.as_str()) {
                ("step", "height") => height = value(&v),
                ("step", "offset") => offset = value(&v),
                ("ramp", "height" | "duration" | "offset" | "startTime") => {
                    return Err(format!("`{id}`: a ramp is imported only with its defaults; set {path} in Numera"));
                }
                _ => match map.params.iter().find(|(m, _)| *m == path) {
                    Some((_, n)) => {
                        b.insert((*n).into(), value(&v));
                    }
                    // `R(displayUnit = …)`, `useHeatPort = false`, … do not change the model
                    None if path.ends_with("displayUnit") || path == "useHeatPort" || path.ends_with(".stateSelect") => {}
                    None => return Err(format!("`{id}`: the modifier `{path}` has no counterpart in Numera's {}", map.numera)),
                },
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
        if let Some(o) = numbers_after(&ann, "origin").filter(|o| o.len() == 2) {
            placed.push((blocks.len(), o[0], o[1]));
        } else if let Some(e) = numbers_after(&ann, "extent").filter(|e| e.len() == 4) {
            placed.push((blocks.len(), (e[0] + e[2]) / 2.0, (e[1] + e[3]) / 2.0));
        }
        comps.push(Comp { id, map });
        blocks.push(J::Object(b));
    }
    // equations
    let (mut links, mut wires) = (Vec::<J>::new(), Vec::<J>::new());
    if lx.is_name("equation") {
        lx.pos += 1;
        while !lx.is_name("end") && lx.peek().is_some() {
            if lx.is_name("annotation") {
                lx.pos += 1;
                let a = lx.group()?;
                t_end = number_of(&a, "StopTime").or(t_end);
                dt = number_of(&a, "Interval").or(dt);
                lx.sym(';')?;
                continue;
            }
            if !lx.is_name("connect") {
                return lx.err("only `connect` equations are in the subset");
            }
            lx.pos += 1;
            let line = lx.line();
            let g = lx.group()?;
            let ends: Vec<String> = text(&g).split(',').map(str::to_string).collect();
            if ends.len() != 2 {
                return Err(format!("line {line}: connect needs two connectors"));
            }
            if lx.is_name("annotation") {
                lx.pos += 1;
                lx.group()?;
            }
            lx.sym(';')?;
            let side = |e: &str| -> Result<(&Comp, String), String> {
                let (c, port) = e.split_once('.').ok_or_else(|| format!("line {line}: `{e}` is not a component's connector"))?;
                let comp = comps.iter().find(|x| x.id == c).ok_or_else(|| format!("line {line}: there is no component `{c}`"))?;
                Ok((comp, port.to_string()))
            };
            let (a, pa) = side(&ends[0])?;
            let (b, pb) = side(&ends[1])?;
            let out_of = |c: &Comp, p: &str| c.map.outputs.iter().position(|o| *o == p);
            let in_of = |c: &Comp, p: &str| c.map.inputs.iter().position(|o| *o == p);
            let wire_end = |c: &Comp, k: usize, n: usize| if n > 1 { format!("{}:{}", c.id, k + 1) } else { c.id.clone() };
            match (out_of(a, &pa), in_of(b, &pb), out_of(b, &pb), in_of(a, &pa)) {
                (Some(o), Some(i), _, _) => wires.push(json!([wire_end(a, o, a.map.outputs.len()), wire_end(b, i, b.map.inputs.len())])),
                (_, _, Some(o), Some(i)) => wires.push(json!([wire_end(b, o, b.map.outputs.len()), wire_end(a, i, a.map.inputs.len())])),
                _ if [(a, &pa), (b, &pb)].iter().any(|(c, p)| out_of(c, p).is_some() || in_of(c, p).is_some()) => {
                    return Err(format!("line {line}: connect({}, {}) joins a signal to something that is not the other end of a signal", ends[0], ends[1]));
                }
                _ => {
                    let port = |c: &Comp, p: &str| c.map.ports.iter().find(|(m, _)| *m == p).map_or(p.to_string(), |(_, n)| n.to_string());
                    links.push(json!([format!("{}.{}", a.id, port(a, &pa)), format!("{}.{}", b.id, port(b, &pb))]));
                }
            }
        }
    }
    if !lx.is_name("end") {
        return lx.err(format!("expected `end {name};`"));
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
        "t_end": t_end.unwrap_or(1.0),
        "dt": dt.unwrap_or(t_end.unwrap_or(1.0) / 500.0),
        "blocks": blocks,
        "connections": wires,
    });
    if !links.is_empty() {
        model["links"] = J::Array(links);
    }
    if !init.is_empty() {
        model["init"] = J::String(init.join("\n"));
    }
    Ok(model)
}

fn js(v: &J) -> String {
    match v {
        J::String(s) => s.clone(),
        v => v.to_string(),
    }
}
