//! The simulator's `heat1d` block against `pdepe` on the same problem: both discretize
//! ρ·cp·Tₜ = (k·Tₓ)ₓ + q with the same finite-volume scheme (pdepe's m = 0 on a uniform mesh), so
//! on the same nodes they must agree to the time integrators' tolerance, for temperature ends
//! (also varying in time), heat-flux ends and a source, on every mesh; and refining the mesh
//! moves both towards the PDE's solution at second order.

use numera_core::{Interpreter, Value};
use numera_sim::*;

const LEN: f64 = 1.0;
const K: f64 = 2.0;
const RHO: f64 = 1.5;
const CP: f64 = 2.0;
const TIMES: [f64; 3] = [0.05, 0.2, 0.5];

/// The boundary conditions of a case: the simulator's ends and inputs, and pdepe's bcfun.
struct Case {
    name: &'static str,
    left: &'static str,
    right: &'static str,
    /// the blocks a, b (and q) feeding the ends (and the source)
    inputs: &'static str,
    source: Option<f64>,
    /// pdepe's boundary function: p + q·f = 0 with f = k·Tₓ
    bc: &'static str,
}

const CASES: [Case; 3] = [
    Case {
        name: "temperatures, the left one a sine",
        left: "temperature",
        right: "temperature",
        inputs: r#"{"id":"a","type":"sine","amplitude":3,"frequency":2},{"id":"b","type":"constant","value":1}"#,
        source: None,
        bc: "@(xl, ul, xr, ur, t) deal(ul - 3*sin(4*pi*t), 0, ur - 1, 0)",
    },
    Case {
        // a flux into the rod at the left is −k·Tₓ: k·Tₓ + qL = 0
        name: "a flux in at the left, a temperature at the right, a source",
        left: "flux",
        right: "temperature",
        inputs: r#"{"id":"a","type":"constant","value":5},{"id":"b","type":"constant","value":1},{"id":"q","type":"constant","value":4}"#,
        source: Some(4.0),
        bc: "@(xl, ul, xr, ur, t) deal(5, 1, ur - 1, 0)",
    },
    Case {
        // into the rod at the right is +k·Tₓ: k·Tₓ − qR = 0
        name: "fluxes at both ends",
        left: "flux",
        right: "flux",
        inputs: r#"{"id":"a","type":"constant","value":2},{"id":"b","type":"constant","value":-1}"#,
        source: None,
        bc: "@(xl, ul, xr, ur, t) deal(2, 1, 1, 1)",
    },
];

/// T(x, 0) = x², which meets both temperature ends of the first case at t = 0.
fn t0(n: usize) -> Vec<f64> {
    (0..n).map(|i| (LEN * i as f64 / (n - 1) as f64).powi(2)).collect()
}

/// The block's nodal temperatures at `TIMES`, [time][node].
fn simulated(case: &Case, n: usize) -> Vec<Vec<f64>> {
    let t0: Vec<String> = t0(n).iter().map(|v| v.to_string()).collect();
    let source = if case.source.is_some() { r#","source":true"# } else { "" };
    let m = parse_model(&format!(
        r#"{{"name":"heat","dt":0.001,"t_end":0.5,"solver":"rodas4","rtol":1e-8,"atol":1e-10,"blocks":[{inputs},
        {{"id":"h","type":"heat1d","length":{LEN},"nodes":{n},"k":{K},"rho":{RHO},"cp":{CP},"left":"{left}","right":"{right}","t0":[{t0}]{source}}},
        {{"id":"T","type":"outport"}}],
        "connections":[["a","h:1"],["b","h:2"],["h","T"]{conn}]}}"#,
        inputs = case.inputs,
        left = case.left,
        right = case.right,
        t0 = t0.join(","),
        conn = if case.source.is_some() { r#",["q","h:3"]"# } else { "" },
    ))
    .unwrap();
    let r = simulate(&m).unwrap();
    TIMES
        .iter()
        .map(|&t| {
            let s = r.t.iter().position(|x| (x - t).abs() < 1e-9).unwrap_or_else(|| panic!("no output at t = {t}"));
            (1..=n).map(|i| r.signals[&format!("T[{i}]")][s]).collect()
        })
        .collect()
}

/// pdepe's solution on `n` uniform nodes at `TIMES`, [time][node].
fn by_pdepe(it: &mut Interpreter, case: &Case, n: usize) -> Vec<Vec<f64>> {
    let code = format!(
        r#"
        x = linspace(0, {LEN}, {n}); t = [0 {times}];
        pde = @(x, t, u, dudx) deal({c}, {K}*dudx, {s});
        ic = @(x) x.^2;
        bc = {bc};
        o = odeset("RelTol", 1e-8, "AbsTol", 1e-10);
        sol = pdepe(0, pde, ic, bc, x, t, o);
        u = sol(2:end, :);
        "#,
        times = TIMES.map(|t| t.to_string()).join(" "),
        c = RHO * CP,
        s = case.source.unwrap_or(0.0),
        bc = case.bc,
    );
    it.eval(&code).unwrap_or_else(|e| panic!("{code}: {e}"));
    let u = match it.get_var("u") {
        Some(Value::Num(m)) => m,
        v => panic!("u = {v:?}"),
    };
    assert_eq!((u.rows, u.cols), (TIMES.len(), n));
    (0..TIMES.len()).map(|i| (0..n).map(|j| u.data[i + j * u.rows]).collect()).collect()
}

fn max_diff(a: &[Vec<f64>], b: &[Vec<f64>]) -> f64 {
    a.iter().flatten().zip(b.iter().flatten()).map(|(x, y)| (x - y).abs()).fold(0.0, f64::max)
}

/// The values at the nodes of the coarse mesh (every `step`-th node of the fine one).
fn coarse(fine: &[Vec<f64>], step: usize) -> Vec<Vec<f64>> {
    fine.iter().map(|row| row.iter().step_by(step).copied().collect()).collect()
}

#[test]
fn the_heat1d_block_agrees_with_pdepe_on_every_mesh() {
    let mut it = Interpreter::new();
    numera_sim::register(&mut it);
    for case in &CASES {
        // the PDE's solution, nearly: pdepe on a mesh 4 times finer than the finest below
        let reference = by_pdepe(&mut it, case, 81);
        let mut errors = Vec::new();
        for n in [6, 11, 21] {
            let sim = simulated(case, n);
            let pde = by_pdepe(&mut it, case, n);
            let scale = pde.iter().flatten().fold(1.0f64, |m, v| m.max(v.abs()));
            let d = max_diff(&sim, &pde);
            eprintln!("{}, {n} nodes: block − pdepe {d:.2e} (scale {scale:.2})", case.name);
            assert!(d < 1e-5 * scale, "{}, {n} nodes: the block and pdepe differ by {d:e}", case.name);
            errors.push(max_diff(&sim, &coarse(&reference, 80 / (n - 1))));
        }
        eprintln!("{}: error against 81 nodes {errors:?}", case.name);
        // the discretization error (the same for both) falls by about 4 per halving of h
        for w in errors.windows(2) {
            let ratio = w[0] / w[1];
            assert!(ratio > 3.0 && ratio < 5.5, "{}: errors {errors:?} (ratio {ratio})", case.name);
        }
    }
}
