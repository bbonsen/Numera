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
//!      `after` seconds, if given, and for less than `before` seconds, if given; for `every`,
//!      another period has passed since the state was entered (or the transition last fired);
//!      and its `guard`, if any, is nonzero.
//!    * The first enabled transition fires: the states it leaves are exited (innermost first,
//!      running `exit` actions), its `action` runs, and the target is entered (outermost first,
//!      running `entry` actions, then down to the default substates, or to the remembered ones
//!      with a history junction). A transition leaves the source and enters the target below
//!      their closest common parent, so a self-transition exits and re-enters its state. A
//!      self-transition with `every` is internal: only its action runs. A transition between
//!      two parallel states (or states inside them) leaves their parallel parent and enters
//!      it again, as in SCXML: all its substates are exited (the last listed first), the
//!      action runs, and the parent is entered with the target's region on the way to the
//!      target and the other regions in their default states; between parallel top-level
//!      states, all top-level states are exited and entered so. The parallel substates not
//!      yet executed in this pass then do not execute.
//!    * If none fires, the state's `during` action runs and its active substates are executed
//!      (parallel ones in the order listed).
//! 3. Events sent with `send(name)`: a local event is processed after the current execution,
//!    in the same sample hit, as another execution in which only that event is present (in the
//!    order sent; at most 64 per hit). An output event adds one to its output port, which
//!    another chart reads with a `count` input event.
//!
//! *Junctions.* A transition may lead to a connective junction, and segments leave the
//! junction to states or further junctions. A transition from a state through junctions to
//! a state is one path: it is taken only when every segment on it is enabled (its guard is
//! true), and its actions run in order when it is taken. The paths leaving a state are tried
//! depth first, in the order the segments are listed, so a junction with the segments
//! `[x > 0]`, `[x < 0]` and an unguarded one is an if / elseif / else. Only the first segment
//! of a path (the one leaving the state) can have an event, `after`, `before` or `every`.
//!
//! *Graphical functions* are flow graphs of junctions inside a chart that compute outputs
//! from inputs; actions and guards call them by name (see [`crate::model::ChartFunction`]).
//!
//! *Vector data.* Inputs and outputs with a width in `sizes`, and variables and parameters
//! with a vector value, are vectors: the code indexes them as `x(k)`.
//!
//! Actions and guards are Numera code over the chart's inputs, outputs, variables,
//! parameters and the time `t`. Outputs and variables keep their values between executions.
//! Like other discrete blocks, the outputs are computed at a hit and held until the next;
//! the new chart state is committed after the step, so every evaluation at the same hit
//! gives the same result.

use crate::model::{BlockKind, ChartEvent, ChartFunction, ChartJunction, ChartState, ChartTrigger, EventScope, FlowWhen, History, Reset, Transition, Vals};
use crate::script::{self, CFunc, CTranslator, Host};
use numera_core::Value;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::fmt::Write;

/// Most events sent within one execution of a chart.
pub const MAX_EVENTS: usize = 64;
/// Most junctions a graphical function passes in one call (a guard against endless loops).
pub const MAX_FN_STEPS: usize = 100_000;
/// Most paths through junctions from the states of one chart.
const MAX_PATHS: usize = 1000;

/// A transition from a state to a state (through junctions, a whole path), resolved to state
/// and event indices.
#[derive(Debug, Clone)]
pub struct Tr {
    pub from: usize,
    pub to: usize,
    pub event: Option<usize>,
    pub after: Option<f64>,
    /// Enabled only while its state has been active for less than this.
    pub before: Option<f64>,
    pub every: Option<f64>,
    /// With an event: taken only from the n-th time the event comes in the state.
    pub count: Option<u32>,
    /// Counter slot of an `every` or `count` transition.
    pub slot: Option<usize>,
    /// The guards of the segments, in order: all must be true.
    pub guards: Vec<String>,
    /// The actions of the segments, in order.
    pub action: String,
    /// The transition (or the path) for messages: `transition 2 (A → B)`.
    pub label: String,
    /// The state exited (the child of the common parent that contains `from`).
    pub exit: usize,
    /// The states entered, from the child of the common parent down to `to`.
    pub path: Vec<usize>,
    /// An internal `every` self-transition (only its action runs).
    pub internal: bool,
    /// The transition goes between parallel top-level states: it exits all top-level states
    /// and enters them again (`exit` and `path` then start below the top).
    pub whole: bool,
}

/// A default path into a state's substates through junctions: when its guards all hold, its
/// actions run and the substate `to` is entered.
#[derive(Debug, Clone)]
pub struct DefaultPath {
    /// The state whose substates it enters (`root()`: the top-level states).
    pub of: usize,
    pub to: usize,
    pub guards: Vec<String>,
    pub action: String,
    /// For messages: `the default path j1 → B`.
    pub label: String,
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
    /// The condition of `duration` n starts or stops holding while its state is active.
    Duration(usize),
}

