//! Interpreter timings: loop-heavy m-scripts, the cases where the interpreter itself
//! (not a builtin) is the cost.
//!
//!     cargo run --release -p numera-core --example bench_interp
//!     cargo run --release -p numera-core --example bench_interp -- 3   # 3× longer loops
//!     cargo run --release -p numera-core --example bench_interp -- 1 index   # cases matching "index"
//!
//! Wall-clock times swing on a busy machine; for a before/after comparison run one case at
//! a time under `/usr/bin/time -l` (macOS) or `perf stat` (Linux) and compare the
//! instructions retired, which do not depend on load, with `NUMERA_BENCH_RUNS=1` so both
//! sides do the same work.
//!
//! Each script runs in a fresh interpreter until about 0.5 s has passed (at least
//! twice) and the fastest run is reported, with the time per loop iteration.
//! No dependencies beyond numera-core and std.

use numera_core::Interpreter;
use std::time::{Duration, Instant};

/// (name, iterations, setup, timed loop). `N` in the code is replaced by the iteration count.
const CASES: &[(&str, usize, &str, &str)] = &[
    ("scalar arithmetic", 200_000, "", "s = 0; for k = 1:N, s = s + k * k - 1; end"),
    ("while + if", 200_000, "", "k = 0; c = 0; while k < N, k = k + 1; if mod(k, 3) == 0, c = c + 1; else, c = c - 1; end, end"),
    ("index read", 200_000, "x = 1:N;", "s = 0; for k = 1:N, s = s + x(k); end"),
    ("index write", 100_000, "", "x = zeros(1, N); for k = 1:N, x(k) = k; end"),
    ("growing array", 20_000, "", "x = []; for k = 1:N, x(end + 1) = k; end"),
    ("user function call", 50_000, "function y = sq(v)\n  y = v * v;\nend", "s = 0; for k = 1:N, s = s + sq(k); end"),
    ("anonymous function", 50_000, "f = @(v) v + 1;", "s = 0; for k = 1:N, s = f(s); end"),
    ("builtin call", 100_000, "", "s = 0; for k = 1:N, s = s + abs(-k) + max(k, 2); end"),
    ("struct field", 100_000, "p.count = 0;", "for k = 1:N, p.count = p.count + 1; end"),
    ("field then index", 100_000, "p.v = 1:N;", "s = 0; for k = 1:N, s = s + p.v(k); end"),
    ("method call", 50_000, "classdef Acc\n  properties\n    n = 1\n  end\n  methods\n    function y = twice(o, v)\n      y = 2 * v;\n    end\n  end\nend\na = Acc;", "s = 0; for k = 1:N, s = s + a.twice(k); end"),
    ("compound assignment", 200_000, "x = zeros(1, 10);", "s = 0; for k = 1:N, s += k; x(mod(k, 10) + 1) += 1; end"),
    ("matrix element 2-D", 50_000, "A = zeros(100, 100);", "for k = 1:N, A(mod(k, 100) + 1, 7) = k; end"),
    // a large matrix passed to functions: the cost is copying it, unless values are shared
    ("large matrix to function", 2_000, "A = ones(500, 500);\nfunction y = first(M)\n  y = M(1);\nend", "s = 0; for k = 1:N, s = s + first(A); end"),
    ("large matrix to anonymous", 2_000, "A = ones(500, 500); f = @(M) M(end);", "s = 0; for k = 1:N, s = s + f(A); end"),
    ("large matrix copied", 2_000, "A = ones(500, 500);", "for k = 1:N, B = A; s = B(1); end"),
    ("copy then change one", 1_000, "A = ones(500, 500);", "for k = 1:N, B = A; B(1) = k; end"),
];

fn time(src: &str, setup: &str) -> Duration {
    // NUMERA_BENCH_RUNS=n runs every case exactly n times (fixed work, for instruction counts)
    let fixed: Option<usize> = std::env::var("NUMERA_BENCH_RUNS").ok().and_then(|s| s.parse().ok());
    let start = Instant::now();
    let mut best = Duration::MAX;
    let mut runs = 0;
    loop {
        let mut it = Interpreter::new();
        it.eval(setup).expect("setup runs");
        let t = Instant::now();
        it.eval(src).expect("benchmark runs");
        best = best.min(t.elapsed());
        runs += 1;
        if fixed.is_some_and(|n| runs >= n) || fixed.is_none() && runs >= 2 && start.elapsed() > Duration::from_millis(500) {
            return best;
        }
    }
}

fn main() {
    let scale: f64 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(1.0);
    let filter = std::env::args().nth(2).unwrap_or_default();
    println!("{:<22} {:>10} {:>12} {:>12}", "case", "iterations", "total", "per iter");
    let mut total = Duration::ZERO;
    for (name, n, setup, body) in CASES.iter().filter(|c| c.0.contains(filter.as_str())) {
        let n = ((*n as f64) * scale) as usize;
        let d = time(&body.replace('N', &n.to_string()), &setup.replace('N', &n.to_string()));
        total += d;
        println!("{name:<22} {n:>10} {:>9.2} ms {:>9.0} ns", d.as_secs_f64() * 1e3, d.as_secs_f64() * 1e9 / n as f64);
    }
    println!("{:<22} {:>10} {:>9.2} ms", "all", "", total.as_secs_f64() * 1e3);
}
