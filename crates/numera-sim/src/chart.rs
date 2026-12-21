//! Event-based state machines (`chart` blocks), with substates, parallel states, history and
//! events sent between states and charts.
//!
//! A chart is a discrete block: it executes at its sample hits (every `ts`, default the
//! model's `dt`), and with `exact` also at the instants its triggers fire (located by the
//! solver). States form a tree: a state may have substates (`parent`); the substates of a
//! state (and the top-level states) are either *exclusive*, exactly one active while the
//! parent is, or *parallel* (`parallel` on the parent), all active together.
//!
//! One execution:
//!
//! 1. The first execution enters the default states: from the top, the `initial` substate of
//!    every exclusive state (default: the first listed) and all substates of parallel states,
//!    running each `entry` action, parents before children.
//! 2. Later executions execute the active top-level states. Executing a state:
//!    * look at the transitions leaving it, in the order they are listed. A transition is
//!      enabled when its `event`, if any, is present; the state has been active for at least
//!      `after` seconds, if given; for `every`, another period has passed since the state was
//!      entered (or the transition last fired); and its `guard`, if any, is nonzero.
//!    * The first enabled transition fires: the states it leaves are exited (innermost first,
//!      running `exit` actions), its `action` runs, and the target is entered (outermost first,
//!      running `entry` actions, then down to the default substates, or to the remembered ones
//!      with a history junction). A transition leaves the source and enters the target below
//!      their closest common parent, so a self-transition exits and re-enters its state. A
//!      self-transition with `every` is internal: only its action runs.
//!    * If none fires, the state's `during` action runs and its active substates are executed
//!      (parallel ones in the order listed).
//! 3. Events sent with `send(name)`: a local event is processed after the current execution,
//!    in the same sample hit, as another execution in which only that event is present (in the
//!    order sent; at most 64 per hit). An output event adds one to its output port, which
//!    another chart reads with a `count` input event.
//!
//! Actions and guards are Numera code over the chart's inputs, outputs, variables,
//! parameters and the time `t`. Outputs and variables keep their values between executions.
//! Like other discrete blocks, the outputs are computed at a hit and held until the next;
//! the new chart state is committed after the step, so every evaluation at the same hit
//! gives the same result.

use crate::model::{BlockKind, ChartEvent, ChartState, ChartTrigger, EventScope, History, Reset, Transition};
use crate::script::{self, CTranslator, Host};
use numera_core::Value;
use std::collections::{BTreeMap, HashSet, VecDeque};
use std::fmt::Write;

/// Most events sent within one execution of a chart.
pub const MAX_EVENTS: usize = 64;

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
    /// The state exited (the child of the common parent that contains `from`).
    pub exit: usize,
    /// The states entered, from the child of the common parent down to `to`.
    pub path: Vec<usize>,
    /// An internal `every` self-transition (only its action runs).
    pub internal: bool,
}

/// What makes an `exact` chart execute between its sample hits.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Trigger {
    /// The signal of input event `port` (index among the input events) crosses zero.
    Event { port: usize, dir: Reset },
    /// The guard of a transition (without event) becomes true while its source is active.
    Guard(usize),
    /// The `after` / `every` time of a transition (without event) is reached.
    Timer(usize),
}

/// A chart checked and laid out. Its discrete state is `size()` values (committed) followed
/// by as many (pending): a started flag, per state an active flag and the time it was
/// entered, per state and the top the last active substate (history), the `every` counters,
/// the variables, the outputs, the previous values of the input events and the counts of
/// the output events.
#[derive(Debug, Clone)]
pub struct ChartInfo {
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
    pub vars: Vec<(String, f64)>,
    pub params: Vec<(String, f64)>,
    pub events: Vec<ChartEvent>,
    /// Indices in `events` of the input events, in port order.
    pub in_events: Vec<usize>,
    /// Indices in `events` of the output events, in port order.
    pub out_events: Vec<usize>,
    /// Indices in `events` of the events actions can send (local and output).
    pub sendable: Vec<usize>,
    pub states: Vec<ChartState>,
    /// Parent of each state (`root()` for a top-level state).
    pub parent: Vec<usize>,
    /// Substates of each state, and of the top (`root()`) last.
    pub children: Vec<Vec<usize>>,
    /// Are the substates of each state (and of the top, last) parallel?
    pub parallel: Vec<bool>,
    /// Default substate of each state with substates (and of the top, last).
    pub initial: Vec<usize>,
    pub history: Vec<Option<History>>,
    pub trans: Vec<Tr>,
    pub n_every: usize,
    pub state_output: bool,
    pub exact: bool,
    /// Triggers of an exact chart (its zero-crossing functions).
    pub triggers: Vec<Trigger>,
}

/// Tolerance of the `after` / `every` comparisons (times are sums of sample times).
pub fn time_eps(t: f64) -> f64 {
    1e-9 * (1.0 + t.abs())
}

fn sent_var(name: &str) -> String {
    format!("nm__sent_{name}")
}

