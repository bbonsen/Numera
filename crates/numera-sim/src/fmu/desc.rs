//! `modelDescription.xml` of FMI 2.0 and 3.0: the interfaces, the variables and which of
//! them are states and derivatives. Only what the FMU block needs is read.

use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Version {
    V2,
    V3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Causality {
    Input,
    Output,
    Parameter,
    Other,
}

/// The type of a variable, as far as the FMU block can use it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// FMI 2 Real, FMI 3 Float64.
    Real,
    /// FMI 2 Integer, FMI 3 Int32.
    Integer,
    Boolean,
    /// Strings, other integer sizes, enumerations, clocks…: not connected.
    Other,
}

/// One variable: a Real (FMI 2) or Float64 (FMI 3) one (`real`), an Integer or Boolean one
/// (`kind`), or another type that the block cannot connect.
#[derive(Clone, Debug)]
pub struct Var {
    pub name: String,
    pub vr: u32,
    pub causality: Causality,
    pub real: bool,
    pub kind: Kind,
    /// The start value (a Boolean's is 0 or 1).
    pub start: Option<f64>,
    pub description: String,
    /// For a derivative: the state it is the derivative of (FMI 2: an index, 1-based; FMI 3:
    /// a value reference), as written.
    pub derivative: Option<u32>,
    /// `variability="fixed"` or `"constant"`: it cannot change after initialization.
    pub fixed: bool,
    /// `variability="discrete"`: it changes only at events (a Model Exchange FMU takes such an
    /// input only in event mode).
    pub discrete: bool,
    /// FMI 3: an array (it has `<Dimension>`s).
    pub array: bool,
    /// FMI 3: a `<Clock>` variable.
    pub clock: Option<Clock>,
    /// FMI 3: the value references of the clocks the variable belongs to (`clocks`): it is
    /// set or read only while one of them ticks.
    pub clocks: Vec<u32>,
}

/// An FMI 3 clock: how its interval varies, and (when the description gives them) its
/// interval and shift in seconds.
#[derive(Clone, Debug, PartialEq)]
pub struct Clock {
    /// `constant`, `fixed`, `tunable`, `changing`, `countdown` or `triggered`.
    pub variability: String,
    pub interval: Option<f64>,
    pub shift: f64,
    /// Which clock's model partition runs first when several tick at once: the smaller
    /// number (Scheduled Execution).
    pub priority: i64,
}

impl Clock {
    /// A clock that ticks at the times `shift + k·interval` (from the start time), known from
    /// the description.
    pub fn periodic(&self) -> Option<(f64, f64)> {
        let i = self.interval.filter(|&i| i > 0.0 && i.is_finite())?;
        matches!(self.variability.as_str(), "constant" | "fixed" | "tunable").then_some((i, self.shift))
    }
}

/// One interface (`CoSimulation`, `ModelExchange` or `ScheduledExecution`).
#[derive(Clone, Debug, Default)]
pub struct Interface {
    pub model_identifier: String,
    /// FMI 2: the source files listed in the description.
    pub sources: Vec<String>,
    pub can_handle_variable_step: bool,
    /// FMI 3 Co-Simulation: the FMU has an event mode (`hasEventMode`), which the importer uses.
    pub has_event_mode: bool,
}

#[derive(Clone, Debug)]
pub struct Desc {
    pub version: Version,
    pub model_name: String,
    /// FMI 2 `guid`, FMI 3 `instantiationToken`.
    pub token: String,
    pub cs: Option<Interface>,
    pub me: Option<Interface>,
    /// FMI 3 Scheduled Execution: the importer activates the model partition of each input
    /// clock.
    pub se: Option<Interface>,
    pub vars: Vec<Var>,
    pub n_event_indicators: usize,
    /// The derivatives of the continuous states, in the states' order (indices into `vars`).
    pub derivatives: Vec<usize>,
    /// Outputs and the inputs each depends on at once (None: not said, so all of them).
    pub output_deps: Vec<(usize, Option<Vec<usize>>)>,
    pub step_size: Option<f64>,
    pub stop_time: Option<f64>,
}

fn kind_of(element: &str) -> Kind {
    match element {
        "Real" | "Float64" => Kind::Real,
        "Integer" | "Int32" => Kind::Integer,
        "Boolean" => Kind::Boolean,
        _ => Kind::Other,
    }
}

fn start_value(s: &str) -> Option<f64> {
    match s.trim() {
        "true" => Some(1.0),
        "false" => Some(0.0),
        s => s.parse().ok(),
    }
}

