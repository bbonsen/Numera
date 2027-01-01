//! The built-in components ([`library.mo`](library.mo)) and resolving a class: its base
//! classes merged in, its connectors expanded, its units checked.

use super::lang::{self, Class, ClassKind, Elem, Equation, Ex, ModVal, Prefix};
use super::units::{self, Dim};
use std::collections::HashMap;
use std::sync::OnceLock;

const SOURCE: &str = include_str!("library.mo");

/// The parsed built-in classes, by name.
pub fn classes() -> &'static HashMap<String, Class> {
    static LIB: OnceLock<HashMap<String, Class>> = OnceLock::new();
    LIB.get_or_init(|| {
        let cs = lang::parse(SOURCE).unwrap_or_else(|e| panic!("library.mo: {e}"));
        cs.into_iter().map(|c| (c.name.clone(), c)).collect()
    })
}

/// A variable of a connector: name, flow or not, unit.
#[derive(Clone, Debug, PartialEq)]
pub struct ConnVar {
    pub name: String,
    pub flow: bool,
    pub unit: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Port {
    pub name: String,
    /// The connector class: `Pin`, `Flange`, `RotFlange`.
    pub connector: String,
    pub vars: Vec<ConnVar>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Param {
    pub name: String,
    pub default: Option<Ex>,
    pub unit: Option<String>,
    pub doc: String,
    /// Declared `constant`: its value is fixed, and it is not listed or set.
    pub constant: bool,
}

/// A variable of the component itself (inputs and outputs included).
#[derive(Clone, Debug, PartialEq)]
pub struct Var {
    pub name: String,
    pub prefix: Prefix,
    pub unit: Option<String>,
    pub start: Option<Ex>,
    /// `fixed = true`: the start value must hold at the initial time.
    pub fixed: bool,
    /// A `Boolean` or `Integer`: it changes only at events.
    pub discrete: bool,
    /// A `Boolean` (shown as true or false).
    pub boolean: bool,
    /// `stateSelect = StateSelect.prefer`: kept as a state where index reduction has a choice.
    pub prefer: bool,
}

/// A component class ready to instantiate.
#[derive(Clone, Debug, PartialEq)]
pub struct Component {
    pub name: String,
    pub doc: String,
    pub ports: Vec<Port>,
    pub params: Vec<Param>,
    pub vars: Vec<Var>,
    pub equations: Vec<Equation>,
    pub initial_equations: Vec<Equation>,
    pub annotation: Vec<(String, String)>,
}

impl Component {
    /// The signal inputs (`input Real`), in order: the block's input ports.
    pub fn inputs(&self) -> Vec<&Var> {
        self.vars.iter().filter(|v| v.prefix == Prefix::Input).collect()
    }
    /// The signal outputs (`output Real`), in order: the block's output ports.
    pub fn outputs(&self) -> Vec<&Var> {
        self.vars.iter().filter(|v| v.prefix == Prefix::Output).collect()
    }
    pub fn annotation(&self, name: &str) -> Option<&str> {
        self.annotation.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }
}

/// The built-in component (a model that is not partial) of this name, resolved.
pub fn component(name: &str) -> Option<&'static Component> {
    static RESOLVED: OnceLock<HashMap<String, Component>> = OnceLock::new();
    RESOLVED
        .get_or_init(|| {
            let lib = classes();
            lib.values()
                .filter(|c| c.kind == ClassKind::Model && !c.partial)
                .map(|c| (c.name.clone(), resolve(c, lib).unwrap_or_else(|e| panic!("library.mo: {e}"))))
                .collect()
        })
        .get(name)
}

/// The names of the built-in components, sorted.
pub fn component_names() -> Vec<&'static str> {
    let mut v: Vec<&str> = classes().values().filter(|c| c.kind == ClassKind::Model && !c.partial).map(|c| c.name.as_str()).collect();
    v.sort();
    v
}

/// A class's elements, equations and annotation items, with its bases merged in.
type Merged = (Vec<Elem>, Vec<Equation>, Vec<Equation>, Vec<(String, String)>);

