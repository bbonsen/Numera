//! Sample hits and delays, in one place for the simulator and the code generator (the fourth
//! group after [`crate::sources`], [`crate::lookup`] and [`crate::rate`]).
//!
//! * A discrete block with sample time `ts` runs every [`step_divisor`] steps of a
//!   fixed-step run: [`is_hit`] in the simulator, [`c_hit`] in C (the step counter `K`).
//!   A variable-step run lands on its sample hits: hit k is at [`hit_time`] and is taken
//!   when [`is_due`] at the step's time; on a fixed grid this agrees with [`is_hit`].
//! * A transport or variable delay keeps [`delay_len`] samples in C; a variable delay is
//!   held within its bounds by [`variable_delay`] and by [`C_VDELAY`] in C.
//! * [`grid_delay`] reads a signal sampled every `dt` at a past time as [`C_DELAY`] does,
//!   with the same operations in the same order: from a ring buffer ([`ring_delay`]), and in
//!   the simulator of a fixed-step run from its time-stamped history (the adaptive solvers,
//!   whose samples are not on a grid, use [`crate::engine::delayed`]).
//!
//! `tests/sil.rs` compiles the C on random arguments and compares it bit for bit.

/// The number of steps `dt` in a sample time `ts`, or `None` when `ts` is not a whole
/// multiple of `dt` (to a relative 1e-9).
pub fn step_divisor(ts: f64, dt: f64) -> Option<u64> {
    let n = (ts / dt).round();
    if n < 1.0 || (n * dt - ts).abs() > 1e-9 * ts { None } else { Some(n as u64) }
}

/// Is step `step` of a fixed-step run a sample hit of a block that runs every `div` steps
/// (0: a continuous block, never)?
pub fn is_hit(step: u64, div: u64) -> bool {
    div > 0 && step.is_multiple_of(div)
}

/// The time of sample hit `k` (counted from 0) of a block with sample time `ts`.
pub fn hit_time(k: u64, ts: f64) -> f64 {
    k as f64 * ts
}

/// Is sample hit `k` of a block with sample time `ts` due at time `t` (to a relative 1e-9 of
/// `ts`)? A variable-step run, which lands on [`hit_time`], counts `k` up when it is.
pub fn is_due(k: u64, ts: f64, t: f64) -> bool {
    (hit_time(k, ts) - t).abs() <= 1e-9 * ts
}

/// [`is_hit`] in C, for the step counter `K`.
pub fn c_hit(div: u64) -> String {
    format!("K % {div}UL == 0")
}

/// The number of input samples a delay of up to `delay` keeps in C (a step `dt` apart),
/// with room for the two it interpolates between.
pub fn delay_len(delay: f64, dt: f64) -> usize {
    (delay / dt - 1e-9).ceil().max(0.0) as usize + 2
}

/// The delay of a variable delay for the value `d` of its delay input: held between `lo` and
/// `hi` (the maximum delay; also when `d` is NaN).
pub fn variable_delay(d: f64, lo: f64, hi: f64) -> f64 {
    if d.is_nan() || d > hi {
        return hi;
    }
    if d < lo { lo } else { d }
}

/// [`variable_delay`] in C.
pub const C_VDELAY: &str = r#"static real_t nm_vdelay(real_t d, real_t lo, real_t hi)
{
    if (isnan(d) || d > hi) return hi;
    return d < lo ? lo : d;
}
"#;

/// The value at time `s` of a signal sampled every `dt` from 0, interpolated linearly
/// between samples j and j + 1 (`sample(j)`, `None` when not kept); `initial` before 0.
pub fn grid_delay(s: f64, dt: f64, initial: f64, sample: impl Fn(i64) -> Option<f64>) -> Option<f64> {
    if s < 0.0 {
        return Some(initial);
    }
    let p = s / dt;
    let j = p.floor() as i64;
    let f = p - j as f64;
    let a = sample(j)?;
    Some(a + f * (sample(j + 1)? - a))
}

/// [`grid_delay`] from the ring buffer `buf` (sample k at `buf[k % n]`), as in C.
pub fn ring_delay(s: f64, buf: &[f64], dt: f64, initial: f64) -> f64 {
    let n = buf.len() as i64;
    grid_delay(s, dt, initial, |j| Some(buf[(j % n) as usize])).expect("a ring buffer keeps every sample")
}

/// [`ring_delay`] in C, and the same after a restart at `from` (a delay in a subsystem that
/// was enabled with reset).
pub const C_DELAY: &str = r#"static real_t nm_delay(double s, const real_t *buf, int n, double dt, real_t initial)
{
    double p, f;
    long long j;
    if (s < 0.0) return initial;
    p = s / dt;
    j = (long long)floor(p);
    f = p - (double)j;
    return buf[j % n] + (real_t)f * (buf[(j + 1) % n] - buf[j % n]);
}
static real_t nm_delay_from(double s, double from, const real_t *buf, int n, double dt, real_t initial)
{
    /* a delay that started again at `from` (its subsystem was enabled with reset) */
    return s < from ? initial : nm_delay(s, buf, n, dt, initial);
}
"#;