/// A chart checked and laid out. Its discrete state is `size()` values (committed) followed
/// by as many (pending): a started flag, per state an active flag and the time it was
/// entered, per state and the top the last active substate (history), the `every` counters,
/// the variables, the outputs, the previous values of the input events and the counts of
/// the output events.
/// A graphical function, checked: `segs[j]` are the segments leaving junction j, as (guard,
/// action, target junction).
#[derive(Debug, Clone)]
pub struct GFn {
    pub name: String,
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
    /// Widths of the inputs and of the outputs (1: a scalar).
    pub in_w: Vec<usize>,
    pub out_w: Vec<usize>,
    pub junctions: Vec<String>,
    pub start: usize,
    pub segs: Vec<Vec<(Option<String>, String, usize)>>,
    /// The chart's inputs, outputs and variables the function reads (itself or through the
    /// functions it calls), in that order: hidden first arguments added to every call.
    pub reads: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct ChartInfo {
    pub inputs: Vec<String>,
    /// Width of each input.
    pub in_w: Vec<usize>,
    pub outputs: Vec<String>,
    /// Width of each output.
    pub out_w: Vec<usize>,
    pub vars: Vec<(String, Vec<f64>)>,
    pub params: Vec<(String, Vec<f64>)>,
    /// Graphical functions, in the order listed (each calls only those before it).
    pub funcs: Vec<GFn>,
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
    /// Default paths through junctions, for the states whose `initial` is a junction, in the
    /// order they are tried (the last one of each state has no guards).
    pub defaults: Vec<DefaultPath>,
    /// Counters of the `every` and `count` transitions.
    pub n_every: usize,
    /// Code run at each execution of a state before its transitions are tried: it updates
    /// the start times of the `duration(C)` in their guards (empty for most states).
    pub pre: Vec<String>,
    /// The `duration(C)` of the chart, in the order of their hidden variables: the state it
    /// measures in and C.
    pub durations: Vec<(usize, String)>,
    /// The flow chart of each state as Numera code (empty: none), run after its `during`
    /// action, or its entry or exit action ([`ChartInfo::flow_when`]).
    pub flows: Vec<String>,
    /// After which action each state's flow runs.
    pub flow_when: Vec<crate::model::FlowWhen>,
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

/// Name of graphical function `name` in rewritten code (made unique per chart when defined).
fn fn_var(name: &str) -> String {
    format!("nm__fn_{name}")
}

/// Hidden variables of the flows in states: the junction, the next one, the steps, the guard.
const FLOW_VARS: [&str; 4] = ["nm__fj", "nm__fk", "nm__fn", "nm__fg"];

/// The flow of a state as Numera code: `segs[j]` leave junction j as (guard, action, target).
/// It stops after MAX_FN_STEPS junctions (the simulator then reports it: [`flow_check`]).
fn flow_code(start: usize, segs: &[Vec<(Option<String>, String, usize)>]) -> String {
    let mut c = String::new();
    let _ = writeln!(c, "nm__fj = {}; nm__fn = 0;\nwhile nm__fj > 0 && nm__fn < {MAX_FN_STEPS}\n  nm__fn = nm__fn + 1;\n  nm__fk = 0;", start + 1);
    let mut first = true;
    for (j, ss) in segs.iter().enumerate().filter(|(_, ss)| !ss.is_empty()) {
        let _ = writeln!(c, "  {} nm__fj == {}", if first { "if" } else { "elseif" }, j + 1);
        first = false;
        for (g, a, to) in ss {
            let _ = writeln!(c, "    if nm__fk == 0\n      nm__fg = {};", g.as_deref().map_or("1".to_string(), |g| format!("({g})")));
            let _ = writeln!(c, "      if nm__fg == nm__fg && nm__fg ~= 0\n{a}\n        nm__fk = {};\n      end\n    end", to + 1);
        }
    }
    if !first {
        let _ = writeln!(c, "  end");
    }
    let _ = writeln!(c, "  nm__fj = nm__fk;\nend");
    c
}

/// Numera code, after a flow, that reports a flow that did not end.
fn flow_check(state: &str) -> String {
    format!("if nm__fj > 0\n  error('the flow of state `{state}` passed more than {MAX_FN_STEPS} junctions in one execution; does it loop forever?');\nend\n")
}

/// Name of the hidden variable of the n-th `duration(C)` in a chart: the time C became true,
/// `Inf` while it is false.
fn dur_var(n: usize) -> String {
    format!("nm__dur_{n}")
}

/// Replace every `duration(C)` in a guard or an action by the time C has held, `max(0, t - start)` with the
/// start in a hidden variable; the conditions C are pushed to `conds` (the chart's durations
/// before this guard are `first`, so the hidden name of `conds[k]` is `dur_var(first + k)`).
fn take_durations(code: &str, first: usize, conds: &mut Vec<String>, what: &str) -> Result<String, String> {
    let b: Vec<char> = code.chars().collect();
    let ident = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let mut out = String::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c == '%' {
            // a comment, to the end of the line
            while i < b.len() && b[i] != '\n' {
                out.push(b[i]);
                i += 1;
            }
            continue;
        }
        if c == '"' {
            out.push(c);
            i += 1;
            while i < b.len() && b[i] != '"' {
                out.push(b[i]);
                i += 1;
            }
            if i < b.len() {
                out.push(b[i]);
                i += 1;
            }
            continue;
        }
        if ident(c) && !ident(prev_char(&out)) {
            let start = i;
            while i < b.len() && ident(b[i]) {
                i += 1;
            }
            let word: String = b[start..i].iter().collect();
            let mut j = i;
            while j < b.len() && (b[j] == ' ' || b[j] == '\t') {
                j += 1;
            }
            if word == "duration" && prev_char(out.trim_end()) != '.' && j < b.len() && b[j] == '(' {
                // the condition: up to the matching parenthesis
                let (mut depth, s0) = (0, j + 1);
                let mut k = j;
                while k < b.len() {
                    match b[k] {
                        '(' | '[' | '{' => depth += 1,
                        ')' | ']' | '}' => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                    k += 1;
                }
                if k >= b.len() {
                    return Err(format!("{what}: `duration(` has no closing parenthesis"));
                }
                let cond: String = b[s0..k].iter().collect();
                if cond.trim().is_empty() {
                    return Err(format!("{what}: write `duration(condition)`, such as `duration(speed > 10) > 2`"));
                }
                if mentions(&cond, "duration") {
                    return Err(format!("{what}: a `duration` inside a `duration`"));
                }
                let _ = write!(out, "max(0, t - {})", dur_var(first + conds.len()));
                conds.push(cond.trim().to_string());
                i = k + 1;
                continue;
            }
            out.push_str(&word);
            continue;
        }
        out.push(c);
        i += 1;
    }
    Ok(out)
}

/// Replace `send(name)` statements by increments of the hidden counter of the event, and
/// the names of graphical functions by their hidden names, with the chart data each one
/// reads (`funcs`: name → those names) added as first arguments.
fn expand_sends(code: &str, sendable: &HashSet<&str>, funcs: &HashMap<&str, Vec<String>>, what: &str) -> Result<String, String> {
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
            // a field `s.name` is not a function
            if let Some(hidden) = funcs.get(word.as_str()).filter(|_| prev_sig != '.') {
                out.push_str(&fn_var(&word));
                if !hidden.is_empty() {
                    let mut j = i;
                    while j < b.len() && (b[j] == ' ' || b[j] == '\t') {
                        j += 1;
                    }
                    if j < b.len() && b[j] == '(' {
                        // f(a, b) → f(x, y, a, b); f() → f(x, y)
                        let mut k = j + 1;
                        while k < b.len() && (b[k] == ' ' || b[k] == '\t') {
                            k += 1;
                        }
                        let _ = write!(out, "({}{}", hidden.join(", "), if k < b.len() && b[k] == ')' { "" } else { ", " });
                        i = j + 1;
                        prev_sig = '(';
                        continue;
                    }
                    let _ = write!(out, "({})", hidden.join(", "));
                    prev_sig = ')';
                    continue;
                }
            } else {
                out.push_str(&word);
            }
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

/// The data of a chart block that [`ChartInfo::new`] checks.
pub struct ChartDef<'a> {
    pub inputs: &'a [String],
    pub outputs: &'a [String],
    pub sizes: &'a BTreeMap<String, usize>,
    pub events: &'a [ChartEvent],
    pub variables: &'a BTreeMap<String, Vals>,
    pub params: &'a BTreeMap<String, Vals>,
    pub states: &'a [ChartState],
    pub transitions: &'a [Transition],
    pub junctions: &'a [ChartJunction],
    pub functions: &'a [ChartFunction],
    pub initial: &'a Option<String>,
    pub state_output: bool,
    pub parallel: bool,
    pub exact: bool,
}

/// Is `code` exactly one expression (a guard)?
fn check_guard(g: &str, what: &str) -> Result<(), String> {
    let stmts = script::parse(g, what)?;
    if !matches!(stmts.as_slice(), [s] if matches!(s.kind, numera_core::ast::StmtKind::Expr(_))) {
        return Err(format!("{what} must be one expression, such as `speed > 10`"));
    }
    Ok(())
}

/// Does `code` mention the identifier `name`?
fn mentions(code: &str, name: &str) -> bool {
    let id = |c: char| c.is_ascii_alphanumeric() || c == '_';
    code.match_indices(name).any(|(i, _)| {
        let before = code[..i].chars().next_back().is_none_or(|c| !id(c));
        let after = code[i + name.len()..].chars().next().is_none_or(|c| !id(c));
        before && after
    })
}

impl ChartInfo {
    /// Check a `chart` block and lay it out.
    pub fn from_block(id: &str, kind: &BlockKind) -> Result<ChartInfo, String> {
        let BlockKind::Chart { inputs, outputs, sizes, events, variables, params, states, transitions, junctions, functions, initial, state_output, parallel, exact, .. } = kind else {
            return Err(format!("{id}: not a chart"));
        };
        ChartInfo::new(
            id,
            &ChartDef {
                inputs,
                outputs,
                sizes,
                events,
                variables,
                params,
                states,
                transitions,
                junctions,
                functions,
                initial,
                state_output: *state_output,
                parallel: *parallel,
                exact: *exact,
            },
        )
    }

    pub fn new(id: &str, d: &ChartDef) -> Result<ChartInfo, String> {
        let (inputs, outputs, events, states, transitions) = (d.inputs, d.outputs, d.events, d.states, d.transitions);
        let e = |m: String| format!("{id}: {m}");
        script::check_names(&[
            ("input", inputs.iter().map(String::as_str).collect()),
            ("output", outputs.iter().map(String::as_str).collect()),
            ("variable", d.variables.keys().map(String::as_str).collect()),
            ("parameter", d.params.keys().map(String::as_str).collect()),
            ("graphical function", d.functions.iter().map(|f| f.name.as_str()).collect()),
        ])
        .map_err(e)?;
        for (n, &w) in d.sizes {
            if !inputs.contains(n) && !outputs.contains(n) {
                return Err(e(format!("`sizes` gives a width for `{n}`, which is not an input or an output")));
            }
            if w == 0 {
                return Err(e(format!("the width of `{n}` must be at least 1")));
            }
        }
        if let Some((n, _)) = d.variables.iter().chain(d.params.iter()).find(|(_, v)| v.is_empty()) {
            return Err(e(format!("`{n}` must not be empty")));
        }
        let width = |n: &String| d.sizes.get(n).copied().unwrap_or(1);
        if states.is_empty() {
            return Err(e("a chart needs at least one state".into()));
        }
        let mut names = HashSet::new();
        for s in states {
            if s.name.trim().is_empty() || !names.insert(s.name.as_str()) {
                return Err(e(format!("state names must be unique and not empty (`{}`)", s.name)));
            }
        }
        for j in d.junctions {
            if j.name.trim().is_empty() || !names.insert(j.name.as_str()) {
                return Err(e(format!("junction names must be unique, not empty and not the name of a state (`{}`)", j.name)));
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
        par.push(d.parallel);
        let mut init = vec![usize::MAX; n + 1];
        let mut def_junctions: Vec<(usize, usize)> = Vec::new(); // (state, junction node)
        for c in 0..=n {
            let want = if c == root { d.initial.as_deref() } else { states[c].initial.as_deref() }.filter(|s| !s.is_empty());
            init[c] = match want {
                Some(nm) if d.junctions.iter().any(|j| j.name == nm) => {
                    if par[c] {
                        return Err(e(format!("the default junction `{nm}`: parallel states have no default substate")));
                    }
                    def_junctions.push((c, n + 1 + d.junctions.iter().position(|j| j.name == nm).unwrap()));
                    usize::MAX // set from the paths below
                }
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
        // what each graphical function reads of the chart's data, itself or through the
        // functions it calls (those before it)
        let time = "t".to_string();
        let data: Vec<&String> = std::iter::once(&time).chain(inputs.iter()).chain(outputs.iter()).chain(d.variables.keys()).collect();
        let mut reads: Vec<Vec<String>> = Vec::new();
        for (fi, f) in d.functions.iter().enumerate() {
            let code: Vec<&str> = f.transitions.iter().flat_map(|t| [t.guard.as_deref().unwrap_or(""), t.action.as_deref().unwrap_or("")]).collect();
            let said = |nm: &str| code.iter().any(|c| mentions(c, nm));
            let calls: Vec<usize> = (0..fi).filter(|&g| said(&d.functions[g].name)).collect();
            let r = data.iter().filter(|n| !f.inputs.contains(n) && !f.outputs.contains(n))
                .filter(|n| said(n) || calls.iter().any(|&g| reads[g].contains(n))).map(|n| n.to_string()).collect();
            reads.push(r);
        }
        let fn_names: HashMap<&str, Vec<String>> = d.functions.iter().zip(&reads).map(|(f, r)| (f.name.as_str(), r.clone())).collect();
        // writable: outputs and variables; inputs and parameters are read-only
        let readonly: HashSet<&str> = inputs.iter().chain(d.params.keys()).map(String::as_str).collect();
        let check_code = |code: &str, what: String| -> Result<String, String> {
            let code = expand_sends(code, &send_names, &fn_names, &what).map_err(e)?;
            let stmts = script::parse(&code, &what).map_err(e)?;
            let mut asg = std::collections::BTreeSet::new();
            script::assigned(&stmts, &mut asg);
            if let Some(n) = asg.iter().find(|n| readonly.contains(n.as_str()) || n.as_str() == "t") {
                return Err(e(format!("{what} assigns to `{n}`, which is an input, a parameter or the time")));
            }
            Ok(code)
        };
        let check_guard_code = |g: &str, what: String| -> Result<String, String> {
            let g = expand_sends(g, &HashSet::new(), &fn_names, &what).map_err(e)?;
            check_guard(&g, &what).map_err(e)?;
            Ok(g)
        };
        // the `duration(C)` of the guards and state actions: (the state it measures in, C)
        let mut durs: Vec<(usize, String)> = Vec::new();
        let mut states = states.to_vec();
        let mut flows = vec![String::new(); states.len()];
        let mut flow_when = vec![crate::model::FlowWhen::During; states.len()];
        for (k, s) in states.iter_mut().enumerate() {
            let name = s.name.clone();
            for (a, w) in [(&mut s.entry, "entry"), (&mut s.during, "during"), (&mut s.exit, "exit")] {
                let what = format!("the {w} action of state `{name}`");
                let mut conds = Vec::new();
                let code = take_durations(a, durs.len(), &mut conds, &what).map_err(e)?;
                for c in conds {
                    durs.push((k, check_guard_code(&c, format!("the condition of `duration` in {what}"))?));
                }
                *a = check_code(&code, what)?;
            }
            // its flow chart, as Numera code
            // (an empty one, as the editor leaves it, is none)
            if let Some(fl) = s.flow.take().filter(|f| !f.junctions.is_empty() || !f.transitions.is_empty()) {
                let fe = |m: String| e(format!("the flow of state `{name}`: {m}"));
                let jn: Vec<&str> = fl.junctions.iter().map(|j| j.name.as_str()).collect();
                if jn.is_empty() {
                    return Err(fe("it needs at least one junction".into()));
                }
                let mut seen = HashSet::new();
                if let Some(dup) = jn.iter().find(|n| n.trim().is_empty() || !seen.insert(**n)) {
                    return Err(fe(format!("junction names must be unique and not empty (`{dup}`)")));
                }
                let jix = |nm: &str| jn.iter().position(|j| *j == nm).ok_or_else(|| fe(format!("no junction named `{nm}` in the flow (a flow has junctions only)")));
                let start = match fl.start.as_deref().filter(|s| !s.is_empty()) {
                    Some(s) => jix(s)?,
                    None => 0,
                };
                let mut segs = vec![Vec::new(); jn.len()];
                for (j, t) in fl.transitions.iter().enumerate() {
                    let what = format!("the flow of state `{name}`, segment {} ({} → {})", j + 1, t.from, t.to);
                    if t.event.as_deref().is_some_and(|s| !s.trim().is_empty()) || t.after.is_some() || t.before.is_some() || t.every.is_some() || t.count.is_some() {
                        return Err(e(format!("{what}: only a guard and an action (no event, after, before, every or count) in a flow")));
                    }
                    let (from, to) = (jix(&t.from)?, jix(&t.to)?);
                    let mut conds = Vec::new();
                    let guard = match t.guard.as_deref().map(str::trim).filter(|g| !g.is_empty()) {
                        Some(g) => {
                            let gw = format!("the guard of {what}");
                            let g = take_durations(g, durs.len(), &mut conds, &gw).map_err(e)?;
                            for c in conds.drain(..) {
                                durs.push((k, check_guard_code(&c, format!("the condition of `duration` in {gw}"))?));
                            }
                            Some(check_guard_code(&g, gw)?)
                        }
                        None => None,
                    };
                    let aw = format!("the action of {what}");
                    let a = take_durations(t.action.as_deref().unwrap_or(""), durs.len(), &mut conds, &aw).map_err(e)?;
                    for c in conds {
                        durs.push((k, check_guard_code(&c, format!("the condition of `duration` in {aw}"))?));
                    }
                    let a = check_code(&a, aw)?;
                    segs[from].push((guard, a, to));
                }
                flows[k] = flow_code(start, &segs);
                flow_when[k] = fl.when;
            }
        }
        // the graphical functions
        let mut funcs: Vec<GFn> = Vec::new();
        for (fi, f) in d.functions.iter().enumerate() {
            let fe = |m: String| e(format!("graphical function `{}`: {m}", f.name));
            script::check_names(&[("input", f.inputs.iter().map(String::as_str).collect()), ("output", f.outputs.iter().map(String::as_str).collect())]).map_err(fe)?;
            if f.outputs.is_empty() {
                return Err(fe("it needs at least one output".into()));
            }
            if let Some(n) = f.inputs.iter().chain(&f.outputs).find(|n| d.params.contains_key(*n)) {
                return Err(fe(format!("`{n}` is also the name of a chart parameter")));
            }
            if f.junctions.is_empty() {
                return Err(fe("it needs at least one junction".into()));
            }
            for (n, &w) in &f.sizes {
                if !f.inputs.contains(n) && !f.outputs.contains(n) {
                    return Err(fe(format!("`sizes` gives a width for `{n}`, which is not an input or an output")));
                }
                if w == 0 {
                    return Err(fe(format!("the width of `{n}` must be at least 1")));
                }
            }
            let fw = |n: &String| f.sizes.get(n).copied().unwrap_or(1);
            let jn: Vec<String> = f.junctions.iter().map(|j| j.name.clone()).collect();
            let mut seen = HashSet::new();
            if let Some(dup) = jn.iter().find(|n| n.trim().is_empty() || !seen.insert(n.as_str())) {
                return Err(fe(format!("junction names must be unique and not empty (`{dup}`)")));
            }
            let jix = |nm: &str| jn.iter().position(|j| j == nm).ok_or_else(|| fe(format!("no junction named `{nm}`")));
            let start = match f.start.as_deref().filter(|s| !s.is_empty()) {
                Some(s) => jix(s)?,
                None => 0,
            };
            // it calls only the functions listed before it
            let callable: HashMap<&str, Vec<String>> = d.functions[..fi].iter().zip(&reads).map(|(g, r)| (g.name.as_str(), r.clone())).collect();
            let finputs: HashSet<&str> = f.inputs.iter().chain(d.params.keys()).map(String::as_str).collect();
            let mut segs = vec![Vec::new(); jn.len()];
            for (k, t) in f.transitions.iter().enumerate() {
                let what = format!("graphical function `{}`, transition {} ({} → {})", f.name, k + 1, t.from, t.to);
                if t.event.as_deref().is_some_and(|s| !s.trim().is_empty()) || t.after.is_some() || t.before.is_some() || t.every.is_some() || t.count.is_some() {
                    return Err(e(format!("{what}: only a guard and an action (no event, after, before, every or count) in a graphical function")));
                }
                let code_of = |c: &str, w: &str| -> Result<String, String> {
                    if let Some(g) = d.functions.iter().skip(fi).find(|g| mentions(c, &g.name)) {
                        return Err(e(format!("the {w} of {what} calls `{}`: a graphical function calls only the functions listed before it", g.name)));
                    }
                    expand_sends(c, &HashSet::new(), &callable, &format!("the {w} of {what}")).map_err(e)
                };
                let guard = match t.guard.as_deref().map(str::trim).filter(|g| !g.is_empty()) {
                    Some(g) => {
                        let g = code_of(g, "guard")?;
                        check_guard(&g, &format!("the guard of {what}")).map_err(e)?;
                        Some(g)
                    }
                    None => None,
                };
                let action = code_of(t.action.as_deref().unwrap_or(""), "action")?;
                let stmts = script::parse(&action, &format!("the action of {what}")).map_err(e)?;
                let mut asg = std::collections::BTreeSet::new();
                script::assigned(&stmts, &mut asg);
                if let Some(n) = asg.iter().find(|n| finputs.contains(n.as_str()) || n.as_str() == "t") {
                    return Err(e(format!("the action of {what} assigns to `{n}`, which is an input of the function or a parameter")));
                }
                if let Some(n) = asg.iter().find(|n| readonly.contains(n.as_str()) || d.variables.contains_key(*n) || outputs.contains(n)) {
                    if !f.outputs.contains(n) && !f.inputs.contains(n) {
                        return Err(e(format!("the action of {what} assigns to `{n}`: a graphical function only reads the chart's inputs, outputs and variables (return the value as an output of the function instead)")));
                    }
                }
                segs[jix(&t.from)?].push((guard, action, jix(&t.to)?));
            }
            funcs.push(GFn { name: f.name.clone(), inputs: f.inputs.clone(), outputs: f.outputs.clone(), in_w: f.inputs.iter().map(fw).collect(), out_w: f.outputs.iter().map(fw).collect(), junctions: jn, start, segs, reads: reads[fi].clone() });
        }
        // nodes: the states, then the junctions (index n + 1 + j)
        let jn: Vec<&str> = d.junctions.iter().map(|j| j.name.as_str()).collect();
        let node_ix = |nm: &str| -> Result<usize, String> {
            if let Some(k) = states.iter().position(|s| s.name == nm) {
                return Ok(k);
            }
            let what = if jn.is_empty() { "state" } else { "state or junction" };
            jn.iter().position(|j| *j == nm).map(|j| n + 1 + j).ok_or_else(|| e(format!("no {what} named `{nm}`")))
        };
        let node_name = |k: usize| if k < n { states[k].name.clone() } else { jn[k - n - 1].to_string() };
        // the segments, checked
        struct Seg {
            from: usize,
            to: usize,
            event: Option<usize>,
            guard: Option<String>,
            action: String,
            slot: Option<usize>,
        }
        let mut segs = Vec::new();
        let mut n_every = 0;
        // the `duration` on segments leaving junctions: (its index, the junction, where)
        let mut junction_durs: Vec<(usize, usize, String)> = Vec::new();
        for (j, t) in transitions.iter().enumerate() {
            let what = format!("transition {} ({} → {})", j + 1, t.from, t.to);
            let (from, to) = (node_ix(&t.from)?, node_ix(&t.to)?);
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
            for (v, w) in [(t.after, "after"), (t.before, "before"), (t.every, "every")] {
                if let Some(v) = v {
                    if !(v >= 0.0 && v.is_finite()) || (w != "after" && v == 0.0) {
                        return Err(e(format!("{what}: `{w}` must be a positive time in seconds")));
                    }
                }
            }
            if from > n && (event.is_some() || t.after.is_some() || t.before.is_some() || t.every.is_some() || t.count.is_some()) {
                return Err(e(format!("{what}: a segment leaving a junction has only a guard and an action (the event, after, before, every or count go on the segment leaving the state)")));
            }
            if let Some(c) = t.count {
                if event.is_none() {
                    return Err(e(format!("{what}: `count` counts an event, so the transition needs an `event`")));
                }
                if c == 0 {
                    return Err(e(format!("{what}: `count` must be at least 1")));
                }
                if t.every.is_some() {
                    return Err(e(format!("{what}: use `count` or `every`, not both")));
                }
            }
            let guard = match t.guard.as_deref().map(str::trim).filter(|g| !g.is_empty()) {
                Some(g) => {
                    let gw = format!("the guard of {what}");
                    let mut conds = Vec::new();
                    let g = take_durations(g, durs.len(), &mut conds, &gw).map_err(e)?;
                    for c in conds {
                        // on a segment leaving a junction: the state it measures in is found
                        // from the paths below
                        if from > n {
                            junction_durs.push((durs.len(), from, gw.clone()));
                        }
                        durs.push((from, check_guard_code(&c, format!("the condition of `duration` in {gw}"))?));
                    }
                    Some(check_guard_code(&g, gw)?)
                }
                None => None,
            };
            let action = check_code(t.action.as_deref().unwrap_or(""), format!("the action of {what}"))?;
            let slot = (t.every.is_some() || t.count.is_some()).then(|| {
                n_every += 1;
                n_every - 1
            });
            segs.push(Seg { from, to, event, guard, action, slot });
        }
        // the paths from each state through junctions to a state, depth first
        let mut paths: Vec<Vec<usize>> = Vec::new();
        fn walk(segs: &[Seg], n: usize, path: &mut Vec<usize>, paths: &mut Vec<Vec<usize>>, name: &dyn Fn(usize) -> String) -> Result<(), String> {
            let last = segs[*path.last().unwrap()].to;
            if last < n {
                paths.push(path.clone());
                return if paths.len() > MAX_PATHS { Err(format!("more than {MAX_PATHS} paths through junctions")) } else { Ok(()) };
            }
            if path.iter().any(|&p| segs[p].from == last) {
                return Err(format!("the transitions loop through the junction `{}` (loops are allowed only in graphical functions)", name(last)));
            }
            let out: Vec<usize> = (0..segs.len()).filter(|&k| segs[k].from == last).collect();
            if out.is_empty() {
                return Err(format!("no transition leaves the junction `{}`", name(last)));
            }
            for k in out {
                path.push(k);
                walk(segs, n, path, paths, name)?;
                path.pop();
            }
            Ok(())
        }
        for (j, sg) in segs.iter().enumerate() {
            if sg.from < n {
                walk(&segs, n, &mut vec![j], &mut paths, &node_name).map_err(e)?;
            }
        }
        // default paths: from a junction to a substate, the last one always taken
        let mut defaults = Vec::new();
        for &(c, jn_node) in &def_junctions {
            let of = if c == root { "the top-level states".to_string() } else { format!("`{}`", states[c].name) };
            let mut dp: Vec<Vec<usize>> = Vec::new();
            for (k, sg) in segs.iter().enumerate() {
                if sg.from == jn_node {
                    walk(&segs, n, &mut vec![k], &mut dp, &node_name).map_err(e)?;
                }
            }
            if dp.is_empty() {
                return Err(e(format!("no transition leaves the junction `{}`, the default of {of}", node_name(jn_node))));
            }
            for p in &dp {
                let to = segs[*p.last().unwrap()].to;
                let via: Vec<String> = std::iter::once(jn_node).chain(p.iter().map(|&k| segs[k].to)).map(node_name).collect();
                let label = format!("the default path {}", via.join(" → "));
                if parent[to] != c {
                    return Err(e(format!("{label} ends in `{}`, which is not a substate of {of}", states[to].name)));
                }
                let guards: Vec<String> = p.iter().filter_map(|&k| segs[k].guard.clone()).collect();
                let action = p.iter().map(|&k| segs[k].action.as_str()).filter(|a| !a.trim().is_empty()).collect::<Vec<_>>().join("\n");
                let open = guards.is_empty();
                defaults.push(DefaultPath { of: c, to, guards, action, label });
                if open {
                    break; // the ones after it are never tried
                }
            }
            let last = defaults.last().unwrap();
            if !last.guards.is_empty() {
                return Err(e(format!("the default junction `{}` of {of} needs a path without guards (an else), so that a substate is always entered", node_name(jn_node))));
            }
            init[c] = last.to;
        }
        let mut trans = Vec::new();
        for p in paths {
            let first = &segs[p[0]];
            let (from, to) = (first.from, segs[*p.last().unwrap()].to);
            let label = if p.len() == 1 {
                format!("transition {} ({} → {})", p[0] + 1, states[from].name, states[to].name)
            } else {
                let nums: Vec<String> = p.iter().map(|k| (k + 1).to_string()).collect();
                let via: Vec<String> = std::iter::once(from).chain(p.iter().map(|&k| segs[k].to)).map(node_name).collect();
                format!("transitions {} ({})", nums.join(", "), via.join(" → "))
            };
            // closest common parent: the deepest proper ancestor of both
            let af = ancestors(from);
            let at = ancestors(to);
            let mut lca = *af[1..].iter().find(|a| at[1..].contains(a)).expect("the top is a common ancestor");
            let below = |lca: usize| {
                let exit = af[af.iter().position(|&a| parent_of(&parent, a, root) == lca).unwrap()];
                let ti = at.iter().position(|&a| parent_of(&parent, a, root) == lca).unwrap();
                (exit, at[..=ti].iter().rev().copied().collect::<Vec<usize>>())
            };
            let (mut exit, mut path) = below(lca);
            // between parallel states: leave their parallel parent and enter it again (the
            // other regions enter their default states), or all top-level states
            let mut whole = false;
            if par[lca] && exit != path[0] {
                if lca == root {
                    whole = true;
                } else {
                    lca = parent_of(&parent, lca, root);
                    (exit, path) = below(lca);
                }
            }
            let internal = transitions[p[0]].every.is_some() && from == to && p.len() == 1;
            let guards = p.iter().filter_map(|&k| segs[k].guard.clone()).collect();
            let action = p.iter().map(|&k| segs[k].action.as_str()).filter(|a| !a.trim().is_empty()).collect::<Vec<_>>().join("\n");
            trans.push(Tr { from, to, event: first.event, after: transitions[p[0]].after, before: transitions[p[0]].before, every: transitions[p[0]].every, count: transitions[p[0]].count, slot: first.slot, guards, action, label, exit, path, internal, whole });
        }
        // a `duration` on a segment leaving a junction measures in the state the paths through
        // it leave, or the closest state that contains all of them
        for (k, jnode, gw) in junction_durs {
            // the junctions that lead to this one, and the states whose segments do
            let mut into = vec![jnode];
            let mut from_states = Vec::new();
            let mut i = 0;
            while i < into.len() {
                let here = into[i];
                for sg in segs.iter().filter(|sg| sg.to == here) {
                    if sg.from < n {
                        if !from_states.contains(&sg.from) {
                            from_states.push(sg.from);
                        }
                    } else if !into.contains(&sg.from) {
                        into.push(sg.from);
                    }
                }
                i += 1;
            }
            if def_junctions.iter().any(|(_, dj)| into.contains(dj)) {
                return Err(e(format!("{gw}: `duration` on a default path (taken when its state is entered, when no time has passed)")));
            }
            let Some(&first) = from_states.first() else {
                return Err(e(format!("{gw}: no transition from a state leads to the junction `{}`", node_name(jnode))));
            };
            // the deepest state that is (or contains) every state the paths leave
            let common = ancestors(first).into_iter().find(|&a| from_states.iter().all(|&f| ancestors(f).contains(&a))).unwrap_or(root);
            if common == root {
                let names: Vec<String> = from_states.iter().map(|&f| format!("`{}`", states[f].name)).collect();
                return Err(e(format!("{gw}: `duration` measures the time in a state, but the paths through `{}` leave {}, which no state contains (put it on the segments leaving those states)", node_name(jnode), names.join(" and "))));
            }
            durs[k].0 = common;
        }
        // durations: the clock starts when the state is entered (if C holds at its next
        // execution) or at the first execution at which C holds; Inf while C does not hold.
        // An exact chart also executes when C changes, so there the clock starts at entry only
        // if C holds then.
        let mut pre = vec![String::new(); n];
        for (k, (s, c)) in durs.iter().enumerate() {
            let v = dur_var(k);
            let start = if d.exact { format!("if ({c}) == ({c}) && ({c}) ~= 0\n  {v} = t;\nelse\n  {v} = Inf;\nend") } else { format!("{v} = t;") };
            states[*s].entry = format!("{start}\n{}", states[*s].entry);
            let _ = writeln!(pre[*s], "if ({c}) == ({c}) && ({c}) ~= 0\n  if {v} == Inf\n    {v} = t;\n  end\nelse\n  {v} = Inf;\nend");
        }
        let mut vars: Vec<(String, Vec<f64>)> = d.variables.iter().map(|(k, v)| (k.clone(), v.as_slice().to_vec())).collect();
        vars.extend((0..durs.len()).map(|k| (dur_var(k), vec![f64::INFINITY])));
        if flows.iter().any(|f| !f.is_empty()) {
            vars.extend(FLOW_VARS.iter().map(|v| (v.to_string(), vec![0.0])));
        }
        let in_events: Vec<usize> = (0..events.len()).filter(|&j| events[j].scope == EventScope::Input).collect();
        let out_events: Vec<usize> = (0..events.len()).filter(|&j| events[j].scope == EventScope::Output).collect();
        let mut triggers = Vec::new();
        if d.exact {
            for (port, &j) in in_events.iter().enumerate() {
                if let Some(dir) = events[j].trigger.edge() {
                    triggers.push(Trigger::Event { port, dir });
                }
            }
            for (j, t) in trans.iter().enumerate() {
                if t.event.is_none() {
                    if !t.guards.is_empty() {
                        triggers.push(Trigger::Guard(j));
                    }
                    if t.after.is_some() || t.every.is_some() {
                        triggers.push(Trigger::Timer(j));
                    }
                }
            }
            // a duration's clock starts and stops at the instant its condition changes
            triggers.extend((0..durs.len()).map(Trigger::Duration));
        }
        Ok(ChartInfo {
            inputs: inputs.to_vec(),
            in_w: inputs.iter().map(width).collect(),
            outputs: outputs.to_vec(),
            out_w: outputs.iter().map(width).collect(),
            vars,
            params: d.params.iter().map(|(k, v)| (k.clone(), v.as_slice().to_vec())).collect(),
            funcs,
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
            defaults,
            n_every,
            pre,
            durations: durs,
            flows,
            flow_when,
            state_output: d.state_output,
            exact: d.exact,
            triggers,
        })
    }

    /// The `count` transitions' counters, once each: (source state, counter slot, event).
    pub fn counted(&self) -> Vec<(usize, usize, usize)> {
        let mut v: Vec<(usize, usize, usize)> = Vec::new();
        for t in &self.trans {
            if let (Some(_), Some(slot), Some(ev)) = (t.count, t.slot, t.event) {
                if !v.iter().any(|x| x.1 == slot) {
                    v.push((t.from, slot, ev));
                }
            }
        }
        v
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
    /// First element of variable `j`.
    pub fn off_var(&self, j: usize) -> usize {
        self.off_counter(self.n_every) + self.vars[..j].iter().map(|(_, v)| v.len()).sum::<usize>()
    }
    /// First element of output `j`.
    pub fn off_out(&self, j: usize) -> usize {
        self.off_var(self.vars.len()) + self.out_w[..j].iter().sum::<usize>()
    }
    /// First element of input `j` in the inputs, one after the other.
    pub fn off_in(&self, j: usize) -> usize {
        self.in_w[..j].iter().sum()
    }
    /// Number of input elements.
    pub fn n_in(&self) -> usize {
        self.in_w.iter().sum()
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
            let o = self.off_var(j);
            s[o..o + v.len()].copy_from_slice(v);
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
    /// Width of each output port: the outputs, the output events, the state number.
    pub fn port_widths(&self) -> Vec<usize> {
        let mut w = self.out_w.clone();
        w.extend(std::iter::repeat_n(1, self.out_events.len() + self.state_output as usize));
        w
    }
    /// Values of the output ports, one after the other: the outputs, the output event counts,
    /// the state number.
    pub fn port_values(&self, st: &[f64]) -> Vec<f64> {
        let o = self.off_out(0);
        let mut v: Vec<f64> = st[o..o + self.out_w.iter().sum::<usize>()].to_vec();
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
            Trigger::Duration(k) => {
                if st[0] == 0.0 || !self.is_active(st, self.durations[k].0) {
                    return -1.0;
                }
                let sent = vec![0.0; self.events.len()];
                let Some(g) = &fns.dur[k] else { return -1.0 };
                match host.call(g, action_args(self, st, &sent, ins, t), 1) {
                    Ok(v) => match script::elements(&v[0], 1, "duration") {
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
            Trigger::Duration(_) => Some(Reset::Either),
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
    pre: Vec<Option<String>>,
    action: Vec<Option<String>>,
    guard: Vec<Option<String>>,
    /// The actions and guards of the default paths.
    def_action: Vec<Option<String>>,
    def_guard: Vec<Option<String>>,
    /// The conditions of the durations (exact charts: their triggers).
    dur: Vec<Option<String>>,
}

/// Numera code that sets `nm__g` to the guards, all true (1) or not: each is evaluated only
/// when the ones before it hold, and NaN counts as false.
fn guard_code(guards: &[String]) -> String {
    let mut code = String::from("nm__g = 1;\n");
    for (k, g) in guards.iter().enumerate() {
        let indent = "  ".repeat(k);
        let _ = writeln!(code, "{indent}nm__g = ({g});\n{indent}if nm__g == nm__g && nm__g ~= 0");
    }
    let last = "  ".repeat(guards.len());
    let _ = writeln!(code, "{last}nm__g = 1;");
    for k in (0..guards.len()).rev() {
        let indent = "  ".repeat(k);
        let _ = writeln!(code, "{indent}else\n{indent}  nm__g = 0;\n{indent}end");
    }
    code
}

/// The body of graphical function f in Numera: a loop over its junctions.
fn function_code(f: &GFn, params: &[(String, Vec<f64>)]) -> String {
    let mut c = String::new();
    for (i, w) in f.inputs.iter().zip(&f.in_w) {
        let _ = writeln!(c, "if numel({i}) ~= {w}\n  error('the input `{i}` of the graphical function `{}` must have {w} element(s)');\nend", f.name);
    }
    for (o, w) in f.outputs.iter().zip(&f.out_w) {
        let _ = writeln!(c, "{o} = {};", if *w == 1 { "0".to_string() } else { format!("zeros({w}, 1)") });
    }
    for (p, v) in params {
        let vals: Vec<String> = v.iter().map(|x| format!("{x:?}")).collect();
        let _ = writeln!(c, "{p} = [{}];", vals.join("; ").replace("inf", "Inf"));
    }
    let _ = writeln!(c, "nm__j = {}; nm__n = 0;\nwhile nm__j > 0", f.start + 1);
    let _ = writeln!(c, "  nm__n = nm__n + 1;\n  if nm__n > {MAX_FN_STEPS}");
    let _ = writeln!(c, "    error('the graphical function `{}` passed more than {MAX_FN_STEPS} junctions in one call; does its flow loop forever?');\n  end", f.name);
    let _ = writeln!(c, "  nm__k = 0;");
    for (j, segs) in f.segs.iter().enumerate() {
        let _ = writeln!(c, "  {} nm__j == {}", if j == 0 { "if" } else { "elseif" }, j + 1);
        for (g, a, to) in segs {
            let _ = writeln!(c, "    if nm__k == 0\n      nm__g = {};", g.as_deref().map_or("1".to_string(), |g| format!("({g})")));
            let _ = writeln!(c, "      if nm__g == nm__g && nm__g ~= 0\n{a}\n        nm__k = {};\n      end\n    end", to + 1);
        }
    }
    if !f.segs.is_empty() {
        let _ = writeln!(c, "  end");
    }
    let _ = writeln!(c, "  nm__j = nm__k;\nend");
    c
}

impl ChartFns {
    pub fn define(info: &ChartInfo, host: &mut Host) -> Result<ChartFns, String> {
        // the graphical functions, under names unique to this chart
        let prefix = format!("nm__fn{}_", host.next_id());
        let uniq = |code: &str| code.replace("nm__fn_", &prefix);
        for f in &info.funcs {
            let ins: Vec<&str> = f.reads.iter().chain(&f.inputs).map(String::as_str).collect();
            let outs: Vec<&str> = f.outputs.iter().map(String::as_str).collect();
            host.define_named(&format!("{prefix}{}", f.name), &ins, &outs, &uniq(&function_code(f, &info.params))).map_err(|m| format!("graphical function `{}`: {m}", f.name))?;
        }
        let args = info.arg_names();
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let outs = info.writable();
        let outs: Vec<&str> = outs.iter().map(String::as_str).collect();
        let mut act = |code: &str| -> Result<Option<String>, String> {
            if code.trim().is_empty() {
                return Ok(None);
            }
            let code = uniq(code);
            // a function needs an output even when the chart has none
            let (outs, body) = if outs.is_empty() { (vec!["nm__none"], format!("nm__none = 0;\n{code}")) } else { (outs.clone(), code.to_string()) };
            host.define(&args, &outs, &body).map(Some)
        };
        let mut f = ChartFns::default();
        for (k, s) in info.states.iter().enumerate() {
            // the flow after the action it goes with
            let with_flow = |code: &str, w: FlowWhen| if info.flows[k].is_empty() || info.flow_when[k] != w { code.to_string() } else { format!("{code}\n{}{}", info.flows[k], flow_check(&s.name)) };
            f.entry.push(act(&with_flow(&s.entry, FlowWhen::Entry))?);
            f.during.push(act(&with_flow(&s.during, FlowWhen::During))?);
            f.exit.push(act(&with_flow(&s.exit, FlowWhen::Exit))?);
        }
        for p in &info.pre {
            f.pre.push(act(p)?);
        }
        for t in &info.trans {
            f.action.push(act(&t.action)?);
        }
        for d in &info.defaults {
            f.def_action.push(act(&d.action)?);
        }
        let mut guard = |gs: &[String]| -> Result<Option<String>, String> {
            Ok(match gs {
                [] => None,
                [g] => Some(host.define(&args, &["nm__g"], &uniq(&format!("nm__g = {g};")))?),
                gs => Some(host.define(&args, &["nm__g"], &uniq(&guard_code(gs)))?),
            })
        };
        for t in &info.trans {
            f.guard.push(guard(&t.guards)?);
        }
        for d in &info.defaults {
            f.def_guard.push(guard(&d.guards)?);
        }
        if info.exact {
            for (_, c) in &info.durations {
                f.dur.push(guard(std::slice::from_ref(c))?);
            }
        }
        Ok(f)
    }
}

fn action_args(info: &ChartInfo, st: &[f64], sent: &[f64], ins: &[f64], t: f64) -> Vec<Value> {
    let mut args: Vec<Value> = (0..info.inputs.len()).map(|j| script::value_of(&ins[info.off_in(j)..info.off_in(j) + info.in_w[j]])).collect();
    args.extend((0..info.outputs.len()).map(|j| script::value_of(&st[info.off_out(j)..info.off_out(j) + info.out_w[j]])));
    args.extend((0..info.vars.len()).map(|j| script::value_of(&st[info.off_var(j)..info.off_var(j) + info.vars[j].1.len()])));
    args.extend(info.sendable.iter().map(|&j| Value::scalar(sent[j])));
    args.extend(info.params.iter().map(|(_, v)| script::value_of(v)));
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
    /// Parallel states (and the top) left during this pass: their remaining substates do not
    /// execute, even when a transition entered them again.
    left: Vec<bool>,
}

impl Exec<'_> {
    /// Run an action (if there is one): it updates the outputs, variables and sent events.
    fn act(&mut self, name: &Option<String>) -> Result<(), String> {
        let Some(name) = name else { return Ok(()) };
        let info = self.info;
        let n = info.outputs.len() + info.vars.len() + info.sendable.len();
        let out = self.host.call(name, action_args(info, self.st, &self.sent, self.ins, self.t), n)?;
        for j in 0..info.outputs.len() {
            let (o, w) = (info.off_out(j), info.out_w[j]);
            self.st[o..o + w].copy_from_slice(&script::elements(&out[j], w, &format!("output `{}`", info.outputs[j]))?);
        }
        let no = info.outputs.len();
        for j in 0..info.vars.len() {
            let (o, w) = (info.off_var(j), info.vars[j].1.len());
            self.st[o..o + w].copy_from_slice(&script::elements(&out[no + j], w, &format!("variable `{}`", info.vars[j].0))?);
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
        self.left.iter_mut().for_each(|l| *l = false);
        if self.st[0] == 0.0 {
            self.st[0] = 1.0;
            return self.enter_children(root, false);
        }
        // the events that `count` transitions count, while their states are active
        for (k, slot, ev) in self.info.counted() {
            if self.present[ev] && self.active(k) {
                self.st[self.info.off_counter(slot)] += 1.0;
            }
        }
        self.exec_container(root)
    }
    fn exec_container(&mut self, c: usize) -> Result<(), String> {
        let info = self.info;
        if info.parallel[c] {
            for &k in &info.children[c] {
                if !self.active(c) || self.left[c] {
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
        self.act(&self.fns.pre[s])?;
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
        if tr.event.is_some_and(|ev| !self.present[ev]) || tr.after.is_some_and(|a| tin < a - eps) || tr.before.is_some_and(|b| tin >= b - eps) {
            return Ok(false);
        }
        if let (Some(p), Some(slot)) = (tr.every, tr.slot) {
            if tin < (self.st[info.off_counter(slot)] + 1.0) * p - eps {
                return Ok(false);
            }
        }
        if let (Some(c), Some(slot)) = (tr.count, tr.slot) {
            if self.st[info.off_counter(slot)] < c as f64 {
                return Ok(false);
            }
        }
        if let Some(g) = &self.fns.guard[j] {
            let v = self.host.call(g, action_args(info, self.st, &self.sent, self.ins, self.t), 1)?;
            let ok = script::elements(&v[0], 1, &format!("the guard of {}", tr.label))?[0];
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
        if tr.whole {
            let root = info.root();
            self.left[root] = true;
            for &k in info.children[root].iter().rev() {
                self.exit_state(k)?;
            }
            self.act(&self.fns.action[j])?;
            for &k in &info.children[root] {
                if k == tr.path[0] { self.enter_path(&tr.path, 0)? } else { self.enter_default(k, false)? }
            }
            return Ok(());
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
            self.left[s] = true;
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
        let child = if (deep || hist.is_some()) && h >= 0.0 { h as usize } else { self.default_child(c)? };
        self.enter_default(child, deeper)
    }
    /// The default substate of `c`: its initial one, or the first default path through
    /// junctions whose guards hold (its actions run).
    fn default_child(&mut self, c: usize) -> Result<usize, String> {
        let info = self.info;
        for (i, d) in info.defaults.iter().enumerate() {
            if d.of != c {
                continue;
            }
            if let Some(g) = &self.fns.def_guard[i] {
                let v = self.host.call(g, action_args(info, self.st, &self.sent, self.ins, self.t), 1)?;
                let ok = script::elements(&v[0], 1, &format!("the guard of {}", d.label))?[0];
                if ok == 0.0 || ok.is_nan() {
                    continue;
                }
            }
            self.act(&self.fns.def_action[i])?;
            return Ok(d.to);
        }
        Ok(info.initial[c])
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
    let mut x = Exec { info, fns, host, st, ins, t, present, sent: vec![0.0; info.events.len()], left: vec![false; info.root() + 1] };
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
    vectors: HashMap<String, usize>,
    funcs: HashMap<String, CFunc>,
    /// Offset of the pending copy in `XD`.
    p: usize,
}

/// The C names of a chart's data: the known variables, the vectors among them and the
/// graphical functions (C functions named `fprefix` + name).
fn c_env(info: &ChartInfo, fprefix: &str) -> (HashSet<String>, HashMap<String, usize>, HashMap<String, CFunc>) {
    let known: HashSet<String> = info.arg_names().into_iter().filter(|n| n != "t").collect();
    let mut vectors = HashMap::new();
    let data = info.inputs.iter().zip(info.in_w.iter().copied()).chain(info.outputs.iter().zip(info.out_w.iter().copied()));
    for (n, w) in data.chain(info.vars.iter().chain(&info.params).map(|(n, v)| (n, v.len()))) {
        if w > 1 {
            vectors.insert(n.clone(), w);
        }
    }
    let funcs = info
        .funcs
        .iter()
        .map(|f| {
            let vec_in = f.reads.iter().map(|n| vectors.contains_key(n)).chain(f.in_w.iter().map(|&w| w > 1)).collect();
            let in_w = f.reads.iter().map(|_| 0).chain(f.in_w.iter().map(|&w| if w > 1 { w } else { 0 })).collect();
            (fn_var(&f.name), CFunc { c_name: format!("{fprefix}{}", f.name), n_in: f.reads.len() + f.inputs.len(), n_out: f.outputs.len(), vec_in, in_w, out_w: f.out_w.clone() })
        })
        .collect();
    (known, vectors, funcs)
}

/// C declarations of a chart's data at the start of its code: the inputs (`ins`, one C
/// expression per element), the outputs and variables (from the chart state at `XD[base]`,
/// constant with `read_only`), the sent-event counters and the parameters.
fn c_decls(info: &ChartInfo, base: usize, ins: &[String], read_only: bool, pad: &str, s: &mut String) {
    let w_ = if read_only { "const real_t" } else { "real_t" };
    let decl = |s: &mut String, kind: &str, name: &str, vals: Vec<String>| {
        if vals.len() == 1 {
            let _ = writeln!(s, "{pad}{kind} v_{name} = {};", vals[0]);
        } else {
            let _ = writeln!(s, "{pad}{kind} v_{name}[{}] = {{{}}};", vals.len(), vals.join(", "));
        }
    };
    for (j, name) in info.inputs.iter().enumerate() {
        let o = info.off_in(j);
        decl(s, "const real_t", name, ins[o..o + info.in_w[j]].to_vec());
    }
    for (j, name) in info.outputs.iter().enumerate() {
        let o = base + info.off_out(j);
        decl(s, w_, name, (o..o + info.out_w[j]).map(|k| format!("XD[{k}]")).collect());
    }
    for (j, (name, v)) in info.vars.iter().enumerate() {
        let o = base + info.off_var(j);
        decl(s, w_, name, (o..o + v.len()).map(|k| format!("XD[{k}]")).collect());
    }
    for &j in &info.sendable {
        let _ = writeln!(s, "{pad}{w_} v_{} = 0.0;", sent_var(&info.events[j].name));
    }
    for (name, v) in &info.params {
        decl(s, "const real_t", name, v.iter().map(|x| crate::codegen::c_num(*x)).collect());
    }
}

/// The C condition that every guard of transition `t` holds (NaN counts as false).
fn c_guards(guards: &[String], tr: &CTranslator, known: &HashSet<String>, what: &str) -> Result<Vec<String>, String> {
    let mut conds = Vec::new();
    for g in guards {
        let stmts = script::parse(g, "guard")?;
        let numera_core::ast::StmtKind::Expr(e) = &stmts[0].kind else { unreachable!("checked by ChartInfo::new") };
        let ge = tr.expr(e, known).map_err(|m| format!("{m} (guard of {what})"))?;
        conds.push(format!("(nm_g = ({ge}), nm_g == nm_g && nm_g != 0.0)"));
    }
    Ok(conds)
}

/// C definitions of a chart's graphical functions (before the code that calls them):
/// `static real_t <fprefix><name>(inputs…, real_t *output2, …)`.
pub fn emit_c_functions(info: &ChartInfo, id: &str, fprefix: &str) -> Result<String, String> {
    let mut s = String::new();
    let (_, all_vectors, funcs) = c_env(info, fprefix);
    // only the functions called (C compilers warn about unused static functions); a function
    // calls only those before it, so one pass from the last decides
    let calls = |code: &str, f: &GFn| mentions(code, &fn_var(&f.name));
    let chart_code: Vec<&str> = info.states.iter().flat_map(|x| [x.entry.as_str(), x.during.as_str(), x.exit.as_str()]).chain(info.pre.iter().map(String::as_str)).chain(info.flows.iter().map(String::as_str)).chain(info.trans.iter().flat_map(|t| t.guards.iter().map(String::as_str).chain([t.action.as_str()]))).collect();
    let mut used = vec![false; info.funcs.len()];
    for k in (0..info.funcs.len()).rev() {
        let f = &info.funcs[k];
        used[k] = chart_code.iter().any(|c| calls(c, f))
            || (k + 1..info.funcs.len()).any(|m| used[m] && info.funcs[m].segs.iter().flatten().any(|(g, a, _)| calls(a, f) || g.as_deref().is_some_and(|g| calls(g, f))));
    }
    for f in info.funcs.iter().zip(&used).filter(|(_, u)| **u).map(|(f, _)| f) {
        let what = format!("{id}: graphical function `{}`", f.name);
        // the time is `t` in C, not a variable
        let mut known: HashSet<String> = f.reads.iter().filter(|n| *n != "t").chain(&f.inputs).chain(&f.outputs).cloned().collect();
        let mut vectors: HashMap<String, usize> = f.reads.iter().filter_map(|n| all_vectors.get(n).map(|&w| (n.clone(), w))).collect();
        for (n, &w) in f.inputs.iter().zip(&f.in_w).chain(f.outputs.iter().zip(&f.out_w)) {
            if w > 1 {
                vectors.insert(n.clone(), w);
            }
        }
        for (p, v) in &info.params {
            known.insert(p.clone());
            if v.len() > 1 {
                vectors.insert(p.clone(), all_vectors[p]);
            }
        }
        let mut locals = std::collections::BTreeSet::new();
        let mut parsed = Vec::new();
        for segs in &f.segs {
            let mut ps = Vec::new();
            for (g, a, to) in segs {
                let stmts = script::parse(a, &what)?;
                script::assigned(&stmts, &mut locals);
                ps.push((g.clone(), stmts, *to));
            }
            parsed.push(ps);
        }
        let locals: Vec<String> = locals.into_iter().filter(|l| !known.contains(l)).collect();
        for l in &locals {
            script::check_name(l, "variable").map_err(|m| format!("{what}: {m}"))?;
        }
        known.extend(locals.iter().cloned());
        let tr = CTranslator { known: &known, what: &what, vectors: &vectors, funcs: &funcs };
        let mut args: Vec<String> = f.reads.iter().map(|n| match n.as_str() {
            "t" => "const real_t t".to_string(),
            _ if vectors.contains_key(n) => format!("const real_t *v_{n}"),
            _ => format!("const real_t v_{n}"),
        }).collect();
        args.extend(f.inputs.iter().zip(&f.in_w).map(|(n, &w)| if w > 1 { format!("const real_t *v_{n}") } else { format!("real_t v_{n}") }));
        args.extend((0..f.outputs.len()).filter(|&k| k > 0 || f.out_w[0] > 1).map(|k| format!("real_t *nm_o{k}")));
        let sig = if args.is_empty() { "void".to_string() } else { args.join(", ") };
        let _ = writeln!(s, "/* {id}: graphical function {} */\nstatic real_t {fprefix}{}({sig})\n{{", f.name, f.name);
        for (n, w) in f.outputs.iter().zip(&f.out_w).chain(locals.iter().zip(std::iter::repeat(&1))) {
            if *w > 1 {
                let _ = writeln!(s, "    real_t v_{n}[{w}] = {{0.0}}; (void)v_{n};");
            } else {
                let _ = writeln!(s, "    real_t v_{n} = 0.0; (void)v_{n};");
            }
        }
        for (name, v) in &info.params {
            if v.len() == 1 {
                let _ = writeln!(s, "    const real_t v_{name} = {}; (void)v_{name};", crate::codegen::c_num(v[0]));
            } else {
                let vals: Vec<String> = v.iter().map(|x| crate::codegen::c_num(*x)).collect();
                let _ = writeln!(s, "    const real_t v_{name}[{}] = {{{}}}; (void)v_{name};", v.len(), vals.join(", "));
            }
        }
        let _ = writeln!(s, "    real_t nm_g = 0.0; long nm_n = 0; int nm_j = {}, nm_k = 0;\n    (void)nm_g;", f.start + 1);
        let _ = writeln!(s, "    while (nm_j > 0 && nm_n < {MAX_FN_STEPS}L) {{\n        ++nm_n;\n        nm_k = 0;");
        for (j, ps) in parsed.iter().enumerate() {
            let _ = writeln!(s, "        {}if (nm_j == {}) {{", if j == 0 { "" } else { "else " }, j + 1);
            for (g, stmts, to) in ps {
                let cond = match g {
                    Some(g) => {
                        let gs = script::parse(g, &what)?;
                        let numera_core::ast::StmtKind::Expr(e) = &gs[0].kind else { unreachable!("checked by ChartInfo::new") };
                        format!(" && (nm_g = ({}), nm_g == nm_g && nm_g != 0.0)", tr.expr(e, &known)?)
                    }
                    None => String::new(),
                };
                let _ = writeln!(s, "            if (nm_k == 0{cond}) {{");
                tr.stmts(stmts, &known, 4, &mut s)?;
                let _ = writeln!(s, "                nm_k = {};\n            }}", to + 1);
            }
            let _ = writeln!(s, "        }}");
        }
        let _ = writeln!(s, "        nm_j = nm_k;\n    }}");
        for (k, o) in f.outputs.iter().enumerate() {
            let w = f.out_w[k];
            if w > 1 {
                let _ = writeln!(s, "    if (nm_o{k}) {{ int i; for (i = 0; i < {w}; ++i) nm_o{k}[i] = v_{o}[i]; }}");
            } else if k > 0 {
                let _ = writeln!(s, "    if (nm_o{k}) *nm_o{k} = v_{o};");
            }
        }
        if f.out_w[0] > 1 {
            let _ = writeln!(s, "    return 0.0;\n}}\n");
            // element k of its first output, for vector expressions (unused ones draw no warning)
            let ins: Vec<&str> = args.iter().take(f.reads.len() + f.inputs.len()).map(String::as_str).collect();
            let names: Vec<String> = ins.iter().map(|a| a.rsplit([' ', '*']).next().unwrap().to_string()).collect();
            let rest: Vec<&str> = std::iter::once("nm_r").chain((1..f.outputs.len()).map(|_| "NULL")).collect();
            let all: Vec<String> = names.into_iter().chain(rest.iter().map(|x| x.to_string())).collect();
            let _ = writeln!(
                s,
                "static inline real_t {fprefix}{n}_e({}int nm_k)\n{{\n    real_t nm_r[{w}];\n    {fprefix}{n}({});\n    return nm_r[nm_k];\n}}\n",
                ins.iter().map(|a| format!("{a}, ")).collect::<String>(),
                all.join(", "),
                n = f.name,
                w = f.out_w[0]
            );
        } else {
            let _ = writeln!(s, "    return v_{};\n}}\n", f.outputs[0]);
        }
    }
    Ok(s)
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
        CTranslator { known: &self.known, what: &format!("{}: {what}", self.id), vectors: &self.vectors, funcs: &self.funcs }.block(&stmts, ind + 1, s)?;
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
                let cond = if c == info.root() { format!("!nm_l{c} && {} != 0.0", self.active(k)) } else { format!("{} != 0.0 && !nm_l{c} && {} != 0.0", self.active(c), self.active(k)) };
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
        let tr = CTranslator { known: &self.known, what: self.id, vectors: &self.vectors, funcs: &self.funcs };
        self.action(&info.pre[st], &format!("durations in {}", self.name(st)), ind, s)?;
        for (j, t) in info.trans.iter().enumerate() {
            if t.from != st {
                continue;
            }
            let mut conds = vec![format!("!{done}")];
            if let Some(ev) = t.event {
                conds.push(format!("e_{}", info.events[ev].name));
            }
            // times in double (also on a single-precision board: see `codegen::c_time`)
            use crate::codegen::{c_time, c_time_var};
            let tin = format!("(t - {})", entry_time(p + info.off_tin(st)));
            let eps = c_time_var("eps");
            if let Some(a) = t.after {
                conds.push(format!("{tin} >= {} - {eps}", c_time(a)));
            }
            if let Some(b) = t.before {
                conds.push(format!("{tin} < {} - {eps}", c_time(b)));
            }
            if let (Some(pd), Some(slot)) = (t.every, t.slot) {
                conds.push(format!("{tin} >= ({} + {}) * {} - {eps}", c_time_var(&format!("XD[{}]", p + info.off_counter(slot))), c_time(1.0), c_time(pd)));
            }
            if let (Some(c), Some(slot)) = (t.count, t.slot) {
                conds.push(format!("XD[{}] >= {c}.0", p + info.off_counter(slot)));
            }
            let _ = j;
            let what = t.label.replace('→', "->");
            conds.extend(c_guards(&t.guards, &tr, &self.known, &what)?);
            let _ = writeln!(s, "{pad}if ({}) {{  /* {what} */", conds.join(" && "));
            let pad2 = "    ".repeat(ind + 1);
            let _ = writeln!(s, "{pad2}{done} = 1;");
            if t.internal {
                let _ = writeln!(s, "{pad2}XD[{}] += 1.0;", p + info.off_counter(t.slot.unwrap()));
                self.action(&t.action, &format!("action of {what}"), ind + 1, s)?;
            } else if t.whole {
                let root = info.root();
                let _ = writeln!(s, "{pad2}nm_l{root} = 1;");
                for &k in info.children[root].iter().rev() {
                    self.exit_state(k, ind + 1, s)?;
                }
                self.action(&t.action, &format!("action of {what}"), ind + 1, s)?;
                for &k in &info.children[root] {
                    if k == t.path[0] { self.enter_path(&t.path, 0, ind + 1, s)? } else { self.enter_default(k, false, ind + 1, s)? }
                }
            } else {
                self.exit_state(t.exit, ind + 1, s)?;
                self.action(&t.action, &format!("action of {what}"), ind + 1, s)?;
                self.enter_path(&t.path, 0, ind + 1, s)?;
            }
            let _ = writeln!(s, "{pad}}}");
        }
        let _ = writeln!(s, "{pad}if (!{done}) {{");
        self.action(&info.states[st].during, &format!("during of {}", self.name(st)), ind + 1, s)?;
        self.flow(st, FlowWhen::During, ind + 1, s)?;
        self.exec_container(st, ind + 1, s)?;
        let _ = writeln!(s, "{pad}}}");
        Ok(())
    }
    fn exit_state(&self, st: usize, ind: usize, s: &mut String) -> Result<(), String> {
        let info = self.info;
        let pad = "    ".repeat(ind);
        let _ = writeln!(s, "{pad}if ({} != 0.0) {{  /* exit {} */", self.active(st), self.name(st));
        if info.parallel[st] && !info.children[st].is_empty() {
            let _ = writeln!(s, "{pad}    nm_l{st} = 1;");
        }
        let kids: Vec<usize> = if info.parallel[st] { info.children[st].iter().rev().copied().collect() } else { info.children[st].clone() };
        for k in kids {
            self.exit_state(k, ind + 1, s)?;
        }
        self.action(&info.states[st].exit, &format!("exit of {}", self.name(st)), ind + 1, s)?;
        self.flow(st, FlowWhen::Exit, ind + 1, s)?;
        let _ = writeln!(s, "{pad}    {} = 0.0; XD[{}] = {st}.0;", self.active(st), self.p + info.off_hist(info.parent[st]));
        let _ = writeln!(s, "{pad}}}");
        Ok(())
    }
    fn enter_self(&self, st: usize, ind: usize, s: &mut String) -> Result<(), String> {
        let info = self.info;
        let pad = "    ".repeat(ind);
        let _ = writeln!(s, "{pad}{} = 1.0; {} = t;  /* enter {} */", self.active(st), entry_time(self.p + info.off_tin(st)), self.name(st));
        for t in &info.trans {
            if let (true, Some(slot)) = (t.from == st, t.slot) {
                let _ = writeln!(s, "{pad}XD[{}] = 0.0;", self.p + info.off_counter(slot));
            }
        }
        self.action(&info.states[st].entry, &format!("entry of {}", self.name(st)), ind, s)?;
        self.flow(st, FlowWhen::Entry, ind, s)
    }
    /// The flow of state `st`, if it runs after the action `w`.
    fn flow(&self, st: usize, w: FlowWhen, ind: usize, s: &mut String) -> Result<(), String> {
        if self.info.flow_when[st] != w {
            return Ok(());
        }
        self.action(&self.info.flows[st], &format!("flow of {}", self.name(st)), ind, s)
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
            return self.enter_initial(c, deeper, ind, s);
        }
        let pad = "    ".repeat(ind);
        let h = format!("XD[{}]", self.p + info.off_hist(c));
        for (n, &k) in kids.iter().enumerate() {
            let _ = writeln!(s, "{pad}{}if ({h} == {k}.0) {{", if n == 0 { "" } else { "else " });
            self.enter_default(k, deeper, ind + 1, s)?;
            let _ = writeln!(s, "{pad}}}");
        }
        let _ = writeln!(s, "{pad}else {{");
        self.enter_initial(c, deeper, ind + 1, s)?;
        let _ = writeln!(s, "{pad}}}");
        Ok(())
    }
    /// Enter the default substate of `c`: its initial one, or the first default path through
    /// junctions whose guards hold (the last one has none).
    fn enter_initial(&self, c: usize, deeper: bool, ind: usize, s: &mut String) -> Result<(), String> {
        let info = self.info;
        let paths: Vec<&DefaultPath> = info.defaults.iter().filter(|d| d.of == c).collect();
        if paths.is_empty() {
            return self.enter_default(info.initial[c], deeper, ind, s);
        }
        let pad = "    ".repeat(ind);
        let tr = CTranslator { known: &self.known, what: self.id, vectors: &self.vectors, funcs: &self.funcs };
        for (i, d) in paths.iter().enumerate() {
            let what = d.label.replace('→', "->");
            let conds = c_guards(&d.guards, &tr, &self.known, &what)?;
            let head = if conds.is_empty() { "{".to_string() } else { format!("if ({}) {{", conds.join(" && ")) };
            let _ = writeln!(s, "{pad}{}{head}  /* {what} */", if i == 0 { "" } else { "else " });
            self.action(&d.action, &format!("action of {what}"), ind + 1, s)?;
            self.enter_default(d.to, deeper, ind + 1, s)?;
            let _ = writeln!(s, "{pad}}}");
        }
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

/// Where a state's entry time `XD[k]` is kept in C: in `XD` itself, or on a single-precision board
/// in `CT[k]`, a `double` array of the same size (`codegen` declares it), as a time in float would
/// lose the chart's timers after about a day (float's step at 1e5 s is 8 ms).
pub(crate) fn entry_time(k: usize) -> String {
    if crate::codegen::in_float() { format!("CT[{k}]") } else { format!("XD[{k}]") }
}

/// C that copies a chart's `n` state values from `XD[from]` to `XD[to]` (and on a single-precision
/// board its entry times in `CT`, see [`entry_time`]).
pub(crate) fn c_copy_state(n: usize, to: usize, from: usize) -> String {
    if crate::codegen::in_float() {
        format!("for (j = 0; j < {n}; ++j) {{ XD[{to} + j] = XD[{from} + j]; CT[{to} + j] = CT[{from} + j]; }}")
    } else {
        format!("for (j = 0; j < {n}; ++j) XD[{to} + j] = XD[{from} + j];")
    }
}

/// C for one chart execution. `base` is the offset of the chart state in `XD` (the
/// committed copy; the pending copy follows), `ins`/`evs` the C expressions of the data
/// input elements (one after the other) and input events, `fired` (exact charts) the C
/// expression of whether input event j was located at this instant, `outs` where each
/// output port's held values start in `H`, and `fprefix` the prefix of the C names of the
/// graphical functions ([`emit_c_functions`]).
#[allow(clippy::too_many_arguments)]
pub fn emit_c(info: &ChartInfo, id: &str, base: usize, ins: &[String], evs: &[String], fired: &dyn Fn(usize) -> String, outs: &[usize], fprefix: &str, indent: usize) -> Result<String, String> {
    let pad = "    ".repeat(indent);
    let n = info.size();
    let p = base + n; // pending copy
    let mut s = String::new();
    let (known, vectors, funcs) = c_env(info, fprefix);
    let em = Emit { info, id, known: known.clone(), vectors, funcs, p };
    let _ = writeln!(s, "{pad}{{");
    let _ = writeln!(s, "{pad}    int j, nm_pass, nm_q[{MAX_EVENTS}], nm_qh = 0, nm_qn = 0;");
    let _ = writeln!(s, "{pad}    real_t nm_g = 0.0, nm_sn = 0.0;");
    let _ = writeln!(s, "{pad}    {}", c_copy_state(n, p, base));
    c_decls(info, p, ins, false, &format!("{pad}    "), &mut s);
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
    // in name order: the generated C is the same on every run
    let mut names: Vec<&String> = known.iter().collect();
    names.sort();
    let voids: String = names
        .into_iter()
        .map(|n| format!("(void)v_{n}; "))
        .chain(info.events.iter().map(|e| format!("(void)e_{}; ", e.name)))
        .collect();
    let _ = writeln!(s, "{pad}    (void)eps; (void)nm_g; (void)nm_sn; (void)nm_q; (void)nm_qh; {voids}");
    let pars: Vec<usize> = (0..=info.root()).filter(|&c| info.parallel[c] && !info.children[c].is_empty()).collect();
    for &c in &pars {
        let _ = writeln!(s, "{pad}    int nm_l{c} = 0;\n{pad}    (void)nm_l{c};");
    }
    let _ = writeln!(s, "{pad}    for (nm_pass = 0; ; ++nm_pass) {{");
    let ind = indent + 2;
    let pad2 = "    ".repeat(ind);
    for &c in &pars {
        let _ = writeln!(s, "{pad2}nm_l{c} = 0;");
    }
    let _ = writeln!(s, "{pad2}if (XD[{p}] == 0.0) {{");
    let _ = writeln!(s, "{pad2}    XD[{p}] = 1.0;");
    em.enter_children(info.root(), false, ind + 1, &mut s)?;
    let _ = writeln!(s, "{pad2}}} else {{");
    for (k, slot, ev) in info.counted() {
        let _ = writeln!(s, "{pad2}    if (e_{} && {} != 0.0) XD[{}] += 1.0;  /* count {} in {} */", info.events[ev].name, em.active(k), p + info.off_counter(slot), info.events[ev].name, em.name(k));
    }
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
    let store = |s: &mut String, name: &str, o: usize, w: usize| {
        if w == 1 {
            let _ = writeln!(s, "{pad}    XD[{o}] = v_{name};");
        } else {
            let _ = writeln!(s, "{pad}    for (j = 0; j < {w}; ++j) XD[{o} + j] = v_{name}[j];");
        }
    };
    for (j, name) in info.outputs.iter().enumerate() {
        store(&mut s, name, p + info.off_out(j), info.out_w[j]);
    }
    for (j, (name, v)) in info.vars.iter().enumerate() {
        store(&mut s, name, p + info.off_var(j), v.len());
    }
    if info.state_output {
        let _ = writeln!(s, "{pad}    if (XD[{p}] != 0.0) {{");
        em.state_number(info.root(), indent + 2, &mut s);
        let _ = writeln!(s, "{pad}    }}");
    }
    let no = info.outputs.len();
    let ne = info.out_events.len();
    for (j, &o) in outs.iter().enumerate() {
        if j < no {
            for k in 0..info.out_w[j] {
                let _ = writeln!(s, "{pad}    H[{}] = XD[{}];", o + k, p + info.off_out(j) + k);
            }
        } else if j < no + ne {
            let _ = writeln!(s, "{pad}    H[{o}] = XD[{}];", p + info.off_sent(j - no));
        } else {
            let _ = writeln!(s, "{pad}    H[{o}] = nm_sn;");
        }
    }
    let _ = writeln!(s, "{pad}}}");
    Ok(s)
}

/// C that sets `z[n]` to the value of each trigger of an exact chart, from the committed
/// chart state at `base`, the data input elements `ins` and the event signals `evs`.
#[allow(clippy::too_many_arguments)]
pub fn emit_c_triggers(info: &ChartInfo, id: &str, base: usize, ins: &[String], evs: &[String], z: &str, fprefix: &str, indent: usize) -> Result<String, String> {
    let pad = "    ".repeat(indent);
    let mut s = String::new();
    let (known, vectors, funcs) = c_env(info, fprefix);
    let tr = CTranslator { known: &known, what: id, vectors: &vectors, funcs: &funcs };
    let _ = writeln!(s, "{pad}{{");
    c_decls(info, base, ins, true, &format!("{pad}    "), &mut s);
    // in name order: the generated C is the same on every run
    let mut names: Vec<&String> = known.iter().collect();
    names.sort();
    let voids: String = names.into_iter().map(|n| format!("(void)v_{n}; ")).collect();
    let _ = writeln!(s, "{pad}    real_t nm_g = 0.0;\n{pad}    (void)nm_g; {voids}");
    let on = |k: usize| format!("XD[{base}] != 0.0 && XD[{}] != 0.0", base + info.off_active(k));
    for (n, trig) in info.triggers.iter().enumerate() {
        let v = match *trig {
            Trigger::Event { port, .. } => evs[port].clone(),
            Trigger::Guard(j) => {
                let t = &info.trans[j];
                let conds = c_guards(&t.guards, &tr, &known, &t.label.replace('→', "->"))?;
                format!("({}) ? (({}) ? 1.0 : -1.0) : -1.0", on(t.from), conds.join(" && "))
            }
            Trigger::Duration(k) => {
                let (st, c) = &info.durations[k];
                let conds = c_guards(std::slice::from_ref(c), &tr, &known, &format!("duration {} in {}", k + 1, info.states[*st].name))?;
                format!("({}) ? (({}) ? 1.0 : -1.0) : -1.0", on(*st), conds.join(" && "))
            }
            Trigger::Timer(j) => {
                let t = &info.trans[j];
                use crate::codegen::{c_time, c_time_var};
                let t0 = entry_time(base + info.off_tin(t.from));
                let at = match (t.every, t.slot) {
                    (Some(pd), Some(slot)) => format!("{t0} + ({} + {}) * {}", c_time_var(&format!("XD[{}]", base + info.off_counter(slot))), c_time(1.0), c_time(pd)),
                    _ => format!("{t0} + {}", c_time(t.after.unwrap_or(0.0))),
                };
                format!("({}) ? t - ({at}) : -{}", on(t.from), c_time(1.0))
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