/// Merge a class's bases into it (the bases' elements first) and apply their modifiers.
fn merged(c: &Class, lib: &HashMap<String, Class>, depth: usize) -> Result<Merged, String> {
    if depth > 16 {
        return Err(format!("{}: `extends` goes round in a circle", c.name));
    }
    let (mut elems, mut eqs, mut init, mut ann) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for (base, mods) in &c.extends {
        let b = lib.get(base).ok_or_else(|| format!("{}: `extends {base}`: there is no class {base}", c.name))?;
        let (mut be, beq, binit, bann) = merged(b, lib, depth + 1)?;
        for (elem, m) in mods {
            let e = be.iter_mut().find(|e| &e.name == elem).ok_or_else(|| format!("{}: `extends {base}({elem}(…))`: {base} has no element {elem}", c.name))?;
            for (k, v) in m {
                e.mods.retain(|(n, _)| n != k);
                e.mods.push((k.clone(), v.clone()));
            }
        }
        elems.extend(be);
        eqs.extend(beq);
        init.extend(binit);
        ann.extend(bann);
    }
    for e in &c.elems {
        if elems.iter().any(|x: &Elem| x.name == e.name) {
            return Err(format!("{}, line {}: `{}` is declared twice", c.name, e.line, e.name));
        }
        elems.push(e.clone());
    }
    eqs.extend(c.equations.iter().cloned());
    init.extend(c.initial_equations.iter().cloned());
    for (k, v) in &c.annotation {
        ann.retain(|(n, _)| n != k);
        ann.push((k.clone(), v.clone()));
    }
    Ok((elems, eqs, init, ann))
}

/// Resolve a model class against the classes in `lib`.
pub fn resolve(c: &Class, lib: &HashMap<String, Class>) -> Result<Component, String> {
    if c.kind != ClassKind::Model {
        return Err(format!("{} is a connector, not a component", c.name));
    }
    let (elems, equations, initial_equations, annotation) = merged(c, lib, 0)?;
    let mut comp = Component { name: c.name.clone(), doc: c.doc.clone(), ports: vec![], params: vec![], vars: vec![], equations, initial_equations, annotation };
    for e in elems {
        let at = |m: &str| format!("{}, line {}: {m}", c.name, e.line);
        if e.ty == "Real" {
            let start = match e.modifier("start") {
                Some(ModVal::Expr(x)) => Some(x.clone()),
                Some(_) => return Err(at(&format!("the start value of `{}` must be a number or an expression", e.name))),
                None => None,
            };
            if let Some(u) = e.unit() {
                units::parse(u).map_err(|m| at(&m))?;
            }
            match e.prefix {
                Prefix::Parameter | Prefix::Constant => {
                    if e.prefix == Prefix::Constant && e.value.is_none() {
                        return Err(at("a constant needs a value"));
                    }
                    comp.params.push(Param { name: e.name.clone(), default: e.value.clone(), unit: e.unit().map(str::to_string), doc: e.doc.clone(), constant: e.prefix == Prefix::Constant })
                }
                Prefix::Flow => return Err(at("`flow` variables belong in connectors")),
                p => {
                    if e.value.is_some() {
                        return Err(at(&format!("`{}` has a value in its declaration: write it as an equation", e.name)));
                    }
                    let fixed = matches!(e.modifier("fixed"), Some(ModVal::Bool(true)));
                    let prefer = match e.modifier("stateSelect") {
                        None => false,
                        Some(ModVal::Expr(Ex::Name(n))) if matches!(n.as_str(), "StateSelect.prefer" | "StateSelect.always") => true,
                        Some(ModVal::Expr(Ex::Name(n))) if matches!(n.as_str(), "StateSelect.default" | "StateSelect.avoid" | "StateSelect.never") => false,
                        Some(_) => return Err(at(&format!("`{}`: stateSelect is StateSelect.prefer, always, default, avoid or never", e.name))),
                    };
                    comp.vars.push(Var { name: e.name.clone(), prefix: p, unit: e.unit().map(str::to_string), start, fixed, discrete: false, boolean: false, prefer })
                }
            }
            continue;
        }
        if e.ty == "Boolean" || e.ty == "Integer" {
            if e.prefix != Prefix::None {
                return Err(at(&format!("a {} variable cannot be a parameter, flow, input or output yet", e.ty)));
            }
            if e.value.is_some() {
                return Err(at(&format!("`{}` has a value in its declaration: write it as an equation", e.name)));
            }
            let start = match e.modifier("start") {
                Some(ModVal::Bool(b)) => Some(Ex::Num(*b as u8 as f64)),
                Some(ModVal::Expr(x)) => Some(x.clone()),
                Some(_) => return Err(at(&format!("the start value of `{}` must be a number, true or false", e.name))),
                None => None,
            };
            comp.vars.push(Var { name: e.name.clone(), prefix: Prefix::None, unit: None, start, fixed: false, discrete: true, boolean: e.ty == "Boolean", prefer: false });
            continue;
        }
        let conn = lib.get(&e.ty).ok_or_else(|| at(&format!("there is no type `{}`", e.ty)))?;
        if conn.kind != ClassKind::Connector {
            return Err(at(&format!("`{}` is a model; components inside components come in a later version", e.ty)));
        }
        let vars = conn
            .elems
            .iter()
            .map(|v| ConnVar { name: v.name.clone(), flow: v.prefix == Prefix::Flow, unit: v.unit().map(str::to_string) })
            .collect::<Vec<_>>();
        if vars.iter().filter(|v| v.flow).count() != vars.iter().filter(|v| !v.flow).count() {
            return Err(format!("connector {}: it needs as many flow variables as potential variables", conn.name));
        }
        comp.ports.push(Port { name: e.name.clone(), connector: e.ty.clone(), vars });
    }
    check_units(&comp)?;
    Ok(comp)
}