/// Replace `send(name)` statements by increments of the hidden counter of the event.
fn expand_sends(code: &str, sendable: &HashSet<&str>, what: &str) -> Result<String, String> {
    let b: Vec<char> = code.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    let ident = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let mut prev_sig = ' '; // last non-space character copied
    while i < b.len() {
        let c = b[i];
        // comments and strings are copied as they are
        if c == '%' {
            while i < b.len() && b[i] != '\n' {
                out.push(b[i]);
                i += 1;
            }
            continue;
        }
        if c == '"' || (c == '\'' && !(ident(prev_sig) || matches!(prev_sig, ')' | ']' | '}' | '\'' | '.'))) {
            out.push(c);
            i += 1;
            while i < b.len() && b[i] != c && b[i] != '\n' {
                out.push(b[i]);
                i += 1;
            }
            if i < b.len() {
                out.push(b[i]);
                i += 1;
            }
            prev_sig = c;
            continue;
        }
        if ident(c) && !ident(prev_char(&out)) {
            let start = i;
            while i < b.len() && ident(b[i]) {
                i += 1;
            }
            let word: String = b[start..i].iter().collect();
            if word == "send" {
                let mut j = i;
                let skip = |j: &mut usize| {
                    while *j < b.len() && (b[*j] == ' ' || b[*j] == '\t') {
                        *j += 1;
                    }
                };
                skip(&mut j);
                if j < b.len() && b[j] == '(' {
                    j += 1;
                    skip(&mut j);
                    let s0 = j;
                    while j < b.len() && ident(b[j]) {
                        j += 1;
                    }
                    let name: String = b[s0..j].iter().collect();
                    skip(&mut j);
                    if j >= b.len() || b[j] != ')' || name.is_empty() {
                        return Err(format!("{what}: write `send(name)` with the name of a local or output event"));
                    }
                    if !sendable.contains(name.as_str()) {
                        return Err(format!("{what}: `send({name})` — there is no local or output event named `{name}`"));
                    }
                    j += 1;
                    let v = sent_var(&name);
                    let _ = write!(out, "{v} = {v} + 1");
                    let mut k = j;
                    skip(&mut k);
                    if !(k < b.len() && matches!(b[k], ';' | ',')) {
                        out.push(';');
                    }
                    i = j;
                    prev_sig = ';';
                    continue;
                }
            }
            out.push_str(&word);
            prev_sig = word.chars().last().unwrap_or(' ');
            continue;
        }
        out.push(c);
        if !c.is_whitespace() {
            prev_sig = c;
        }
        i += 1;
    }
    Ok(out)
}

fn prev_char(s: &str) -> char {
    s.chars().last().unwrap_or(' ')
}

