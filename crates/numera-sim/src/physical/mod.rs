//! Physical modelling: components with equations, joined by undirected links.
//!
//! A component (a resistor, a spring, …) is a block whose type is the component's name:
//! `{"id": "C1", "type": "Capacitor", "C": 10e-6}`. Its physical ports are joined by the
//! model's `links`, `[["R1.n", "C1.p"], …]`; signal ports (the input of a driven source, the
//! output of a sensor) are wired with ordinary connections. Before simulation every set of
//! linked components becomes one [`BlockKind::PhysicalNetwork`] block: its inputs are the
//! components' signal inputs, its outputs their signal outputs, and its states the variables
//! that the equations differentiate. See docs/PHYSICAL-MODELLING.md.

pub mod lang;
pub mod library;
pub mod modelica;
pub mod network;
mod tape;
pub mod units;

pub use network::Network;

use crate::model::{Block, BlockKind, Model, PATH_SEP};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

/// Keys of a block that are not a component's parameters.
/// The keys of a component block that are not its parameters.
pub(crate) const BLOCK_KEYS: &[&str] = &["id", "type", "pos", "size", "shape", "second_in", "rotation", "notes", "label", "flip"];

/// Whether `ty` is a component type.
pub fn is_component(ty: &str) -> bool {
    library::component(ty).is_some()
}

/// The component of a block type, with its parameters.
pub fn component_info(ty: &str) -> Option<&'static library::Component> {
    library::component(ty)
}

/// The domain of a connector class: `electrical`, `translational`, `rotational`, `hydraulic`,
/// `pneumatic`, `thermal`.
pub fn connector_domain(connector: &str) -> &str {
    match connector {
        "Pin" => "electrical",
        "Flange" => "translational",
        "RotFlange" => "rotational",
        "FluidPort" => "hydraulic",
        "GasPort" => "pneumatic",
        "HeatPort" => "thermal",
        "Frame" => "planar",
        other => other,
    }
}

/// The built-in components for the editor: per component its name, description, domain,
/// symbol (`icon`), the parameter shown next to the symbol (`label`), its physical ports with
/// their domains, its signal inputs and outputs, and its parameters with defaults and units.
pub fn catalog() -> serde_json::Value {
    use serde_json::json;
    fn number(e: &lang::Ex) -> Option<f64> {
        match e {
            lang::Ex::Num(x) => Some(*x),
            lang::Ex::Neg(a) => number(a).map(|x| -x),
            _ => None,
        }
    }
    let list: Vec<serde_json::Value> = library::component_names()
        .into_iter()
        .filter_map(library::component)
        .map(|c| {
            let sig = |v: &library::Var| json!({ "name": v.name, "unit": v.unit });
            json!({
                "name": c.name,
                "doc": c.doc,
                "domain": c.annotation("domain"),
                "icon": c.annotation("icon"),
                "label": c.annotation("label"),
                "ports": c.ports.iter().map(|p| json!({ "name": p.name, "domain": connector_domain(&p.connector) })).collect::<Vec<_>>(),
                "inputs": c.inputs().into_iter().map(sig).collect::<Vec<_>>(),
                "outputs": c.outputs().into_iter().map(sig).collect::<Vec<_>>(),
                // what a probe can read: the component's own variables and those of its ports
                "variables": c.vars.iter().filter(|v| v.prefix != lang::Prefix::Input).map(sig)
                    .chain(c.ports.iter().flat_map(|p| p.vars.iter().map(move |v| json!({ "name": format!("{}.{}", p.name, v.name), "unit": v.unit }))))
                    .collect::<Vec<_>>(),
                "params": c.params.iter().filter(|p| !p.constant).map(|p| json!({
                    "name": p.name,
                    "default": p.default.as_ref().map(|d| number(d).map_or_else(|| json!(d.to_string()), |x| json!(x))),
                    "unit": p.unit,
                    "doc": p.doc,
                })).collect::<Vec<_>>(),
            })
        })
        .collect();
    json!({ "components": list })
}

/// The numbers of signal inputs and outputs of a component.
pub fn io_counts(component: &str) -> (usize, usize) {
    library::component(component).map_or((0, 0), |c| (c.inputs().len(), c.outputs().len()))
}