fn attr(e: &BytesStart, name: &str) -> Option<String> {
    e.try_get_attribute(name).ok().flatten().and_then(|a| a.unescape_value().ok().map(|v| v.into_owned()))
}

impl Desc {
    pub fn parse(xml: &str) -> Result<Desc, String> {
        let bad = |e: &dyn std::fmt::Display| format!("modelDescription.xml: {e}");
        let mut r = Reader::from_str(xml);
        let mut d = Desc {
            version: Version::V2,
            model_name: String::new(),
            token: String::new(),
            cs: None,
            me: None,
            se: None,
            vars: Vec::new(),
            n_event_indicators: 0,
            derivatives: Vec::new(),
            output_deps: Vec::new(),
            step_size: None,
            stop_time: None,
        };
        let mut seen_root = false;
        // where we are: the interface whose source files are being read, the variable being
        // read (FMI 2's ScalarVariable holds its type as a child), and the structure section
        let (mut in_iface, mut in_var, mut section) = (None::<bool>, false, String::new());
        // FMI 2: the indices of the derivatives and outputs and their dependencies, resolved at the end
        let mut der2: Vec<usize> = Vec::new();
        let mut out2: Vec<(usize, Option<Vec<usize>>)> = Vec::new();
        let mut der3: Vec<u32> = Vec::new();
        let mut out3: Vec<(u32, Option<Vec<u32>>)> = Vec::new();
        let mut n_ei3 = 0;
        loop {
            let ev = r.read_event().map_err(|e| bad(&e))?;
            let (e, empty) = match &ev {
                Event::Start(e) => (e.clone(), false),
                Event::Empty(e) => (e.clone(), true),
                Event::End(e) => {
                    match e.local_name().as_ref() {
                        b"CoSimulation" | b"ModelExchange" => in_iface = None,
                        b"ScalarVariable" => in_var = false,
                        b"Outputs" | b"Derivatives" | b"InitialUnknowns" | b"ModelStructure" => section.clear(),
                        _ => {}
                    }
                    continue;
                }
                Event::Eof => break,
                _ => continue,
            };
            let name = String::from_utf8_lossy(e.local_name().as_ref()).into_owned();
            match name.as_str() {
                "fmiModelDescription" => {
                    seen_root = true;
                    d.version = match attr(&e, "fmiVersion").as_deref() {
                        Some(v) if v.starts_with("2.") => Version::V2,
                        Some(v) if v.starts_with("3.") => Version::V3,
                        Some(v) => return Err(format!("FMI version {v} is not supported (2.0 and 3.0 are)")),
                        None => return Err(bad(&"no fmiVersion")),
                    };
                    d.model_name = attr(&e, "modelName").unwrap_or_default();
                    d.token = attr(&e, if d.version == Version::V2 { "guid" } else { "instantiationToken" }).unwrap_or_default();
                    d.n_event_indicators = attr(&e, "numberOfEventIndicators").and_then(|s| s.parse().ok()).unwrap_or(0);
                }
                "ScheduledExecution" => {
                    d.se = Some(Interface {
                        model_identifier: attr(&e, "modelIdentifier").ok_or_else(|| bad(&"ScheduledExecution without modelIdentifier"))?,
                        ..Default::default()
                    });
                }
                "CoSimulation" | "ModelExchange" => {
                    let iface = Interface {
                        model_identifier: attr(&e, "modelIdentifier").ok_or_else(|| bad(&format!("{name} without modelIdentifier")))?,
                        sources: Vec::new(),
                        can_handle_variable_step: attr(&e, "canHandleVariableCommunicationStepSize").as_deref() == Some("true"),
                        has_event_mode: attr(&e, "hasEventMode").as_deref() == Some("true"),
                    };
                    let cs = name == "CoSimulation";
                    if cs {
                        d.cs = Some(iface);
                    } else {
                        d.me = Some(iface);
                    }
                    if !empty {
                        in_iface = Some(cs);
                    }
                }
                "File" if in_iface.is_some() => {
                    if let Some(f) = attr(&e, "name") {
                        let iface = if in_iface == Some(true) { d.cs.as_mut() } else { d.me.as_mut() };
                        if let Some(i) = iface {
                            i.sources.push(f);
                        }
                    }
                }
                "DefaultExperiment" => {
                    d.step_size = attr(&e, "stepSize").and_then(|s| s.parse().ok());
                    d.stop_time = attr(&e, "stopTime").and_then(|s| s.parse().ok());
                }
                "ScalarVariable" => {
                    d.vars.push(var_of(&e, false)?);
                    in_var = !empty;
                }
                "Real" | "Integer" | "Boolean" | "String" | "Enumeration" if in_var => {
                    let v = d.vars.last_mut().expect("in a variable");
                    v.real = name == "Real";
                    v.kind = kind_of(&name);
                    v.start = attr(&e, "start").and_then(|s| start_value(&s));
                    v.derivative = attr(&e, "derivative").and_then(|s| s.parse().ok());
                }
                "Float64" | "Float32" | "Int8" | "UInt8" | "Int16" | "UInt16" | "Int32" | "UInt32" | "Int64" | "UInt64" | "Boolean" | "String" | "Binary" | "Enumeration" | "Clock"
                    if d.version == Version::V3 && section.is_empty() =>
                {
                    let mut v = var_of(&e, true)?;
                    v.real = name == "Float64";
                    v.kind = kind_of(&name);
                    v.start = attr(&e, "start").and_then(|s| start_value(&s));
                    v.derivative = attr(&e, "derivative").and_then(|s| s.parse().ok());
                    d.vars.push(v);
                }
                "Dimension" if d.version == Version::V3 && section.is_empty() => {
                    if let Some(v) = d.vars.last_mut() {
                        v.array = true;
                    }
                }
                "ModelStructure" => section = "structure".into(),
                "Outputs" | "Derivatives" | "InitialUnknowns" => section = name.clone(),
                "Unknown" => {
                    let index: usize = attr(&e, "index").and_then(|s| s.parse().ok()).ok_or_else(|| bad(&"an Unknown without index"))?;
                    let deps = attr(&e, "dependencies").map(|s| s.split_whitespace().filter_map(|x| x.parse().ok()).collect::<Vec<usize>>());
                    match section.as_str() {
                        "Outputs" => out2.push((index, deps)),
                        "Derivatives" => der2.push(index),
                        _ => {}
                    }
                }
                "Output" | "ContinuousStateDerivative" | "EventIndicator" if d.version == Version::V3 => {
                    let vr: u32 = attr(&e, "valueReference").and_then(|s| s.parse().ok()).ok_or_else(|| bad(&format!("{name} without valueReference")))?;
                    let deps = attr(&e, "dependencies").map(|s| s.split_whitespace().filter_map(|x| x.parse().ok()).collect::<Vec<u32>>());
                    match name.as_str() {
                        "Output" => out3.push((vr, deps)),
                        "ContinuousStateDerivative" => der3.push(vr),
                        _ => n_ei3 += 1,
                    }
                }
                _ => {}
            }
        }
        if !seen_root {
            return Err(bad(&"this is not an FMI model description"));
        }
        let by_vr = |vr: u32| d.vars.iter().position(|v| v.vr == vr);
        match d.version {
            Version::V2 => {
                d.derivatives = der2.iter().map(|&i| i - 1).filter(|&i| i < d.vars.len()).collect();
                d.output_deps = out2.into_iter().filter(|(i, _)| *i >= 1 && *i <= d.vars.len()).map(|(i, deps)| (i - 1, deps.map(|v| v.into_iter().map(|j| j.saturating_sub(1)).collect()))).collect();
            }
            Version::V3 => {
                d.n_event_indicators = n_ei3;
                d.derivatives = der3.iter().filter_map(|&vr| by_vr(vr)).collect();
                d.output_deps = out3.into_iter().filter_map(|(vr, deps)| Some((by_vr(vr)?, deps.map(|v| v.into_iter().filter_map(by_vr).collect())))).collect();
            }
        }
        if d.cs.is_none() && d.me.is_none() && d.se.is_none() {
            return Err(bad(&"neither CoSimulation, ModelExchange nor ScheduledExecution"));
        }
        Ok(d)
    }

