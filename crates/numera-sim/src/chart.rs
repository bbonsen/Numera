//! Event-based state machines (`chart` blocks).
//!
//! A chart is a discrete block: it executes at its sample hits (every `ts`, default the
//! model's `dt`). One execution:
//!
//! 1. The first execution enters the initial state (its `entry` action runs).
//! 2. Later executions look at the transitions leaving the active state, in the order they
//!    are listed. A transition is enabled when
//!    * its `event`, if any, is present: the event's input crossed zero in the event's
//!      direction since the previous execution;
//!    * the active state has been active for at least `after` seconds, if given;
//!    * for `every`: another period of `every` seconds has passed since the state was
//!      entered (or since the transition last fired);
//!    * its `guard`, if any, is nonzero.
//! 3. The first enabled transition fires: the source's `exit` action, the transition's
//!    `action`, then the target's `entry` action; the target becomes active and its timer
//!    starts. A self-transition with `every` is *internal*: only its action runs, and the
//!    state is not left (Stateflow's `on every`). At most one transition fires per execution.
//! 4. If none fires, the active state's `during` action runs.
//!
//! Actions and guards are Numera code over the chart's inputs, outputs, variables,
//! parameters and the time `t`. Outputs and variables keep their values between executions.
//! Like other discrete blocks, the outputs are computed at a hit and held until the next;
//! the new chart state is committed after the step, so every evaluation at the same hit
//! gives the same result.

use crate::model::{ChartEvent, ChartState, Reset, Transition};
use crate::script::{self, CTranslator, Host};
use numera_core::Value;
use std::collections::{BTreeMap, HashSet};
use std::fmt::Write;

/// A transition, resolved to state and event indices.
#[derive(Debug, Clone)]
pub struct Tr {
    pub from: usize,
    pub to: usize,
    pub event: Option<usize>,
    pub after: Option<f64>,
    pub every: Option<f64>,
    /// Counter slot of an `every` transition.
    pub slot: Option<usize>,
    pub guard: Option<String>,
    pub action: String,
}

/// A chart checked and laid out. Its discrete state is `size()` values (committed) followed
/// by as many (pending): the active state (-1 before the first execution), the time it was
/// entered, the `every` counters, the variables, the outputs and the previous event inputs.
#[derive(Debug, Clone)]
pub struct ChartInfo {
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
    pub vars: Vec<(String, f64)>,
    pub params: Vec<(String, f64)>,
    pub events: Vec<ChartEvent>,
    pub states: Vec<ChartState>,
    pub initial: usize,
    pub trans: Vec<Tr>,
    pub n_every: usize,
    pub state_output: bool,
}

/// Tolerance of the `after` / `every` comparisons (times are sums of sample times).
pub fn time_eps(t: f64) -> f64 {
    1e-9 * (1.0 + t.abs())
}