/// Rewrite a component block as written (`"type": "Capacitor", "C": 1e-5`) into the
/// simulator's form (`"type": "physical", "component": "Capacitor", "params": {"C": 1e-5}`).
/// Its parameters must already be numbers.
pub fn rewrite_block(b: &mut serde_json::Value) -> Result<(), String> {
    let Some(obj) = b.as_object_mut() else { return Ok(()) };
    let id = obj.get("id").and_then(|x| x.as_str()).unwrap_or("?").to_string();
    let ty = obj.get("type").and_then(|x| x.as_str()).unwrap_or_default().to_string();
    let mut params = serde_json::Map::new();
    let keys: Vec<String> = obj.keys().filter(|k| !BLOCK_KEYS.contains(&k.as_str())).cloned().collect();
    for k in keys {
        let v = obj.remove(&k).unwrap();
        let x = match &v {
            serde_json::Value::Number(n) => n.as_f64(),
            serde_json::Value::Array(a) if a.len() == 1 => a[0].as_f64(),
            _ => None,
        };
        let x = x.ok_or_else(|| format!("{id}: the parameter `{k}` of a {ty} must be a number"))?;
        params.insert(k, serde_json::json!(x));
    }
    obj.insert("type".into(), "physical".into());
    obj.insert("component".into(), ty.into());
    obj.insert("params".into(), serde_json::Value::Object(params));
    Ok(())
}

/// `"id:port"` (1-based, default 1) as the id and the 0-based port.
fn split_port(s: &str) -> (&str, usize) {
    match s.rsplit_once(':') {
        Some((id, p)) => match p.parse::<usize>() {
            Ok(k) if k >= 1 => (id, k - 1),
            _ => (s, 0),
        },
        None => (s, 0),
    }
}

