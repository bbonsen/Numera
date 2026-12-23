//! Truth tables: conditions, decisions and actions in a grid.
//!
//! A `truth_table` block has named `inputs` and `outputs` (as a chart), a list of
//! `conditions` (Numera expressions of the inputs and `params`), a list of `actions` (Numera
//! code that sets outputs) and `decisions`: one column per decision, giving for each condition
//! `T` (true), `F` (false) or `-` (either), and the actions it runs (1-based, in order).
//!
//! ```json
//! { "id": "fan", "type": "truth_table", "inputs": ["temp", "door"], "outputs": ["speed"],
//!   "conditions": ["temp > 30", "door > 0"],
//!   "actions": ["speed = 2;", "speed = 1;", "speed = 0;"],
//!   "decisions": [ { "values": ["T", "F"], "actions": [1] },
//!                  { "values": ["T", "T"], "actions": [2] },
//!                  { "values": ["-", "-"], "actions": [3] } ] }
//! ```
//!
//! At each execution (its sample time `ts`, default `dt`) every condition is evaluated once,
//! then the first decision whose column matches runs its actions; outputs that no action sets
//! keep their value (0 at first). The table is checked before it runs: every combination of
//! the conditions must be matched by some decision (a last column of `-` is the default), and
//! a decision that earlier ones match in every case it covers can never be taken. Both are
//! errors; a decision that shares some cases with an earlier one is allowed (the earlier one
//! wins) and listed by [`check`] as a note.
//!
//! The block becomes a chart with one state whose entry and during actions are the table as
//! `if`/`elseif`, so it simulates, linearizes and generates C as a chart does.

use crate::model::{Block, BlockKind, ChartState};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// One decision (column) of a truth table.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Decision {
    /// One entry per condition: `T`, `F` or `-`.
    pub values: Vec<String>,
    /// The actions it runs, 1-based, in order.
    #[serde(default)]
    pub actions: Vec<usize>,
}

/// The most conditions a table may have (every combination is checked).
pub const MAX_CONDITIONS: usize = 16;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Cell {
    T,
    F,
    Any,
}

fn cell(s: &str) -> Option<Cell> {
    match s.trim() {
        "T" | "t" | "1" | "true" => Some(Cell::T),
        "F" | "f" | "0" | "false" => Some(Cell::F),
        "-" | "" | "x" | "X" | "*" => Some(Cell::Any),
        _ => None,
    }
}

fn matches(col: &[Cell], case: u32) -> bool {
    col.iter().enumerate().all(|(c, v)| match v {
        Cell::Any => true,
        Cell::T => case >> c & 1 == 1,
        Cell::F => case >> c & 1 == 0,
    })
}

fn case_text(n: usize, case: u32) -> String {
    (0..n).map(|c| if case >> c & 1 == 1 { "T" } else { "F" }).collect::<Vec<_>>().join(" ")
}

