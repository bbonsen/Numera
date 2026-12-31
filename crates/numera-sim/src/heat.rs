//! The `heat1d` block: heat conduction in a rod (or a slab, per unit area),
//!
//! ```text
//! ρ·cp·∂T/∂t = ∂/∂x (k·∂T/∂x) + q,   0 ≤ x ≤ L
//! ```
//!
//! with a temperature or a heat flux into the rod given at each end, by the method of lines.
//!
//! Space: the finite-volume scheme of [`crate::pdepe`] for m = 0 (Skeel & Berzins) on a
//! uniform mesh of `nodes` points, h = L/(nodes − 1): each node balances the conductive
//! fluxes k·(Tⱼ − Tᵢ)/h through the midpoints to its neighbours against ρ·cp·Vᵢ·dTᵢ/dt − q·Vᵢ,
//! with Vᵢ = h inside and h/2 at an end. A temperature end is the input itself (not a state;
//! pdepe's algebraic Dirichlet row solved); a flux end is a state whose half cell also takes
//! the flux input (W/m², positive into the rod). Total energy is conserved exactly: with both
//! ends given as fluxes, d/dt Σ ρ·cp·Vᵢ·Tᵢ = q_left + q_right + q·L.
//!
//! Since k, ρ and cp are constants and the boundary conditions linear, the result is a linear
//! system x' = A x + B u, y = C x + D u ([`Ss`]): the block runs, linearizes and generates C
//! as a `state_space` block does, with its inputs on separate ports (left, right, and the
//! source q in W/m³ when `source` is set). A is tridiagonal, and the C keeps only its nonzero
//! terms. The outputs are the temperatures at the nodes, or at the given `points` (linear
//! between nodes, so a temperature end shows up as a direct feedthrough there).

use crate::model::{HeatBc, Solver, Ss, Vals};

/// An explicit fixed-step solver is stable for the rod only with dt·λ below its limit (2 for
/// Euler, 2.785 for RK4), λ = 4α/h² bounding the fastest mode's rate (α = k/(ρ·cp)); refuse
/// a larger dt with the largest that works.
pub fn check_step(solver: Solver, dt: f64, length: f64, nodes: usize, k: f64, rho: f64, cp: f64) -> Result<(), String> {
    let (limit, name) = match solver {
        Solver::Euler => (2.0, "euler"),
        Solver::Rk4 => (2.785, "rk4"),
        _ => return Ok(()),
    };
    let h = length / (nodes.max(2) - 1) as f64;
    let rate = 4.0 * k / (rho * cp) / (h * h);
    if dt * rate > limit {
        return Err(format!(
            "with {nodes} nodes its fastest mode has a rate of {rate:.4} 1/s, for which the fixed-step {name} solver is stable only up to dt = {:.4}, \
             not {dt}: use a smaller dt, fewer nodes, or a stiff solver (rodas4, or ros2 at a fixed step)",
            limit / rate
        ));
    }
    Ok(())
}

/// The most states whose eigenvalues [`check_ss_step`] computes (beyond, it checks nothing).
const MOST_CHECKED: usize = 400;