/// Replace every set of linked components by one network block (see the module docs).
pub fn lower(model: &Model) -> Result<Model, String> {
    // connection ports left on the top level lead nowhere: drop them and their links
    let open: Vec<&str> = model.blocks.iter().filter(|b| matches!(b.kind, BlockKind::ConnectionPort)).map(|b| b.id.as_str()).collect();
    if !open.is_empty() {
        let end = |e: &String| e.split_once('.').map_or(e.as_str(), |(id, _)| id).to_string();
        let model = Model {
            blocks: model.blocks.iter().filter(|b| !matches!(b.kind, BlockKind::ConnectionPort)).cloned().collect(),
            links: model.links.iter().filter(|(a, b)| !open.contains(&end(a).as_str()) && !open.contains(&end(b).as_str())).cloned().collect(),
            ..model.clone()
        };
        return lower(&model);
    }
    let phys: Vec<usize> = (0..model.blocks.len()).filter(|&i| matches!(model.blocks[i].kind, BlockKind::Physical { .. })).collect();
    // probes: (probe id, signal), by the component they read
    let probes: Vec<(&str, &str)> = model.blocks.iter().filter_map(|b| if let BlockKind::Probe { signal } = &b.kind { Some((b.id.as_str(), signal.as_str())) } else { None }).collect();
    if phys.is_empty() {
        if let Some((id, signal)) = probes.first() {
            return Err(format!("{id}: the probe {signal} needs a physical component {}", signal.split_once('.').map_or(*signal, |(c, _)| c)));
        }
        if let Some((a, _)) = model.links.first() {
            return Err(format!("the link from {a} joins blocks that are not physical components"));
        }
        return Ok(model.clone());
    }
    let index: HashMap<&str, usize> = phys.iter().enumerate().map(|(k, &i)| (model.blocks[i].id.as_str(), k)).collect();
    for (id, signal) in &probes {
        let comp = signal.split_once('.').map(|(c, _)| c).ok_or_else(|| format!("{id}: a probe reads `component.variable` (`L1.i`), not `{signal}`"))?;
        if !index.contains_key(comp) {
            return Err(format!("{id}: the probe {signal}: there is no physical component {comp}"));
        }
    }
    // group the components by links
    let mut parent: Vec<usize> = (0..phys.len()).collect();
    fn find(p: &mut [usize], mut a: usize) -> usize {
        while p[a] != a {
            p[a] = p[p[a]];
            a = p[a];
        }
        a
    }
    for (a, b) in &model.links {
        let block = |r: &str| -> Result<usize, String> {
            let id = r.split_once('.').map_or(r, |(id, _)| id);
            index.get(id).copied().ok_or_else(|| {
                if model.blocks.iter().any(|b| b.id == id) {
                    format!("the link {a} — {b}: {id} is not a physical component (wire signals with connections)")
                } else {
                    format!("the link {a} — {b}: there is no block {id}")
                }
            })
        };
        let (ka, kb) = (block(a)?, block(b)?);
        let (ra, rb) = (find(&mut parent, ka), find(&mut parent, kb));
        if ra != rb {
            parent[rb] = ra;
        }
    }
    let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for k in 0..phys.len() {
        let r = find(&mut parent, k);
        groups.entry(r).or_default().push(k);
    }

    let mut blocks: Vec<Block> = Vec::new();
    let mut replaced: HashMap<usize, Block> = HashMap::new(); // first member -> network block
    // (member id, port) -> (network id, port), for inputs and outputs
    let mut in_map: HashMap<(String, usize), (String, usize)> = HashMap::new();
    let mut out_map: HashMap<(String, usize), (String, usize)> = HashMap::new();
    let taken: std::collections::HashSet<&str> = model.blocks.iter().map(|b| b.id.as_str()).collect();
    let mut n_net = 0;
    // tap blocks and their networks
    let mut taps: Vec<(Block, String)> = Vec::new();
    // the clocks of networks that read `time`, and their connections
    let mut clocks: Vec<Block> = Vec::new();
    let mut clock_conns: Vec<(String, String)> = Vec::new();
    for members in groups.values() {
        let mut net_id;
        loop {
            n_net += 1;
            net_id = format!("network{n_net}");
            if !taken.contains(net_id.as_str()) {
                break;
            }
        }
        let comps: Vec<(&Block, &library::Component, &BTreeMap<String, f64>)> = members
            .iter()
            .map(|&k| {
                let b = &model.blocks[phys[k]];
                let BlockKind::Physical { component, params } = &b.kind else { unreachable!() };
                let c = library::component(component).ok_or_else(|| format!("{}: there is no physical component {component}", b.id))?;
                Ok((b, c, params))
            })
            .collect::<Result<_, String>>()?;
        let insts: Vec<network::Instance> = comps.iter().map(|(b, c, p)| network::Instance { id: &b.id, comp: c, params: p }).collect();
        let ids: Vec<&str> = insts.iter().map(|i| i.id).collect();
        let links: Vec<(String, String)> = model.links.iter().filter(|(a, _)| ids.contains(&a.split_once('.').map_or(a.as_str(), |(id, _)| id))).cloned().collect();
        let mine: Vec<(&str, &str)> = probes.iter().filter(|(_, s)| ids.contains(&s.split_once('.').map_or(*s, |(c, _)| c))).copied().collect();
        let net = network::build(&insts, &links, network::Options { steady: model.steady_start, probes: mine.iter().map(|(_, s)| s.to_string()).collect() })
            .map_err(|e| e.replace(PATH_SEP, "/"))?;
        // outputs that follow an input at once come from a tap block (see Network::tap_outputs)
        let tap_id = if net.tap_outputs().is_empty() {
            None
        } else {
            let mut k = 0;
            loop {
                k += 1;
                let id = format!("{net_id}_tap{}", if k == 1 { String::new() } else { k.to_string() });
                if !taken.contains(id.as_str()) {
                    break Some(id);
                }
            }
        };
        let place = |o: usize| -> (String, usize) {
            match net.main_outputs().iter().position(|&m| m == o) {
                Some(q) => (net_id.clone(), q),
                None => (tap_id.clone().unwrap(), net.tap_outputs().iter().position(|&m| m == o).unwrap()),
            }
        };
        let (mut ni, mut no) = (0, 0);
        for (b, c, _) in &comps {
            for p in 0..c.inputs().len() {
                in_map.insert((b.id.clone(), p), (net_id.clone(), ni));
                ni += 1;
            }
            for p in 0..c.outputs().len() {
                out_map.insert((b.id.clone(), p), place(no));
                no += 1;
            }
        }
        for (id, _) in &mine {
            out_map.insert((id.to_string(), 0), place(no));
            no += 1;
        }
        let first = &model.blocks[phys[members[0]]];
        // a network in a conditional subsystem executes with it: it pauses while the
        // subsystem is off (its outputs held) and holds or resets its states when it is on
        // again, as the subsystem says; all of it must be in the same one
        if let Some(&k) = members.iter().find(|&&k| model.blocks[phys[k]].cond != first.cond) {
            let shown = |b: &Block| b.id.replace(PATH_SEP, "/");
            let (a, b) = (&model.blocks[phys[k]], first);
            let (inside, outside) = if a.cond.is_some() { (a, b) } else { (b, a) };
            return Err(format!(
                "{} and {} are joined but {} is in a conditional subsystem and {} is not in the same one: a network executes as a whole, so put all of it in one conditional subsystem (or none)",
                shown(inside), shown(outside), shown(inside), shown(outside)
            ));
        }
        // in a triggered subsystem a network is a continuous system sampled at the triggers,
        // like an integrator there: its states move all the time with the inputs held from the
        // latest trigger, its modes switch when they must, and its outputs are taken at the
        // triggers
        // `time` in its equations: the last input, from a ramp of slope 1 (exactly t, in the
        // simulation and in C); in a triggered subsystem the inputs are held between the
        // triggers, and time must not be
        if net.uses_time {
            let triggered = first.cond.as_ref().and_then(|c| model.blocks.iter().find(|b| &b.id == c)).is_some_and(|b| matches!(&b.kind, BlockKind::Condition { control, .. } if control.has_trigger()));
            if triggered {
                let user = comps.iter().find(|(_, c, _)| c.equations.iter().any(|eq| eq.lhs.uses(&|n| n == "time") || eq.rhs.uses(&|n| n == "time"))).map_or(first.id.as_str(), |(b, _, _)| b.id.as_str());
                return Err(format!(
                    "{}: its equations use `time`, and it is in a triggered subsystem, whose network sees its inputs held between the triggers; move the source out of the triggered subsystem and drive it from there",
                    user.replace(PATH_SEP, "/")
                ));
            }
            let mut k = 0;
            let clock_id = loop {
                let id = format!("{net_id}_time{}", if k == 0 { String::new() } else { k.to_string() });
                if !taken.contains(id.as_str()) {
                    break id;
                }
                k += 1;
            };
            let mut cb = Block::new(&clock_id, BlockKind::Ramp { slope: 1.0, start: 0.0 });
            cb.pos = first.pos;
            clock_conns.push((format!("{clock_id}:1"), format!("{net_id}:{}", ni + 1)));
            if let Some(t) = &tap_id {
                clock_conns.push((format!("{clock_id}:1"), format!("{t}:{}", ni + 1)));
            }
            clocks.push(cb);
        }
        let net = Arc::new(net);
        let mut nb = Block::new(&net_id, BlockKind::PhysicalNetwork(net.clone()));
        nb.pos = first.pos;
        nb.cond = first.cond.clone();
        replaced.insert(phys[members[0]], nb);
        if let Some(t) = &tap_id {
            let mut tb = Block::new(t, BlockKind::PhysicalTap { net, of: net_id.clone() });
            tb.pos = first.pos;
            tb.cond = first.cond.clone();
            taps.push((tb, net_id.clone()));
        }
    }
    for (i, b) in model.blocks.iter().enumerate() {
        if let Some(nb) = replaced.remove(&i) {
            blocks.push(nb);
        } else if !matches!(b.kind, BlockKind::Physical { .. } | BlockKind::Probe { .. }) {
            blocks.push(b.clone());
        }
    }
    // a tap reads the network's inputs too
    let mut tap_conns = Vec::new();
    for (tb, _) in &taps {
        blocks.push(tb.clone());
    }
    blocks.extend(clocks);
    let mut connections = Vec::with_capacity(model.connections.len());
    for (src, dst) in &model.connections {
        let (sid, sp) = split_port(src);
        let (did, dp) = split_port(dst);
        let src = match out_map.get(&(sid.to_string(), sp)) {
            Some((n, p)) => format!("{n}:{}", p + 1),
            None if index.contains_key(sid) => return Err(format!("{sid} has no signal output {}", sp + 1)),
            None => src.clone(),
        };
        let dst = match in_map.get(&(did.to_string(), dp)) {
            Some((n, p)) => format!("{n}:{}", p + 1),
            None if index.contains_key(did) => return Err(format!("{did} has no signal input {}", dp + 1)),
            None => dst.clone(),
        };
        if let Some((n, p)) = in_map.get(&(did.to_string(), dp)) {
            for (tb, of) in &taps {
                if of == n {
                    tap_conns.push((src.clone(), format!("{}:{}", tb.id, p + 1)));
                }
            }
        }
        connections.push((src, dst));
    }
    connections.extend(tap_conns);
    connections.extend(clock_conns);
    // linearization points on component outputs and probes name the network's outputs
    let mut linearization = model.linearization.clone();
    for lp in &mut linearization {
        let (id, p) = split_port(&lp.signal);
        if let Some((n, q)) = out_map.get(&(id.to_string(), p)) {
            lp.signal = format!("{n}:{}", q + 1);
        }
    }
    let mut signal_alias = model.signal_alias.clone();
    for ((id, p), (n, q)) in &out_map {
        signal_alias.insert(format!("{id}:{}", p + 1), format!("{n}:{}", q + 1));
        if *p == 0 {
            signal_alias.insert(id.clone(), format!("{n}:{}", q + 1));
        }
    }
    Ok(Model { blocks, connections, linearization, signal_alias, links: vec![], ..model.clone() })
}