impl ChartInfo {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: &str,
        inputs: &[String],
        outputs: &[String],
        events: &[ChartEvent],
        variables: &BTreeMap<String, f64>,
        params: &BTreeMap<String, f64>,
        states: &[ChartState],
        transitions: &[Transition],
        initial: &Option<String>,
        state_output: bool,
    ) -> Result<ChartInfo, String> {
        let e = |m: String| format!("{id}: {m}");
        script::check_names(&[
            ("input", inputs.iter().map(String::as_str).collect()),
            ("output", outputs.iter().map(String::as_str).collect()),
            ("variable", variables.keys().map(String::as_str).collect()),
            ("parameter", params.keys().map(String::as_str).collect()),
        ])
        .map_err(e)?;
        if states.is_empty() {
            return Err(e("a chart needs at least one state".into()));
        }
        let mut names = HashSet::new();
        for s in states {
            if s.name.trim().is_empty() || !names.insert(s.name.as_str()) {
                return Err(e(format!("state names must be unique and not empty (`{}`)", s.name)));
            }
        }
        let mut evnames = HashSet::new();
        for ev in events {
            script::check_name(&ev.name, "event").map_err(e)?;
            if !evnames.insert(ev.name.as_str()) {
                return Err(e(format!("the event `{}` is declared twice", ev.name)));
            }
        }
        let state_ix = |n: &str| states.iter().position(|s| s.name == n).ok_or_else(|| e(format!("no state named `{n}`")));
        let initial = match initial {
            Some(n) if !n.is_empty() => state_ix(n)?,
            _ => 0,
        };
        // writable: outputs and variables; inputs and parameters are read-only
        let readonly: HashSet<&str> = inputs.iter().chain(params.keys()).map(String::as_str).collect();
        let check_code = |code: &str, what: String| -> Result<(), String> {
            let stmts = script::parse(code, &what).map_err(e)?;
            let mut asg = std::collections::BTreeSet::new();
            script::assigned(&stmts, &mut asg);
            if let Some(n) = asg.iter().find(|n| readonly.contains(n.as_str()) || n.as_str() == "t") {
                return Err(e(format!("{what} assigns to `{n}`, which is an input, a parameter or the time")));
            }
            Ok(())
        };
        for s in states {
            for (a, w) in [(&s.entry, "entry"), (&s.during, "during"), (&s.exit, "exit")] {
                check_code(a, format!("the {w} action of state `{}`", s.name))?;
            }
        }
        let mut trans = Vec::new();
        let mut n_every = 0;
        for (j, t) in transitions.iter().enumerate() {
            let what = format!("transition {} ({} → {})", j + 1, t.from, t.to);
            let event = match t.event.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                Some(n) => Some(events.iter().position(|ev| ev.name == n).ok_or_else(|| e(format!("{what}: no event named `{n}`")))?),
                None => None,
            };
            for (v, w) in [(t.after, "after"), (t.every, "every")] {
                if let Some(v) = v {
                    if !(v >= 0.0 && v.is_finite()) || (w == "every" && v == 0.0) {
                        return Err(e(format!("{what}: `{w}` must be a positive time in seconds")));
                    }
                }
            }
            let guard = t.guard.as_deref().map(str::trim).filter(|g| !g.is_empty()).map(String::from);
            if let Some(g) = &guard {
                let stmts = script::parse(g, &format!("the guard of {what}")).map_err(e)?;
                if !matches!(stmts.as_slice(), [s] if matches!(s.kind, numera_core::ast::StmtKind::Expr(_))) {
                    return Err(e(format!("the guard of {what} must be one expression, such as `speed > 10`")));
                }
            }
            let action = t.action.clone().unwrap_or_default();
            check_code(&action, format!("the action of {what}"))?;
            let slot = t.every.map(|_| {
                n_every += 1;
                n_every - 1
            });
            trans.push(Tr { from: state_ix(&t.from)?, to: state_ix(&t.to)?, event, after: t.after, every: t.every, slot, guard, action });
        }
        Ok(ChartInfo {
            inputs: inputs.to_vec(),
            outputs: outputs.to_vec(),
            vars: variables.iter().map(|(k, v)| (k.clone(), *v)).collect(),
            params: params.iter().map(|(k, v)| (k.clone(), *v)).collect(),
            events: events.to_vec(),
            states: states.to_vec(),
            initial,
            trans,
            n_every,
            state_output,
        })
    }

    /// Values per copy of the chart state.
    pub fn size(&self) -> usize {
        2 + self.n_every + self.vars.len() + self.outputs.len() + self.events.len()
    }
    pub fn off_counter(&self, j: usize) -> usize {
        2 + j
    }
    pub fn off_var(&self, j: usize) -> usize {
        2 + self.n_every + j
    }
    pub fn off_out(&self, j: usize) -> usize {
        2 + self.n_every + self.vars.len() + j
    }
    pub fn off_event(&self, j: usize) -> usize {
        2 + self.n_every + self.vars.len() + self.outputs.len() + j
    }

    /// Initial discrete state (committed and pending copies).
    pub fn initial_xd(&self) -> Vec<f64> {
        let mut s = vec![0.0; self.size()];
        s[0] = -1.0;
        for (j, (_, v)) in self.vars.iter().enumerate() {
            s[self.off_var(j)] = *v;
        }
        for j in 0..self.events.len() {
            s[self.off_event(j)] = f64::NAN;
        }
        let mut both = s.clone();
        both.extend(s);
        both
    }

    /// Variables of the actions, in the order of the action functions' arguments.
    fn arg_names(&self) -> Vec<&str> {
        self.inputs
            .iter()
            .map(String::as_str)
            .chain(self.outputs.iter().map(String::as_str))
            .chain(self.vars.iter().map(|(n, _)| n.as_str()))
            .chain(self.params.iter().map(|(n, _)| n.as_str()))
            .chain(["t"])
            .collect()
    }
    /// What actions can change: the outputs and the variables.
    fn writable(&self) -> Vec<&str> {
        self.outputs.iter().map(String::as_str).chain(self.vars.iter().map(|(n, _)| n.as_str())).collect()
    }
}

