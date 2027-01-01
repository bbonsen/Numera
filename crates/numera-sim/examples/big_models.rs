//! Timing of large block models: `cargo run --release -p numera-sim --example big_models`.
//! Prints the time to compile and to run each model, and a checksum of its results (which
//! must not change when the engine gets faster).

use numera_sim::*;
use serde_json::json;
use std::time::Instant;

/// `chains` loops of a controller and a plant: sum, gain, saturation, integrator, transfer
/// function, unit delay; every `scope_every`-th chain logged by a scope.
fn chains(chains: usize, scope_every: usize, solver: &str, dt: f64, t_end: f64) -> serde_json::Value {
    let mut blocks = vec![json!({"id": "ref", "type": "sine", "frequency": 0.5})];
    let mut conns = vec![];
    for i in 0..chains {
        let p = |s: &str| format!("c{i}_{s}");
        blocks.extend([
            json!({"id": p("e"), "type": "sum", "signs": "+-"}),
            json!({"id": p("k"), "type": "gain", "k": 2.0 + (i % 7) as f64 * 0.1}),
            json!({"id": p("sat"), "type": "saturation", "lower": -5, "upper": 5}),
            json!({"id": p("i"), "type": "integrator"}),
            json!({"id": p("g"), "type": "transfer_fn", "num": [1], "den": [0.2, 1]}),
            json!({"id": p("d"), "type": "unit_delay"}),
            json!({"id": p("m"), "type": "sum", "signs": "++"}),
        ]);
        conns.extend([
            json!(["ref", p("e")]),
            json!([p("g"), format!("{}:2", p("e"))]),
            json!([p("e"), p("k")]),
            json!([p("k"), p("sat")]),
            json!([p("sat"), p("i")]),
            json!([p("i"), p("g")]),
            json!([p("g"), p("d")]),
            json!([p("d"), p("m")]),
            json!([p("i"), format!("{}:2", p("m"))]),
        ]);
        if i % scope_every == 0 {
            blocks.push(json!({"id": p("scope"), "type": "scope"}));
            conns.push(json!([p("m"), p("scope")]));
        }
    }
    json!({"name": "big", "dt": dt, "t_end": t_end, "solver": solver, "blocks": blocks, "connections": conns})
}

fn checksum(r: &SimResult) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for v in r.t.iter().chain(r.signals.values().flatten()) {
        h ^= v.to_bits();
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn main() {
    let cases = [
        ("100 chains (700 blocks), rk4, 20k steps, 10 scopes", chains(100, 10, "rk4", 0.001, 20.0)),
        ("300 chains (2100 blocks), euler, 10k steps, 300 scopes", chains(300, 1, "euler", 0.001, 10.0)),
        ("50 chains, dopri45, 50 s", chains(50, 5, "dopri45", 0.01, 50.0)),
        ("30 chains, ros2, 20k steps", chains(30, 3, "ros2", 0.001, 20.0)),
        ("100 chains (200 states), ros2, 2k steps", chains(100, 10, "ros2", 0.001, 2.0)),
        ("100 chains (200 states), rodas4, 20 s", chains(100, 10, "rodas4", 0.01, 20.0)),
    ];
    let only = std::env::args().nth(1);
    for (name, j) in cases {
        if only.as_deref().is_some_and(|o| !name.contains(o)) {
            continue;
        }
        let m = parse_model(&j.to_string()).unwrap();
        let t0 = Instant::now();
        let c = Compiled::new(&m).unwrap();
        let compile = t0.elapsed().as_secs_f64();
        drop(c);
        // the best of five runs: other programs on the computer make single runs vary
        let mut run = f64::INFINITY;
        let mut r = None;
        for _ in 0..5 {
            let t1 = Instant::now();
            r = Some(simulate(&m).unwrap());
            run = run.min(t1.elapsed().as_secs_f64());
        }
        let r = r.unwrap();
        println!("{name}: compile {compile:.3} s, simulate {run:.3} s (best of 5), {} points, checksum {:016x}", r.t.len(), checksum(&r));
    }
}