impl ChartInfo {
    /// Check a `chart` block and lay it out.
    pub fn from_block(id: &str, kind: &BlockKind) -> Result<ChartInfo, String> {
        let BlockKind::Chart { inputs, outputs, events, variables, params, states, transitions, initial, state_output, parallel, exact, .. } = kind else {
            return Err(format!("{id}: not a chart"));
        };
        ChartInfo::new(id, inputs, outputs, events, variables, params, states, transitions, initial, *state_output, *parallel, *exact)
    }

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
        top_parallel: bool,
        exact: bool,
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
            if ev.scope != EventScope::Input && ev.trigger != ChartTrigger::Rising {
                return Err(e(format!("the event `{}`: only input events have a trigger", ev.name)));
            }
        }
        let n = states.len();
        let root = n;
        let state_ix = |nm: &str| states.iter().position(|s| s.name == nm).ok_or_else(|| e(format!("no state named `{nm}`")));
        // the tree
        let mut parent = vec![root; n];
        for (k, s) in states.iter().enumerate() {
            if let Some(p) = s.parent.as_deref().filter(|p| !p.is_empty()) {
                parent[k] = state_ix(p)?;
            }
        }
        for k in 0..n {
            let mut p = parent[k];
            let mut steps = 0;
            while p != root {
                if p == k || steps > n {
                    return Err(e(format!("state `{}` is inside itself", states[k].name)));
                }
                p = parent[p];
                steps += 1;
            }
        }
        let mut children = vec![Vec::new(); n + 1];
        for k in 0..n {
            children[parent[k]].push(k);
        }
        let mut par: Vec<bool> = states.iter().map(|s| s.parallel).collect();
        par.push(top_parallel);
        let mut init = vec![usize::MAX; n + 1];
        for c in 0..=n {
            let want = if c == root { initial.as_deref() } else { states[c].initial.as_deref() }.filter(|s| !s.is_empty());
            init[c] = match want {
                Some(nm) => {
                    let k = state_ix(nm)?;
                    if parent[k] != c {
                        let of = if c == root { "a top-level state".to_string() } else { format!("a substate of `{}`", states[c].name) };
                        return Err(e(format!("the initial state `{nm}` is not {of}")));
                    }
                    k
                }
                None => children[c].first().copied().unwrap_or(usize::MAX),
            };
        }
        let ancestors = |mut k: usize| {
            let mut v = vec![k];
            while k != root {
                k = parent[k];
                v.push(k);
            }
            v // k, its parent, …, root
        };
        // events actions can send: hidden counter variables
        let sendable: Vec<usize> = (0..events.len()).filter(|&j| events[j].scope != EventScope::Input).collect();
        let send_names: HashSet<&str> = sendable.iter().map(|&j| events[j].name.as_str()).collect();
        // writable: outputs and variables; inputs and parameters are read-only
        let readonly: HashSet<&str> = inputs.iter().chain(params.keys()).map(String::as_str).collect();
        let check_code = |code: &str, what: String| -> Result<String, String> {
            let code = expand_sends(code, &send_names, &what).map_err(e)?;
            let stmts = script::parse(&code, &what).map_err(e)?;
            let mut asg = std::collections::BTreeSet::new();
            script::assigned(&stmts, &mut asg);
            if let Some(n) = asg.iter().find(|n| readonly.contains(n.as_str()) || n.as_str() == "t") {
                return Err(e(format!("{what} assigns to `{n}`, which is an input, a parameter or the time")));
            }
            Ok(code)
        };
        let mut states = states.to_vec();
        for s in states.iter_mut() {
            let name = s.name.clone();
            for (a, w) in [(&mut s.entry, "entry"), (&mut s.during, "during"), (&mut s.exit, "exit")] {
                *a = check_code(a, format!("the {w} action of state `{name}`"))?;
            }
        }
        let mut trans = Vec::new();
        let mut n_every = 0;
        for (j, t) in transitions.iter().enumerate() {
            let what = format!("transition {} ({} → {})", j + 1, t.from, t.to);
            let event = match t.event.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                Some(nm) => {
                    let k = events.iter().position(|ev| ev.name == nm).ok_or_else(|| e(format!("{what}: no event named `{nm}`")))?;
                    if events[k].scope == EventScope::Output {
                        return Err(e(format!("{what}: `{nm}` is an output event, which the chart sends but does not receive")));
                    }
                    Some(k)
                }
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
            let action = check_code(t.action.as_deref().unwrap_or(""), format!("the action of {what}"))?;
            let slot = t.every.map(|_| {
                n_every += 1;
                n_every - 1
            });
            let (from, to) = (state_ix(&t.from)?, state_ix(&t.to)?);
            // closest common parent: the deepest proper ancestor of both
            let af = ancestors(from);
            let at = ancestors(to);
            let lca = *af[1..].iter().find(|a| at[1..].contains(a)).expect("the top is a common ancestor");
            let exit = af[af.iter().position(|&a| parent_of(&parent, a, root) == lca).unwrap()];
            let ti = at.iter().position(|&a| parent_of(&parent, a, root) == lca).unwrap();
            let path: Vec<usize> = at[..=ti].iter().rev().copied().collect();
            if par[lca] && exit != path[0] {
                return Err(e(format!("{what} goes between parallel states, which are active together")));
            }
            let internal = t.every.is_some() && from == to;
            trans.push(Tr { from, to, event, after: t.after, every: t.every, slot, guard, action, exit, path, internal });
        }
        let in_events: Vec<usize> = (0..events.len()).filter(|&j| events[j].scope == EventScope::Input).collect();
        let out_events: Vec<usize> = (0..events.len()).filter(|&j| events[j].scope == EventScope::Output).collect();
        let mut triggers = Vec::new();
        if exact {
            for (port, &j) in in_events.iter().enumerate() {
                if let Some(dir) = events[j].trigger.edge() {
                    triggers.push(Trigger::Event { port, dir });
                }
            }
            for (j, t) in trans.iter().enumerate() {
                if t.event.is_none() {
                    if t.guard.is_some() {
                        triggers.push(Trigger::Guard(j));
                    }
                    if t.after.is_some() || t.every.is_some() {
                        triggers.push(Trigger::Timer(j));
                    }
                }
            }
        }
        Ok(ChartInfo {
            inputs: inputs.to_vec(),
            outputs: outputs.to_vec(),
            vars: variables.iter().map(|(k, v)| (k.clone(), *v)).collect(),
            params: params.iter().map(|(k, v)| (k.clone(), *v)).collect(),
            events: events.to_vec(),
            in_events,
            out_events,
            sendable,
            history: states.iter().map(|s| s.history).collect(),
            states,
            parent,
            children,
            parallel: par,
            initial: init,
            trans,
            n_every,
            state_output,
            exact,
            triggers,
        })
    }

    pub fn root(&self) -> usize {
        self.states.len()
    }
    /// Values per copy of the chart state.
    pub fn size(&self) -> usize {
        self.off_sent(self.out_events.len())
    }
    pub fn off_active(&self, k: usize) -> usize {
        1 + k
    }
    pub fn off_tin(&self, k: usize) -> usize {
        1 + self.states.len() + k
    }
    /// History slot of state `c` (or of the top, `root()`).
    pub fn off_hist(&self, c: usize) -> usize {
        1 + 2 * self.states.len() + c
    }
    pub fn off_counter(&self, j: usize) -> usize {
        2 + 3 * self.states.len() + j
    }
    pub fn off_var(&self, j: usize) -> usize {
        self.off_counter(self.n_every) + j
    }
    pub fn off_out(&self, j: usize) -> usize {
        self.off_var(self.vars.len()) + j
    }
    /// Previous value of input event `j` (index among the input events).
    pub fn off_prev(&self, j: usize) -> usize {
        self.off_out(self.outputs.len()) + j
    }
    /// Count of output event `j` (index among the output events).
    pub fn off_sent(&self, j: usize) -> usize {
        self.off_prev(self.in_events.len()) + j
    }

    /// Initial discrete state (committed and pending copies).
    pub fn initial_xd(&self) -> Vec<f64> {
        let mut s = vec![0.0; self.size()];
        for c in 0..=self.root() {
            s[self.off_hist(c)] = -1.0;
        }
        for (j, (_, v)) in self.vars.iter().enumerate() {
            s[self.off_var(j)] = *v;
        }
        for j in 0..self.in_events.len() {
            s[self.off_prev(j)] = f64::NAN;
        }
        let mut both = s.clone();
        both.extend(s);
        both
    }

    /// Is state k active in chart state `st`?
    pub fn is_active(&self, st: &[f64], k: usize) -> bool {
        k == self.root() || st[self.off_active(k)] != 0.0
    }
    /// The active states, in `states` order.
    pub fn active_states(&self, st: &[f64]) -> Vec<usize> {
        (0..self.states.len()).filter(|&k| st[self.off_active(k)] != 0.0).collect()
    }
    /// The number of the state shown by the state output: 1-based, the innermost active
    /// state, taking the first of parallel states; 0 before the first execution.
    pub fn state_number(&self, st: &[f64]) -> f64 {
        if st[0] == 0.0 {
            return 0.0;
        }
        let mut c = self.root();
        loop {
            let kids = &self.children[c];
            let next = if self.parallel[c] { kids.first().copied() } else { kids.iter().copied().find(|&k| self.is_active(st, k)) };
            match next {
                Some(k) => c = k,
                None => break,
            }
        }
        if c == self.root() { 0.0 } else { (c + 1) as f64 }
    }
    /// Values of the output ports: the outputs, the output event counts, the state number.
    pub fn port_values(&self, st: &[f64]) -> Vec<f64> {
        let mut v: Vec<f64> = (0..self.outputs.len()).map(|j| st[self.off_out(j)]).collect();
        v.extend((0..self.out_events.len()).map(|j| st[self.off_sent(j)]));
        if self.state_output {
            v.push(self.state_number(st));
        }
        v
    }

    /// Variables of the actions, in the order of the action functions' arguments.
    fn arg_names(&self) -> Vec<String> {
        self.inputs
            .iter()
            .cloned()
            .chain(self.writable())
            .chain(self.params.iter().map(|(n, _)| n.clone()))
            .chain(["t".to_string()])
            .collect()
    }
    /// What actions can change: the outputs, the variables and the sent-event counters.
    fn writable(&self) -> Vec<String> {
        self.outputs
            .iter()
            .cloned()
            .chain(self.vars.iter().map(|(n, _)| n.clone()))
            .chain(self.sendable.iter().map(|&j| sent_var(&self.events[j].name)))
            .collect()
    }

    /// Value of trigger `n` of an exact chart: `st` is the committed chart state, `ins` the
    /// data inputs and `evs` the input event signals. Guards give ±1.
    #[allow(clippy::too_many_arguments)]
    pub fn trigger_value(&self, n: usize, fns: &ChartFns, host: &mut Host, st: &[f64], ins: &[f64], evs: &[f64], t: f64) -> f64 {
        match self.triggers[n] {
            Trigger::Event { port, .. } => evs[port],
            Trigger::Guard(j) => {
                let tr = &self.trans[j];
                if st[0] == 0.0 || !self.is_active(st, tr.from) {
                    return -1.0;
                }
                let sent = vec![0.0; self.events.len()];
                let Some(g) = &fns.guard[j] else { return -1.0 };
                match host.call(g, action_args(self, st, &sent, ins, t), 1) {
                    Ok(v) => match script::elements(&v[0], 1, "guard") {
                        Ok(x) if x[0] != 0.0 && !x[0].is_nan() => 1.0,
                        _ => -1.0,
                    },
                    Err(_) => -1.0,
                }
            }
            Trigger::Timer(j) => {
                let tr = &self.trans[j];
                if st[0] == 0.0 || !self.is_active(st, tr.from) {
                    return -1.0;
                }
                let t0 = st[self.off_tin(tr.from)];
                match (tr.every, tr.slot) {
                    (Some(p), Some(slot)) => t - (t0 + (st[self.off_counter(slot)] + 1.0) * p),
                    _ => t - (t0 + tr.after.unwrap_or(0.0)),
                }
            }
        }
    }

    /// The zero-crossing rule of trigger n: an edge direction, or `None` for a time.
    pub fn trigger_rule(&self, n: usize) -> Option<Reset> {
        match self.triggers[n] {
            Trigger::Event { dir, .. } => Some(dir),
            Trigger::Guard(_) => Some(Reset::Rising),
            Trigger::Timer(_) => None,
        }
    }
}

