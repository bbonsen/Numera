//! From connected components to an ODE: instantiate the components, write the connection
//! equations, eliminate aliases, match equations to unknowns, sort them into blocks (BLT) and
//! solve each block — symbolically when it is one equation linear in its unknown, as a linear
//! system when the block is linear, and with Newton's method otherwise.
//!
//! The states are the variables that appear differentiated (`der(x)`), so the network must
//! have index 1 after alias elimination: index reduction comes in a later milestone.

use super::lang::{Ex, Prefix};
use super::library::Component;
use super::tape::{Leaf, Tape};
use numera_sym::{diff, subs_many, Expr, Func};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Mutex;

/// One component of a network: its block id, its class and the parameter values given.
pub struct Instance<'a> {
    pub id: &'a str,
    pub comp: &'a Component,
    pub params: &'a BTreeMap<String, f64>,
}

/// A compiled network: from the inputs (signals into source components) and the states, it
/// gives the outputs (sensor signals) and the state derivatives.
#[derive(Debug)]
pub struct Network {
    /// The ids of the blocks it was made of.
    pub members: Vec<String>,
    /// Names of the states (`C1.v`, `M1.s`, …), in order.
    pub state_names: Vec<String>,
    pub x0: Vec<f64>,
    n_in: usize,
    n_slots: usize,
    steps: Vec<Step>,
    der_slots: Vec<usize>,
    outputs: Vec<Tape>,
    feedthrough: Vec<bool>,
    guess: Mutex<Vec<f64>>,
}

impl PartialEq for Network {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

#[derive(Debug)]
enum Step {
    /// `slot = tape`
    Assign(usize, Tape),
    /// `A x = b` for the slots, `A` by rows.
    Linear { slots: Vec<usize>, a: Vec<Tape>, b: Vec<Tape> },
    /// `f(x) = 0` by Newton's method with the Jacobian `jac` (by rows).
    Newton { slots: Vec<usize>, f: Vec<Tape>, jac: Vec<Tape> },
}

thread_local! {
    static STACK: std::cell::RefCell<Vec<f64>> = const { std::cell::RefCell::new(Vec::new()) };
}

impl Network {
    pub fn n_inputs(&self) -> usize {
        self.n_in
    }
    pub fn n_outputs(&self) -> usize {
        self.outputs.len()
    }
    pub fn n_states(&self) -> usize {
        self.x0.len()
    }
    /// Whether some output depends on input `p` at the same instant.
    pub fn feedthrough(&self, p: usize) -> bool {
        self.feedthrough.get(p).copied().unwrap_or(false)
    }

    /// All values of the network at inputs `u` and states `x`.
    fn values(&self, u: &[f64], x: &[f64]) -> Vec<f64> {
        let mut v = self.guess.lock().map(|g| g.clone()).unwrap_or_else(|_| vec![0.0; self.n_slots]);
        v[..self.n_in].copy_from_slice(&u[..self.n_in]);
        v[self.n_in..self.n_in + x.len()].copy_from_slice(x);
        let mut newton = false;
        STACK.with(|st| {
            let st = &mut *st.borrow_mut();
            for step in &self.steps {
                match step {
                    Step::Assign(s, t) => v[*s] = t.eval(&v, st),
                    Step::Linear { slots, a, b } => {
                        let n = slots.len();
                        let mut m: Vec<f64> = a.iter().map(|t| t.eval(&v, st)).collect();
                        let mut r: Vec<f64> = b.iter().map(|t| t.eval(&v, st)).collect();
                        if !lu_solve(n, &mut m, &mut r) {
                            r.iter_mut().for_each(|x| *x = f64::NAN);
                        }
                        for (k, s) in slots.iter().enumerate() {
                            v[*s] = r[k];
                        }
                    }
                    Step::Newton { slots, f, jac } => {
                        newton = true;
                        let n = slots.len();
                        let mut ok = false;
                        let norm = |v: &[f64], st: &mut Vec<f64>| f.iter().map(|t| t.eval(v, st).powi(2)).sum::<f64>();
                        let mut fx = norm(&v, st);
                        for _ in 0..100 {
                            let mut r: Vec<f64> = f.iter().map(|t| -t.eval(&v, st)).collect();
                            let mut m: Vec<f64> = jac.iter().map(|t| t.eval(&v, st)).collect();
                            if !lu_solve(n, &mut m, &mut r) {
                                break;
                            }
                            // damped: halve the step until the residual goes down
                            let x0: Vec<f64> = slots.iter().map(|s| v[*s]).collect();
                            let mut alpha = 1.0;
                            loop {
                                for (k, s) in slots.iter().enumerate() {
                                    v[*s] = x0[k] + alpha * r[k];
                                }
                                let fy = norm(&v, st);
                                if fy.is_finite() && (fy <= (1.0 - 1e-4 * alpha) * fx || alpha < 1e-8) {
                                    fx = fy;
                                    break;
                                }
                                alpha *= 0.5;
                            }
                            if fx == 0.0 || slots.iter().enumerate().all(|(k, s)| (alpha * r[k]).abs() <= 1e-12 * (1.0 + v[*s].abs())) {
                                ok = true;
                                break;
                            }
                        }
                        if !ok {
                            for s in slots {
                                v[*s] = f64::NAN;
                            }
                        }
                    }
                }
            }
        });
        if newton && v.iter().all(|x| x.is_finite()) {
            if let Ok(mut g) = self.guess.lock() {
                g.clone_from(&v);
            }
        }
        v
    }

