//! The stiff solvers' Jacobian by the model's structure (groups of columns, only the blocks that
//! change evaluated) gives the same results as column by column, with fewer evaluations.

use numera_sim::engine::{simulate_final, Compiled, SimResult};
use serde_json::json;

fn interp() -> numera_core::interp::Interpreter {
    let mut it = numera_core::interp::Interpreter::new();
    numera_sim::register(&mut it);
    it
}

/// Independent loops: a gain, a saturation, an integrator and a first-order lag each.
fn chains(n: usize, solver: &str) -> serde_json::Value {
    let mut blocks = vec![json!({"id": "ref", "type": "sine", "frequency": 0.5})];
    let mut conns = vec![];
    for i in 0..n {
        let p = |s: &str| format!("c{i}_{s}");
        blocks.extend([
            json!({"id": p("e"), "type": "sum", "signs": "+-"}),
            json!({"id": p("k"), "type": "gain", "k": 2.0 + i as f64 * 0.1}),
            json!({"id": p("sat"), "type": "saturation", "lower": -5, "upper": 5}),
            json!({"id": p("i"), "type": "integrator"}),
            json!({"id": p("g"), "type": "transfer_fn", "num": [1], "den": [0.001, 0.2, 1]}),
            json!({"id": p("y"), "type": "scope"}),
        ]);
        conns.extend([
            json!(["ref", p("e")]),
            json!([p("g"), format!("{}:2", p("e"))]),
            json!([p("e"), p("k")]),
            json!([p("k"), p("sat")]),
            json!([p("sat"), p("i")]),
            json!([p("i"), p("g")]),
            json!([p("g"), p("y")]),
        ]);
    }
    json!({"name": "chains", "dt": 0.001, "t_end": 0.5, "solver": solver, "blocks": blocks, "connections": conns})
}

/// The run with the model's Jacobian structure and the run column by column.
fn both(c: &Compiled) -> ((SimResult, Vec<f64>), (SimResult, Vec<f64>)) {
    let (r1, x1, _) = simulate_final(c).unwrap();
    let mut plain = c.clone();
    plain.jac = None;
    let (r2, x2, _) = simulate_final(&plain).unwrap();
    ((r1, x1), (r2, x2))
}

#[test]
fn grouped_columns_give_the_same_run_with_fewer_evaluations() {
    for solver in ["ros2", "rosenbrock", "rodas4"] {
        let m = numera_sim::prepare_model(&chains(20, solver), None, None).unwrap();
        let c = Compiled::new(&m).unwrap();
        let plan = c.jac.as_ref().expect("independent loops have a structure");
        // each loop has 3 states (integrator, second-order lag); the loops share no row
        assert_eq!(plan.groups.cols.len(), 3, "{solver}");
        let ((r1, x1), (r2, x2)) = both(&c);
        assert_eq!(r1.t, r2.t, "{solver}");
        assert_eq!(r1.signals, r2.signals, "{solver}");
        assert_eq!(x1, x2, "{solver}");
        assert_eq!(r1.stats.jacobians, r2.stats.jacobians, "{solver}");
        assert!(r1.stats.rhs_evals * 3 < r2.stats.rhs_evals, "{solver}: {} vs {} evaluations", r1.stats.rhs_evals, r2.stats.rhs_evals);
    }
}

#[test]
fn feedthrough_carries_a_column_through_blocks_without_states() {
    // a loop through a lead (direct feedthrough), a gain, a PID (feedthrough too) and a
    // state_space block, and a second loop that reads the first one's output: the first loop's
    // states reach the second loop's rows, not the other way round
    let m = json!({"name": "ft", "dt": 0.001, "t_end": 3, "solver": "rosenbrock", "rtol": 1e-8, "atol": 1e-10,
        "blocks": [
            {"id": "ref", "type": "step", "time": 0.1},
            {"id": "e", "type": "sum", "signs": "+-"},
            {"id": "lead", "type": "transfer_fn", "num": [1, 2], "den": [1, 20]},
            {"id": "k", "type": "gain", "k": 3},
            {"id": "pid", "type": "pid", "kp": 2, "ki": 1, "kd": 0.1, "n": 50},
            {"id": "plant", "type": "state_space", "a": [[0, 1], [-4, -0.4]], "b": [[0], [1]], "c": [[1, 0]], "d": [[0]]},
            {"id": "e2", "type": "sum", "signs": "+-"},
            {"id": "i2", "type": "integrator"},
            {"id": "lag2", "type": "transfer_fn", "num": [1], "den": [0.05, 1]},
            {"id": "y", "type": "scope"}, {"id": "y2", "type": "scope"}
        ],
        "connections": [["ref", "e"], ["plant", "e:2"], ["e", "lead"], ["lead", "k"], ["k", "pid"], ["pid", "plant"], ["plant", "y"],
            ["plant", "e2"], ["lag2", "e2:2"], ["e2", "i2"], ["i2", "lag2"], ["lag2", "y2"]]});
    let m = numera_sim::prepare_model(&m, None, None).unwrap();
    let c = Compiled::new(&m).unwrap();
    let plan = c.jac.as_ref().expect("two loops have a structure");
    // states: lead 1, pid 2, plant 2, i2 1, lag2 1
    assert_eq!(c.n_states, 7);
    let g = &plan.groups;
    let col = |b: &str| c.state_offset[c.model.blocks.iter().position(|x| x.id == b).unwrap()];
    // the lead's state moves the gain and the PID's output (feedthrough): the lead's, the PID's
    // and the plant's rows
    let mut want: Vec<usize> = [("lead", 1), ("pid", 2), ("plant", 2)].iter().flat_map(|&(b, n)| col(b)..col(b) + n).collect();
    want.sort_unstable();
    assert_eq!(g.rows[col("lead")], want);
    // the plant's output reaches both loops, but not the second lag: it reads the integrator
    let mut want: Vec<usize> = (0..7).filter(|&r| r != col("lag2")).collect();
    want.sort_unstable();
    assert_eq!(g.rows[col("plant")], want);
    // the second loop's integrator moves only the second loop
    assert_eq!(g.rows[col("i2")], vec![col("i2"), col("lag2")]);
    let ((r1, x1), (r2, x2)) = both(&c);
    assert_eq!((&r1.t, &r1.signals, &x1), (&r2.t, &r2.signals, &x2));
    assert!(r1.stats.rhs_evals < r2.stats.rhs_evals);
}

#[test]
fn a_conditional_subsystem_keeps_column_by_column() {
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/enabled_subsystem.nsim")).unwrap();
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    let m = numera_sim::prepare_model(&v, Some(&mut interp()), None).unwrap();
    assert!(Compiled::new(&m).unwrap().jac.is_none());
}