fn parent_of(parent: &[usize], k: usize, root: usize) -> usize {
    if k == root { usize::MAX } else { parent[k] }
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
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let outs = info.writable();
        let outs: Vec<&str> = outs.iter().map(String::as_str).collect();
        let mut act = |code: &str| -> Result<Option<String>, String> {
            if code.trim().is_empty() {
                return Ok(None);
            }
            // a function needs an output even when the chart has none
            let (outs, body) = if outs.is_empty() { (vec!["nm__none"], format!("nm__none = 0;\n{code}")) } else { (outs.clone(), code.to_string()) };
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

fn action_args(info: &ChartInfo, st: &[f64], sent: &[f64], ins: &[f64], t: f64) -> Vec<Value> {
    let mut args: Vec<Value> = ins.iter().map(|v| Value::scalar(*v)).collect();
    args.extend((0..info.outputs.len()).map(|j| Value::scalar(st[info.off_out(j)])));
    args.extend((0..info.vars.len()).map(|j| Value::scalar(st[info.off_var(j)])));
    args.extend(info.sendable.iter().map(|&j| Value::scalar(sent[j])));
    args.extend(info.params.iter().map(|(_, v)| Value::scalar(*v)));
    args.push(Value::scalar(t));
    args
}

/// One pass of a chart execution.
struct Exec<'a> {
    info: &'a ChartInfo,
    fns: &'a ChartFns,
    host: &'a mut Host,
    st: &'a mut [f64],
    ins: &'a [f64],
    t: f64,
    present: Vec<bool>,
    /// Events sent during this pass, by event index.
    sent: Vec<f64>,
}

impl Exec<'_> {
    /// Run an action (if there is one): it updates the outputs, variables and sent events.
    fn act(&mut self, name: &Option<String>) -> Result<(), String> {
        let Some(name) = name else { return Ok(()) };
        let info = self.info;
        let n = info.outputs.len() + info.vars.len() + info.sendable.len();
        let out = self.host.call(name, action_args(info, self.st, &self.sent, self.ins, self.t), n)?;
        for j in 0..info.outputs.len() {
            self.st[info.off_out(j)] = script::elements(&out[j], 1, &format!("output `{}`", info.outputs[j]))?[0];
        }
        let no = info.outputs.len();
        for j in 0..info.vars.len() {
            self.st[info.off_var(j)] = script::elements(&out[no + j], 1, &format!("variable `{}`", info.vars[j].0))?[0];
        }
        let nv = no + info.vars.len();
        for (m, &j) in info.sendable.iter().enumerate() {
            self.sent[j] = script::elements(&out[nv + m], 1, "send")?[0];
        }
        Ok(())
    }
    fn active(&self, k: usize) -> bool {
        self.info.is_active(self.st, k)
    }
    fn step(&mut self) -> Result<(), String> {
        let root = self.info.root();
        if self.st[0] == 0.0 {
            self.st[0] = 1.0;
            return self.enter_children(root, false);
        }
        self.exec_container(root)
    }
    fn exec_container(&mut self, c: usize) -> Result<(), String> {
        let info = self.info;
        if info.parallel[c] {
            for &k in &info.children[c] {
                if !self.active(c) {
                    break;
                }
                if self.active(k) {
                    self.exec_state(k)?;
                }
            }
            Ok(())
        } else {
            match info.children[c].iter().copied().find(|&k| self.active(k)) {
                Some(k) => self.exec_state(k),
                None => Ok(()),
            }
        }
    }
    fn exec_state(&mut self, s: usize) -> Result<(), String> {
        let info = self.info;
        for (j, tr) in info.trans.iter().enumerate() {
            if tr.from == s && self.enabled(j)? {
                return self.fire(j);
            }
        }
        self.act(&self.fns.during[s])?;
        self.exec_container(s)
    }
    fn enabled(&mut self, j: usize) -> Result<bool, String> {
        let info = self.info;
        let tr = &info.trans[j];
        let tin = self.t - self.st[info.off_tin(tr.from)];
        let eps = time_eps(self.t);
        if tr.event.is_some_and(|ev| !self.present[ev]) || tr.after.is_some_and(|a| tin < a - eps) {
            return Ok(false);
        }
        if let (Some(p), Some(slot)) = (tr.every, tr.slot) {
            if tin < (self.st[info.off_counter(slot)] + 1.0) * p - eps {
                return Ok(false);
            }
        }
        if let Some(g) = &self.fns.guard[j] {
            let v = self.host.call(g, action_args(info, self.st, &self.sent, self.ins, self.t), 1)?;
            let ok = script::elements(&v[0], 1, &format!("the guard of transition {}", j + 1))?[0];
            if ok == 0.0 || ok.is_nan() {
                return Ok(false);
            }
        }
        Ok(true)
    }
    fn fire(&mut self, j: usize) -> Result<(), String> {
        let info = self.info;
        let tr = &info.trans[j];
        if tr.internal {
            self.st[info.off_counter(tr.slot.unwrap())] += 1.0;
            return self.act(&self.fns.action[j]);
        }
        self.exit_state(tr.exit)?;
        self.act(&self.fns.action[j])?;
        self.enter_path(&tr.path, 0)
    }
    fn exit_state(&mut self, s: usize) -> Result<(), String> {
        let info = self.info;
        if !self.active(s) {
            return Ok(());
        }
        if info.parallel[s] {
            for &k in info.children[s].iter().rev() {
                self.exit_state(k)?;
            }
        } else if let Some(k) = info.children[s].iter().copied().find(|&k| self.active(k)) {
            self.exit_state(k)?;
        }
        self.act(&self.fns.exit[s])?;
        self.st[info.off_active(s)] = 0.0;
        self.st[info.off_hist(info.parent[s])] = s as f64;
        Ok(())
    }
    fn enter_self(&mut self, s: usize) -> Result<(), String> {
        let info = self.info;
        self.st[info.off_active(s)] = 1.0;
        self.st[info.off_tin(s)] = self.t;
        for tr in &info.trans {
            if let (true, Some(slot)) = (tr.from == s, tr.slot) {
                self.st[info.off_counter(slot)] = 0.0;
            }
        }
        self.act(&self.fns.entry[s])
    }
    fn enter_path(&mut self, path: &[usize], i: usize) -> Result<(), String> {
        let info = self.info;
        let n = path[i];
        self.enter_self(n)?;
        if i + 1 < path.len() {
            let next = path[i + 1];
            if info.parallel[n] {
                for &k in &info.children[n] {
                    if k == next { self.enter_path(path, i + 1)? } else { self.enter_default(k, false)? }
                }
                Ok(())
            } else {
                self.enter_path(path, i + 1)
            }
        } else {
            self.enter_children(n, false)
        }
    }
    fn enter_default(&mut self, s: usize, deep: bool) -> Result<(), String> {
        self.enter_self(s)?;
        self.enter_children(s, deep)
    }
    /// Enter the default substates of `c` (or the remembered ones, with history).
    fn enter_children(&mut self, c: usize, deep: bool) -> Result<(), String> {
        let info = self.info;
        if info.children[c].is_empty() {
            return Ok(());
        }
        let hist = if c == info.root() { None } else { info.history[c] };
        let deeper = deep || hist == Some(History::Deep);
        if info.parallel[c] {
            for &k in &info.children[c] {
                self.enter_default(k, deeper)?;
            }
            return Ok(());
        }
        let h = self.st[info.off_hist(c)];
        let child = if (deep || hist.is_some()) && h >= 0.0 { h as usize } else { info.initial[c] };
        self.enter_default(child, deeper)
    }
}

