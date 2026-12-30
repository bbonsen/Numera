//! Sample hits and delays, in one place for the simulator and the code generator (the fourth
//! group after [`crate::sources`], [`crate::lookup`] and [`crate::rate`]).
//!
//! * A discrete block with sample time `ts` runs every [`step_divisor`] steps of a
//!   fixed-step run, from step [`step_offset`] of its offset on: [`is_hit`] in the
//!   simulator, [`c_hit`] in C (the step counter `K`).
//!   A variable-step run lands on its sample hits: hit k is at [`hit_time`] and is taken
//!   when [`is_due`] at the step's time; on a fixed grid this agrees with [`is_hit`].
//! * A transport or variable delay keeps [`delay_len`] samples in C; a variable delay is
//!   held within its bounds by [`variable_delay`] and by [`C_VDELAY`] in C.
//! * [`grid_delay`] reads a signal sampled every `dt` at a past time as [`C_DELAY`] does,
//!   with the same operations in the same order: from a ring buffer ([`ring_delay`]), and in
//!   the simulator from its time-stamped history ([`read_history`], which on a variable-step
//!   run searches the times instead, with the same rules: the initial value before the
//!   first sample, the newest sample at or after it, linear between).
//!
//!
//! The C keeps the index of the newest sample stored (`TDN`), as the simulator's history
//! ends with it: a delay shorter than a step reads that sample, not an old one in the buffer.
//!
//! `tests/sil.rs` compiles the C on random arguments and compares it bit for bit.

use std::collections::VecDeque;

/// The number of steps `dt` in a sample time `ts`, or `None` when `ts` is not a whole
/// multiple of `dt` (to a relative 1e-9).
pub fn step_divisor(ts: f64, dt: f64) -> Option<u64> {
    let n = (ts / dt).round();
    if n < 1.0 || (n * dt - ts).abs() > 1e-9 * ts { None } else { Some(n as u64) }
}

/// The number of steps `dt` in a sample-time offset `off` (whole, to a relative 1e-9 of
/// `dt`), or `None` when it is not a whole multiple.
pub fn step_offset(off: f64, dt: f64) -> Option<u64> {
    let n = (off / dt).round();
    if n < 0.0 || (n * dt - off).abs() > 1e-9 * dt.max(off) { None } else { Some(n as u64) }
}

/// Is step `step` of a fixed-step run a sample hit of a block that runs every `div` steps
/// from step `off` on (`div` 0: a continuous block, never)?
pub fn is_hit(step: u64, div: u64, off: u64) -> bool {
    div > 0 && step >= off && (step - off).is_multiple_of(div)
}

/// The index of the sample hit at step `step` of a block that runs every `div` steps from step
/// `off` on (when [`is_hit`]).
pub fn hit_index(step: u64, div: u64, off: u64) -> u64 {
    (step - off) / div
}

/// The time of sample hit `k` (counted from 0) of a block with sample time `ts` and offset `off`.
pub fn hit_time(k: u64, ts: f64, off: f64) -> f64 {
    off + k as f64 * ts
}

/// Is sample hit `k` of a block with sample time `ts` and offset `off` due at time `t` (to a
/// relative 1e-9 of `ts`)? A variable-step run, which lands on [`hit_time`], counts `k` up
/// when it is.
pub fn is_due(k: u64, ts: f64, off: f64, t: f64) -> bool {
    (hit_time(k, ts, off) - t).abs() <= 1e-9 * ts
}

/// [`is_hit`] in C, for the step counter `K`.
pub fn c_hit(div: u64, off: u64) -> String {
    if off == 0 { format!("K % {div}UL == 0") } else { format!("(K >= {off}UL && (K - {off}UL) % {div}UL == 0)") }
}

/// [`hit_index`] in C, for the step counter `K`.
pub fn c_hit_index(div: u64, off: u64) -> String {
    if off == 0 { format!("K / {div}UL") } else { format!("(K - {off}UL) / {div}UL") }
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

/// The value at time `s` of a signal sampled every `dt` from 0 (`sample(j)` at `j * dt`),
/// whose newest sample is `newest`: `initial` before 0 or before any sample, the newest
/// sample at or after it, otherwise linear between samples j and j + 1.
pub fn grid_delay(s: f64, dt: f64, initial: f64, newest: i64, sample: impl Fn(i64) -> f64) -> f64 {
    if s < 0.0 || newest < 0 {
        return initial;
    }
    let p = s / dt;
    let j = p.floor() as i64;
    let f = p - j as f64;
    if j >= newest {
        return sample(newest);
    }
    let a = sample(j);
    a + f * (sample(j + 1) - a)
}

/// [`grid_delay`] from the ring buffer `buf` (sample k at `buf[k % n]`), as in C.
pub fn ring_delay(s: f64, buf: &[f64], dt: f64, initial: f64, newest: i64) -> f64 {
    let n = buf.len() as i64;
    grid_delay(s, dt, initial, newest, |j| buf[j.rem_euclid(n) as usize])
}

/// The value at time `s` of a signal recorded as (time, value) pairs, oldest first: the
/// simulator's delays. `initial` before the first sample, the newest at or after it,
/// otherwise linear between the samples around `s`. On a fixed-step run (`dt`, the samples
/// on its grid) the samples are found and weighed as the C finds them in its buffer
/// ([`grid_delay`]); otherwise by searching the times (variable-step runs).
pub fn read_history(h: &VecDeque<(f64, f64)>, s: f64, initial: f64, dt: Option<f64>) -> f64 {
    let (Some(&(t0, _)), Some(&(tn, last))) = (h.front(), h.back()) else { return initial };
    if s < t0 {
        return initial; // before the history: not started yet, or started again (a reset)
    }
    let newest = h.len() - 1;
    if let Some(dt) = dt.filter(|_| t0.is_finite()) {
        let k0 = (t0 / dt).round() as i64;
        if t0 == k0 as f64 * dt && tn == (k0 + newest as i64) as f64 * dt {
            let at = |j: i64| h[(j - k0).clamp(0, newest as i64) as usize].1;
            return grid_delay(s, dt, initial, k0 + newest as i64, at);
        }
    }
    let j = h.partition_point(|p| p.0 <= s) - 1;
    if j >= newest {
        return last;
    }
    let ((ta, a), (tb, b)) = (h[j], h[j + 1]);
    a + (s - ta) / (tb - ta) * (b - a)
}

/// [`ring_delay`] in C, and the same after a restart at `from` (a delay in a subsystem that
/// was enabled with reset).
pub const C_DELAY: &str = r#"static real_t nm_delay(double s, const real_t *buf, int n, double dt, real_t initial, long long m)
{
    /* m: the newest sample stored (-1: none yet) */
    double p, f;
    long long j;
    if (s < 0.0 || m < 0) return initial;
    p = s / dt;
    j = (long long)floor(p);
    f = p - (double)j;
    if (j >= m) return buf[m % n];
    return buf[j % n] + (real_t)f * (buf[(j + 1) % n] - buf[j % n]);
}
static real_t nm_delay_from(double s, double from, const real_t *buf, int n, double dt, real_t initial, long long m)
{
    /* a delay that started again at `from` (its subsystem was enabled with reset) */
    return s < from ? initial : nm_delay(s, buf, n, dt, initial, m);
}
"#;