/// A chart's actions and guards as functions of the simulator's [`Host`].
#[derive(Debug, Clone, Default)]
pub struct ChartFns {
    entry: Vec<Option<String>>,
    during: Vec<Option<String>>,
    exit: Vec<Option<String>>,
    action: Vec<Option<String>>,
    guard: Vec<Option<String>>,
}

impl ChartFns {
    pub fn define(info: &ChartInfo, host: &mut Host) -> Result<ChartFns, String> {
        let args = info.arg_names();
        let outs = info.writable();
        let mut act = |code: &str| -> Result<Option<String>, String> {
            if code.trim().is_empty() {
                return Ok(None);
            }
            // a function needs an output even when the chart has none
            let outs: Vec<&str> = if outs.is_empty() { vec!["nm__none"] } else { outs.clone() };
            let body = if info.writable().is_empty() { format!("nm__none = 0;\n{code}") } else { code.to_string() };
            host.define(&args, &outs, &body).map(Some)
        };
        let mut f = ChartFns::default();
        for s in &info.states {
            f.entry.push(act(&s.entry)?);
            f.during.push(act(&s.during)?);
            f.exit.push(act(&s.exit)?);
        }
        for t in &info.trans {
            f.action.push(act(&t.action)?);
        }
        for t in &info.trans {
            f.guard.push(match &t.guard {
                Some(g) => Some(host.define(&args, &["nm__g"], &format!("nm__g = {g};"))?),
                None => None,
            });
        }
        Ok(f)
    }
}

fn action_args(info: &ChartInfo, st: &[f64], ins: &[f64], t: f64) -> Vec<Value> {
    let mut args: Vec<Value> = ins.iter().map(|v| Value::scalar(*v)).collect();
    args.extend((0..info.outputs.len()).map(|j| Value::scalar(st[info.off_out(j)])));
    args.extend((0..info.vars.len()).map(|j| Value::scalar(st[info.off_var(j)])));
    args.extend(info.params.iter().map(|(_, v)| Value::scalar(*v)));
    args.push(Value::scalar(t));
    args
}

/// Run an action (if there is one): it updates the outputs and variables in `st`.
fn run_action(info: &ChartInfo, host: &mut Host, name: &Option<String>, st: &mut [f64], ins: &[f64], t: f64) -> Result<(), String> {
    let Some(name) = name else { return Ok(()) };
    let n = info.outputs.len() + info.vars.len();
    let out = host.call(name, action_args(info, st, ins, t), n)?;
    for j in 0..info.outputs.len() {
        st[info.off_out(j)] = script::elements(&out[j], 1, &format!("output `{}`", info.outputs[j]))?[0];
    }
    for j in 0..info.vars.len() {
        st[info.off_var(j)] = script::elements(&out[info.outputs.len() + j], 1, &format!("variable `{}`", info.vars[j].0))?[0];
    }
    Ok(())
}

/// One execution of a chart at time t: `st` holds the chart state (one copy), `ins` the
/// data inputs and `evs` the event inputs.
pub fn execute(info: &ChartInfo, fns: &ChartFns, host: &mut Host, st: &mut [f64], ins: &[f64], evs: &[f64], t: f64) -> Result<(), String> {
    let present: Vec<bool> = info
        .events
        .iter()
        .enumerate()
        .map(|(j, ev)| {
            let prev = st[info.off_event(j)];
            !prev.is_nan() && crate::engine::crossed(prev, evs[j], ev.trigger)
        })
        .collect();
    for (j, v) in evs.iter().enumerate() {
        st[info.off_event(j)] = *v;
    }
    let enter = |st: &mut [f64], s: usize| {
        st[0] = s as f64;
        st[1] = t;
        for j in 0..info.n_every {
            st[info.off_counter(j)] = 0.0;
        }
    };
    if st[0] < 0.0 {
        enter(st, info.initial);
        return run_action(info, host, &fns.entry[info.initial], st, ins, t);
    }
    let active = st[0] as usize;
    let tin = t - st[1];
    let eps = time_eps(t);
    for (j, tr) in info.trans.iter().enumerate() {
        if tr.from != active || tr.event.is_some_and(|ev| !present[ev]) || tr.after.is_some_and(|a| tin < a - eps) {
            continue;
        }
        if let (Some(p), Some(slot)) = (tr.every, tr.slot) {
            if tin < (st[info.off_counter(slot)] + 1.0) * p - eps {
                continue;
            }
        }
        if let Some(g) = &fns.guard[j] {
            let v = host.call(g, action_args(info, st, ins, t), 1)?;
            let ok = script::elements(&v[0], 1, &format!("the guard of transition {}", j + 1))?[0];
            if ok == 0.0 || ok.is_nan() {
                continue;
            }
        }
        if tr.every.is_some() && tr.to == tr.from {
            st[info.off_counter(tr.slot.unwrap())] += 1.0;
            return run_action(info, host, &fns.action[j], st, ins, t);
        }
        run_action(info, host, &fns.exit[active], st, ins, t)?;
        run_action(info, host, &fns.action[j], st, ins, t)?;
        enter(st, tr.to);
        return run_action(info, host, &fns.entry[tr.to], st, ins, t);
    }
    run_action(info, host, &fns.during[active], st, ins, t)
}