/// Check a table: the errors (missing cases, decisions never taken, malformed columns) as
/// `Err`, otherwise notes about decisions that share cases with earlier ones.
pub fn check(id: &str, conditions: &[String], actions: &[String], decisions: &[Decision]) -> Result<Vec<String>, String> {
    let n = conditions.len();
    if n > MAX_CONDITIONS {
        return Err(format!("{id}: a truth table has at most {MAX_CONDITIONS} conditions, not {n}"));
    }
    if decisions.is_empty() {
        return Err(format!("{id}: the truth table has no decisions"));
    }
    for (k, c) in conditions.iter().enumerate() {
        if c.trim().is_empty() {
            return Err(format!("{id}: condition {} is empty", k + 1));
        }
    }
    let mut cols: Vec<Vec<Cell>> = Vec::new();
    for (d, dec) in decisions.iter().enumerate() {
        if dec.values.len() != n {
            return Err(format!("{id}: decision {} has {} value(s); give one (T, F or -) per condition ({n})", d + 1, dec.values.len()));
        }
        let col = dec
            .values
            .iter()
            .enumerate()
            .map(|(c, v)| cell(v).ok_or_else(|| format!("{id}: decision {}, condition {}: `{v}` is not T, F or -", d + 1, c + 1)))
            .collect::<Result<Vec<_>, _>>()?;
        for &a in &dec.actions {
            if a == 0 || a > actions.len() {
                return Err(format!("{id}: decision {} runs action {a}, but there are {} action(s)", d + 1, actions.len()));
            }
        }
        cols.push(col);
    }
    let all = 1u32 << n;
    // which decision takes each case
    let mut taken_by: Vec<Option<usize>> = vec![None; all as usize];
    let mut missing = Vec::new();
    for case in 0..all {
        taken_by[case as usize] = cols.iter().position(|col| matches(col, case));
        if taken_by[case as usize].is_none() {
            missing.push(case);
        }
    }
    if !missing.is_empty() {
        let shown: Vec<String> = missing.iter().take(4).map(|&c| format!("[{}]", case_text(n, c))).collect();
        let more = if missing.len() > 4 { format!(" and {} more", missing.len() - 4) } else { String::new() };
        return Err(format!(
            "{id}: the truth table misses {} case(s) of its conditions: {}{more} (add decisions, or a last decision of - as the default)",
            missing.len(),
            shown.join(", ")
        ));
    }
    let mut notes = Vec::new();
    for (d, col) in cols.iter().enumerate() {
        let mine: Vec<u32> = (0..all).filter(|&c| matches(col, c)).collect();
        let earlier: Vec<usize> = {
            let mut e: Vec<usize> = mine.iter().filter_map(|&c| taken_by[c as usize]).filter(|&t| t != d).collect();
            e.sort_unstable();
            e.dedup();
            e
        };
        if mine.iter().all(|&c| taken_by[c as usize] != Some(d)) {
            let by: Vec<String> = earlier.iter().map(|e| (e + 1).to_string()).collect();
            return Err(format!(
                "{id}: decision {} is never taken: decision{} {} cover{} every case it matches",
                d + 1,
                if by.len() == 1 { "" } else { "s" },
                by.join(", "),
                if by.len() == 1 { "s" } else { "" }
            ));
        }
        // a last all-`-` column is the default: overlapping is its purpose
        let default = col.iter().all(|c| *c == Cell::Any);
        if !earlier.is_empty() && !default {
            let by: Vec<String> = earlier.iter().map(|e| (e + 1).to_string()).collect();
            notes.push(format!("{id}: decision {} shares cases with decision {} (the earlier one is taken)", d + 1, by.join(", ")));
        }
    }
    Ok(notes)
}

/// The Numera code of a table: the conditions once each, then the decisions as
/// `if`/`elseif`. `nm_c<k>` hold the condition values.
pub fn code(conditions: &[String], actions: &[String], decisions: &[Decision]) -> String {
    let mut s = String::new();
    for (k, c) in conditions.iter().enumerate() {
        s.push_str(&format!("nm_c{} = ({}) ~= 0;\n", k + 1, c.trim()));
    }
    for (d, dec) in decisions.iter().enumerate() {
        let terms: Vec<String> = dec
            .values
            .iter()
            .enumerate()
            .filter_map(|(c, v)| match cell(v) {
                Some(Cell::T) => Some(format!("nm_c{}", c + 1)),
                Some(Cell::F) => Some(format!("~nm_c{}", c + 1)),
                _ => None,
            })
            .collect();
        let test = if terms.is_empty() { "1".to_string() } else { terms.join(" && ") };
        s.push_str(&format!("{} {test}\n", if d == 0 { "if" } else { "elseif" }));
        for &a in &dec.actions {
            for line in actions[a - 1].lines() {
                s.push_str(&format!("  {line}\n"));
            }
        }
    }
    s.push_str("end\n");
    s
}

/// Replace every truth table among `blocks` by its chart (after [`check`]).
pub fn lower(blocks: &mut [Block]) -> Result<(), String> {
    for b in blocks.iter_mut() {
        let BlockKind::TruthTable { inputs, outputs, conditions, actions, decisions, params, ts } = &b.kind else { continue };
        check(&b.id, conditions, actions, decisions)?;
        let body = code(conditions, actions, decisions);
        let variables: BTreeMap<String, crate::model::Vals> = (1..=conditions.len()).map(|k| (format!("nm_c{k}"), 0.0.into())).collect();
        let state = ChartState {
            name: "table".into(),
            entry: body.clone(),
            during: body,
            exit: String::new(),
            parent: None,
            parallel: false,
            initial: None,
            history: None,
            pos: None,
            size: None,
            flow: None,
        };
        b.kind = BlockKind::Chart {
            inputs: inputs.clone(),
            outputs: outputs.clone(),
            events: Vec::new(),
            variables,
            params: params.iter().map(|(k, v)| (k.clone(), (*v).into())).collect(),
            states: vec![state],
            transitions: Vec::new(),
            junctions: Vec::new(),
            functions: Vec::new(),
            sizes: BTreeMap::new(),
            initial: None,
            state_output: false,
            parallel: false,
            exact: false,
            ts: *ts,
        };
    }
    Ok(())
}