    pub fn outputs(&self, u: &[f64], x: &[f64], y: &mut [f64]) {
        let v = self.values(u, x);
        STACK.with(|st| {
            let st = &mut *st.borrow_mut();
            for (k, t) in self.outputs.iter().enumerate() {
                y[k] = t.eval(&v, st);
            }
        });
    }

    pub fn derivatives(&self, u: &[f64], x: &[f64], dx: &mut [f64]) {
        let v = self.values(u, x);
        for (k, s) in self.der_slots.iter().enumerate() {
            dx[k] = v[*s];
        }
    }
}

/// Solve `m x = r` in place (`m` n×n by rows) with partial pivoting; false if singular.
fn lu_solve(n: usize, m: &mut [f64], r: &mut [f64]) -> bool {
    for c in 0..n {
        let p = (c..n).max_by(|&i, &j| m[i * n + c].abs().total_cmp(&m[j * n + c].abs())).unwrap();
        let piv = m[p * n + c];
        if piv == 0.0 || !piv.is_finite() {
            return false;
        }
        if p != c {
            for k in 0..n {
                m.swap(p * n + k, c * n + k);
            }
            r.swap(p, c);
        }
        for i in c + 1..n {
            let f = m[i * n + c] / piv;
            if f != 0.0 {
                for k in c..n {
                    m[i * n + k] -= f * m[c * n + k];
                }
                r[i] -= f * r[c];
            }
        }
    }
    for c in (0..n).rev() {
        let s: f64 = (c + 1..n).map(|k| m[c * n + k] * r[k]).sum();
        r[c] = (r[c] - s) / m[c * n + c];
    }
    true
}

/// A number from an expression of the parameters (defaults and start values).
fn number(e: &Ex, env: &dyn Fn(&str) -> Option<f64>) -> Result<f64, String> {
    Ok(match e {
        Ex::Num(x) => *x,
        Ex::Name(n) => env(n).ok_or_else(|| format!("`{n}` is not a parameter"))?,
        Ex::Neg(a) => -number(a, env)?,
        Ex::Bin(op, a, b) => {
            let (a, b) = (number(a, env)?, number(b, env)?);
            match op {
                '+' => a + b,
                '-' => a - b,
                '*' => a * b,
                '/' => a / b,
                _ => a.powf(b),
            }
        }
        Ex::Call(f, args) => {
            let a = args.iter().map(|x| number(x, env)).collect::<Result<Vec<_>, _>>()?;
            match (f.as_str(), a.as_slice()) {
                ("sqrt", [x]) => x.sqrt(),
                ("exp", [x]) => x.exp(),
                ("log", [x]) => x.ln(),
                ("sin", [x]) => x.sin(),
                ("cos", [x]) => x.cos(),
                ("abs", [x]) => x.abs(),
                _ => return Err(format!("`{e}` cannot be computed from the parameters")),
            }
        }
    })
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Var(usize),
    Input(usize),
    Param,
    Der(usize),
    Other,
}

struct Var {
    name: String,
    start: Option<f64>,
    explicit_start: bool,
    /// Declared in the component (not a connector variable).
    own: bool,
    potential_pin: bool,
}

struct Equation {
    r: Expr,
    origin: String,
}

fn der_name(v: &str) -> String {
    format!("der({v})")
}

/// The network's symbols and how to read them.
struct Names {
    vars: Vec<Var>,
    var_index: HashMap<String, usize>,
    inputs: HashMap<String, usize>,
    params: HashMap<String, f64>,
}

impl Names {
    fn kind(&self, s: &str) -> Kind {
        if let Some(&k) = self.var_index.get(s) {
            return Kind::Var(k);
        }
        if let Some(&k) = self.inputs.get(s) {
            return Kind::Input(k);
        }
        if self.params.contains_key(s) {
            return Kind::Param;
        }
        if let Some(inner) = s.strip_prefix("der(").and_then(|x| x.strip_suffix(')')) {
            if let Some(&k) = self.var_index.get(inner) {
                return Kind::Der(k);
            }
        }
        Kind::Other
    }

