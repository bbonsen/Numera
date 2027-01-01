//! The structure of a model's Jacobian ∂f/∂x, for the stiff solvers' finite differences.
//!
//! A state moves the outputs of its own block, and from there the outputs of every block it
//! reaches through direct feedthrough; it moves the derivatives of the blocks with states that
//! read any of those outputs (and its own block's). Columns whose rows do not overlap are
//! perturbed together ([`ode::Groups`]): one evaluation per group instead of one per state. In
//! each group only the blocks whose outputs change are evaluated, the others keep the values of
//! one evaluation at the unperturbed point, and only the derivatives of the rows in the group
//! are computed.
//!
//! Each entry is computed with exactly the operations of a column perturbed alone (a row of a
//! group depends on no other column of it), so the Jacobian is the same bit for bit; only the
//! entries outside the structure, which are differences of equal numbers, are now exactly 0.
//!
//! Models whose evaluation has effects beyond its outputs (conditional subsystems, FMUs, state
//! machines, scripts with persistent variables) keep the plain column-by-column Jacobian.

use crate::engine::Compiled;
use crate::model::BlockKind;
use crate::ode::Groups;
use std::sync::Arc;

/// Groups of columns and, per group, the blocks to evaluate (in evaluation order) and the blocks
/// whose derivatives give its rows.
#[derive(Debug)]
pub struct JacPlan {
    pub groups: Arc<Groups>,
    pub blocks: Vec<Vec<usize>>,
    pub derivs: Vec<Vec<usize>>,
}

/// The plan of a compiled model, or None when it would not save evaluations or the model's
/// evaluation has side effects. `ft[d][p]`: block d's outputs depend directly on its input p;
/// `sig_block[s]`: the block that writes signal s.
pub fn plan(c: &Compiled, ft: &[Vec<bool>], sig_block: &[usize]) -> Option<JacPlan> {
    let n = c.n_states;
    let nb = c.model.blocks.len();
    if n < 2 || c.cond.iter().any(Option::is_some) {
        return None;
    }
    // blocks with state an evaluation changes: a physical network starts its Newton iteration
    // from its last solution, so evaluating it less often would change the last bits
    let side_effects = |k: &BlockKind| {
        matches!(
            k,
            BlockKind::PhysicalNetwork(_)
                | BlockKind::Fmu { .. } | BlockKind::Chart { .. } | BlockKind::Script { .. } | BlockKind::StateTable { .. } | BlockKind::Condition { .. } | BlockKind::If { .. } | BlockKind::SwitchCase { .. } | BlockKind::Merge { .. }
        )
    };
    if c.model.blocks.iter().any(|b| side_effects(&b.kind)) {
        return None;
    }
    // readers[b]: (block, directly) for every input that reads an output of block b
    let mut readers: Vec<Vec<(usize, bool)>> = vec![vec![]; nb];
    for d in 0..nb {
        for (p, &s) in c.inputs[d].iter().enumerate() {
            readers[sig_block[s]].push((d, ft[d].get(p).copied().unwrap_or(true)));
        }
    }
    // physical taps read their network's states
    let mut taps: Vec<Vec<usize>> = vec![vec![]; nb];
    for (&t, &net) in &c.tap_of {
        taps[net].push(t);
    }
    let owners: Vec<usize> = (0..nb).filter(|&i| c.block_states(i) > 0).collect();
    // per block with states: the blocks whose outputs its states move, and its rows
    let mut moved: Vec<Vec<usize>> = vec![vec![]; nb];
    let mut rows_of: Vec<Vec<usize>> = vec![vec![]; nb];
    let mut seen = vec![usize::MAX; nb];
    for &b in &owners {
        let mut stack = vec![b];
        seen[b] = b;
        for &t in &taps[b] {
            if seen[t] != b {
                seen[t] = b;
                stack.push(t);
            }
        }
        let mut set = Vec::new();
        let mut rowb = vec![b];
        while let Some(a) = stack.pop() {
            set.push(a);
            for &(d, direct) in &readers[a] {
                if c.block_states(d) > 0 {
                    rowb.push(d);
                }
                if direct && seen[d] != b {
                    seen[d] = b;
                    stack.push(d);
                }
            }
        }
        rowb.sort_unstable();
        rowb.dedup();
        moved[b] = set;
        rows_of[b] = rowb;
    }
    // columns coloured greedily: a column joins the first group none of whose rows it has
    let block_rows = |b: usize| rows_of[b].iter().flat_map(|&d| c.state_offset[d]..c.state_offset[d] + c.block_states(d));
    let mut cols: Vec<Vec<usize>> = Vec::new();
    let mut col_owner: Vec<Vec<usize>> = Vec::new();
    let mut used: Vec<Vec<bool>> = Vec::new();
    let mut rows = vec![Vec::new(); n];
    for &b in &owners {
        let r: Vec<usize> = block_rows(b).collect();
        let first = c.state_offset[b];
        for (col, rows_col) in rows.iter_mut().enumerate().skip(first).take(c.block_states(b)) {
            let g = match used.iter().position(|u| r.iter().all(|&q| !u[q])) {
                Some(g) => g,
                None => {
                    used.push(vec![false; n]);
                    cols.push(Vec::new());
                    col_owner.push(Vec::new());
                    used.len() - 1
                }
            };
            for &q in &r {
                used[g][q] = true;
            }
            cols[g].push(col);
            col_owner[g].push(b);
            *rows_col = r.clone();
        }
    }
    // no saving: each column would be alone
    if cols.len() >= n {
        return None;
    }
    let mut blocks = Vec::with_capacity(cols.len());
    let mut derivs = Vec::with_capacity(cols.len());
    let mut mark = vec![usize::MAX; nb];
    for (g, owners) in col_owner.iter().enumerate() {
        let mut ds = Vec::new();
        for &b in owners {
            for &a in &moved[b] {
                mark[a] = g;
            }
            ds.extend(rows_of[b].iter().copied());
        }
        blocks.push(c.order.iter().copied().filter(|&i| mark[i] == g).collect());
        ds.sort_unstable();
        ds.dedup();
        derivs.push(ds);
    }
    Some(JacPlan { groups: Arc::new(Groups { cols, rows }), blocks, derivs })
}
