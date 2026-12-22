//! A small benchmark set with generous time limits (GT-8 in the 0.5.0 review).
//!
//! Each case runs a fixed workload and fails when it takes far longer than it does today,
//! so a change that makes a common pattern much slower (or quadratic) is caught in CI. The
//! limits are about 20 times today's time in a debug build, so a slow CI machine passes.
//! Times are printed: `cargo test --test benchmarks -- --nocapture` shows them.
//!
//! Cell growth has been linear since GP-1, and struct-array growth (`s(end + 1).a = v`,
//! `s(end + 1) = t`) since round 5 of the language work.

use numera_core::Interpreter;
use std::time::{Duration, Instant};

fn bench(name: &str, src: &str, limit_secs: f64) {
    let mut it = Interpreter::new();
    let start = Instant::now();
    it.eval(src).unwrap_or_else(|e| panic!("{name}: {e:?}"));
    let took = start.elapsed();
    eprintln!("{name}: {:.3} s (limit {limit_secs} s)", took.as_secs_f64());
    assert!(took < Duration::from_secs_f64(limit_secs), "{name} took {:.2} s, more than its limit of {limit_secs} s", took.as_secs_f64());
}

#[test]
fn scalar_loop() {
    // 200,000 iterations; about 0.1 s in a debug build
    bench("scalar loop", "s = 0; for k = 1:200000, s = s + k * 0.5; end; if s ~= 0.5 * 200000 * 200001 / 2, error(\"wrong sum\"); end", 3.0);
}

#[test]
fn element_assignment() {
    // into a preallocated array and growing one; about 0.05 s in a debug build
    bench("element assignment", "x = zeros(1, 50000); for k = 1:50000, x(k) = k^2; end; y = []; for k = 1:50000, y(end + 1) = k; end; if numel(y) ~= 50000, error(\"wrong size\"); end", 2.0);
}

#[test]
fn cell_growth() {
    // 20,000 elements; about 0.02 s in a debug build (it took 0.2 s for 1,500 before GP-1)
    bench("cell growth", "c = {}; for k = 1:20000, c{end + 1} = k; end; if numel(c) ~= 20000 || c{20000} ~= 20000, error(\"wrong cell\"); end", 1.0);
}

#[test]
fn struct_growth() {
    // 20,000 elements each way; about 0.05 s in a debug build (113 s for the first before)
    bench("struct growth", "s = struct(\"a\", {}); for k = 1:20000, s(end + 1).a = k; end; if numel(s) ~= 20000 || s(20000).a ~= 20000, error(\"wrong struct\"); end", 1.0);
    bench("struct growth by element", "s = struct(\"a\", {}); for k = 1:20000, s(end + 1) = struct(\"a\", k); end; if numel(s) ~= 20000 || s(20000).a ~= 20000, error(\"wrong struct\"); end", 1.0);
}

#[test]
fn simulation_1000_steps() {
    // a damped oscillator, 1,000 explicit Euler steps with a matrix product each
    bench(
        "1,000-step simulation",
        "x = [1; 0]; dt = 0.01; A = [0 1; -4 -0.2]; y = zeros(1, 1000); for k = 1:1000, x = x + dt * (A * x); y(k) = x(1); end; if abs(y(end)) > 1, error(\"diverged\"); end",
        1.0,
    );
}

#[test]
fn simplify_fixed_expression() {
    bench(
        "simplify",
        "syms a b; for k = 1:5, r = simplify((a + b)^2 - (a - b)^2 + sin(a)^2 + cos(a)^2); end; if ~isequal(r, 4*a*b + 1), error(\"simplify changed its answer\"); end",
        2.0,
    );
}

#[test]
fn user_function_calls() {
    // 50,000 calls of a one-line function; about 0.15 s in a debug build
    bench(
        "user function calls",
        "function y = sq(v)\n  y = v * v;\nend\ns = 0; for k = 1:50000, s = s + sq(k); end; if s ~= 50000 * 50001 * 100001 / 6, error(\"wrong sum\"); end",
        3.0,
    );
}

#[test]
fn anonymous_function_calls() {
    // 50,000 calls of an anonymous function with a captured value; about 0.1 s in a debug build
    bench("anonymous function calls", "a = 1; f = @(v) v + a; s = 0; for k = 1:50000, s = f(s); end; if s ~= 50000, error(\"wrong sum\"); end", 2.0);
}