/// C for one chart execution. `base` is the offset of the chart state in `XD` (the
/// committed copy; the pending copy follows), `ins`/`evs` the C expressions of the inputs
/// and `outs` where the held outputs go (`H[...]`).
pub fn emit_c(info: &ChartInfo, id: &str, base: usize, ins: &[String], evs: &[String], outs: &[String], indent: usize) -> Result<String, String> {
    let pad = "    ".repeat(indent);
    let n = info.size();
    let p = base + n; // pending copy
    let mut s = String::new();
    let known: HashSet<String> = info.arg_names().iter().filter(|n| **n != "t").map(|n| n.to_string()).collect();
    let _ = writeln!(s, "{pad}{{");
    let _ = writeln!(s, "{pad}    int j;");
    let _ = writeln!(s, "{pad}    for (j = 0; j < {n}; ++j) XD[{p} + j] = XD[{base} + j];");
    for (j, name) in info.inputs.iter().enumerate() {
        let _ = writeln!(s, "{pad}    const real_t v_{name} = {};", ins[j]);
    }
    for (j, name) in info.outputs.iter().enumerate() {
        let _ = writeln!(s, "{pad}    real_t v_{name} = XD[{}];", p + info.off_out(j));
    }
    for (j, (name, _)) in info.vars.iter().enumerate() {
        let _ = writeln!(s, "{pad}    real_t v_{name} = XD[{}];", p + info.off_var(j));
    }
    for (name, v) in &info.params {
        let _ = writeln!(s, "{pad}    const real_t v_{name} = {};", crate::codegen::c_num(*v));
    }
    for (j, ev) in info.events.iter().enumerate() {
        let prev = format!("XD[{}]", p + info.off_event(j));
        let fired = crate::codegen::c_fired(ev.trigger, &prev, &evs[j]);
        let _ = writeln!(s, "{pad}    const int e_{} = !isnan({prev}) && {fired};", ev.name);
        let _ = writeln!(s, "{pad}    {prev} = {};", evs[j]);
    }
    let _ = writeln!(s, "{pad}    const real_t tin = t - XD[{}], eps = 1e-9 * (1.0 + fabs(t));", p + 1);
    let voids: String = known.iter().map(|n| format!("(void)v_{n}; ")).chain(info.events.iter().map(|e| format!("(void)e_{}; ", e.name))).collect();
    let _ = writeln!(s, "{pad}    (void)tin; (void)eps; {voids}");
    let tr = CTranslator { known: &known, what: id };
    let action = |code: &str, what: &str, ind: usize, s: &mut String| -> Result<(), String> {
        if code.trim().is_empty() {
            return Ok(());
        }
        let stmts = script::parse(code, what)?;
        let pad = "    ".repeat(ind);
        let _ = writeln!(s, "{pad}{{  /* {what} */");
        CTranslator { known: &known, what: &format!("{id}: {what}") }.block(&stmts, ind + 1, s)?;
        let _ = writeln!(s, "{pad}}}");
        Ok(())
    };
    let enter = |to: usize, ind: usize, s: &mut String| -> Result<(), String> {
        let pad = "    ".repeat(ind);
        let _ = writeln!(s, "{pad}XD[{p}] = {}.0; XD[{}] = t;", to, p + 1);
        for j in 0..info.n_every {
            let _ = writeln!(s, "{pad}XD[{}] = 0.0;", p + info.off_counter(j));
        }
        action(&info.states[to].entry, &format!("entry of {}", info.states[to].name), ind, s)
    };
    let _ = writeln!(s, "{pad}    if (XD[{p}] < 0.0) {{");
    enter(info.initial, indent + 2, &mut s)?;
    let _ = writeln!(s, "{pad}    }} else {{");
    let _ = writeln!(s, "{pad}        const int active = (int)XD[{p}];");
    let _ = writeln!(s, "{pad}        int fired = 0;");
    let _ = writeln!(s, "{pad}        (void)active; (void)fired;");
    for (j, t) in info.trans.iter().enumerate() {
        let mut conds = vec![format!("!fired && active == {}", t.from)];
        if let Some(ev) = t.event {
            conds.push(format!("e_{}", info.events[ev].name));
        }
        if let Some(a) = t.after {
            conds.push(format!("tin >= {} - eps", crate::codegen::c_num(a)));
        }
        if let (Some(pd), Some(slot)) = (t.every, t.slot) {
            conds.push(format!("tin >= (XD[{}] + 1.0) * {} - eps", p + info.off_counter(slot), crate::codegen::c_num(pd)));
        }
        let what = format!("transition {} ({} -> {})", j + 1, info.states[t.from].name, info.states[t.to].name);
        let _ = writeln!(s, "{pad}        if ({}) {{  /* {what} */", conds.join(" && "));
        let mut ind = indent + 3;
        if let Some(g) = &t.guard {
            let stmts = script::parse(g, "guard")?;
            let numera_core::ast::StmtKind::Expr(e) = &stmts[0].kind else { unreachable!("checked by ChartInfo::new") };
            let _ = writeln!(s, "{}if ({} != 0.0) {{", "    ".repeat(ind), tr.expr(e, &known).map_err(|m| format!("{m} (guard of {what})"))?);
            ind += 1;
        }
        let pad2 = "    ".repeat(ind);
        let _ = writeln!(s, "{pad2}fired = 1;");
        if t.every.is_some() && t.to == t.from {
            let _ = writeln!(s, "{pad2}XD[{}] += 1.0;", p + info.off_counter(t.slot.unwrap()));
            action(&t.action, &format!("action of {what}"), ind, &mut s)?;
        } else {
            action(&info.states[t.from].exit, &format!("exit of {}", info.states[t.from].name), ind, &mut s)?;
            action(&t.action, &format!("action of {what}"), ind, &mut s)?;
            enter(t.to, ind, &mut s)?;
        }
        if t.guard.is_some() {
            let _ = writeln!(s, "{}}}", "    ".repeat(ind - 1));
        }
        let _ = writeln!(s, "{pad}        }}");
    }
    let _ = writeln!(s, "{pad}        if (!fired) {{");
    for (k, st) in info.states.iter().enumerate() {
        if st.during.trim().is_empty() {
            continue;
        }
        let _ = writeln!(s, "{pad}            if (active == {k}) {{");
        action(&st.during, &format!("during of {}", st.name), indent + 4, &mut s)?;
        let _ = writeln!(s, "{pad}            }}");
    }
    let _ = writeln!(s, "{pad}        }}");
    let _ = writeln!(s, "{pad}    }}");
    for (j, name) in info.outputs.iter().enumerate() {
        let _ = writeln!(s, "{pad}    XD[{}] = v_{name};", p + info.off_out(j));
    }
    for (j, (name, _)) in info.vars.iter().enumerate() {
        let _ = writeln!(s, "{pad}    XD[{}] = v_{name};", p + info.off_var(j));
    }
    for (j, o) in outs.iter().enumerate() {
        if j < info.outputs.len() {
            let _ = writeln!(s, "{pad}    {o} = XD[{}];", p + info.off_out(j));
        } else {
            let _ = writeln!(s, "{pad}    {o} = XD[{p}] + 1.0;");
        }
    }
    let _ = writeln!(s, "{pad}}}");
    Ok(s)
}

/// Is a chart event's trigger direction rising, falling or either (for messages)?
pub fn trigger_name(r: Reset) -> &'static str {
    match r {
        Reset::Rising => "rising",
        Reset::Falling => "falling",
        Reset::Either => "either",
    }
}
