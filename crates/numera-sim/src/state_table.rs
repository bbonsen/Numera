//! State transition tables: a state machine written as a table.
//!
//! A `state_table` block has named `inputs` and `outputs` (as a chart), `params`, and a row
//! per state: its `entry`, `during` and `exit` actions, and the transitions that leave it, in
//! order of priority. A transition has a condition (`guard`, a Numera expression of the
//! inputs, outputs and parameters), or a time (`after` seconds in the state, or `every`
//! seconds), an `event` that must be present, an `action` and the state it goes `to`:
//!
//! ```json
//! { "id": "heater", "type": "state_table", "inputs": ["temp"], "outputs": ["power"],
//!   "states": [ { "name": "Off", "entry": "power = 0;" },
//!               { "name": "On", "entry": "power = 1;" } ],
//!   "transitions": [ { "from": "Off", "guard": "temp < 20", "to": "On" },
//!                    { "from": "On", "guard": "temp > 22", "to": "Off" },
//!                    { "from": "On", "after": 600, "to": "Off" } ] }
//! ```
//!
//! It starts in the first state. At each execution (its sample time `ts`, default `dt`) the
//! transitions of the active state are tried in the order they are listed and the first one
//! whose condition holds is taken (exit, action, entry); otherwise the state's `during`
//! action runs. Its `events` are a chart's: input events (ports after the data inputs, on a
//! rising, falling or either edge, or counted), local events (`send(name)` in an action) and
//! output events (ports after the outputs). It is the same as a chart without substates or a
//! drawing: the block becomes such a chart, so it simulates, linearizes and generates C as
//! one. [`check`] refuses unknown states and events, substates, and transitions that come
//! after one without a condition or event (they are never taken); states that no transition
//! reaches are notes.

use crate::model::{Block, BlockKind, ChartEvent, ChartState, EventScope, Transition};
use std::collections::BTreeMap;

/// Check a state transition table; returns notes (states never reached) or the first error.
pub fn check(id: &str, states: &[ChartState], transitions: &[Transition], events: &[ChartEvent]) -> Result<Vec<String>, String> {
    let shown = id.replace(crate::model::PATH_SEP, "/");
    let err = |m: String| Err(format!("{shown}: {m}"));
    if states.is_empty() {
        return err("a state transition table needs at least one state".into());
    }
    for (k, s) in states.iter().enumerate() {
        if s.name.trim().is_empty() {
            return err(format!("state {} has no name", k + 1));
        }
        if states[..k].iter().any(|o| o.name == s.name) {
            return err(format!("there are two states named {}", s.name));
        }
        if s.parent.is_some() || s.parallel || s.history.is_some() || s.initial.is_some() {
            return err(format!("state {}: a state transition table has no substates (use a chart for those)", s.name));
        }
    }
    for (k, e) in events.iter().enumerate() {
        if e.name.trim().is_empty() {
            return err(format!("event {} has no name", k + 1));
        }
        if events[..k].iter().any(|o| o.name == e.name) {
            return err(format!("there are two events named {}", e.name));
        }
    }
    let known = |n: &str| states.iter().any(|s| s.name == n);
    for (k, t) in transitions.iter().enumerate() {
        let which = format!("transition {} (from {} to {})", k + 1, t.from, t.to);
        if !known(&t.from) {
            return err(format!("{which}: there is no state {}", t.from));
        }
        if !known(&t.to) {
            return err(format!("{which}: there is no state {}", t.to));
        }
        if let Some(e) = t.event.as_deref() {
            match events.iter().find(|x| x.name == e) {
                None => return err(format!("{which}: there is no event {e}")),
                Some(x) if x.scope == EventScope::Output => {
                    return err(format!("{which}: {e} is an output event: it is sent, not received"));
                }
                _ => {}
            }
        }
        let always = t.guard.as_deref().is_none_or(|g| g.trim().is_empty()) && t.after.is_none() && t.before.is_none() && t.every.is_none() && t.event.is_none();
        if always {
            if let Some(later) = transitions[k + 1..].iter().position(|o| o.from == t.from) {
                return err(format!(
                    "{which} has no condition, so it is always taken and transition {} after it never is; \
                     give it a condition or an event, or move it last",
                    k + 2 + later
                ));
            }
        }
    }
    // states reached from the first
    let mut seen = vec![false; states.len()];
    seen[0] = true;
    let mut todo = vec![0];
    while let Some(i) = todo.pop() {
        for t in transitions.iter().filter(|t| t.from == states[i].name) {
            let j = states.iter().position(|s| s.name == t.to).unwrap();
            if !seen[j] {
                seen[j] = true;
                todo.push(j);
            }
        }
    }
    Ok(states.iter().zip(&seen).filter(|(_, s)| !**s).map(|(st, _)| format!("state {} is never reached: no transition leads to it from {}", st.name, states[0].name)).collect())
}

/// Turn every state transition table into the chart it stands for (after checking it).
pub fn lower(blocks: &mut [Block]) -> Result<(), String> {
    for b in blocks.iter_mut() {
        let BlockKind::StateTable { inputs, outputs, events, states, transitions, params, ts } = &b.kind else { continue };
        check(&b.id, states, transitions, events)?;
        b.kind = BlockKind::Chart {
            inputs: inputs.clone(),
            outputs: outputs.clone(),
            events: events.clone(),
            variables: BTreeMap::new(),
            params: params.iter().map(|(k, v)| (k.clone(), (*v).into())).collect(),
            states: states.clone(),
            transitions: transitions.clone(),
            junctions: Vec::new(),
            functions: Vec::new(),
            sizes: BTreeMap::new(),
            initial: Some(states[0].name.clone()),
            state_output: false,
            parallel: false,
            exact: false,
            ts: *ts,
        };
    }
    Ok(())
}
