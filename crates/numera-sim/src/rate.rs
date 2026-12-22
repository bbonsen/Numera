//! The rate limiter, in one place for the simulator and the code generator (the third group
//! after [`crate::sources`] and [`crate::lookup`]): [`rate_limit`] is one sample of the
//! block and [`C_RATE`] the same computation in C, with the same operations in the same
//! order, so the generated C gives the simulator's numbers bit for bit (`tests/sil.rs`
//! compiles both on random arguments and compares them). [`step_bounds`] turns the rates
//! into the largest fall and rise per sample, for both.

/// The largest fall (`lo`, ≤ 0) and rise (`hi`, ≥ 0) per sample of `ts` seconds, for the
/// rates `falling` and `rising` (per second).
pub fn step_bounds(rising: f64, falling: f64, ts: f64) -> (f64, f64) {
    (falling * ts, rising * ts)
}

/// One rate-limiter sample: `prev` moved towards `u` by at most `lo..hi` (NaN `prev`: the
/// first sample, which passes `u` through).
pub fn rate_limit(prev: f64, u: f64, lo: f64, hi: f64) -> f64 {
    if prev.is_nan() {
        return u;
    }
    let d = u - prev;
    prev + if d < lo { lo } else if d > hi { hi } else { d }
}

/// [`rate_limit`] in C.
pub const C_RATE: &str = r#"static real_t nm_rate(real_t prev, real_t u, real_t lo, real_t hi)
{
    real_t d;
    if (isnan(prev)) return u;
    d = u - prev;
    return prev + (d < lo ? lo : (d > hi ? hi : d));
}
"#;

/// A call of [`C_RATE`] for the C expressions of the previous output, the input and the
/// bounds.
pub fn c_rate(prev: &str, u: &str, lo: &str, hi: &str) -> String {
    format!("nm_rate({prev}, {u}, {lo}, {hi})")
}