/// One execution of a chart at time t: `st` holds the chart state (one copy), `ins` the
/// data inputs, `evs` the input event signals and `fired` (exact charts) which edge input
/// events the solver located at this instant.
#[allow(clippy::too_many_arguments)]
pub fn execute(info: &ChartInfo, fns: &ChartFns, host: &mut Host, st: &mut [f64], ins: &[f64], evs: &[f64], fired: &[bool], t: f64) -> Result<(), String> {
    let mut present = vec![false; info.events.len()];
    let mut queue: VecDeque<usize> = VecDeque::new();
    for (j, &e) in info.in_events.iter().enumerate() {
        let prev = st[info.off_prev(j)];
        match info.events[e].trigger.edge() {
            None => {
                let n = if prev.is_nan() { 0.0 } else { (evs[j] - prev).round().max(0.0) };
                if n >= 1.0 {
                    present[e] = true;
                    for _ in 1..(n as usize).min(MAX_EVENTS + 1) {
                        queue.push_back(e);
                    }
                }
            }
            Some(dir) => {
                present[e] = if info.exact { fired.get(j).copied().unwrap_or(false) } else { !prev.is_nan() && crate::engine::crossed(prev, evs[j], dir) };
            }
        }
        st[info.off_prev(j)] = evs[j];
    }
    let mut x = Exec { info, fns, host, st, ins, t, present, sent: vec![0.0; info.events.len()] };
    let mut passes = 0;
    loop {
        x.sent.iter_mut().for_each(|v| *v = 0.0);
        x.step()?;
        for &e in &info.sendable {
            let n = x.sent[e].round().max(0.0) as usize;
            match info.events[e].scope {
                EventScope::Local => queue.extend(std::iter::repeat_n(e, n.min(MAX_EVENTS + 1))),
                _ => {
                    let j = info.out_events.iter().position(|&o| o == e).unwrap();
                    x.st[info.off_sent(j)] += n as f64;
                }
            }
        }
        let Some(e) = queue.pop_front() else { return Ok(()) };
        passes += 1;
        if passes > MAX_EVENTS {
            return Err(format!("more than {MAX_EVENTS} events in one execution — do the actions send events in a loop?"));
        }
        x.present.iter_mut().for_each(|p| *p = false);
        x.present[e] = true;
    }
}

/// C generation of a chart.
struct Emit<'a> {
    info: &'a ChartInfo,
    id: &'a str,
    known: HashSet<String>,
    /// Offset of the pending copy in `XD`.
    p: usize,
}