/// An explicit fixed-step solver keeps a decaying mode λ (Re λ < 0) of `ẋ = A x` decaying only
/// when dt·λ lies in its stability region (|R(dt·λ)| ≤ 1, R(z) = 1 + z for Euler and the
/// Taylor polynomial of degree 4 for RK4). Refuse a dt outside it for the fastest such mode,
/// with the largest dt that works (as for `heat1d`; a reduced PDE is a `state_space` block).
/// Modes that do not decay (Re λ ≥ 0) are the model's own and not checked.
pub fn check_ss_step(solver: Solver, dt: f64, a: &[Vec<f64>]) -> Result<(), String> {
    let name = match solver {
        Solver::Euler => "euler",
        Solver::Rk4 => "rk4",
        _ => return Ok(()),
    };
    let n = a.len();
    if n == 0 || n > MOST_CHECKED || a.iter().any(|r| r.len() != n || r.iter().any(|v| !v.is_finite())) {
        return Ok(());
    }
    let Ok(eig) = numera_core::Matrix::from_rows(a).eigenvalues() else { return Ok(()) };
    let amp = |h: f64, (re, im): (f64, f64)| -> f64 {
        let z = (h * re, h * im);
        let mul = |a: (f64, f64), b: (f64, f64)| (a.0 * b.0 - a.1 * b.1, a.0 * b.1 + a.1 * b.0);
        // R(z) = Σ z^k / k! up to the solver's order, by Horner
        let order = if solver == Solver::Euler { 1 } else { 4 };
        let mut r = (1.0, 0.0);
        for k in (1..=order).rev() {
            let t = mul(r, z);
            r = (1.0 + t.0 / k as f64, t.1 / k as f64);
        }
        r.0.hypot(r.1)
    };
    let tol = 1e-9;
    let mut worst: Option<(f64, (f64, f64))> = None;
    for &l in eig.iter().filter(|l| l.0 < 0.0) {
        if amp(dt, l) <= 1.0 + tol {
            continue;
        }
        // the largest stable step for this mode: stable just above 0, unstable at dt
        let (mut lo, mut hi) = (0.0, dt);
        for _ in 0..60 {
            let mid = 0.5 * (lo + hi);
            if amp(mid, l) <= 1.0 + tol {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        if worst.is_none_or(|(w, _)| lo < w) {
            worst = Some((lo, l));
        }
    }
    match worst {
        None => Ok(()),
        Some((h, (re, im))) => {
            let mode = if im.abs() > 1e-12 * re.abs() { format!("{re:.4} ± {:.4}i", im.abs()) } else { format!("{re:.4}") };
            Err(format!(
                "its fastest decaying mode has the eigenvalue {mode} 1/s, for which the fixed-step {name} solver is stable only up to dt = {h:.4}, \
                 not {dt}: use a smaller dt, fewer states (modes), or a stiff solver (rodas4, or ros2 at a fixed step)"
            ))
        }
    }
}

/// The state-space realisation of a `heat1d` block.
#[allow(clippy::too_many_arguments)]
pub fn heat_ss(length: f64, nodes: usize, k: f64, rho: f64, cp: f64, left: HeatBc, right: HeatBc, t0: &Vals, source: bool, points: &[f64]) -> Result<Ss, String> {
    if !(length > 0.0 && length.is_finite()) {
        return Err(format!("the length must be > 0 (got {length})"));
    }
    if nodes < 3 {
        return Err(format!("it needs at least 3 nodes (got {nodes})"));
    }
    for (name, v) in [("k", k), ("rho", rho), ("cp", cp)] {
        if !(v > 0.0 && v.is_finite()) {
            return Err(format!("{name} must be > 0 (got {v})"));
        }
    }
    if t0.len() != 1 && t0.len() != nodes {
        return Err(format!("t0 must be one temperature or one per node ({nodes}), not {}", t0.len()));
    }
    if let Some(p) = points.iter().find(|p| !(**p >= 0.0 && **p <= length)) {
        return Err(format!("the output point {p} is outside the rod (0 to {length})"));
    }
    let h = length / (nodes - 1) as f64;
    // inputs: 0 left, 1 right, 2 the source
    let m = 2 + source as usize;
    // the node of each state, and the state (or the input) of each node
    #[derive(Clone, Copy)]
    enum Node {
        State(usize),
        Input(usize),
    }
    let mut of = Vec::with_capacity(nodes);
    let mut at = Vec::new();
    for i in 0..nodes {
        let end = if i == 0 { Some((left, 0)) } else if i == nodes - 1 { Some((right, 1)) } else { None };
        match end {
            Some((HeatBc::Temperature, input)) => of.push(Node::Input(input)),
            _ => {
                of.push(Node::State(at.len()));
                at.push(i);
            }
        }
    }
    let n = at.len();
    let (mut a, mut b) = (vec![vec![0.0; n]; n], vec![vec![0.0; m]; n]);
    let g = k / h;
    for (r, &i) in at.iter().enumerate() {
        let end = i == 0 || i == nodes - 1;
        let cap = rho * cp * if end { h / 2.0 } else { h };
        for j in [i.wrapping_sub(1), i + 1].into_iter().filter(|&j| j < nodes) {
            a[r][r] -= g / cap;
            match of[j] {
                Node::State(s) => a[r][s] += g / cap,
                Node::Input(q) => b[r][q] += g / cap,
            }
        }
        if end {
            // the flux into the rod at this end
            b[r][if i == 0 { 0 } else { 1 }] += 1.0 / cap;
        }
        if source {
            b[r][2] += 1.0 / (rho * cp);
        }
    }
    // outputs: the nodes, or the points between them
    let weights: Vec<Vec<(usize, f64)>> = if points.is_empty() {
        (0..nodes).map(|i| vec![(i, 1.0)]).collect()
    } else {
        points
            .iter()
            .map(|&p| {
                let s = (p / h).min((nodes - 1) as f64);
                let j = (s.floor() as usize).min(nodes - 2);
                let f = s - j as f64;
                if f == 0.0 { vec![(j, 1.0)] } else if f == 1.0 { vec![(j + 1, 1.0)] } else { vec![(j, 1.0 - f), (j + 1, f)] }
            })
            .collect()
    };
    let (mut c, mut d) = (vec![vec![0.0; n]; weights.len()], vec![vec![0.0; m]; weights.len()]);
    for (r, w) in weights.iter().enumerate() {
        for &(i, f) in w {
            match of[i] {
                Node::State(s) => c[r][s] += f,
                Node::Input(q) => d[r][q] += f,
            }
        }
    }
    let x0 = at.iter().map(|&i| t0.get(i)).collect();
    Ok(Ss { a, b, c, d, x0 })
}

/// The C of a `heat1d` block's state-space input `q`: (port, element).
pub fn input_port(q: usize) -> (usize, usize) {
    (q, 0)
}