impl Component {
    /// The dimension of a name used in an equation: a variable, a parameter or `port.var`.
    pub fn dim(&self, name: &str) -> Option<Dim> {
        let unit = if let Some((port, var)) = name.split_once('.') {
            self.ports.iter().find(|p| p.name == port)?.vars.iter().find(|v| v.name == var)?.unit.clone()
        } else if let Some(v) = self.vars.iter().find(|v| v.name == name) {
            v.unit.clone()
        } else {
            self.params.iter().find(|p| p.name == name)?.unit.clone()
        };
        unit.and_then(|u| units::parse(&u).ok()).map(|(d, _)| d)
    }

    /// Whether `name` is something an equation may use.
    pub fn knows(&self, name: &str) -> bool {
        if let Some((port, var)) = name.split_once('.') {
            return self.ports.iter().any(|p| p.name == port && p.vars.iter().any(|v| v.name == var));
        }
        self.vars.iter().any(|v| v.name == name) || self.params.iter().any(|p| p.name == name)
    }
}

/// Both sides of every equation in the same unit.
fn check_units(c: &Component) -> Result<(), String> {
    let dim = |n: &str| c.dim(n);
    for eq in c.equations.iter().chain(&c.initial_equations) {
        let at = |m: String| format!("{}, line {}: {m}", c.name, eq.line);
        // an if-equation (`if c then a1 - b1 else a2 - b2 = 0`): each branch on its own
        if let (Ex::If(..), Ex::Num(z)) = (&eq.lhs, &eq.rhs) {
            if *z == 0.0 {
                let mut e = &eq.lhs;
                while let Ex::If(cond, a, b) = e {
                    units::infer(cond, &dim).map_err(at)?;
                    units::infer(a, &dim).map_err(at)?;
                    e = b;
                }
                units::infer(e, &dim).map_err(at)?;
                continue;
            }
        }
        let l = units::infer(&eq.lhs, &dim).map_err(at)?;
        let r = units::infer(&eq.rhs, &dim).map_err(at)?;
        if let (Some(l), Some(r)) = (l, r) {
            if l != r {
                return Err(at(format!("the left side `{}` is in {l} but the right side `{}` is in {r}", eq.lhs, eq.rhs)));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_library_resolves_and_its_units_agree() {
        let names = component_names();
        for n in ["Resistor", "Capacitor", "Inductor", "Ground", "Mass", "Spring", "Damper", "Inertia", "EMF", "TorqueSensor"] {
            assert!(names.contains(&n), "{n}");
        }
        for n in &names {
            let c = component(n).unwrap();
            assert!(c.annotation("icon").is_some(), "{n} has no icon");
        }
        let c = component("Capacitor").unwrap();
        assert_eq!(c.ports.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["p", "n"]);
        assert_eq!(c.vars.iter().find(|v| v.name == "v").unwrap().start, Some(Ex::Name("v0".into())));
        assert_eq!(c.equations.len(), 4);
        assert_eq!(component("SignalVoltage").unwrap().inputs().len(), 1);
        assert_eq!(component("VoltageSensor").unwrap().outputs().len(), 1);
        assert!(component("OnePort").is_none());
    }

    #[test]
    fn a_unit_mismatch_is_an_error() {
        let src = r#"connector Pin Real v(unit="V"); flow Real i(unit="A"); end Pin;
            model Bad Pin p; parameter Real R(unit="Ohm") = 1; equation p.v = R; end Bad;"#;
        let lib: HashMap<String, Class> = lang::parse(src).unwrap().into_iter().map(|c| (c.name.clone(), c)).collect();
        let e = resolve(&lib["Bad"], &lib).unwrap_err();
        assert!(e.contains("Bad, line 2") && e.contains("is in"), "{e}");
    }
}