impl Emit<'_> {
    fn active(&self, k: usize) -> String {
        format!("XD[{}]", self.p + self.info.off_active(k))
    }
    fn action(&self, code: &str, what: &str, ind: usize, s: &mut String) -> Result<(), String> {
        if code.trim().is_empty() {
            return Ok(());
        }
        let stmts = script::parse(code, what)?;
        let pad = "    ".repeat(ind);
        let _ = writeln!(s, "{pad}{{  /* {what} */");
        CTranslator { known: &self.known, what: &format!("{}: {what}", self.id) }.block(&stmts, ind + 1, s)?;
        let _ = writeln!(s, "{pad}}}");
        Ok(())
    }
    fn name(&self, k: usize) -> &str {
        &self.info.states[k].name
    }
    fn exec_container(&self, c: usize, ind: usize, s: &mut String) -> Result<(), String> {
        let info = self.info;
        let pad = "    ".repeat(ind);
        let kids = &info.children[c];
        if kids.is_empty() {
            return Ok(());
        }
        if info.parallel[c] {
            for &k in kids {
                let cond = if c == info.root() { format!("{} != 0.0", self.active(k)) } else { format!("{} != 0.0 && {} != 0.0", self.active(c), self.active(k)) };
                let _ = writeln!(s, "{pad}if ({cond}) {{  /* {} */", self.name(k));
                self.exec_state(k, ind + 1, s)?;
                let _ = writeln!(s, "{pad}}}");
            }
        } else {
            let a = format!("a{c}");
            let pick: String = kids.iter().map(|&k| format!("{} != 0.0 ? {k} : ", self.active(k))).collect();
            let _ = writeln!(s, "{pad}{{\n{pad}    const int {a} = {pick}-1;");
            for &k in kids {
                let _ = writeln!(s, "{pad}    if ({a} == {k}) {{  /* {} */", self.name(k));
                self.exec_state(k, ind + 2, s)?;
                let _ = writeln!(s, "{pad}    }}");
            }
            let _ = writeln!(s, "{pad}}}");
        }
        Ok(())
    }
    fn exec_state(&self, st: usize, ind: usize, s: &mut String) -> Result<(), String> {
        let info = self.info;
        let p = self.p;
        let pad = "    ".repeat(ind);
        let done = format!("d{st}");
        let _ = writeln!(s, "{pad}int {done} = 0;\n{pad}(void){done};");
        let tr = CTranslator { known: &self.known, what: self.id };
        for (j, t) in info.trans.iter().enumerate() {
            if t.from != st {
                continue;
            }
            let mut conds = vec![format!("!{done}")];
            if let Some(ev) = t.event {
                conds.push(format!("e_{}", info.events[ev].name));
            }
            let tin = format!("(t - XD[{}])", p + info.off_tin(st));
            if let Some(a) = t.after {
                conds.push(format!("{tin} >= {} - eps", crate::codegen::c_num(a)));
            }
            if let (Some(pd), Some(slot)) = (t.every, t.slot) {
                conds.push(format!("{tin} >= (XD[{}] + 1.0) * {} - eps", p + info.off_counter(slot), crate::codegen::c_num(pd)));
            }
            let what = format!("transition {} ({} -> {})", j + 1, self.name(t.from), self.name(t.to));
            if let Some(g) = &t.guard {
                let stmts = script::parse(g, "guard")?;
                let numera_core::ast::StmtKind::Expr(e) = &stmts[0].kind else { unreachable!("checked by ChartInfo::new") };
                let ge = tr.expr(e, &self.known).map_err(|m| format!("{m} (guard of {what})"))?;
                conds.push(format!("(nm_g = ({ge}), nm_g == nm_g && nm_g != 0.0)"));
            }
            let _ = writeln!(s, "{pad}if ({}) {{  /* {what} */", conds.join(" && "));
            let pad2 = "    ".repeat(ind + 1);
            let _ = writeln!(s, "{pad2}{done} = 1;");
            if t.internal {
                let _ = writeln!(s, "{pad2}XD[{}] += 1.0;", p + info.off_counter(t.slot.unwrap()));
                self.action(&t.action, &format!("action of {what}"), ind + 1, s)?;
            } else {
                self.exit_state(t.exit, ind + 1, s)?;
                self.action(&t.action, &format!("action of {what}"), ind + 1, s)?;
                self.enter_path(&t.path, 0, ind + 1, s)?;
            }
            let _ = writeln!(s, "{pad}}}");
        }
        let _ = writeln!(s, "{pad}if (!{done}) {{");
        self.action(&info.states[st].during, &format!("during of {}", self.name(st)), ind + 1, s)?;
        self.exec_container(st, ind + 1, s)?;
        let _ = writeln!(s, "{pad}}}");
        Ok(())
    }
    fn exit_state(&self, st: usize, ind: usize, s: &mut String) -> Result<(), String> {
        let info = self.info;
        let pad = "    ".repeat(ind);
        let _ = writeln!(s, "{pad}if ({} != 0.0) {{  /* exit {} */", self.active(st), self.name(st));
        let kids: Vec<usize> = if info.parallel[st] { info.children[st].iter().rev().copied().collect() } else { info.children[st].clone() };
        for k in kids {
            self.exit_state(k, ind + 1, s)?;
        }
        self.action(&info.states[st].exit, &format!("exit of {}", self.name(st)), ind + 1, s)?;
        let _ = writeln!(s, "{pad}    {} = 0.0; XD[{}] = {st}.0;", self.active(st), self.p + info.off_hist(info.parent[st]));
        let _ = writeln!(s, "{pad}}}");
        Ok(())
    }
    fn enter_self(&self, st: usize, ind: usize, s: &mut String) -> Result<(), String> {
        let info = self.info;
        let pad = "    ".repeat(ind);
        let _ = writeln!(s, "{pad}{} = 1.0; XD[{}] = t;  /* enter {} */", self.active(st), self.p + info.off_tin(st), self.name(st));
        for t in &info.trans {
            if let (true, Some(slot)) = (t.from == st, t.slot) {
                let _ = writeln!(s, "{pad}XD[{}] = 0.0;", self.p + info.off_counter(slot));
            }
        }
        self.action(&info.states[st].entry, &format!("entry of {}", self.name(st)), ind, s)
    }
    fn enter_path(&self, path: &[usize], i: usize, ind: usize, s: &mut String) -> Result<(), String> {
        let info = self.info;
        let n = path[i];
        self.enter_self(n, ind, s)?;
        if i + 1 < path.len() {
            let next = path[i + 1];
            if info.parallel[n] {
                for &k in &info.children[n] {
                    if k == next { self.enter_path(path, i + 1, ind, s)? } else { self.enter_default(k, false, ind, s)? }
                }
                Ok(())
            } else {
                self.enter_path(path, i + 1, ind, s)
            }
        } else {
            self.enter_children(n, false, ind, s)
        }
    }
    fn enter_default(&self, st: usize, deep: bool, ind: usize, s: &mut String) -> Result<(), String> {
        self.enter_self(st, ind, s)?;
        self.enter_children(st, deep, ind, s)
    }
    fn enter_children(&self, c: usize, deep: bool, ind: usize, s: &mut String) -> Result<(), String> {
        let info = self.info;
        let kids = &info.children[c];
        if kids.is_empty() {
            return Ok(());
        }
        let hist = if c == info.root() { None } else { info.history[c] };
        let deeper = deep || hist == Some(History::Deep);
        if info.parallel[c] {
            for &k in kids {
                self.enter_default(k, deeper, ind, s)?;
            }
            return Ok(());
        }
        if !(deep || hist.is_some()) {
            return self.enter_default(info.initial[c], deeper, ind, s);
        }
        let pad = "    ".repeat(ind);
        let h = format!("XD[{}]", self.p + info.off_hist(c));
        for (n, &k) in kids.iter().enumerate() {
            let _ = writeln!(s, "{pad}{}if ({h} == {k}.0) {{", if n == 0 { "" } else { "else " });
            self.enter_default(k, deeper, ind + 1, s)?;
            let _ = writeln!(s, "{pad}}}");
        }
        let _ = writeln!(s, "{pad}else {{");
        self.enter_default(info.initial[c], deeper, ind + 1, s)?;
        let _ = writeln!(s, "{pad}}}");
        Ok(())
    }
    fn state_number(&self, c: usize, ind: usize, s: &mut String) {
        let info = self.info;
        let pad = "    ".repeat(ind);
        if c != info.root() {
            let _ = writeln!(s, "{pad}nm_sn = {}.0;", c + 1);
        }
        let kids = &info.children[c];
        if info.parallel[c] {
            if let Some(&k) = kids.first() {
                self.state_number(k, ind, s);
            }
        } else {
            for &k in kids {
                let _ = writeln!(s, "{pad}if ({} != 0.0) {{", self.active(k));
                self.state_number(k, ind + 1, s);
                let _ = writeln!(s, "{pad}}}");
            }
        }
    }
}