    /// `d/dt e` for `e` in variables and parameters: Σ ∂e/∂v · der(v).
    fn der(&self, e: &Expr) -> Result<Expr, String> {
        let mut terms = Vec::new();
        for s in e.symbols() {
            let name = s.as_sym().unwrap_or_default().to_string();
            match self.kind(&name) {
                Kind::Var(_) => terms.push(Expr::mul(vec![diff(e, &s), Expr::sym(&der_name(&name))])),
                Kind::Param => {}
                Kind::Input(_) => return Err(format!("the derivative of the input `{name}` would be needed: drive a state of the network instead")),
                Kind::Der(_) | Kind::Other => return Err(format!("`der({e})` is not supported: only first derivatives of variables")),
            }
        }
        Ok(Expr::add(terms))
    }
}

/// An equation of a component as a residual `lhs - rhs` in the network's names.
fn residual(lhs: &Ex, rhs: &Ex, id: &str, comp: &Component, names: &Names) -> Result<Expr, String> {
    let l = to_expr(lhs, id, comp, names)?;
    let r = to_expr(rhs, id, comp, names)?;
    Ok(Expr::add(vec![l, r.neg()]))
}

fn to_expr(e: &Ex, id: &str, comp: &Component, names: &Names) -> Result<Expr, String> {
    let go = |x: &Ex| to_expr(x, id, comp, names);
    Ok(match e {
        Ex::Num(x) => {
            if x.fract() == 0.0 && x.abs() < 1e15 {
                Expr::int(*x as i128)
            } else {
                Expr::float(*x)
            }
        }
        Ex::Name(n) if n == "time" => return Err("`time` is not supported yet in component equations".into()),
        Ex::Name(n) => {
            if !comp.knows(n) {
                return Err(format!("`{n}` is not declared"));
            }
            Expr::sym(&format!("{id}.{n}"))
        }
        Ex::Neg(a) => go(a)?.neg(),
        Ex::Bin(op, a, b) => {
            let (a, b) = (go(a)?, go(b)?);
            match op {
                '+' => Expr::add(vec![a, b]),
                '-' => Expr::add(vec![a, b.neg()]),
                '*' => Expr::mul(vec![a, b]),
                '/' => Expr::mul(vec![a, b.recip()]),
                _ => Expr::pow(a, b),
            }
        }
        Ex::Call(f, args) => {
            let [a] = args.as_slice() else {
                return Err(format!("`{f}` takes one argument"));
            };
            let a = go(a)?;
            match f.as_str() {
                "der" => names.der(&a)?,
                "sqrt" => a.sqrt(),
                "exp" => a.exp(),
                "log" => a.log(),
                "sin" => Expr::fun(Func::Sin, a),
                "cos" => Expr::fun(Func::Cos, a),
                "tan" => Expr::fun(Func::Tan, a),
                "asin" => Expr::fun(Func::Asin, a),
                "acos" => Expr::fun(Func::Acos, a),
                "atan" => Expr::fun(Func::Atan, a),
                "sinh" => Expr::fun(Func::Sinh, a),
                "cosh" => Expr::fun(Func::Cosh, a),
                "tanh" => Expr::fun(Func::Tanh, a),
                "abs" => Expr::fun(Func::Abs, a),
                "sign" => Expr::fun(Func::Sign, a),
                _ => return Err(format!("there is no function `{f}`")),
            }
        }
    })
}

/// Union–find over port names.
struct Sets {
    parent: Vec<usize>,
}

impl Sets {
    fn new(n: usize) -> Sets {
        Sets { parent: (0..n).collect() }
    }
    fn find(&mut self, mut a: usize) -> usize {
        while self.parent[a] != a {
            self.parent[a] = self.parent[self.parent[a]];
            a = self.parent[a];
        }
        a
    }
    fn union(&mut self, a: usize, b: usize) {
        let (a, b) = (self.find(a), self.find(b));
        if a != b {
            self.parent[b] = a;
        }
    }
}

/// Compile the network of `insts` joined by `links` (`["R1.p", "C1.n"]`).
pub fn build(insts: &[Instance], links: &[(String, String)]) -> Result<Network, String> {
    let members: Vec<String> = insts.iter().map(|i| i.id.to_string()).collect();
    let mut names = Names { vars: vec![], var_index: HashMap::new(), inputs: HashMap::new(), params: HashMap::new() };
    let mut outputs_named = Vec::new();

    // parameters, variables, inputs and outputs
    for inst in insts {
        let (id, comp) = (inst.id, inst.comp);
        for k in inst.params.keys() {
            if !comp.params.iter().any(|p| &p.name == k) {
                let all: Vec<&str> = comp.params.iter().map(|p| p.name.as_str()).collect();
                return Err(format!("{id}: a {} has no parameter `{k}` (its parameters: {})", comp.name, if all.is_empty() { "none".into() } else { all.join(", ") }));
            }
        }
        let mut local: HashMap<&str, f64> = HashMap::new();
        for p in &comp.params {
            let scale = p.unit.as_deref().map(|u| super::units::parse(u).map(|(_, s)| s)).transpose()?.unwrap_or(1.0);
            let value = match inst.params.get(&p.name) {
                Some(v) => v * scale,
                None => match &p.default {
                    Some(d) => number(d, &|n| local.get(n).copied()).map_err(|e| format!("{id}: the default of `{}`: {e}", p.name))? * scale,
                    None => return Err(format!("{id}: the parameter `{}` of a {} needs a value", p.name, comp.name)),
                },
            };
            if !value.is_finite() {
                return Err(format!("{id}: the parameter `{}` must be a finite number", p.name));
            }
            local.insert(&p.name, value);
            names.params.insert(format!("{id}.{}", p.name), value);
        }
        for v in &comp.vars {
            let name = format!("{id}.{}", v.name);
            if v.prefix == Prefix::Input {
                let k = names.inputs.len();
                names.inputs.insert(name, k);
                continue;
            }
            if v.prefix == Prefix::Output {
                outputs_named.push(name.clone());
            }
            let start = v.start.as_ref().map(|s| number(s, &|n| local.get(n).copied())).transpose().map_err(|e| format!("{id}: the start value of `{}`: {e}", v.name))?;
            names.var_index.insert(name.clone(), names.vars.len());
            names.vars.push(Var { name, explicit_start: start.is_some(), start, own: true, potential_pin: false });
        }
        for p in &comp.ports {
            for cv in &p.vars {
                let name = format!("{id}.{}.{}", p.name, cv.name);
                names.var_index.insert(name.clone(), names.vars.len());
                names.vars.push(Var { name, start: None, explicit_start: false, own: false, potential_pin: !cv.flow && p.connector == "Pin" });
            }
        }
    }

    // the components' equations
    let mut eqs: Vec<Equation> = Vec::new();
    for inst in insts {
        for eq in &inst.comp.equations {
            let r = residual(&eq.lhs, &eq.rhs, inst.id, inst.comp, &names).map_err(|e| format!("{} ({}, line {}): {e}", inst.id, inst.comp.name, eq.line))?;
            eqs.push(Equation { r, origin: format!("{} ({}): {} = {}", inst.id, inst.comp.name, eq.lhs, eq.rhs) });
        }
    }

    // connections
    let mut port_ids: Vec<(usize, usize)> = Vec::new(); // (instance, port)
    let mut port_index: HashMap<String, usize> = HashMap::new();
    for (ii, inst) in insts.iter().enumerate() {
        for (pi, p) in inst.comp.ports.iter().enumerate() {
            port_index.insert(format!("{}.{}", inst.id, p.name), port_ids.len());
            port_ids.push((ii, pi));
        }
    }
    let port_name = |k: usize| {
        let (ii, pi) = port_ids[k];
        format!("{}.{}", insts[ii].id, insts[ii].comp.ports[pi].name)
    };
    let mut sets = Sets::new(port_ids.len());
    for (a, b) in links {
        let find = |r: &str| {
            port_index.get(r).copied().ok_or_else(|| match r.split_once('.') {
                Some((id, port)) => match insts.iter().find(|i| i.id == id) {
                    Some(i) => format!("{id} has no port `{port}` (its ports: {})", i.comp.ports.iter().map(|p| p.name.as_str()).collect::<Vec<_>>().join(", ")),
                    None => format!("there is no physical component `{id}`"),
                },
                None => format!("a link end is `block.port`, not `{r}`"),
            })
        };
        let (ka, kb) = (find(a)?, find(b)?);
        let (ca, cb) = (&insts[port_ids[ka].0].comp.ports[port_ids[ka].1], &insts[port_ids[kb].0].comp.ports[port_ids[kb].1]);
        if ca.connector != cb.connector {
            return Err(format!("{a} ({}) cannot be connected to {b} ({})", domain_name(&ca.connector), domain_name(&cb.connector)));
        }
        sets.union(ka, kb);
    }
    let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for k in 0..port_ids.len() {
        groups.entry(sets.find(k)).or_default().push(k);
    }
    for group in groups.values() {
        let (ii, pi) = port_ids[group[0]];
        let port = &insts[ii].comp.ports[pi];
        let what = if group.len() == 1 { format!("{} is not connected", port_name(group[0])) } else { format!("the connection of {}", group.iter().map(|&k| port_name(k)).collect::<Vec<_>>().join(", ")) };
        for cv in &port.vars {
            let sym = |k: usize| Expr::sym(&format!("{}.{}", port_name(k), cv.name));
            if cv.flow {
                eqs.push(Equation { r: Expr::add(group.iter().map(|&k| sym(k)).collect()), origin: format!("{what}: the sum of the {}s is 0", cv.name) });
            } else {
                for &k in &group[1..] {
                    eqs.push(Equation { r: Expr::add(vec![sym(group[0]), sym(k).neg()]), origin: format!("{what}: equal {}", cv.name) });
                }
            }
        }
    }

    // every circuit needs a ground
    let mut islands = Sets::new(insts.len());
    for group in groups.values() {
        for &k in &group[1..] {
            islands.union(port_ids[group[0]].0, port_ids[k].0);
        }
    }
    let mut grounded: HashMap<usize, bool> = HashMap::new();
    for (ii, inst) in insts.iter().enumerate() {
        if inst.comp.ports.iter().any(|p| p.connector == "Pin") {
            let root = islands.find(ii);
            *grounded.entry(root).or_default() |= inst.comp.name == "Ground";
        }
    }
    if let Some((&root, _)) = grounded.iter().find(|(_, &g)| !g) {
        let island: Vec<&str> = (0..insts.len()).filter(|&i| islands.find(i) == root && insts[i].comp.ports.iter().any(|p| p.connector == "Pin")).map(|i| insts[i].id).collect();
        return Err(format!("the circuit of {} has no Ground: add a Ground component and connect it to the circuit", island.join(", ")));
    }

    // alias elimination
    let mut alias: Vec<(usize, Expr)> = Vec::new();
    let mut alias_of: HashMap<usize, usize> = HashMap::new(); // var -> index in `alias`
    loop {
        let mut changed = false;
        let mut k = 0;
        while k < eqs.len() {
            substitute(&mut eqs[k].r, &alias, &alias_of, &names)?;
            if eqs[k].r.is_zero() {
                eqs.remove(k);
                continue;
            }
            if let Some((v, val)) = find_alias(&eqs[k].r, &names) {
                let der_val = names.der(&val).ok();
                for (_, existing) in alias.iter_mut() {
                    if !existing.free_of(&Expr::sym(&names.vars[v].name)) {
                        let mut pairs = vec![(Expr::sym(&names.vars[v].name), val.clone())];
                        if let Some(d) = &der_val {
                            pairs.push((Expr::sym(&der_name(&names.vars[v].name)), d.clone()));
                        }
                        *existing = subs_many(existing, &pairs);
                    }
                }
                check_starts(v, &val, &names)?;
                pass_start(v, &val, &mut names);
                alias_of.insert(v, alias.len());
                alias.push((v, val));
                eqs.remove(k);
                changed = true;
                continue;
            }
            k += 1;
        }
        if !changed {
            break;
        }
    }
    for e in &eqs {
        if e.r.symbols().iter().all(|s| matches!(names.kind(s.as_sym().unwrap_or_default()), Kind::Param)) {
            return Err(format!("the network contradicts itself: {} cannot hold (for example two sources fix the same voltage or position)", e.origin));
        }
    }

    // states and unknowns
    let mut states: BTreeSet<usize> = BTreeSet::new();
    for e in &eqs {
        for s in e.r.symbols() {
            match names.kind(s.as_sym().unwrap_or_default()) {
                Kind::Der(v) => {
                    states.insert(v);
                }
                Kind::Other => return Err(format!("{}: `{s}` is unknown", e.origin)),
                _ => {}
            }
        }
    }
    let states: Vec<usize> = states.into_iter().collect();
    let n_in = names.inputs.len();
    let mut unknown_syms: Vec<String> = Vec::new();
    for (v, var) in names.vars.iter().enumerate() {
        if alias_of.contains_key(&v) {
            continue;
        }
        if states.contains(&v) {
            unknown_syms.push(der_name(&var.name));
        } else {
            unknown_syms.push(var.name.clone());
        }
    }
    let unknown_index: HashMap<&str, usize> = unknown_syms.iter().enumerate().map(|(k, s)| (s.as_str(), k)).collect();
    let incidence: Vec<Vec<usize>> = eqs
        .iter()
        .map(|e| {
            let mut v: Vec<usize> = e.r.symbols().iter().filter_map(|s| unknown_index.get(s.as_sym().unwrap_or_default()).copied()).collect();
            v.sort_unstable();
            v.dedup();
            v
        })
        .collect();

    // matching
    let (eq_of, var_of) = matching(&incidence, unknown_syms.len());
    let unmatched_eqs: Vec<usize> = (0..eqs.len()).filter(|&e| var_of[e].is_none()).collect();
    let unmatched_vars: Vec<usize> = (0..unknown_syms.len()).filter(|&u| eq_of[u].is_none()).collect();
    if !unmatched_eqs.is_empty() || !unmatched_vars.is_empty() {
        let who = members.join(", ");
        let mut msg = if eqs.len() > unknown_syms.len() {
            format!("the physical network of {who} is over-determined ({} equations for {} unknowns)", eqs.len(), unknown_syms.len())
        } else if eqs.len() < unknown_syms.len() {
            format!("the physical network of {who} is under-determined ({} equations for {} unknowns)", eqs.len(), unknown_syms.len())
        } else {
            format!("the physical network of {who} is singular")
        };
        let state_only: Vec<&Equation> = unmatched_eqs.iter().map(|&e| &eqs[e]).filter(|e| incidence_is_empty(e, &unknown_index)).collect();
        if !state_only.is_empty() {
            let shown: Vec<&str> = state_only.iter().take(3).map(|e| e.origin.as_str()).collect();
            msg.push_str(&format!(
                ". These equations fix states directly: {}. That needs index reduction, which is not supported yet (it happens with two capacitors in parallel, a capacitor across a voltage source, a mass fixed to a fixed point, two masses joined rigidly and the like)",
                shown.join("; ")
            ));
        } else if !unmatched_eqs.is_empty() {
            let shown: Vec<&str> = unmatched_eqs.iter().take(4).map(|&e| eqs[e].origin.as_str()).collect();
            msg.push_str(&format!(". Equations with nothing left to determine: {}", shown.join("; ")));
        }
        if !unmatched_vars.is_empty() {
            let shown: Vec<&str> = unmatched_vars.iter().take(6).map(|&u| unknown_syms[u].as_str()).collect();
            msg.push_str(&format!(". Not determined: {}", shown.join(", ")));
            if unmatched_vars.iter().any(|&u| names.var_index.get(&unknown_syms[u]).is_some_and(|&v| names.vars[v].potential_pin)) {
                msg.push_str(" (is a pin left unconnected or a part of the circuit not grounded?)");
            }
        }
        return Err(msg);
    }

    // slots: inputs, states, unknowns
    let mut slot: HashMap<String, usize> = HashMap::new();
    for (name, &k) in &names.inputs {
        slot.insert(name.clone(), k);
    }
    for (k, &v) in states.iter().enumerate() {
        slot.insert(names.vars[v].name.clone(), n_in + k);
    }
    let base = n_in + states.len();
    for (k, s) in unknown_syms.iter().enumerate() {
        slot.insert(s.clone(), base + k);
    }
    let n_slots = base + unknown_syms.len();
    let leaf = |s: &str| -> Result<Leaf, String> {
        if let Some(&k) = slot.get(s) {
            return Ok(Leaf::Slot(k));
        }
        names.params.get(s).map(|&x| Leaf::Value(x)).ok_or_else(|| format!("`{s}` has no value"))
    };

    // sort into blocks and solve them
    let blocks = tarjan(&incidence, &eq_of, &var_of);
    let mut steps = Vec::new();
    for blk in blocks {
        let vars: Vec<usize> = blk.iter().map(|&e| var_of[e].unwrap()).collect();
        let syms: Vec<Expr> = vars.iter().map(|&u| Expr::sym(&unknown_syms[u])).collect();
        let slots: Vec<usize> = vars.iter().map(|&u| base + u).collect();
        let at = |e: usize| eqs[e].origin.clone();
        if blk.len() == 1 {
            let (e, x) = (blk[0], &syms[0]);
            let r = &eqs[e].r;
            let d = diff(r, x);
            if d.free_of(x) {
                let rest = subs_many(r, &[(x.clone(), Expr::zero())]);
                let sol = Expr::mul(vec![Expr::int(-1), rest, d.recip()]);
                steps.push(Step::Assign(slots[0], Tape::new(&sol, &leaf).map_err(|m| format!("{}: {m}", at(e)))?));
            } else {
                steps.push(Step::Newton {
                    slots,
                    f: vec![Tape::new(r, &leaf).map_err(|m| format!("{}: {m}", at(e)))?],
                    jac: vec![Tape::new(&d, &leaf).map_err(|m| format!("{}: {m}", at(e)))?],
                });
            }
            continue;
        }
        let mut jac = Vec::new();
        let mut linear = true;
        for &e in &blk {
            for x in &syms {
                let d = diff(&eqs[e].r, x);
                linear &= syms.iter().all(|y| d.free_of(y));
                jac.push(d);
            }
        }
        let tape = |x: &Expr, e: usize| Tape::new(x, &leaf).map_err(|m| format!("{}: {m}", at(e)));
        let n = blk.len();
        let jac_t = jac.iter().enumerate().map(|(k, d)| tape(d, blk[k / n])).collect::<Result<Vec<_>, _>>()?;
        if linear {
            let zero: Vec<(Expr, Expr)> = syms.iter().map(|x| (x.clone(), Expr::zero())).collect();
            let b = blk.iter().map(|&e| tape(&subs_many(&eqs[e].r, &zero).neg(), e)).collect::<Result<Vec<_>, _>>()?;
            steps.push(Step::Linear { slots, a: jac_t, b });
        } else {
            let f = blk.iter().map(|&e| tape(&eqs[e].r, e)).collect::<Result<Vec<_>, _>>()?;
            steps.push(Step::Newton { slots, f, jac: jac_t });
        }
    }

    // outputs, through the aliases
    let mut outputs = Vec::new();
    for name in &outputs_named {
        let v = names.var_index[name];
        let e = match alias_of.get(&v) {
            Some(&a) => alias[a].1.clone(),
            None => Expr::sym(name),
        };
        outputs.push(Tape::new(&e, &leaf).map_err(|m| format!("the output {name}: {m}"))?);
    }

    // which outputs an input reaches without passing a state
    let mut deps: Vec<BTreeSet<usize>> = (0..n_slots).map(|s| if s < n_in { BTreeSet::from([s]) } else { BTreeSet::new() }).collect();
    for step in &steps {
        let (targets, tapes): (Vec<usize>, Vec<&Tape>) = match step {
            Step::Assign(s, t) => (vec![*s], vec![t]),
            Step::Linear { slots, a, b } => (slots.clone(), a.iter().chain(b).collect()),
            Step::Newton { slots, f, jac } => (slots.clone(), f.iter().chain(jac).collect()),
        };
        let mut d = BTreeSet::new();
        for t in tapes {
            for s in t.slots() {
                if !targets.contains(&s) {
                    d.extend(deps[s].iter().copied());
                }
            }
        }
        for s in targets {
            deps[s] = d.clone();
        }
    }
    let mut feedthrough = vec![false; n_in];
    for t in &outputs {
        for s in t.slots() {
            for &p in &deps[s] {
                feedthrough[p] = true;
            }
        }
    }

    let der_slots = states.iter().map(|&v| slot[&der_name(&names.vars[v].name)]).collect();
    let mut guess = vec![0.0; n_slots];
    for (name, &s) in &slot {
        if let Some(&v) = names.var_index.get(name) {
            if let Some(x) = names.vars[v].start {
                guess[s] = x;
            }
        }
    }
    Ok(Network {
        members,
        state_names: states.iter().map(|&v| names.vars[v].name.clone()).collect(),
        x0: states.iter().map(|&v| names.vars[v].start.unwrap_or(0.0)).collect(),
        n_in,
        n_slots,
        steps,
        der_slots,
        outputs,
        feedthrough,
        guess: Mutex::new(guess),
    })
}

fn incidence_is_empty(e: &Equation, unknown_index: &HashMap<&str, usize>) -> bool {
    e.r.symbols().iter().all(|s| !unknown_index.contains_key(s.as_sym().unwrap_or_default()))
}

pub fn domain_name(connector: &str) -> &str {
    match connector {
        "Pin" => "an electrical pin",
        "Flange" => "a translational flange",
        "RotFlange" => "a rotational flange",
        c => c,
    }
}

/// A variable with a start value made equal to ±another with a different one.
fn check_starts(gone: usize, val: &Expr, names: &Names) -> Result<(), String> {
    let g = &names.vars[gone];
    let Some(sg) = g.start.filter(|_| g.explicit_start) else { return Ok(()) };
    let syms = val.symbols();
    let [k] = syms.as_slice() else { return Ok(()) };
    let Kind::Var(kept) = names.kind(k.as_sym().unwrap_or_default()) else { return Ok(()) };
    let kv = &names.vars[kept];
    let (Some(sk), true) = (kv.start, kv.explicit_start) else { return Ok(()) };
    let Some(c) = diff(val, k).as_num().map(|n| n.to_f64()) else { return Ok(()) };
    if subs_many(val, &[(k.clone(), Expr::zero())]).is_zero() && (sg - c * sk).abs() > 1e-12 * (1.0 + sg.abs()) {
        return Err(format!(
            "{} and {} are joined rigidly, so they cannot start at different values ({sg} and {})",
            g.name,
            kv.name,
            c * sk
        ));
    }
    Ok(())
}

/// The start value of an eliminated variable, as a guess for the one that replaces it.
fn pass_start(gone: usize, val: &Expr, names: &mut Names) {
    let Some(sg) = names.vars[gone].start else { return };
    let syms: Vec<Expr> = val.symbols().into_iter().filter(|s| matches!(names.kind(s.as_sym().unwrap_or_default()), Kind::Var(_))).collect();
    let [k] = syms.as_slice() else { return };
    let Kind::Var(kept) = names.kind(k.as_sym().unwrap_or_default()) else { return };
    if names.vars[kept].start.is_some() {
        return;
    }
    let (Some(c), Ok(rest)) = (diff(val, k).as_num().map(|n| n.to_f64()), Tape::new(&subs_many(val, &[(k.clone(), Expr::zero())]), &|s| names.params.get(s).map(|&x| Leaf::Value(x)).ok_or_else(String::new))) else { return };
    let rest = rest.eval(&[], &mut Vec::new());
    if c != 0.0 && rest.is_finite() {
        names.vars[kept].start = Some((sg - rest) / c);
    }
}

/// Replace the eliminated variables (and their derivatives) in `r`.
fn substitute(r: &mut Expr, alias: &[(usize, Expr)], alias_of: &HashMap<usize, usize>, names: &Names) -> Result<(), String> {
    let mut pairs = Vec::new();
    for s in r.symbols() {
        let name = s.as_sym().unwrap_or_default();
        match names.kind(name) {
            Kind::Var(v) => {
                if let Some(&a) = alias_of.get(&v) {
                    pairs.push((s.clone(), alias[a].1.clone()));
                }
            }
            Kind::Der(v) => {
                if let Some(&a) = alias_of.get(&v) {
                    pairs.push((s.clone(), names.der(&alias[a].1)?));
                }
            }
            _ => {}
        }
    }
    if !pairs.is_empty() {
        *r = subs_many(r, &pairs);
    }
    Ok(())
}

/// An equation that makes a variable equal to ±another (or an input) plus a constant, or to
/// a constant: the variable to eliminate and its value.
fn find_alias(r: &Expr, names: &Names) -> Option<(usize, Expr)> {
    let mut vars = Vec::new();
    let mut inputs = Vec::new();
    for s in r.symbols() {
        match names.kind(s.as_sym()?) {
            Kind::Var(v) => vars.push((v, s.clone())),
            Kind::Input(_) => inputs.push(s.clone()),
            Kind::Param => {}
            _ => return None,
        }
    }
    let coef = |x: &Expr| diff(r, x).as_num().map(|n| n.to_f64()).filter(|c| *c != 0.0);
    match (vars.as_slice(), inputs.as_slice()) {
        ([(v, x)], []) => {
            let c = coef(x)?;
            let rest = subs_many(r, &[(x.clone(), Expr::zero())]);
            let k = if c.abs() == 1.0 { Expr::int(-c as i128) } else { Expr::float(-1.0 / c) };
            rest.free_of(x).then(|| (*v, Expr::mul(vec![k, rest])))
        }
        ([(v, x)], [u]) => {
            let (cx, cu) = (coef(x)?, coef(u)?);
            if cx.abs() != 1.0 || cu.abs() != 1.0 {
                return None;
            }
            let rest = subs_many(r, &[(x.clone(), Expr::zero()), (u.clone(), Expr::zero())]);
            (rest.free_of(x) && rest.free_of(u)).then(|| (*v, Expr::mul(vec![Expr::int(-cx as i128), Expr::add(vec![Expr::mul(vec![Expr::int(cu as i128), u.clone()]), rest])])))
        }
        ([(va, xa), (vb, xb)], []) => {
            let (ca, cb) = (coef(xa)?, coef(xb)?);
            if ca.abs() != 1.0 || cb.abs() != 1.0 {
                return None;
            }
            let rest = subs_many(r, &[(xa.clone(), Expr::zero()), (xb.clone(), Expr::zero())]);
            if !(rest.free_of(xa) && rest.free_of(xb)) {
                return None;
            }
            // keep the variable with a start value, else the component's own, else the first
            let score = |v: usize| (names.vars[v].explicit_start, names.vars[v].own, std::cmp::Reverse(v));
            let (gone, cg, keep, ck) = if score(*va) >= score(*vb) { (*vb, cb, xa, ca) } else { (*va, ca, xb, cb) };
            Some((gone, Expr::mul(vec![Expr::int(-cg as i128), Expr::add(vec![Expr::mul(vec![Expr::int(ck as i128), keep.clone()]), rest])])))
        }
        _ => None,
    }
}

/// Maximum bipartite matching of equations to unknowns (augmenting paths).
/// Returns the equation of each unknown and the unknown of each equation.
fn matching(incidence: &[Vec<usize>], n_vars: usize) -> (Vec<Option<usize>>, Vec<Option<usize>>) {
    let mut eq_of: Vec<Option<usize>> = vec![None; n_vars];
    let mut var_of: Vec<Option<usize>> = vec![None; incidence.len()];
    // cheap first pass
    for (e, vs) in incidence.iter().enumerate() {
        if let Some(&v) = vs.iter().find(|&&v| eq_of[v].is_none()) {
            eq_of[v] = Some(e);
            var_of[e] = Some(v);
        }
    }
    let mut seen = vec![usize::MAX; n_vars];
    for e0 in 0..incidence.len() {
        if var_of[e0].is_some() {
            continue;
        }
        // iterative DFS for an augmenting path from e0
        let mut stack: Vec<(usize, usize)> = vec![(e0, 0)];
        let mut path: Vec<usize> = Vec::new(); // variables taken along the path
        let mut found = false;
        while let Some(&mut (e, ref mut next)) = stack.last_mut() {
            if *next >= incidence[e].len() {
                stack.pop();
                path.pop();
                continue;
            }
            let v = incidence[e][*next];
            *next += 1;
            if seen[v] == e0 {
                continue;
            }
            seen[v] = e0;
            path.push(v);
            match eq_of[v] {
                None => {
                    found = true;
                    break;
                }
                Some(e2) => stack.push((e2, 0)),
            }
        }
        if found {
            // stack[k] is the equation that takes path[k]
            for (k, &(e, _)) in stack.iter().enumerate() {
                let v = path[k];
                eq_of[v] = Some(e);
                var_of[e] = Some(v);
            }
        }
    }
    (eq_of, var_of)
}

/// The strongly connected blocks of the matched equations, in evaluation order.
fn tarjan(incidence: &[Vec<usize>], eq_of: &[Option<usize>], var_of: &[Option<usize>]) -> Vec<Vec<usize>> {
    let n = incidence.len();
    // e depends on the equations that compute its other unknowns
    let succ: Vec<Vec<usize>> = (0..n).map(|e| incidence[e].iter().filter(|&&v| Some(v) != var_of[e]).filter_map(|&v| eq_of[v]).collect()).collect();
    let mut index = vec![usize::MAX; n];
    let mut low = vec![0; n];
    let mut on = vec![false; n];
    let mut st = Vec::new();
    let mut out = Vec::new();
    let mut counter = 0;
    for root in 0..n {
        if index[root] != usize::MAX {
            continue;
        }
        let mut call: Vec<(usize, usize)> = vec![(root, 0)];
        index[root] = counter;
        low[root] = counter;
        counter += 1;
        st.push(root);
        on[root] = true;
        while let Some(&mut (v, ref mut i)) = call.last_mut() {
            if *i < succ[v].len() {
                let w = succ[v][*i];
                *i += 1;
                if index[w] == usize::MAX {
                    index[w] = counter;
                    low[w] = counter;
                    counter += 1;
                    st.push(w);
                    on[w] = true;
                    call.push((w, 0));
                } else if on[w] {
                    low[v] = low[v].min(index[w]);
                }
            } else {
                call.pop();
                if let Some(&(p, _)) = call.last() {
                    low[p] = low[p].min(low[v]);
                }
                if low[v] == index[v] {
                    let mut comp = Vec::new();
                    loop {
                        let w = st.pop().unwrap();
                        on[w] = false;
                        comp.push(w);
                        if w == v {
                            break;
                        }
                    }
                    comp.reverse();
                    out.push(comp);
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matching_and_blocks() {
        // e0: x0 ; e1: x0 x1 ; e2: x1 x2 x3 ; e3: x2 x3  ->  e0, e1, then e2 and e3 together
        let inc = vec![vec![0], vec![0, 1], vec![1, 2, 3], vec![2, 3]];
        let (eq_of, var_of) = matching(&inc, 4);
        assert!(eq_of.iter().all(Option::is_some) && var_of.iter().all(Option::is_some));
        let mut blocks = tarjan(&inc, &eq_of, &var_of);
        blocks.iter_mut().for_each(|b| b.sort());
        assert_eq!(blocks, vec![vec![0], vec![1], vec![2, 3]]);
        // one equation too many: e2 and e3 both only see x1
        let inc = vec![vec![0], vec![0, 1], vec![1], vec![1]];
        let (_, var_of) = matching(&inc, 2);
        assert_eq!(var_of.iter().filter(|v| v.is_none()).count(), 2);
        // a matching that needs an augmenting path: e0 takes x0 first, e1 only has x0
        let inc = vec![vec![0, 1], vec![0]];
        let (eq_of, _) = matching(&inc, 2);
        assert_eq!(eq_of, vec![Some(1), Some(0)]);
    }

    #[test]
    fn solves_a_small_linear_system() {
        let mut m = vec![2.0, 1.0, 1.0, 3.0];
        let mut r = vec![3.0, 5.0];
        assert!(lu_solve(2, &mut m, &mut r));
        assert!((r[0] - 0.8).abs() < 1e-12 && (r[1] - 1.4).abs() < 1e-12);
    }
}
