//! The time and edge computations of the source blocks (step, ramp, sine and pulse), in one
//! place for the simulator and the code generator: each Rust function here has its C
//! counterpart next to it, written with the same operations in the same order, so that the
//! generated C gives the simulator's numbers bit for bit (`tests/sil.rs` compiles both on
//! random arguments and compares them).
//!
//! This was the first step towards one definition per block ([`crate::lookup`] and
//! [`crate::rate`] followed); the other blocks' C still lives in [`crate::codegen`].

use std::f64::consts::PI;

/// The step block is at its `after` value from `time` on.
pub fn step_on(t: f64, time: f64) -> bool {
    t >= time
}

/// The step block in C (`t` a double; the arguments are C expressions).
pub fn c_step(time: &str, before: &str, after: &str) -> String {
    format!("(t >= {time} ? {after} : {before})")
}

/// The ramp block: 0 before `start`, then rising by `slope` per second.
pub fn ramp(t: f64, slope: f64, start: f64) -> f64 {
    if t >= start { slope * (t - start) } else { 0.0 }
}

/// [`ramp`] in C.
pub fn c_ramp(slope: &str, start: &str) -> String {
    format!("(t >= {start} ? {slope} * (t - {start}) : 0.0)")
}

/// The sine block (`frequency` in Hz, `phase` in rad).
pub fn sine(t: f64, amplitude: f64, frequency: f64, phase: f64, bias: f64) -> f64 {
    bias + amplitude * (2.0 * PI * frequency * t + phase).sin()
}

/// [`sine`] in C: the same constant (the C literal rounds to `PI`) and order of operations.
pub fn c_sine(amplitude: &str, frequency: &str, phase: &str, bias: &str) -> String {
    format!("{bias} + {amplitude} * sin(2.0 * 3.14159265358979323846 * {frequency} * t + {phase})")
}

/// Number of pulse edges at or before t (even: low, odd: high).
pub fn pulse_edges(t: f64, period: f64, duty: f64, delay: f64) -> i64 {
    if t < delay {
        return 0;
    }
    let q = ((t - delay) / period).floor();
    let r = (t - delay) - q * period;
    let mut m = 2 * q as i64 + 1 + (r >= duty * period) as i64;
    // agree with `pulse_edge_time` (the zero-crossing function) at the edges themselves,
    // where rounding in the division can put t in the previous period
    while pulse_edge_time(m, period, duty, delay) <= t {
        m += 1;
    }
    while m > 1 && pulse_edge_time(m - 1, period, duty, delay) > t {
        m -= 1;
    }
    m
}

/// Time of pulse edge number m (0-based).
pub fn pulse_edge_time(m: i64, period: f64, duty: f64, delay: f64) -> f64 {
    delay + (m / 2) as f64 * period + if m % 2 == 1 { duty * period } else { 0.0 }
}

/// [`pulse_edges`] and [`pulse_edge_time`] in C, as the pulse block's output: `amplitude`
/// after an odd number of edges, else 0. Time is a double, also on single-precision boards.
pub const C_PULSE: &str = r#"static double nm_edge(long long m, double period, double duty, double delay)
{
    return delay + (double)(m / 2) * period + (m % 2 == 1 ? duty * period : 0.0);
}

static real_t nm_pulse(double t, real_t amplitude, double period, double duty, double delay)
{
    double q, r;
    long long m;
    if (t < delay) return 0.0;
    q = floor((t - delay) / period);
    r = (t - delay) - q * period;
    m = 2 * (long long)q + 1 + (r >= duty * period ? 1 : 0);
    /* agree with the edge times themselves, where rounding can put t in the previous period */
    while (nm_edge(m, period, duty, delay) <= t) ++m;
    while (m > 1 && nm_edge(m - 1, period, duty, delay) > t) --m;
    return m % 2 == 1 ? amplitude : 0.0;
}
"#;

/// [`C_PULSE`] for the C being generated: in float the value between the pulses is a float too
/// (GCC counts `amplitude : 0.0` as a calculation in double; Clang does not say so).
pub(crate) fn c_pulse_code() -> String {
    C_PULSE.replace("? amplitude : 0.0;", &format!("? amplitude : 0.0{};", crate::codegen::fl()))
}

/// [`C_PULSE`]'s call for a pulse block.
pub fn c_pulse(amplitude: &str, period: &str, duty: &str, delay: &str) -> String {
    format!("nm_pulse(t, {amplitude}, {period}, {duty}, {delay})")
}