/// C for one chart execution. `base` is the offset of the chart state in `XD` (the
/// committed copy; the pending copy follows), `ins`/`evs` the C expressions of the data
/// inputs and input events, `fired` (exact charts) the C expression of whether input event
/// j was located at this instant, and `outs` where the held outputs go (`H[...]`).
#[allow(clippy::too_many_arguments)]
pub fn emit_c(info: &ChartInfo, id: &str, base: usize, ins: &[String], evs: &[String], fired: &dyn Fn(usize) -> String, outs: &[String], indent: usize) -> Result<String, String> {
    let pad = "    ".repeat(indent);
    let n = info.size();
    let p = base + n; // pending copy
    let mut s = String::new();
    let known: HashSet<String> = info.arg_names().into_iter().filter(|n| n != "t").collect();
    let em = Emit { info, id, known: known.clone(), p };
    let _ = writeln!(s, "{pad}{{");
    let _ = writeln!(s, "{pad}    int j, nm_pass, nm_q[{MAX_EVENTS}], nm_qh = 0, nm_qn = 0;");
    let _ = writeln!(s, "{pad}    real_t nm_g = 0.0, nm_sn = 0.0;");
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
    for &j in &info.sendable {
        let _ = writeln!(s, "{pad}    real_t v_{} = 0.0;", sent_var(&info.events[j].name));
    }
    for (name, v) in &info.params {
        let _ = writeln!(s, "{pad}    const real_t v_{name} = {};", crate::codegen::c_num(*v));
    }
    for ev in &info.events {
        let _ = writeln!(s, "{pad}    int e_{} = 0;", ev.name);
    }
    let push = |ev: usize, pad: &str| format!("{pad}if (nm_qn < {MAX_EVENTS}) {{ nm_q[(nm_qh + nm_qn) % {MAX_EVENTS}] = {ev}; ++nm_qn; }}");
    for (j, &e) in info.in_events.iter().enumerate() {
        let ev = &info.events[e];
        let prev = format!("XD[{}]", p + info.off_prev(j));
        match ev.trigger.edge() {
            Some(dir) => {
                let c = if info.exact { fired(j) } else { format!("!isnan({prev}) && {}", crate::codegen::c_fired(dir, &prev, &evs[j])) };
                let _ = writeln!(s, "{pad}    e_{} = {c};", ev.name);
            }
            None => {
                let _ = writeln!(s, "{pad}    if (!isnan({prev})) {{");
                let _ = writeln!(s, "{pad}        int m = (int)floor({} - {prev} + 0.5);", evs[j]);
                let _ = writeln!(s, "{pad}        if (m >= 1) e_{} = 1;", ev.name);
                let _ = writeln!(s, "{pad}        for (; m > 1; --m) {{\n{}\n{pad}        }}", push(e, &format!("{pad}            ")));
                let _ = writeln!(s, "{pad}    }}");
            }
        }
        let _ = writeln!(s, "{pad}    {prev} = {};", evs[j]);
    }
    let _ = writeln!(s, "{pad}    const real_t eps = 1e-9 * (1.0 + fabs(t));");
    let voids: String = known
        .iter()
        .map(|n| format!("(void)v_{n}; "))
        .chain(info.events.iter().map(|e| format!("(void)e_{}; ", e.name)))
        .collect();
    let _ = writeln!(s, "{pad}    (void)eps; (void)nm_g; (void)nm_sn; (void)nm_q; (void)nm_qh; {voids}");
    let _ = writeln!(s, "{pad}    for (nm_pass = 0; ; ++nm_pass) {{");
    let ind = indent + 2;
    let pad2 = "    ".repeat(ind);
    let _ = writeln!(s, "{pad2}if (XD[{p}] == 0.0) {{");
    let _ = writeln!(s, "{pad2}    XD[{p}] = 1.0;");
    em.enter_children(info.root(), false, ind + 1, &mut s)?;
    let _ = writeln!(s, "{pad2}}} else {{");
    em.exec_container(info.root(), ind + 1, &mut s)?;
    let _ = writeln!(s, "{pad2}}}");
    // events sent in this pass
    for &e in &info.sendable {
        let v = format!("v_{}", sent_var(&info.events[e].name));
        if info.events[e].scope == EventScope::Local {
            let _ = writeln!(s, "{pad2}{{ int m; for (m = (int)floor({v} + 0.5); m > 0; --m) {{ {} }} }}", push(e, "").trim());
        } else {
            let j = info.out_events.iter().position(|&o| o == e).unwrap();
            let _ = writeln!(s, "{pad2}XD[{}] += floor({v} + 0.5);", p + info.off_sent(j));
        }
        let _ = writeln!(s, "{pad2}{v} = 0.0;");
    }
    let _ = writeln!(s, "{pad2}if (nm_qn == 0 || nm_pass >= {MAX_EVENTS}) break;");
    let _ = writeln!(s, "{pad2}{{");
    let _ = writeln!(s, "{pad2}    const int ev = nm_q[nm_qh];");
    let _ = writeln!(s, "{pad2}    nm_qh = (nm_qh + 1) % {MAX_EVENTS}; --nm_qn;");
    for (k, ev) in info.events.iter().enumerate() {
        let _ = writeln!(s, "{pad2}    e_{} = ev == {k};", ev.name);
    }
    let _ = writeln!(s, "{pad2}    (void)ev;\n{pad2}}}");
    let _ = writeln!(s, "{pad}    }}");
    for (j, name) in info.outputs.iter().enumerate() {
        let _ = writeln!(s, "{pad}    XD[{}] = v_{name};", p + info.off_out(j));
    }
    for (j, (name, _)) in info.vars.iter().enumerate() {
        let _ = writeln!(s, "{pad}    XD[{}] = v_{name};", p + info.off_var(j));
    }
    if info.state_output {
        let _ = writeln!(s, "{pad}    if (XD[{p}] != 0.0) {{");
        em.state_number(info.root(), indent + 2, &mut s);
        let _ = writeln!(s, "{pad}    }}");
    }
    let no = info.outputs.len();
    let ne = info.out_events.len();
    for (j, o) in outs.iter().enumerate() {
        if j < no {
            let _ = writeln!(s, "{pad}    {o} = XD[{}];", p + info.off_out(j));
        } else if j < no + ne {
            let _ = writeln!(s, "{pad}    {o} = XD[{}];", p + info.off_sent(j - no));
        } else {
            let _ = writeln!(s, "{pad}    {o} = nm_sn;");
        }
    }
    let _ = writeln!(s, "{pad}}}");
    Ok(s)
}