    /// The variables of a causality (indices into `vars`), in order.
    pub fn of(&self, c: Causality) -> Vec<usize> {
        (0..self.vars.len()).filter(|&i| self.vars[i].causality == c).collect()
    }

    /// The states (indices into `vars`), in the order of their derivatives.
    pub fn states(&self) -> Vec<usize> {
        self.derivatives
            .iter()
            .filter_map(|&k| {
                let of = self.vars[k].derivative?;
                match self.version {
                    Version::V2 => (of as usize).checked_sub(1),
                    Version::V3 => self.vars.iter().position(|v| v.vr == of),
                }
            })
            .collect()
    }
}

fn var_of(e: &BytesStart, _v3: bool) -> Result<Var, String> {
    let name = attr(e, "name").ok_or("modelDescription.xml: a variable without a name")?;
    let vr = attr(e, "valueReference").and_then(|s| s.parse().ok()).ok_or_else(|| format!("modelDescription.xml: `{name}` has no valueReference"))?;
    let causality = match attr(e, "causality").as_deref() {
        Some("input") => Causality::Input,
        Some("output") => Causality::Output,
        Some("parameter") => Causality::Parameter,
        _ => Causality::Other,
    };
    let fixed = matches!(attr(e, "variability").as_deref(), Some("fixed" | "constant"));
    let discrete = attr(e, "variability").as_deref() == Some("discrete");
    let num = |k: &str| attr(e, k).and_then(|s| s.trim().parse::<f64>().ok());
    let resolution = num("resolution").unwrap_or(1.0);
    let clock = (e.name().as_ref() == b"Clock").then(|| Clock {
        variability: attr(e, "intervalVariability").unwrap_or_default(),
        interval: num("intervalDecimal").or_else(|| num("intervalCounter").map(|c| c / resolution)),
        shift: num("shiftDecimal").or_else(|| num("shiftCounter").map(|c| c / resolution)).unwrap_or(0.0),
        priority: attr(e, "priority").and_then(|s| s.trim().parse().ok()).unwrap_or(0),
    });
    let clocks = attr(e, "clocks").map(|s| s.split_whitespace().filter_map(|x| x.parse().ok()).collect()).unwrap_or_default();
    Ok(Var { name, vr, causality, real: false, kind: Kind::Other, start: None, description: attr(e, "description").unwrap_or_default(), derivative: None, fixed, discrete, array: false, clock, clocks })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_fmi2_and_fmi3() {
        let d = Desc::parse(
            r#"<?xml version="1.0"?><fmiModelDescription fmiVersion="2.0" modelName="m" guid="{x}" numberOfEventIndicators="0">
            <CoSimulation modelIdentifier="m" canHandleVariableCommunicationStepSize="true"><SourceFiles><File name="a.c"/></SourceFiles></CoSimulation>
            <ModelExchange modelIdentifier="m"/>
            <DefaultExperiment stepSize="0.01"/>
            <ModelVariables>
              <ScalarVariable name="u" valueReference="0" causality="input"><Real start="1"/></ScalarVariable>
              <ScalarVariable name="x" valueReference="1"><Real/></ScalarVariable>
              <ScalarVariable name="der(x)" valueReference="2"><Real derivative="2"/></ScalarVariable>
              <ScalarVariable name="y" valueReference="3" causality="output"><Real/></ScalarVariable>
              <ScalarVariable name="n" valueReference="0" causality="parameter" variability="fixed"><Integer start="3"/></ScalarVariable>
            </ModelVariables>
            <ModelStructure><Outputs><Unknown index="4" dependencies="2"/></Outputs><Derivatives><Unknown index="3"/></Derivatives></ModelStructure>
            </fmiModelDescription>"#,
        )
        .unwrap();
        assert_eq!(d.version, Version::V2);
        assert_eq!(d.cs.as_ref().unwrap().sources, vec!["a.c"]);
        assert_eq!(d.of(Causality::Input), vec![0]);
        assert_eq!((d.vars[0].start, d.vars[4].real), (Some(1.0), false));
        assert_eq!((d.derivatives.clone(), d.states()), (vec![2], vec![1]));
        assert_eq!(d.output_deps, vec![(3, Some(vec![1]))]);
        assert_eq!(d.step_size, Some(0.01));
        let d = Desc::parse(
            r#"<fmiModelDescription fmiVersion="3.0" modelName="m" instantiationToken="{y}">
            <ModelExchange modelIdentifier="m"/>
            <ModelVariables>
              <Float64 name="time" valueReference="0" causality="independent"/>
              <Float64 name="x" valueReference="1" start="2"/>
              <Float64 name="der(x)" valueReference="2" derivative="1"/>
              <Int32 name="k" valueReference="3" causality="output"/>
            </ModelVariables>
            <ModelStructure><Output valueReference="3"/><ContinuousStateDerivative valueReference="2"/><EventIndicator valueReference="1"/></ModelStructure>
            </fmiModelDescription>"#,
        )
        .unwrap();
        assert_eq!((d.version, d.token.as_str(), d.n_event_indicators), (Version::V3, "{y}", 1));
        assert_eq!(d.states(), vec![1]);
        assert!(!d.vars[3].real);
    }
}