/// C that sets `z[n]` to the value of each trigger of an exact chart, from the committed
/// chart state at `base`, the data inputs `ins` and the event signals `evs`.
pub fn emit_c_triggers(info: &ChartInfo, id: &str, base: usize, ins: &[String], evs: &[String], z: &str, indent: usize) -> Result<String, String> {
    let pad = "    ".repeat(indent);
    let mut s = String::new();
    let known: HashSet<String> = info.arg_names().into_iter().filter(|n| n != "t").collect();
    let tr = CTranslator { known: &known, what: id };
    let _ = writeln!(s, "{pad}{{");
    for (j, name) in info.inputs.iter().enumerate() {
        let _ = writeln!(s, "{pad}    const real_t v_{name} = {};", ins[j]);
    }
    for (j, name) in info.outputs.iter().enumerate() {
        let _ = writeln!(s, "{pad}    const real_t v_{name} = XD[{}];", base + info.off_out(j));
    }
    for (j, (name, _)) in info.vars.iter().enumerate() {
        let _ = writeln!(s, "{pad}    const real_t v_{name} = XD[{}];", base + info.off_var(j));
    }
    for &j in &info.sendable {
        let _ = writeln!(s, "{pad}    const real_t v_{} = 0.0;", sent_var(&info.events[j].name));
    }
    for (name, v) in &info.params {
        let _ = writeln!(s, "{pad}    const real_t v_{name} = {};", crate::codegen::c_num(*v));
    }
    let voids: String = known.iter().map(|n| format!("(void)v_{n}; ")).collect();
    let _ = writeln!(s, "{pad}    real_t nm_g = 0.0;\n{pad}    (void)nm_g; {voids}");
    let on = |k: usize| format!("XD[{base}] != 0.0 && XD[{}] != 0.0", base + info.off_active(k));
    for (n, trig) in info.triggers.iter().enumerate() {
        let v = match *trig {
            Trigger::Event { port, .. } => evs[port].clone(),
            Trigger::Guard(j) => {
                let t = &info.trans[j];
                let stmts = script::parse(t.guard.as_deref().unwrap_or("0"), "guard")?;
                let numera_core::ast::StmtKind::Expr(e) = &stmts[0].kind else { unreachable!("checked by ChartInfo::new") };
                let ge = tr.expr(e, &known)?;
                format!("({}) ? ((nm_g = ({ge}), nm_g == nm_g && nm_g != 0.0) ? 1.0 : -1.0) : -1.0", on(t.from))
            }
            Trigger::Timer(j) => {
                let t = &info.trans[j];
                let t0 = format!("XD[{}]", base + info.off_tin(t.from));
                let at = match (t.every, t.slot) {
                    (Some(pd), Some(slot)) => format!("{t0} + (XD[{}] + 1.0) * {}", base + info.off_counter(slot), crate::codegen::c_num(pd)),
                    _ => format!("{t0} + {}", crate::codegen::c_num(t.after.unwrap_or(0.0))),
                };
                format!("({}) ? t - ({at}) : -1.0", on(t.from))
            }
        };
        let _ = writeln!(s, "{pad}    {z}[{n}] = {v};");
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
