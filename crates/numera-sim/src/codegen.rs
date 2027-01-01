//! C99 code generation from a block-diagram model.
//!
//! The generated code is static-memory, allocation-free and deterministic. It mirrors
//! [`Compiled::outputs`] / [`Compiled::derivatives`] exactly, so simulation and firmware
//! agree (verified by the software-in-the-loop tests in `tests/sil.rs`). Vector signals are
//! laid out in one array `y` exactly as in the simulator; vector inports and outports are
//! arrays in the input and output structs.

use crate::engine::{Compiled, ZcKind};
use crate::rate::rate_limit;
use crate::model::{BlockKind, LogicOp, MinMaxFn, Model, Precision, Reset, Solver};
use std::collections::HashMap;
use std::fmt::Write;

#[derive(Debug)]
pub struct GeneratedCode {
    /// Path in the project (with `/`) and contents.
    pub files: Vec<(String, String)>,
    /// Files for the user's own code: written once, never overwritten.
    pub keep: Vec<String>,
}

impl GeneratedCode {
    /// Write the files into `dir` and return the paths written. Existing files of [`Self::keep`]
    /// stay as they are.
    pub fn write_to(&self, dir: &std::path::Path) -> Result<Vec<std::path::PathBuf>, String> {
        let mut out = Vec::new();
        for (name, body) in &self.files {
            let p = dir.join(name);
            if self.keep.contains(name) && p.exists() {
                continue;
            }
            if let Some(parent) = p.parent() {
                std::fs::create_dir_all(parent).map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
            }
            std::fs::write(&p, body).map_err(|e| format!("cannot write {}: {e}", p.display()))?;
            out.push(p);
        }
        Ok(out)
    }
}

/// A complete firmware project if the model has a `target` board, else the plain C of
/// [`generate_c`].
pub fn generate(model: &Model) -> Result<GeneratedCode, String> {
    if model.target.is_some() { crate::firmware::generate_project(model) } else { generate_c(model) }
}

/// The C name of a model: its name with other characters replaced by `_`. It also names the
/// files `<name>.c` and `<name>.h`, so a name that is one of the other generated files or a
/// standard header (`main`, `board`, `math`, …; any case, for file systems that ignore it)
/// gets `_model` added.
pub fn c_name(model: &Model) -> String {
    let name: String = model.name.chars().map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '_' }).collect();
    let name = if name.is_empty() || name.starts_with(|ch: char| ch.is_ascii_digit()) { format!("m_{name}") } else { name };
    if RESERVED_FILES.contains(&name.to_ascii_lowercase().as_str()) || C_KEYWORDS.contains(&name.as_str()) {
        format!("{name}_model")
    } else {
        name
    }
}

/// Names of other files in generated projects and of headers they include.
const RESERVED_FILES: &[&str] = &[
    "main", "board", "bus", "can", "link", "platform", "serial", "startup", "tuning", "user", "lib", "math", "string", "stdio",
    "stdlib", "stdint", "stddef", "errno", "fcntl", "signal", "time", "sched", "termios", "unistd", "windows", "mmsystem", "netdb",
];

/// The keywords of C (C99 and C11), which cannot name a field of the input or output structs.
pub(crate) const C_KEYWORDS: &[&str] = &[
    "auto", "break", "case", "char", "const", "continue", "default", "do", "double", "else", "enum", "extern", "float", "for",
    "goto", "if", "inline", "int", "long", "register", "restrict", "return", "short", "signed", "sizeof", "static", "struct",
    "switch", "typedef", "union", "unsigned", "void", "volatile", "while", "_Bool", "_Complex", "_Imaginary", "_Alignas",
    "_Alignof", "_Atomic", "_Generic", "_Noreturn", "_Static_assert", "_Thread_local", "real_t",
];

/// Text for a C comment: no `*/` that would end it early, and no line breaks.
pub(crate) fn c_comment(text: &str) -> String {
    text.chars().map(|ch| if ch.is_control() { ' ' } else { ch }).collect::<String>().replace("*/", "* /").replace("/*", "/ *")
}

thread_local! {
    /// Whether the C being generated computes in `float` (a single-precision board): see
    /// [`FloatScope`].
    static FLOAT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// While it lives, the C being generated is for `float`: [`c_real`], [`fl`], [`c_math`] and
/// [`c_float_text`] write float literals and call the float functions (`sqrtf`, `powf`…), so a
/// single-precision board computes in float throughout, except where the code keeps `double` on
/// purpose (time, lookup breakpoints, the derivative's memory), which keeps [`c_num`] and the
/// double functions. Without one every function gives exactly the double text.
pub(crate) struct FloatScope(bool);

impl FloatScope {
    pub(crate) fn new(float: bool) -> FloatScope {
        FloatScope(FLOAT.with(|f| f.replace(float)))
    }
}

impl Drop for FloatScope {
    fn drop(&mut self) {
        FLOAT.with(|f| f.set(self.0));
    }
}

/// Is the C being generated for `float`?
pub(crate) fn in_float() -> bool {
    FLOAT.with(|f| f.get())
}

/// The suffix of a `real_t` literal written in a format string: `f` in float, nothing in double
/// (`"{} != 0.0{f}"`).
pub(crate) fn fl() -> &'static str {
    if in_float() { "f" } else { "" }
}

/// A number where it is a `real_t`: [`c_num`] in double, a float literal in float (beyond float's
/// range, an infinity, and below its smallest value, zero, as the conversion would give).
pub(crate) fn c_real(v: f64) -> String {
    if !in_float() || !v.is_finite() {
        return c_num(v);
    }
    if v.abs() > f32::MAX as f64 {
        return c_num(if v > 0.0 { f64::INFINITY } else { f64::NEG_INFINITY });
    }
    let s = if v != 0.0 && v as f32 == 0.0 { "0.0f".to_string() } else { format!("{v:?}f") };
    if v < 0.0 { format!("({s})") } else { s }
}

/// A real literal's text in float: with `f`, or where float cannot hold it, what the conversion
/// gives (`INFINITY`, `0.0f`), so the compiler has nothing to warn about.
fn float_literal(text: &str) -> String {
    match text.parse::<f64>() {
        Ok(v) if v > f64::from(f32::MAX) => "INFINITY".into(),
        Ok(v) if v != 0.0 && v as f32 == 0.0 => "0.0f".into(),
        _ => format!("{text}f"),
    }
}

/// A number in double arithmetic with time, in code that [`c_float_text`] turns to float (a
/// chart's timers): `(double)0.1` in float, which `c_float_text` leaves double; [`c_num`] in double.
pub(crate) fn c_time(v: f64) -> String {
    if in_float() { format!("(double){}", c_num(v)) } else { c_num(v) }
}

/// A `real_t` variable in double arithmetic with time (a chart's entry time): cast to double in
/// float, so the promotion is on purpose; as it is in double.
pub(crate) fn c_time_var(x: &str) -> String {
    if in_float() { format!("(double){x}") } else { x.to_string() }
}

/// The C library functions that have a float version with the suffix `f`.
const MATH_F: &[&str] = &[
    "sqrt", "cbrt", "pow", "exp", "exp2", "expm1", "log", "log2", "log10", "log1p", "sin", "cos", "tan", "asin", "acos", "atan", "atan2", "sinh",
    "cosh", "tanh", "asinh", "acosh", "atanh", "fabs", "fmod", "remainder", "floor", "ceil", "trunc", "round", "nearbyint", "rint", "fmin", "fmax",
    "hypot", "copysign", "erf", "erfc", "tgamma", "lgamma", "ldexp", "frexp", "fdim", "fma",
];

/// A C math function where it works on `real_t`: `sqrtf` in float, `sqrt` in double.
pub(crate) fn c_math(name: &str) -> String {
    if in_float() && MATH_F.contains(&name) { format!("{name}f") } else { name.to_string() }
}

/// C text that computes only in `real_t` (a helper function, a solver loop) as it is in double,
/// and in float with its floating-point literals as float (`0.5f`, `1e-8f`) and its math calls
/// as the float functions. Integers, hexadecimal numbers, identifiers and a literal right after
/// a `(double)` cast (see [`c_time`]) stay as they are.
pub(crate) fn c_float_text(text: &str) -> String {
    if !in_float() {
        return text.to_string();
    }
    let b = text.as_bytes();
    let mut out = String::with_capacity(text.len() + text.len() / 8);
    let mut i = 0;
    let ident = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    while i < b.len() {
        let c = b[i];
        if c == b'"' || c == b'\'' {
            // a string or character constant: as it is
            let start = i;
            i += 1;
            while i < b.len() && b[i] != c {
                i += if b[i] == b'\\' { 2 } else { 1 };
            }
            i = (i + 1).min(b.len());
            out.push_str(&text[start..i]);
        } else if c == b'/' && b.get(i + 1) == Some(&b'*') {
            // a comment: as it is
            let end = text[i + 2..].find("*/").map_or(b.len(), |e| i + 2 + e + 2);
            out.push_str(&text[i..end]);
            i = end;
        } else if c.is_ascii_alphabetic() || c == b'_' {
            let start = i;
            while i < b.len() && ident(b[i]) {
                i += 1;
            }
            let word = &text[start..i];
            let call = text[i..].trim_start().starts_with('(');
            out.push_str(word);
            if call && MATH_F.contains(&word) {
                out.push('f');
            }
        } else if c.is_ascii_digit() || (c == b'.' && b.get(i + 1).is_some_and(u8::is_ascii_digit)) {
            let start = i;
            if c == b'0' && matches!(b.get(i + 1), Some(b'x' | b'X')) {
                i += 2;
                while i < b.len() && ident(b[i]) {
                    i += 1;
                }
                out.push_str(&text[start..i]);
                continue;
            }
            let mut real = false;
            while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'.') {
                real |= b[i] == b'.';
                i += 1;
            }
            if i < b.len() && matches!(b[i], b'e' | b'E') {
                real = true;
                i += 1;
                if i < b.len() && matches!(b[i], b'+' | b'-') {
                    i += 1;
                }
                while i < b.len() && b[i].is_ascii_digit() {
                    i += 1;
                }
            }
            let suffixed = i < b.len() && ident(b[i]);
            let double = out.trim_end().ends_with("(double)");
            if real && !suffixed && !double {
                out.push_str(&float_literal(&text[start..i]));
            } else {
                out.push_str(&text[start..i]);
            }
        } else {
            let ch = text[i..].chars().next().unwrap_or(' ');
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

pub(crate) fn c_num(v: f64) -> String {
    if v.is_nan() {
        "NAN".into()
    } else if v.is_infinite() {
        if v > 0.0 { "INFINITY".into() } else { "(-INFINITY)".into() }
    } else {
        let s = format!("{v:?}");
        if v < 0.0 { format!("({s})") } else { s }
    }
}

fn c_array(v: &[f64]) -> String {
    if v.is_empty() {
        "{ 0.0 }".into()
    } else {
        format!("{{ {} }}", v.iter().map(|x| c_num(*x)).collect::<Vec<_>>().join(", "))
    }
}

/// C condition for "reset trigger fired" between `zp` (previous) and `z` (current); mirrors
/// [`crate::engine::crossed`].
pub(crate) fn c_fired(dir: Reset, zp: &str, z: &str) -> String {
    let f = fl();
    let up = format!("(({zp} < 0.0{f} && {z} >= 0.0{f}) || ({zp} == 0.0{f} && {z} > 0.0{f}))");
    let down = format!("(({zp} > 0.0{f} && {z} <= 0.0{f}) || ({zp} == 0.0{f} && {z} < 0.0{f}))");
    match dir {
        Reset::Rising => up,
        Reset::Falling => down,
        Reset::Either => format!("({up} || {down})"),
    }
}

/// `a0 + c1*a1 + …` for the nonzero coefficients, or `0.0`.
fn lin(terms: impl Iterator<Item = (f64, String)>) -> String {
    let t: Vec<String> = terms.filter(|(c, _)| *c != 0.0).map(|(c, v)| format!("{} * {v}", c_real(c))).collect();
    if t.is_empty() { format!("0.0{}", fl()) } else { t.join(" + ") }
}

const HELPERS_LOOKUP: &str = crate::lookup::C_LOOKUP;

const HELPER_PULSE: &str = crate::sources::C_PULSE;

/// For physical networks: as `lu_solve`, `powi` and `signum` in the simulator.
const HELPERS_NET: &str = r#"static int nm_lu(int n, real_t *m, real_t *r)
{
    int c, i, k, p;
    for (c = 0; c < n; ++c) {
        real_t piv, f, s;
        p = c;
        for (i = c + 1; i < n; ++i) {
            const real_t a = fabs(m[i * n + c]), b = fabs(m[p * n + c]);
            if (isnan(a) || (!isnan(b) && a >= b)) p = i;
        }
        piv = m[p * n + c];
        if (piv == 0.0 || !isfinite(piv)) return 0;
        if (p != c) {
            for (k = 0; k < n; ++k) { s = m[p * n + k]; m[p * n + k] = m[c * n + k]; m[c * n + k] = s; }
            s = r[p]; r[p] = r[c]; r[c] = s;
        }
        for (i = c + 1; i < n; ++i) {
            f = m[i * n + c] / piv;
            if (f != 0.0) {
                for (k = c; k < n; ++k) m[i * n + k] -= f * m[c * n + k];
                r[i] -= f * r[c];
            }
        }
    }
    for (c = n - 1; c >= 0; --c) {
        real_t s = -0.0;
        for (k = c + 1; k < n; ++k) s += m[c * n + k] * r[k];
        r[c] = (r[c] - s) / m[c * n + c];
    }
    return 1;
}

static real_t nm_powi(real_t a, int b)
{
    const int recip = b < 0;
    real_t r = 1.0;
    for (;;) {
        if (b & 1) r *= a;
        b /= 2;
        if (b == 0) break;
        a *= a;
    }
    return recip ? 1.0 / r : r;
}

static real_t nm_sign(real_t a)
{
    return a > 0.0 ? 1.0 : a < 0.0 ? -1.0 : 0.0;
}
"#;

/// The C helpers a network's functions call (for tests of [`crate::physical::Network::c_functions`]).
#[doc(hidden)]
pub fn network_helpers_c() -> &'static str {
    HELPERS_NET
}

const HELPER_RATE: &str = crate::rate::C_RATE;

const HELPER_DELAY: &str = crate::timing::C_DELAY;
const HELPER_VDELAY: &str = crate::timing::C_VDELAY;

const HELPER_BUS: &str = r#"static real_t nm_to_int(double v, double lo, double hi)
{
    /* a value of an integer element of a bus: toward zero, saturated, NaN to 0 */
    if (isnan(v)) return 0.0;
    v = trunc(v);
    return (real_t)((v < lo ? lo : (v > hi ? hi : v)) + 0.0);
}
"#;

const HELPER_RANDOM: &str = r#"static unsigned long long nm_mix64(unsigned long long z)
{
    z += 0x9E3779B97F4A7C15ULL;
    z = (z ^ (z >> 30)) * 0xBF58476D1CE4E5B9ULL;
    z = (z ^ (z >> 27)) * 0x94D049BB133111EBULL;
    return z ^ (z >> 31);
}

static double nm_unif(unsigned long long s, unsigned long long j)
{
    return ((double)(nm_mix64(s ^ j) >> 11) + 0.5) / 9007199254740992.0;
}

static real_t nm_random(int normal, double a, double b, unsigned long long seed, unsigned long long n)
{
    unsigned long long s = nm_mix64(seed);
    if (!normal) return (real_t)(a + (b - a) * nm_unif(s, 2ULL * n));
    return (real_t)(a + sqrt(b) * sqrt(-2.0 * log(nm_unif(s, 2ULL * n))) * cos(6.283185307179586 * nm_unif(s, 2ULL * n + 1ULL)));
}

"#;

/// C statements that hold the states of limited integrators within their limits.
fn clamp_c(c: &Compiled, indent: &str) -> String {
    let mut s = String::new();
    for (i, b) in c.model.blocks.iter().enumerate() {
        if let BlockKind::Integrator { lower, upper, .. } = b.kind {
            for k in 0..c.width(i) {
                let x = format!("X[{}]", c.state_offset[i] + k);
                if let Some(h) = upper {
                    let _ = writeln!(s, "{indent}if ({x} > {h}) {x} = {h};  /* {} upper limit */", b.id, h = c_num(h));
                }
                if let Some(l) = lower {
                    let _ = writeln!(s, "{indent}if ({x} < {l}) {x} = {l};  /* {} lower limit */", b.id, l = c_num(l));
                }
            }
        }
    }
    s
}

/// Ring-buffer length of a transport delay: the samples from t - delay to t.
use crate::timing::{c_hit, delay_len};

/// Generate `<name>.h`, `<name>.c` and a host test harness `main.c`.
///
/// Supports the fixed-step solvers (`euler`, `rk4`) and discrete blocks whose sample times
/// are whole multiples of `dt`. Subsystems are flattened; their blocks keep their path in
/// comments. With live tuning ([`crate::model::Target::tuning`]) the parameters are variables
/// and the signals can be read.
pub fn generate_c(model: &Model) -> Result<GeneratedCode, String> {
    Ok(generate_versioned(model)?.0)
}

/// A parameter that live tuning can change.
pub(crate) struct Tunable {
    pub block: String,
    pub key: String,
    /// One value, or one per element.
    pub values: Vec<f64>,
    /// The values that the block can work with.
    pub range: (f64, f64),
    /// Elements that must stay as they are or keep their sign (the coefficients of a transfer
    /// function that its realization does not use): their own range.
    pub pinned: Vec<(usize, (f64, f64))>,
}

impl Tunable {
    /// The values element `k` can take.
    pub fn range_of(&self, k: usize) -> (f64, f64) {
        self.pinned.iter().find(|(j, _)| *j == k).map_or(self.range, |(_, r)| *r)
    }

    /// Its name in the generated parameter struct.
    pub fn field(&self) -> String {
        format!("{}{}{}", self.block, crate::model::PATH_SEP, self.key)
    }
}

/// The parameters that live tuning can change, in the order of the generated struct.
pub(crate) fn tunables(model: &Model) -> Vec<Tunable> {
    const ANY: (f64, f64) = (f64::NEG_INFINITY, f64::INFINITY);
    const ABOVE_0: (f64, f64) = (f64::MIN_POSITIVE, f64::INFINITY);
    let mut all = Vec::new();
    for b in &model.blocks {
        let mut add = |key: &str, values: &[f64], range: (f64, f64)| {
            all.push(Tunable { block: b.id.clone(), key: key.into(), values: values.to_vec(), range, pinned: Vec::new() });
        };
        let mut each = |list: &[(&str, f64)]| list.iter().for_each(|(k, v)| add(k, &[*v], ANY));
        match &b.kind {
            BlockKind::Constant { value } => add("value", value.as_slice(), ANY),
            BlockKind::Gain { k } => add("k", k.as_slice(), ANY),
            BlockKind::Step { time, before, after } => each(&[("time", *time), ("before", *before), ("after", *after)]),
            BlockKind::Pulse { amplitude, period, duty, delay } => {
                each(&[("amplitude", *amplitude), ("delay", *delay)]);
                add("period", &[*period], ABOVE_0);
                add("duty", &[*duty], (0.0, 1.0));
            }
            BlockKind::Sine { amplitude, frequency, phase, bias } => {
                each(&[("amplitude", *amplitude), ("frequency", *frequency), ("phase", *phase), ("bias", *bias)]);
            }
            BlockKind::Ramp { slope, start } => each(&[("slope", *slope), ("start", *start)]),
            BlockKind::Saturation { lower, upper } => each(&[("lower", *lower), ("upper", *upper)]),
            BlockKind::DeadZone { start, end } => each(&[("start", *start), ("end", *end)]),
            BlockKind::Quantizer { interval } => add("interval", &[*interval], ABOVE_0),
            BlockKind::Switch { threshold } => each(&[("threshold", *threshold)]),
            BlockKind::Relay { on_point, off_point, on_value, off_value } => {
                each(&[("on_point", *on_point), ("off_point", *off_point), ("on_value", *on_value), ("off_value", *off_value)]);
            }
            BlockKind::Backlash { width, .. } => add("width", &[*width], (0.0, f64::INFINITY)),
            BlockKind::Pid { kp, ki, kd, n } => each(&[("kp", *kp), ("ki", *ki), ("kd", *kd), ("n", *n)]),
            BlockKind::RateLimiter { rising, falling, .. } => {
                add("rising", &[*rising], (0.0, f64::INFINITY));
                add("falling", &[*falling], (f64::NEG_INFINITY, 0.0));
            }
            BlockKind::DiscreteIntegrator { k, .. } => each(&[("k", *k)]),
            BlockKind::Script { params, .. } => params.iter().for_each(|(n, v)| add(n, v.as_slice(), ANY)),
            _ => {}
        }
        // the coefficients of a transfer function that its realization uses; the others stay
        // as they are (see TfLayout)
        if let BlockKind::TransferFn { num, den } | BlockKind::DiscreteTf { num, den, .. } = &b.kind {
            if let Some(l) = TfLayout::new(num, den) {
                let pinned = (0..num.len()).filter(|&k| !l.uses_num(k)).map(|k| (k, (0.0, 0.0))).collect();
                all.push(Tunable { block: b.id.clone(), key: "num".into(), values: num.clone(), range: ANY, pinned });
                let sign = if den[l.lead] > 0.0 { ABOVE_0 } else { (f64::NEG_INFINITY, -f64::MIN_POSITIVE) };
                let pinned = (0..l.lead).map(|k| (k, (0.0, 0.0))).chain([(l.lead, sign)]).collect();
                all.push(Tunable { block: b.id.clone(), key: "den".into(), values: den.clone(), range: ANY, pinned });
            }
        }
    }
    all
}

/// How a transfer function's `num` and `den` make its realization (as [`crate::model::tf_to_ss`]:
/// controllable canonical form, normalized by the first coefficient of `den` that is not 0),
/// for live tuning: the realization's size and whether it has a direct feedthrough are fixed when
/// the code is generated, so the leading zeros of `den` stay 0, its first other coefficient keeps
/// its sign, and coefficients of `num` that would add a feedthrough or a degree stay 0.
pub(crate) struct TfLayout {
    /// The order: number of states.
    pub n: usize,
    /// The index of the first coefficient of `den` that is not 0.
    pub lead: usize,
    /// `num[k]` is coefficient `shift + k` of the normalized numerator (of length n + 1).
    shift: isize,
    /// The first coefficient of the numerator that can be other than 0: 1 without feedthrough.
    first: isize,
    num_len: usize,
}

impl TfLayout {
    pub fn new(num: &[f64], den: &[f64]) -> Option<TfLayout> {
        let lead = den.iter().position(|v| *v != 0.0)?;
        let n = den.len() - 1 - lead;
        let used = num.iter().skip_while(|v| **v == 0.0).count();
        if used > n + 1 {
            return None;
        }
        let first = if used == n + 1 { 0 } else { 1 };
        Some(TfLayout { n, lead, shift: (n + 1) as isize - num.len() as isize, first, num_len: num.len() })
    }

    pub fn uses_num(&self, k: usize) -> bool {
        self.shift + k as isize >= self.first
    }

    /// The index in `num` of coefficient `m` of the normalized numerator, if it can be other than 0.
    pub fn num_at(&self, m: usize) -> Option<usize> {
        let k = m as isize - self.shift;
        (m as isize >= self.first && k >= 0 && (k as usize) < self.num_len).then_some(k as usize)
    }

    pub fn feedthrough(&self) -> bool {
        self.first == 0
    }

    /// C statements that set `out[0..n]` (the last row of A), `out[n..2n]` (C) and `out[2n]` (D)
    /// from the C names of the coefficients, `num(k)` and `den(k)`.
    pub fn coefficients_c(&self, out: &str, num: &dyn Fn(usize) -> String, den: &dyn Fn(usize) -> String) -> String {
        let n = self.n;
        let a = |i: usize| if i == 0 { "1.0".to_string() } else { format!("{} / a0", den(self.lead + i)) };
        let b = |m: usize| self.num_at(m).map_or("0.0".to_string(), |k| format!("{} / a0", num(k)));
        let mut s = format!("{{ const real_t a0 = {};", den(self.lead));
        for j in 0..n {
            let _ = write!(s, " {out}[{j}] = -({});", a(n - j));
        }
        for j in 0..n {
            let _ = write!(s, " {out}[{}] = {} - ({}) * ({});", n + j, b(n - j), a(n - j), b(0));
        }
        let _ = write!(s, " {out}[{}] = {}; }}", 2 * n, b(0));
        c_float_text(&s)
    }

    /// The output (from the states `x(j)` and the input `u`) and the next states or derivatives,
    /// from the coefficients in `k`.
    pub fn step_c(&self, k: &str, x: &dyn Fn(usize) -> String, u: &str) -> (String, Vec<String>) {
        let n = self.n;
        let mut y: Vec<String> = (0..n).map(|j| format!("{k}[{}] * {}", n + j, x(j))).collect();
        if self.feedthrough() {
            y.push(format!("{k}[{}] * {u}", 2 * n));
        }
        let mut next: Vec<String> = (1..n).map(x).collect();
        if n > 0 {
            next.push((0..n).map(|j| format!("{k}[{j}] * {}", x(j))).chain([u.to_string()]).collect::<Vec<_>>().join(" + "));
        }
        (if y.is_empty() { format!("0.0{}", fl()) } else { y.join(" + ") }, next)
    }
}

/// The parameters of a block in C: numbers, or the fields that live tuning changes.
struct Params<'a> {
    /// The C name of the model, with live tuning.
    model: Option<&'a str>,
    block: &'a str,
}

impl Params<'_> {
    fn one(&self, key: &str, v: f64) -> String {
        match self.model {
            // a tuned parameter is a real_t: in double arithmetic on purpose
            Some(_) if in_float() => format!("(double){}", self.field(key)),
            Some(_) => self.field(key),
            None => c_num(v),
        }
    }
    fn field(&self, key: &str) -> String {
        format!("{}_P.{}{}{key}", self.model.unwrap_or_default(), self.block, crate::model::PATH_SEP)
    }
    /// A parameter where it is a `real_t` (the gain of a gain block, a limit): as [`Params::one`],
    /// with a float literal on a single-precision board. `one` keeps double literals, for the
    /// parameters that take part in double arithmetic with time (a step's time, a sine's
    /// frequency).
    fn real(&self, key: &str, v: f64) -> String {
        match self.model {
            Some(_) => self.field(key),
            None => c_real(v),
        }
    }
    fn element(&self, key: &str, v: &crate::model::Vals, k: usize) -> String {
        let name = self.real(key, v.get(k));
        if self.model.is_some() && v.len() > 1 { format!("{name}[{k}]") } else { name }
    }
}

/// FNV-1a.
fn fingerprint(parts: &[&str]) -> u32 {
    parts.iter().flat_map(|p| p.bytes()).fold(0x811C_9DC5, |h, b| (h ^ b as u32).wrapping_mul(0x0100_0193))
}

/// [`generate_c`], and a number that identifies the code apart from the values of its tunable
/// parameters.
pub(crate) fn generate_versioned(model: &Model) -> Result<(GeneratedCode, u32), String> {
    let mut fixed = crate::firmware::fixed::FixedCodegen::new(model)?;
    // the ports of fixed-point subsystems with a bus convert the structs directly
    fixed.use_bus_ports();
    generate_versioned_with(model, &fixed)
}

/// [`generate_versioned`] with the fixed-point subsystems planned from the model before it was
/// flattened (the board projects generate the flattened model).
pub(crate) fn generate_versioned_with(model: &Model, fixed: &crate::firmware::fixed::FixedCodegen) -> Result<(GeneratedCode, u32), String> {
    if !model.solver.has_c() {
        return Err(format!(
            "code generation needs a fixed-step solver (euler, rk4 or ros2), not {:?} — set \"solver\": \"rk4\" and choose dt as the firmware sample time",
            model.solver
        )
        .to_lowercase());
    }
    // a single-precision board computes in float: its literals and math functions too
    let _float = FloatScope::new(model.target.as_ref().is_some_and(|t| t.precision == Precision::Single));
    let c = Compiled::new(model)?;
    if let Some(b) = c.model.blocks.iter().find(|b| matches!(b.kind, BlockKind::Fmu { .. })) {
        return Err(format!("{}: an FMU block has no generated C (its FMU runs in the simulator only)", b.id.replace(crate::model::PATH_SEP, "/")));
    }
    // the rate limiter's helper mirrors the simulator's
    debug_assert_eq!(rate_limit(f64::NAN, 1.0, -1.0, 1.0), 1.0);
    let div = c.step_divisors()?;
    let doff = c.step_offsets()?;
    let model = &c.model;
    let name = c_name(model);
    let target = model.target.as_ref().filter(|t| t.tuning);
    let tuning = target.map(|_| name.as_str());
    let up = name.to_uppercase();
    // with live tuning, the coefficients of transfer functions are computed from the parameters
    // (in `<name>_params_changed()`) into TF<i>: the last row of A, then C, then D
    let tf_tuned: HashMap<usize, TfLayout> = if tuning.is_some() {
        c.model
            .blocks
            .iter()
            .enumerate()
            .filter(|(_, b)| !fixed.contains(&b.id))
            .filter_map(|(i, b)| match &b.kind {
                BlockKind::TransferFn { num, den } | BlockKind::DiscreteTf { num, den, .. } => TfLayout::new(num, den).map(|l| (i, l)),
                _ => None,
            })
            .collect()
    } else {
        HashMap::new()
    };
    let params_changed = tuning.is_some() && (!fixed.is_empty() || !tf_tuned.is_empty());
    let nx = c.n_states;
    let nxd = c.n_dstates;
    let ny = c.ny;
    // (id, width) of the inports and outports
    let port = |want_in: bool| -> Vec<(usize, &str, usize)> {
        model
            .blocks
            .iter()
            .enumerate()
            .filter(|(_, b)| if want_in { matches!(b.kind, BlockKind::Inport { .. }) } else { matches!(b.kind, BlockKind::Outport) })
            .map(|(i, b)| (i, b.id.as_str(), c.width(i)))
            .collect()
    };
    let inports = port(true);
    let outports = port(false);
    if let Some((_, id, _)) = inports.iter().chain(&outports).find(|(_, id, _)| C_KEYWORDS.contains(id)) {
        return Err(format!("{id}: an inport or outport becomes a field in C, and `{id}` is a C keyword: give the block another name"));
    }
    let field = |id: &str, w: usize| if w == 1 { format!("real_t {id};") } else { format!("real_t {id}[{w}];") };
    let elem = |id: &str, w: usize, k: usize| if w == 1 { id.to_string() } else { format!("{id}[{k}]") };
    // inports and outports that carry a nonvirtual bus are structs of its type: the C path of
    // each value (`p.motion.pos`, `p.temps[1]`)
    let port_bus = |i: usize, want_in: bool| -> Option<&std::sync::Arc<crate::engine::Bus>> {
        let s = if want_in { c.outs[i][0] } else { c.inputs[i][0] };
        c.bus[s].as_ref().filter(|b| b.nonvirtual && b.type_name.is_some())
    };
    let mut leaves: HashMap<usize, Vec<String>> = HashMap::new();
    for (want_in, ports) in [(true, &inports), (false, &outports)] {
        for (i, id, _) in ports.iter() {
            if let Some(b) = port_bus(*i, want_in) {
                let mut l = Vec::new();
                struct_leaves(b, id, &mut l)?;
                leaves.insert(*i, l);
            }
        }
    }
    let pelem = |i: usize, id: &str, w: usize, k: usize| leaves.get(&i).map_or_else(|| elem(id, w, k), |l| l[k].clone());
    // nonvirtual buses inside the model are C structs too: the struct of each such signal,
    // which bus selectors read, with the C path and data type of each value. A top-level
    // inport's is its input struct; every other block that puts out such a bus (a bus creator,
    // a delay, a switch, a merge, … also in a conditional subsystem) fills a struct of its own
    // from its numbers in y once they are known; the ports of subsystems pass theirs on.
    let mut bus_vars: HashMap<usize, (String, Vec<(String, crate::model::DataType)>)> = HashMap::new();
    let mut inner_types: Vec<std::sync::Arc<crate::engine::Bus>> = Vec::new();
    for (i, b) in model.blocks.iter().enumerate() {
        let [sg] = c.outs[i][..] else { continue };
        let var = match b.kind {
            BlockKind::Inport { .. } if leaves.contains_key(&i) => format!("{name}_U.{}", b.id),
            BlockKind::Inport { .. } => continue,
            // passes its input's struct on (below); in a conditional subsystem its output may be
            // held or reset, so it has one of its own, and so has an output port of a
            // fixed-point subsystem (its conversion from raw values fills it)
            BlockKind::Mux { inputs: 1 } if c.cond[i].is_none() && fixed.bus_port(&b.id).is_none_or(|f| f.input) => continue,
            _ => format!("B{sg}"),
        };
        let Some(bus) = c.bus[sg].as_ref().filter(|b| b.nonvirtual && b.type_name.is_some()) else { continue };
        let mut paths = Vec::new();
        struct_leaves(bus, "", &mut paths)?;
        let mut types = Vec::new();
        bus.dtypes(&mut types);
        if var.starts_with('B') {
            inner_types.push(bus.clone());
        }
        bus_vars.insert(sg, (var, paths.into_iter().zip(types).collect()));
    }
    // the ports of subsystems pass the struct on
    for &i in &c.order {
        if let (BlockKind::Mux { inputs: 1 }, None) = (&model.blocks[i].kind, c.cond[i]) {
            if fixed.bus_port(&model.blocks[i].id).is_some_and(|f| !f.input) {
                continue;
            }
            if let Some(v) = bus_vars.get(&c.inputs[i][0]).cloned() {
                bus_vars.insert(c.outs[i][0], v);
            }
        }
    }
    // unit delays, holds, switches and merges of a nonvirtual bus (outside fixed-point
    // subsystems) work on the structs themselves: a delay's state is a struct, a switch or
    // merge picks one of its input structs, and y is read out of the result; in a conditional
    // subsystem the output held while it does not run is a struct too (`GB`). The struct of
    // each one's input(s).
    let struct_ins = |i: usize| -> Option<Vec<String>> {
        let b = &model.blocks[i];
        let [sg] = c.outs[i][..] else { return None };
        if fixed.contains(&b.id) || bus_vars.get(&sg).is_none_or(|(v, _)| *v != format!("B{sg}")) {
            return None;
        }
        let ports: Vec<usize> = match b.kind {
            BlockKind::UnitDelay { .. } | BlockKind::Zoh { .. } => vec![0],
            BlockKind::Switch { .. } if c.sig_w[c.inputs[i][1]] == 1 => vec![0, 2],
            BlockKind::Merge { .. } => (0..c.inputs[i].len()).collect(),
            _ => return None,
        };
        let var = |p: usize| bus_vars.get(&c.inputs[i][p]).filter(|(_, v)| v.len() == c.sig_w[sg]).map(|(v, _)| v.clone());
        ports.into_iter().map(var).collect()
    };
    let struct_blocks: HashMap<usize, Vec<String>> = (0..model.blocks.len()).filter_map(|i| struct_ins(i).map(|v| (i, v))).collect();
    // assignments of `values` to the struct `var` of the nonvirtual bus of signal `sg`
    let struct_set = |var: &str, sg: usize, values: &[f64]| -> String {
        bus_vars[&sg].1.iter().zip(values).map(|((path, dt), v)| format!(" {var}{path} = ({}){};", dt.c_type(), c_num(*v))).collect()
    };
    let has_discrete = div.iter().any(|d| *d > 0) || model.blocks.iter().any(|b| matches!(b.kind, BlockKind::Merge { .. }));
    let has_cond = !c.members.is_empty();
    // the C condition of a sample hit of discrete block i: its rate, or the trigger events of
    // the triggered subsystem it is in
    let hit = |i: usize| match c.trigger_of(i) {
        Some(g) => format!("y[{}] != 0.0{}", c.out_idx(g, 0), fl()),
        None => c_hit(div[i], doff[i]),
    };
    // conditional subsystems whose continuous states are reset when they are enabled
    let group_resets: Vec<usize> = model
        .blocks
        .iter()
        .enumerate()
        .filter(|(g, b)| matches!(b.kind, BlockKind::Condition { reset_states: true, .. }) && c.members[g].iter().any(|&j| c.block_states(j) > 0))
        .map(|(g, _)| g)
        .collect();
    let kinds = |f: fn(&BlockKind) -> bool| model.blocks.iter().any(|b| f(&b.kind));
    // physical networks: (block, network); their modes live in M like the relays'
    let nets: Vec<(usize, &crate::physical::Network)> =
        model.blocks.iter().enumerate().filter_map(|(i, b)| if let BlockKind::PhysicalNetwork(n) = &b.kind { Some((i, n.as_ref())) } else { None }).collect();
    let has_relay = kinds(|k| matches!(k, BlockKind::Relay { .. } | BlockKind::Condition { .. })) || nets.iter().any(|(_, n)| n.n_modes() > 0);
    // a network's inputs as a C array `u`, and its modes
    let net_u = |i: usize| -> String {
        let n = c.inputs[i].len();
        if n == 0 { "const real_t *u = 0;".into() } else { format!("const real_t u[{n}] = {{ {} }};", (0..n).map(|p| format!("y[{}]", c.in_idx(i, p, 0))).collect::<Vec<_>>().join(", ")) }
    };
    let net_m = |i: usize, n: &crate::physical::Network| if n.n_modes() > 0 { format!("M + {}", c.mode_offset[i]) } else { "(signed char *)0".into() };
    let resets: Vec<(usize, usize, Reset)> = c
        .zcs
        .iter()
        .filter_map(|z| if let ZcKind::Reset(r) = z.kind { Some((z.block, z.k, r)) } else { None })
        .collect();

    // ---------- header ----------
    let mut h = String::new();
    let _ = writeln!(h, "/* Generated by Numera from model \"{}\". Do not edit by hand. */", c_comment(&model.name));
    let _ = writeln!(h, "#ifndef {up}_H\n#define {up}_H\n");
    let _ = writeln!(h, "#ifndef REAL_T\n#define REAL_T {}\n#endif\ntypedef REAL_T real_t;\n", if in_float() { "float" } else { "double" });
    let _ = writeln!(h, "/** Sample time in seconds: call {name}_step() at this period. */");
    let _ = writeln!(h, "#define {up}_DT {}\n", c_num(model.dt));
    // the bus types of nonvirtual buses at the interface, nested ones first
    let mut typedefs: Vec<String> = Vec::new();
    if !leaves.is_empty() || !inner_types.is_empty() {
        let _ = writeln!(h, "#include <stdint.h>\n");
    }
    for (want_in, ports) in [(true, &inports), (false, &outports)] {
        for (i, _, _) in ports.iter() {
            if let Some(b) = port_bus(*i, want_in) {
                bus_typedefs(b, &mut typedefs, &mut h);
            }
        }
    }
    for b in &inner_types {
        bus_typedefs(b, &mut typedefs, &mut h);
    }
    for (title, ports) in [("inputs", &inports), ("outputs", &outports)] {
        let _ = writeln!(h, "typedef struct {{");
        for (i, p, w) in ports.iter() {
            let s = if title == "inputs" { c.outs[*i][0] } else { c.inputs[*i][0] };
            match &c.bus[s] {
                Some(bus) if leaves.contains_key(i) => {
                    let _ = writeln!(h, "    {} {p};  /* nonvirtual bus */", bus.type_name.as_deref().unwrap_or_default());
                }
                Some(bus) => {
                    let mut names = Vec::new();
                    crate::engine::bus_leaves(bus, p, &mut names);
                    let _ = writeln!(h, "    {}  /* bus: {} */", field(p, *w), names.join(", "));
                }
                None => {
                    let _ = writeln!(h, "    {}", field(p, *w));
                }
            }
        }
        if ports.is_empty() {
            let _ = writeln!(h, "    char _unused;");
        }
        let _ = writeln!(h, "}} {name}_{title}_t;\n");
    }
    let _ = writeln!(h, "extern {name}_inputs_t {name}_U;   /* write inputs here before each step */");
    let _ = writeln!(h, "extern {name}_outputs_t {name}_Y;  /* read outputs here after each step */\n");
    let _ = writeln!(h, "/** Fills {name}_Y with the outputs at time t for the current states, without a step\n * (for co-simulation and FMUs); major = 1 evaluates them as a step does. */\nvoid {name}_output_at(double t, int major);\n");
    let _ = writeln!(h, "/** Applies the resets and mode changes due at the current time, as the next step would at\n * its start (for co-simulation and FMUs, at a communication point). */\nvoid {name}_events_now(void);\n");
    if tuning.is_some() {
        let _ = writeln!(h, "/** The parameters: they can be changed between two steps. */\ntypedef struct {{");
        let all = tunables(model);
        for p in &all {
            let _ = writeln!(h, "    {}", field(&p.field(), p.values.len()));
        }
        if all.is_empty() {
            let _ = writeln!(h, "    char _unused;");
        }
        let _ = writeln!(h, "}} {name}_params_t;\n");
        let _ = writeln!(h, "extern {name}_params_t {name}_P;");
        if params_changed {
            let _ = writeln!(
                h,
                "/** After a change of {name}_P: the coefficients of transfer functions and the parameters of fixed-point subsystems (integers) are made from it. */\nvoid {name}_params_changed(void);\n#define {up}_PARAMS_CHANGED() {name}_params_changed()"
            );
        }
        let _ = writeln!(h, "#define {up}_SIGNALS {}", ny.max(1));
        let _ = writeln!(h, "extern real_t {name}_S[{up}_SIGNALS];  /* all signals of the last step */\n");
    }
    let _ = writeln!(h, "/** Resets the states and sets the inputs to the model's inport values. */");
    let _ = writeln!(h, "void {name}_init(void);\nvoid {name}_step(void);\n");
    let _ = writeln!(
        h,
        "/** 0, or why the model stopped: once it is set, {name}_step() does nothing until\n \
         * {name}_init(), and a board program puts its outputs in their safe state. */\n\
         extern int {name}_fault;\n\
         #define {up}_FAULT_NOT_FINITE 1  /* a state or an output became NaN or infinite */\n\
         #define {up}_FAULT_SINGULAR 2    /* the implicit solver's matrix is singular */\n\
         #define {up}_FAULT_NEWTON 3      /* a physical network's equations could not be solved */\n"
    );
    let _ = writeln!(h, "#endif /* {up}_H */");

    // ---------- source ----------
    let mut s = String::new();
    let _ = writeln!(s, "/* Generated by Numera from model \"{}\". Do not edit by hand. */", c_comment(&model.name));
    let _ = writeln!(s, "#include \"{name}.h\"\n#include <math.h>\n#include <string.h>\n");
    let _ = writeln!(s, "int {name}_fault;\n#define NM_FAIL(code) do {{ if (!{name}_fault) {name}_fault = (code); }} while (0)  /* the first fault counts */\n");
    // no fused multiply-adds: the same roundings as the simulator (GCC does not fuse in
    // ISO C mode, and warns about the pragma)
    let _ = writeln!(s, "#ifdef __clang__\n#pragma STDC FP_CONTRACT OFF\n#endif\n");
    let _ = writeln!(s, "#define NX {nx}\n#define NX_ALLOC {}\n#define NY_ALLOC {}\n", nx.max(1), ny.max(1));
    let _ = writeln!(s, "{name}_inputs_t {name}_U;\n{name}_outputs_t {name}_Y;\n");
    if tuning.is_some() {
        let _ = writeln!(s, "{name}_params_t {name}_P = {{{VALUES_MARK}}};\nreal_t {name}_S[{up}_SIGNALS];\n");
    }
    let _ = writeln!(s, "static real_t X[NX_ALLOC];  /* continuous states */");
    if nxd > 0 {
        let _ = writeln!(s, "static real_t XD[{nxd}];  /* discrete states and block memory */");
    }
    if in_float() && !c.charts.is_empty() {
        // a chart's entry times (at XD's places), as float would lose its timers on a long run
        let _ = writeln!(s, "static double CT[{nxd}];  /* charts' entry times, in double */");
    }
    if has_discrete {
        let _ = writeln!(s, "static real_t H[NY_ALLOC];  /* held outputs of discrete blocks */");
    }
    let mut tfs: Vec<_> = tf_tuned.iter().collect();
    tfs.sort_unstable_by_key(|(i, _)| **i);
    for (i, l) in &tfs {
        let _ = writeln!(s, "static real_t TF{i}[{}];  /* {}: its coefficients, from {name}_P */", 2 * l.n + 1, model.blocks[**i].id);
    }
    if has_relay {
        let _ = writeln!(s, "static signed char M[{}];  /* relay states (1 = on) */", c.n_modes.max(1));
    }
    if !resets.is_empty() {
        let _ = writeln!(s, "static real_t ZP[{}];  /* previous reset triggers */", resets.len());
    }
    let mut vars: Vec<(&usize, &(String, _))> = bus_vars.iter().filter(|(sg, (v, _))| *v == format!("B{sg}")).collect();
    vars.sort_by_key(|(sg, _)| **sg);
    for (&sg, _) in vars {
        let bus = c.bus[sg].as_ref().unwrap();
        let _ = writeln!(s, "static {} B{sg};  /* {}: nonvirtual bus */", bus.type_name.as_deref().unwrap_or_default(), c.outs.iter().position(|o| o.contains(&sg)).map_or("", |i| model.blocks[i].id.as_str()));
    }
    // the ones that keep a struct between calls (a switch keeps none)
    let mut sb: Vec<_> = struct_blocks.keys().copied().filter(|&i| !matches!(model.blocks[i].kind, BlockKind::Switch { .. })).collect();
    sb.sort_unstable();
    for &i in &sb {
        let t = c.bus[c.outs[i][0]].as_ref().and_then(|b| b.type_name.clone()).unwrap_or_default();
        let what = match model.blocks[i].kind {
            BlockKind::UnitDelay { .. } => "its state",
            BlockKind::Zoh { .. } => "its output held between hits",
            _ => "its output held while no input's subsystem runs",
        };
        let _ = writeln!(s, "static {t} D{i};  /* {}: {what} */", model.blocks[i].id);
    }
    // in conditional subsystems: the output held while the subsystem does not run
    let mut gb: Vec<_> = struct_blocks.keys().copied().filter(|&i| c.cond[i].is_some()).collect();
    gb.sort_unstable();
    for &i in &gb {
        let t = c.bus[c.outs[i][0]].as_ref().and_then(|b| b.type_name.clone()).unwrap_or_default();
        let _ = writeln!(s, "static {t} GB{i};  /* {}: its output held while its subsystem does not run */", model.blocks[i].id);
    }
    if has_cond {
        let _ = writeln!(s, "static real_t GH[NY_ALLOC];  /* outputs of conditional subsystems, held while they do not execute */");
    }
    for &g in &group_resets {
        let _ = writeln!(s, "static int GR{g};  /* {}: reset its continuous states */", model.blocks[g].id);
    }
    for (&i, info) in charts_sorted(&c) {
        let _ = writeln!(s, "static int CX{i};  /* {}: executed in this step */", model.blocks[i].id);
        if info.exact {
            let _ = writeln!(s, "static int CHF{i}, CF{i}[{}];  /* {}: triggered now, input events located now */", info.in_events.len().max(1), model.blocks[i].id);
            let _ = writeln!(s, "static real_t CZ{i}[{}];  /* {}: trigger values after the previous step */", info.triggers.len().max(1), model.blocks[i].id);
        }
    }
    let _ = writeln!(s, "static unsigned long long K;  /* step counter; 32 bits would wrap after 50 days at 1 kHz */\n");
    if model.blocks.iter().any(|b| matches!(b.kind, BlockKind::TransportDelay { .. } | BlockKind::VariableDelay { .. })) {
        let _ = writeln!(s, "static long long TDN;  /* transport delays: the newest sample stored (-1: none) */\n");
    }
    // transport delays in subsystems that start again when enabled: the time they started
    let delay_resets: std::collections::HashSet<usize> = c
        .members
        .iter()
        .filter(|(&g, _)| matches!(model.blocks[g].kind, BlockKind::Condition { reset_states: true, .. }))
        .flat_map(|(_, m)| m.iter().copied())
        .filter(|&j| matches!(model.blocks[j].kind, BlockKind::TransportDelay { .. } | BlockKind::VariableDelay { .. }))
        .collect();
    for (i, b) in model.blocks.iter().enumerate() {
        if let BlockKind::TransportDelay { delay, .. } | BlockKind::VariableDelay { max_delay: delay, .. } = b.kind {
            let _ = writeln!(s, "static real_t TD{i}[{}][{}];  /* {}: input samples */", c.width(i), delay_len(delay, model.dt), b.id);
            if delay_resets.contains(&i) {
                let _ = writeln!(s, "static double TDS{i};  /* {}: started at (its subsystem resets it) */", b.id);
            }
        }
        if let BlockKind::Derivative { .. } = b.kind {
            // time, the last input and the last slope in double, also on single-precision boards:
            // the slope divides by a difference of times
            let _ = writeln!(s, "static double DTM{i}[{w}], DMU{i}[{w}], DMD{i}[{w}];  /* {}: time, input and slope at the last step */", b.id, w = c.width(i));
        }
    }
    // lookup-table data
    for (i, b) in model.blocks.iter().enumerate() {
        let Some(axes) = c.axes.get(&i).filter(|_| !fixed.contains(&b.id)) else { continue };
        for (d, ax) in axes.iter().enumerate() {
            // breakpoints in double, also on single-precision boards: they are compared with time
            let _ = writeln!(s, "static const double L{i}_bp{d}[] = {};  /* {} */", c_array(&ax.bp), b.id);
            let _ = writeln!(s, "static const double L{i}_B{d}[] = {};", c_array(&ax.bounds));
        }
        let flat: Vec<f64> = match &b.kind {
            BlockKind::Lookup1d { table, .. } => table.clone(),
            BlockKind::Lookup2d { table, .. } => table.iter().flatten().copied().collect(),
            _ => {
                for (k, col) in c.data_cols[&i].iter().enumerate() {
                    let _ = writeln!(s, "static const real_t L{i}_C{k}[] = {};", c_array(col));
                }
                continue;
            }
        };
        let _ = writeln!(s, "static const real_t L{i}_T[] = {};", c_array(&flat));
    }
    if !fixed.is_empty() {
        let _ = writeln!(s, "#include <stdint.h>\n{}", fixed.data_c());
    }
    // replaced by the helper functions the code uses
    let _ = writeln!(s, "{HELPERS_MARK}");
    // the conversions of the buses at the ports of fixed-point subsystems (each is called below)
    let _ = write!(s, "{}", fixed.bus_port_c());
    for (&i, info) in charts_sorted(&c) {
        if !info.funcs.is_empty() {
            let _ = writeln!(s, "{}", c_float_text(&crate::chart::emit_c_functions(info, &model.blocks[i].id, &format!("nm_cf{i}_"))?));
        }
    }
    for (i, n) in &nets {
        // a network computes only in real_t
        let _ = write!(s, "\n{}", c_float_text(&n.c_functions(&format!("N{i}"))));
    }

    // outputs()
    let _ = writeln!(s, "/* Block outputs. `major` is 1 once per step: sample hits, relay switching and backlash happen then. */");
    let _ = writeln!(s, "static void outputs(double t, const real_t *x, real_t *y, int major)\n{{");
    let _ = writeln!(s, "    (void)t; (void)x; (void)major;");
    // the end of the condition around the previous block of a conditional subsystem
    let mut close: Option<(usize, String)> = None;
    let finish = |s: &mut String, close: &mut Option<(usize, String)>| {
        if let Some((start, cl)) = close.take() {
            let inner = s.split_off(start);
            for l in inner.lines() {
                let _ = writeln!(s, "    {l}");
            }
            s.push_str(&cl);
        }
    };
    // the struct of the previous block's nonvirtual bus, filled once its outputs are final
    let mut fill: Option<String> = None;
    for &i in &c.order {
        finish(&mut s, &mut close);
        s.push_str(&fill.take().unwrap_or_default());
        let b = &model.blocks[i];
        if let Some((var, vals)) = c.outs[i].first().filter(|_| !struct_blocks.contains_key(&i)).and_then(|&sg| bus_vars.get(&sg).filter(|(v, _)| *v == format!("B{sg}"))) {
            let from = c.sig_off[c.outs[i][0]];
            let mut f = String::new();
            match fixed.bus_port(&b.id) {
                // an output port of a fixed-point subsystem: from its raw values, directly
                Some(port) if !port.input => {
                    let _ = writeln!(f, "    if (major) {}(&{var});  /* {}: its nonvirtual bus, from raw values */", port.function, b.id);
                    for (k, (path, _)) in vals.iter().enumerate() {
                        let _ = writeln!(f, "    y[{}] = (real_t){var}{path};  /* {} */", from + k, b.id);
                    }
                }
                _ => {
                    for (k, (path, dt)) in vals.iter().enumerate() {
                        let _ = writeln!(f, "    {var}{path} = ({})y[{}];  /* {}: its nonvirtual bus */", dt.c_type(), from + k, b.id);
                    }
                }
            }
            fill = Some(f);
        }
        if let (Some(g), false) = (c.cond[i], matches!(b.kind, BlockKind::Condition { .. })) {
            let ranges: Vec<(usize, usize)> = c.outs[i].iter().map(|&sg| (c.sig_off[sg], c.sig_w[sg])).collect();
            if !ranges.is_empty() {
                let _ = writeln!(s, "    if (y[{}] != 0.0{}) {{  /* {} runs */", c.out_idx(g, 0), fl(), b.id);
                let mut cl = String::new();
                let mut keep: Vec<String> = ranges.iter().flat_map(|&(o, w)| (o..o + w).map(|j| format!("GH[{j}] = y[{j}];"))).collect();
                let mut held: Vec<String> = match c.cond_outs.get(&i) {
                    Some(&(y0, true)) => ranges.iter().flat_map(|&(o, w)| (o..o + w).map(move |j| format!("y[{j}] = {};", c_num(y0)))).collect(),
                    _ => ranges.iter().flat_map(|&(o, w)| (o..o + w).map(|j| format!("y[{j}] = GH[{j}];"))).collect(),
                };
                // a struct block: its struct is held (or reset) with its outputs
                if struct_blocks.contains_key(&i) {
                    let sg = c.outs[i][0];
                    keep.push(format!("GB{i} = B{sg};"));
                    held.push(match c.cond_outs.get(&i) {
                        Some(&(y0, true)) => struct_set(&format!("B{sg}"), sg, &vec![y0; c.sig_w[sg]]).trim().to_string(),
                        _ => format!("B{sg} = GB{i};"),
                    });
                }
                let _ = writeln!(cl, "        if (major) {{ {} }}", keep.join(" "));
                let _ = writeln!(cl, "    }} else {{ {} }}", held.join(" "));
                close = Some((s.len(), cl));
            }
        }
        let o = c.state_offset[i];
        let od = c.dstate_offset[i];
        let w = c.width(i);
        let nin = c.inputs[i].len();
        let comment = format!("/* {} ({}) */", b.id, b.kind.type_name());
        let u = |p: usize, k: usize| format!("y[{}]", c.in_idx(i, p, k));
        let par = Params { model: tuning, block: &b.id };
        if let Some(ins) = struct_blocks.get(&i) {
            let sg = c.outs[i][0];
            let out = format!("B{sg}");
            match &b.kind {
                // the state (a delay) or the input, taken at a hit and held
                BlockKind::UnitDelay { .. } => {
                    let _ = writeln!(s, "    if (major && {}) {out} = D{i};  {comment}", hit(i));
                }
                BlockKind::Zoh { .. } => {
                    let _ = writeln!(s, "    if (major && {}) D{i} = {};  {comment}\n    {out} = D{i};", hit(i), ins[0]);
                }
                BlockKind::Switch { threshold } => {
                    let _ = writeln!(s, "    {out} = {} >= {} ? {} : {};  {comment}", u(1, 0), par.real("threshold", *threshold), ins[0], ins[1]);
                }
                _ => {
                    // a merge: the input of the subsystem that ran last, else the one held
                    let src = &c.merge_src[&i];
                    let mut first = true;
                    for p in (0..nin).rev() {
                        let cond = src[p].map_or("1".to_string(), |g| format!("y[{}] != 0.0{}", c.out_idx(g, 0), fl()));
                        let _ = writeln!(s, "    {}if ({cond}) {{ {out} = {}; if (major) D{i} = {out}; }}  {comment}", if first { "" } else { "else " }, ins[p]);
                        first = false;
                        if src[p].is_none() {
                            break;
                        }
                    }
                    if src.iter().all(Option::is_some) {
                        let _ = writeln!(s, "    else {out} = D{i};");
                    }
                }
            }
            for (k, (path, _)) in bus_vars[&sg].1.iter().enumerate() {
                let _ = writeln!(s, "    y[{}] = (real_t){out}{path};  {comment}", c.sig_off[sg] + k);
            }
            continue;
        }
        // a block of a fixed-point subsystem: its integer code, once per step
        if let Some((mut once, always)) = fixed.output(&b.id, &hit(i), &|k| u(0, k), &|k| format!("y[{}]", c.out_idx(i, k))) {
            // an input port with a bus: its raw values from the model's struct (after anything
            // else the block does, so they are the ones that count)
            if let Some((port, (var, _))) = fixed.bus_port(&b.id).filter(|f| f.input).zip(c.inputs[i].first().and_then(|sg| bus_vars.get(sg))) {
                once.push_str(&format!("{}(&{var});\n", port.function));
            }
            let _ = writeln!(s, "    if (major) {{  {comment}");
            for l in once.lines() {
                let _ = writeln!(s, "        {l}");
            }
            let _ = writeln!(s, "    }}");
            for l in always.lines() {
                let _ = writeln!(s, "    {l}");
            }
            continue;
        }
        let mut line = |text: String| {
            let _ = writeln!(s, "    {text}  {comment}");
        };
        match &b.kind {
            BlockKind::Scope
            | BlockKind::XyScope
            | BlockKind::Terminator
            | BlockKind::ToWorkspace { .. }
            | BlockKind::ToFile { .. }
            | BlockKind::Display { .. }
            | BlockKind::Led { .. }
            | BlockKind::Outport => continue,
            BlockKind::Subsystem { .. } => unreachable!("subsystems are flattened"),
            BlockKind::SignalBuilder { .. } => unreachable!("signal builders become from_workspace blocks"),
            BlockKind::Condition { control, trigger, reset_states, .. } => {
                let mi = c.mode_offset[i];
                let parent = c.cond[i].map_or("1".to_string(), |g| format!("y[{}] != 0.0{}", c.out_idx(g, 0), fl()));
                let _ = writeln!(s, "    {{  {comment}");
                let _ = writeln!(s, "        int en, act;");
                if control.has_enable() {
                    let _ = writeln!(s, "        if (major) M[{mi}] = {} > 0.0{};", u(0, 0), fl());
                    let _ = writeln!(s, "        en = ({parent}) && M[{mi}];");
                } else {
                    let _ = writeln!(s, "        en = {parent};");
                }
                let mut on_enable = String::new();
                if *reset_states {
                    // the blocks inside start again
                    let xd0 = c.initial_discrete_state();
                    let rs0 = c.initial_run_state();
                    for &j in &c.members[&i] {
                        let od = c.dstate_offset[j];
                        let nd = c.dstate_offset.get(j + 1).copied().unwrap_or(c.n_dstates) - od;
                        for (q, v) in xd0.iter().enumerate().skip(od).take(nd) {
                            let _ = write!(on_enable, " XD[{q}] = {};", c_num(*v));
                        }
                        if model.blocks[j].kind.sample_time(model.dt).is_some() || matches!(model.blocks[j].kind, BlockKind::Merge { .. }) {
                            for &sg in &c.outs[j] {
                                for (q, v) in rs0.held.iter().enumerate().skip(c.sig_off[sg]).take(c.sig_w[sg]) {
                                    let _ = write!(on_enable, " H[{q}] = {};", c_num(*v));
                                }
                            }
                        }
                        if matches!(model.blocks[j].kind, BlockKind::Relay { .. } | BlockKind::Condition { .. }) {
                            let mo = c.mode_offset[j];
                            let nm = c.mode_offset.get(j + 1).copied().unwrap_or(c.n_modes) - mo;
                            for q in mo..mo + nm {
                                let _ = write!(on_enable, " M[{q}] = 0;");
                            }
                        }
                        for &sg in &c.outs[j] {
                            for (q, v) in rs0.ghold.iter().enumerate().skip(c.sig_off[sg]).take(c.sig_w[sg]) {
                                let _ = write!(on_enable, " GH[{q}] = {};", c_num(*v));
                            }
                        }
                        for (r, (bi, _, _)) in resets.iter().enumerate() {
                            if *bi == j {
                                let _ = write!(on_enable, " ZP[{r}] = NAN;");
                            }
                        }
                        if delay_resets.contains(&j) {
                            let _ = write!(on_enable, " TDS{j} = t;");
                        }
                        // a struct block starts again: its state and its held output
                        if struct_blocks.contains_key(&j) {
                            let sg = c.outs[j][0];
                            let (o, w) = (c.sig_off[sg], c.sig_w[sg]);
                            if !matches!(model.blocks[j].kind, BlockKind::Switch { .. }) {
                                let v: Vec<f64> = match model.blocks[j].kind {
                                    BlockKind::UnitDelay { .. } => xd0[c.dstate_offset[j]..c.dstate_offset[j] + w].to_vec(),
                                    _ => rs0.held[o..o + w].to_vec(),
                                };
                                let _ = write!(on_enable, "{}", struct_set(&format!("D{j}"), sg, &v));
                                // its output until its next hit, as the held outputs H
                                let _ = write!(on_enable, "{}", struct_set(&format!("B{sg}"), sg, &rs0.held[o..o + w]));
                            }
                            let _ = write!(on_enable, "{}", struct_set(&format!("GB{j}"), sg, &rs0.ghold[o..o + w]));
                        }
                        if let BlockKind::Derivative { .. } = model.blocks[j].kind {
                            for k in 0..c.width(j) {
                                let _ = write!(on_enable, " DTM{j}[{k}] = NAN;");
                            }
                        }
                    }
                    if group_resets.contains(&i) {
                        let _ = write!(on_enable, " GR{i} = 1;");
                    }
                }
                let _ = writeln!(s, "        if (major) {{{} M[{}] = en; }}", if on_enable.is_empty() { String::new() } else { format!(" if (en && !M[{}]) {{{on_enable} }}", mi + 1) }, mi + 1);
                if control.has_trigger() {
                    let (prev, now) = (format!("XD[{od}]"), u(control.has_enable() as usize, 0));
                    let fired = match trigger.edge() {
                        Some(d) => c_fired(d, &prev, &now),
                        None => format!("(!isnan({prev}) && {now} != {prev})"),
                    };
                    let _ = writeln!(s, "        act = major && en && {fired};");
                } else {
                    let _ = writeln!(s, "        act = en;");
                }
                let _ = writeln!(s, "        y[{}] = act ? 1.0 : 0.0;\n    }}", c.out_idx(i, 0));
                continue;
            }
            BlockKind::If { .. } | BlockKind::SwitchCase { .. } => {
                let sel = match &b.kind {
                    BlockKind::If { .. } => {
                        let es = &c.if_exprs[&i].0;
                        let uu = |p: usize| u(p, 0);
                        let mut e = es.len().to_string();
                        for (n, ex) in es.iter().enumerate().rev() {
                            e = format!("{} != 0.0{} ? {n} : {e}", c_float_text(&ex.c(&uu)), fl());
                        }
                        e
                    }
                    BlockKind::SwitchCase { cases, .. } => {
                        let mut e = cases.len().to_string();
                        for (n, cs) in cases.iter().enumerate().rev() {
                            let any: Vec<String> = cs.as_slice().iter().map(|v| format!("v == {}", c_real(*v))).collect();
                            e = format!("({}) ? {n} : {e}", any.join(" || "));
                        }
                        e
                    }
                    _ => unreachable!(),
                };
                let _ = writeln!(s, "    {{  {comment}");
                if let BlockKind::SwitchCase { .. } = b.kind {
                    let _ = writeln!(s, "        const real_t v = {}({});", c_math("trunc"), u(0, 0));
                }
                let _ = writeln!(s, "        const int sel = {sel};");
                for (p, &sg) in c.outs[i].iter().enumerate() {
                    let _ = writeln!(s, "        y[{}] = sel == {p} ? 1.0 : 0.0;", c.sig_off[sg]);
                }
                let _ = writeln!(s, "    }}");
                continue;
            }
            BlockKind::Merge { .. } => {
                let src = &c.merge_src[&i];
                let mut first = true;
                for p in (0..nin).rev() {
                    let cond = src[p].map_or("1".to_string(), |g| format!("y[{}] != 0.0{}", c.out_idx(g, 0), fl()));
                    let body: Vec<String> = (0..w).map(|k| format!("y[{a}] = {}; if (major) H[{a}] = y[{a}];", u(p, k), a = c.out_idx(i, k))).collect();
                    let _ = writeln!(s, "    {}if ({cond}) {{ {} }}  {comment}", if first { "" } else { "else " }, body.join(" "));
                    first = false;
                    if src[p].is_none() {
                        break;
                    }
                }
                if src.iter().all(Option::is_some) {
                    let body: Vec<String> = (0..w).map(|k| format!("y[{a}] = H[{a}];", a = c.out_idx(i, k))).collect();
                    let _ = writeln!(s, "    else {{ {} }}", body.join(" "));
                }
                continue;
            }
            BlockKind::BusSelector { .. } => {
                let from = c.sig_off[c.inputs[i][0]];
                // from the struct of a nonvirtual bus
                let st = bus_vars.get(&c.inputs[i][0]);
                for (&os, &off) in c.outs[i].iter().zip(&c.bus_sel[&i]) {
                    for k in 0..c.sig_w[os] {
                        match st {
                            Some((var, vals)) => line(format!("y[{}] = (real_t){var}{};", c.sig_off[os] + k, vals[off + k].0)),
                            None => line(format!("y[{}] = y[{}];", c.sig_off[os] + k, from + off + k)),
                        }
                    }
                }
                continue;
            }
            BlockKind::FromWorkspace { .. } | BlockKind::FromFile { .. } => {
                let ax = &c.axes[&i][0];
                for k in 0..w {
                    line(format!(
                        "y[{}] = nm_lookup1(t, L{i}_bp0, {}, L{i}_B0, {}, {}, L{i}_C{k});",
                        c.out_idx(i, k),
                        ax.bp.len(),
                        ax.bounds.len(),
                        ax.kind.code()
                    ));
                }
                continue;
            }
            BlockKind::Script { .. } => {
                // script and chart code compute in real_t (their times: see `chart::emit_c`)
                let _ = write!(s, "{}", c_float_text(&script_c(&c, i, &hit(i), &par)?));
                continue;
            }
            BlockKind::Chart { .. } => {
                let info = &c.charts[&i];
                let (ins, evs) = chart_ins(&c, i);
                let outs: Vec<usize> = c.outs[i].iter().map(|&sg| c.sig_off[sg]).collect();
                let mut when = vec![hit(i)];
                if info.exact {
                    when.push(format!("CHF{i}"));
                }
                for (j, &e) in info.in_events.iter().enumerate() {
                    if info.events[e].trigger == crate::model::ChartTrigger::Count {
                        let prev = format!("XD[{}]", od + info.off_prev(j));
                        when.push(format!("(!isnan({prev}) && {} != {prev})", evs[j]));
                    }
                }
                let _ = writeln!(s, "    if (major && ({}))  {comment}", when.join(" || "));
                let _ = writeln!(s, "    {{
    CX{i} = 1;");
                let fired = |j: usize| format!("CF{i}[{j}]");
                let _ = write!(s, "{}", c_float_text(&crate::chart::emit_c(info, &b.id, od, &ins, &evs, &fired, &outs, &format!("nm_cf{i}_"), 1)?));
                let _ = writeln!(s, "    }}");
                for &sg in &c.outs[i] {
                    for k in 0..c.sig_w[sg] {
                        let _ = writeln!(s, "    y[{0}] = H[{0}];", c.sig_off[sg] + k);
                    }
                }
                continue;
            }
            BlockKind::Mux { .. } | BlockKind::BusCreator { .. } => {
                let start = c.sig_off[c.outs[i][0]];
                let mut at = start;
                for p in 0..nin {
                    let sg = c.inputs[i][p];
                    for k in 0..c.sig_w[sg] {
                        let v = format!("y[{}]", c.sig_off[sg] + k);
                        // a bus type's data types
                        line(format!("y[{at}] = {};", c.bus_cast.get(&i).map_or(v.clone(), |d| d[at - start].c_cast(&v))));
                        at += 1;
                    }
                }
                continue;
            }
            BlockKind::PhysicalNetwork(n) | BlockKind::PhysicalTap { net: n, .. } => {
                // a tap reads the states and modes of its network
                let j = c.tap_of.get(&i).copied().unwrap_or(i);
                let which = if j == i { n.main_outputs() } else { n.tap_outputs() };
                let _ = writeln!(s, "    {{  {comment}\n        {}", net_u(i));
                let _ = writeln!(s, "        N{j}_values(u, x + {}, {});", c.state_offset[j], net_m(j, n));
                for (k, &o) in which.iter().enumerate() {
                    let _ = writeln!(s, "        y[{}] = {};", c.out_idx(i, k), c_float_text(&n.c_output(&format!("N{j}"), o)));
                }
                let _ = writeln!(s, "    }}");
                continue;
            }
            BlockKind::Demux { .. } => {
                let mut from = c.sig_off[c.inputs[i][0]];
                for &os in &c.outs[i] {
                    for k in 0..c.sig_w[os] {
                        line(format!("y[{}] = y[{from}];", c.sig_off[os] + k));
                        from += 1;
                    }
                }
                continue;
            }
            BlockKind::TransferFn { .. } if tf_tuned.contains_key(&i) => {
                let (out, _) = tf_tuned[&i].step_c(&format!("TF{i}"), &|j| format!("x[{}]", o + j), &u(0, 0));
                line(format!("y[{}] = {out};", c.out_idx(i, 0)));
                continue;
            }
            BlockKind::DiscreteTf { .. } if tf_tuned.contains_key(&i) => {
                let at = c.out_idx(i, 0);
                let (out, _) = tf_tuned[&i].step_c(&format!("TF{i}"), &|j| format!("XD[{}]", od + j), &u(0, 0));
                line(format!("if (major && {}) {{ H[{at}] = {out}; }} y[{at}] = H[{at}];", hit(i)));
                continue;
            }
            BlockKind::StateSpace { .. } | BlockKind::TransferFn { .. } | BlockKind::Heat1d { .. } => {
                let ss = &c.ss[&i];
                for r in 0..ss.p() {
                    let xs = ss.c[r].iter().enumerate().map(|(j, v)| (*v, format!("x[{}]", o + j)));
                    let us = ss.d[r].iter().enumerate().map(|(q, v)| {
                        let (p, k) = c.ss_port(i, q);
                        (*v, u(p, k))
                    });
                    line(format!("y[{}] = {};", c.out_idx(i, r), lin(xs.chain(us))));
                }
                continue;
            }
            BlockKind::DiscreteTf { .. } => {
                let ss = &c.ss[&i];
                let at = c.out_idx(i, 0);
                let xs = ss.c[0].iter().enumerate().map(|(j, v)| (*v, format!("XD[{}]", od + j)));
                let fresh = lin(xs.chain([(ss.d[0][0], u(0, 0))]));
                line(format!("if (major && {}) {{ H[{at}] = {fresh}; }} y[{at}] = H[{at}];", hit(i)));
                continue;
            }
            BlockKind::MinMax { function, inputs: 1 } => {
                // successive updates of the output, like the simulator's fold
                let sg = c.inputs[i][0];
                let at = format!("y[{}]", c.out_idx(i, 0));
                line(format!("{at} = y[{}];", c.sig_off[sg]));
                for k in 1..c.sig_w[sg] {
                    line(format!("{at} = {};", minmax_c(*function, &at, &format!("y[{}]", c.sig_off[sg] + k))));
                }
                continue;
            }
            BlockKind::Sum { signs } if nin == 1 => {
                let sg = c.inputs[i][0];
                let terms: Vec<String> = (0..c.sig_w[sg]).map(|k| format!("y[{}]", c.sig_off[sg] + k)).collect();
                let sum = format!("({})", terms.join(" + "));
                line(format!("y[{}] = {}{sum};", c.out_idx(i, 0), if signs.contains('-') { "-" } else { "" }));
                continue;
            }
            _ => {}
        }
        for k in 0..w {
            let at = c.out_idx(i, k);
            let mi = c.mode_offset[i] + k * c.modes_per_elem[i];
            let expr = match &b.kind {
                BlockKind::Constant { value } => par.element("value", value, k),
                // the source blocks' C comes with their simulation code (`crate::sources`)
                BlockKind::Step { time, before, after } => crate::sources::c_step(&par.one("time", *time), &par.real("before", *before), &par.real("after", *after)),
                BlockKind::Pulse { amplitude, period, duty, delay } => {
                    crate::sources::c_pulse(&par.real("amplitude", *amplitude), &par.one("period", *period), &par.one("duty", *duty), &par.one("delay", *delay))
                }
                BlockKind::Sine { amplitude, frequency, phase, bias } => {
                    crate::sources::c_sine(&par.one("amplitude", *amplitude), &par.one("frequency", *frequency), &par.one("phase", *phase), &par.one("bias", *bias))
                }
                BlockKind::Ramp { slope, start } => crate::sources::c_ramp(&par.one("slope", *slope), &par.one("start", *start)),
                BlockKind::Inport { .. } => {
                    let v = format!("{name}_U.{}", pelem(i, &b.id, w, k));
                    match c.bus_cast.get(&i) {
                        Some(d) => d[k].c_cast(&format!("(double){v}")),
                        None => v,
                    }
                }
                BlockKind::Gain { k: g } => format!("{} * {}", par.element("k", g, k), u(0, k)),
                BlockKind::Sum { signs } => signs
                    .chars()
                    .filter(|ch| matches!(ch, '+' | '-'))
                    .enumerate()
                    .map(|(p, sg)| format!("{} {}", if sg == '-' { "-" } else { "+" }, u(p, k)))
                    .collect::<Vec<_>>()
                    .join(" "),
                BlockKind::Product => format!("{} * {}", u(0, k), u(1, k)),
                BlockKind::MinMax { function, .. } => {
                    let _ = writeln!(s, "    y[{at}] = {};  {comment}", u(0, k));
                    for p in 1..nin {
                        let _ = writeln!(s, "    y[{at}] = {};  {comment}", minmax_c(*function, &format!("y[{at}]"), &u(p, k)));
                    }
                    continue;
                }
                BlockKind::Abs => format!("({u} < 0.0{f} ? -{u} : {u})", u = u(0, k), f = fl()),
                BlockKind::Sign => format!("({u} > 0.0{f} ? 1.0{f} : ({u} < 0.0{f} ? -1.0{f} : 0.0{f}))", u = u(0, k), f = fl()),
                BlockKind::Saturation { lower, upper } => {
                    format!("({u} < {lo} ? {lo} : ({u} > {hi} ? {hi} : {u}))", u = u(0, k), lo = par.real("lower", *lower), hi = par.real("upper", *upper))
                }
                BlockKind::DeadZone { start, end } => {
                    format!("({u} < {lo} ? {u} - {lo} : ({u} > {hi} ? {u} - {hi} : 0.0{f}))", u = u(0, k), lo = par.real("start", *start), hi = par.real("end", *end), f = fl())
                }
                BlockKind::Quantizer { interval } => format!("{q} * {}({} / {q})", c_math("round"), u(0, k), q = par.real("interval", *interval)),
                BlockKind::Switch { threshold } => format!("({} >= {} ? {} : {})", u(1, k), par.real("threshold", *threshold), u(0, k), u(2, k)),
                // the nearest whole number of input 1, held to 1 … inputs, picks the data input
                BlockKind::MultiportSwitch { inputs } => {
                    let mut e = u(*inputs, k);
                    for p in (1..*inputs).rev() {
                        e = format!("({} < {}.5{} ? {} : {e})", u(0, k), p, fl(), u(p, k));
                    }
                    e
                }
                BlockKind::Relay { on_point, off_point, on_value, off_value } => {
                    let _ = writeln!(
                        s,
                        "    if (major) {{ if (M[{mi}] == 0 && {u} >= {}) M[{mi}] = 1; else if (M[{mi}] == 1 && {u} <= {}) M[{mi}] = 0; }}",
                        par.real("on_point", *on_point),
                        par.real("off_point", *off_point),
                        u = u(0, k)
                    );
                    format!("(M[{mi}] ? {} : {})", par.real("on_value", *on_value), par.real("off_value", *off_value))
                }
                BlockKind::Relational { op } => format!("({} {} {} ? 1.0 : 0.0)", u(0, k), op.c_op(), u(1, k)),
                BlockKind::Logic { op, .. } => {
                    let n = nin;
                    let count = format!("({})", (0..n).map(|p| format!("({} != 0.0{})", u(p, k), fl())).collect::<Vec<_>>().join(" + "));
                    let cond = match op {
                        LogicOp::And => format!("{count} == {n}"),
                        LogicOp::Or => format!("{count} > 0"),
                        LogicOp::Xor => format!("{count} % 2 == 1"),
                        LogicOp::Not | LogicOp::Nor => format!("{count} == 0"),
                        LogicOp::Nand => format!("{count} != {n}"),
                    };
                    format!("({cond} ? 1.0 : 0.0)")
                }
                BlockKind::Lookup1d { .. } => {
                    let ax = &c.axes[&i][0];
                    format!(
                        "nm_lookup1({}, L{i}_bp0, {}, L{i}_B0, {}, {}, L{i}_T)",
                        // the breakpoints are double (see `lookup.rs`)
                        c_time_var(&u(0, k)),
                        ax.bp.len(),
                        ax.bounds.len(),
                        ax.kind.code()
                    )
                }
                BlockKind::Lookup2d { .. } => {
                    let ax = &c.axes[&i];
                    format!(
                        "nm_lookup2({}, {}, L{i}_bp0, {}, L{i}_B0, {}, L{i}_bp1, {}, L{i}_B1, {}, {}, L{i}_T)",
                        c_time_var(&u(0, k)),
                        c_time_var(&u(1, k)),
                        ax[0].bp.len(),
                        ax[0].bounds.len(),
                        ax[1].bp.len(),
                        ax[1].bounds.len(),
                        ax[0].kind.code()
                    )
                }
                BlockKind::Backlash { width, .. } => {
                    let hw = if tuning.is_some() { format!("0.5{} * {}", fl(), par.real("width", *width)) } else { c_real(0.5 * width) };
                    let _ = writeln!(
                        s,
                        "    {{ const real_t lo = {u} - {hw}, hi = {u} + {hw}; real_t m; if (major) {{ m = XD[{d}]; XD[{d}] = m < lo ? lo : (m > hi ? hi : m); }} m = XD[{d}]; y[{at}] = m < lo ? lo : (m > hi ? hi : m); }}  {comment}",
                        u = u(0, k),
                        d = od + k
                    );
                    continue;
                }
                BlockKind::Integrator { lower, upper, .. } => {
                    let mut e = format!("x[{}]", o + k);
                    if let Some(h) = upper {
                        e = format!("({e} > {h} ? {h} : {e})", h = c_real(*h));
                    }
                    if let Some(l) = lower {
                        e = format!("({e} < {l} ? {l} : {e})", l = c_real(*l));
                    }
                    e
                }
                BlockKind::VariableDelay { max_delay, initial } if delay_resets.contains(&i) => format!(
                    "nm_delay_from(t - nm_vdelay({}, {}, {}), TDS{i}, TD{i}[{k}], {}, {up}_DT, {}, TDN)",
                    u(1, k),
                    c_num(model.dt.min(*max_delay)),
                    c_num(*max_delay),
                    delay_len(*max_delay, model.dt),
                    c_num(initial.get(k))
                ),
                BlockKind::VariableDelay { max_delay, initial } => format!(
                    "nm_delay(t - nm_vdelay({}, {}, {}), TD{i}[{k}], {}, {up}_DT, {}, TDN)",
                    u(1, k),
                    c_num(model.dt.min(*max_delay)),
                    c_num(*max_delay),
                    delay_len(*max_delay, model.dt),
                    c_num(initial.get(k))
                ),
                BlockKind::TransportDelay { delay, initial } if delay_resets.contains(&i) => format!(
                    "nm_delay_from(t - {}, TDS{i}, TD{i}[{k}], {}, {up}_DT, {}, TDN)",
                    c_num(*delay),
                    delay_len(*delay, model.dt),
                    c_num(initial.get(k))
                ),
                BlockKind::Derivative { .. } => {
                    format!("(real_t)(isnan(DTM{i}[{k}]) ? 0.0 : (t > DTM{i}[{k}] ? ((double){u} - DMU{i}[{k}]) / (t - DTM{i}[{k}]) : DMD{i}[{k}]))", u = u(0, k))
                }
                BlockKind::TransportDelay { delay, initial } => format!(
                    "nm_delay(t - {}, TD{i}[{k}], {}, {up}_DT, {}, TDN)",
                    c_num(*delay),
                    delay_len(*delay, model.dt),
                    c_num(initial.get(k))
                ),
                BlockKind::Pid { kp, ki, kd, n } => format!(
                    "{} * {e} + {} * x[{}] + {} * {} * ({e} - x[{}])",
                    par.real("kp", *kp), par.real("ki", *ki), o + k, par.real("kd", *kd), par.real("n", *n), o + w + k, e = u(0, k)
                ),
                BlockKind::UnitDelay { .. }
                | BlockKind::DiscreteIntegrator { .. }
                | BlockKind::Zoh { .. }
                | BlockKind::RateLimiter { .. }
                | BlockKind::RandomNumber { .. } => {
                    let fresh = match &b.kind {
                        BlockKind::Zoh { .. } => u(0, k),
                        BlockKind::RandomNumber { distribution, mean, variance, min, max, seed, .. } => {
                            let (normal, a, bb) = match distribution {
                                crate::model::Distribution::Normal => (1, *mean, *variance),
                                crate::model::Distribution::Uniform => (0, *min, *max),
                            };
                            format!("nm_random({normal}, {}, {}, {}ULL, {})", c_num(a), c_num(bb), seed.round() as i64 as u64, crate::timing::c_hit_index(div[i], doff[i]))
                        }
                        BlockKind::RateLimiter { rising, falling, .. } => {
                            let ts = c.sample_time[i].unwrap_or(0.0);
                            let (lo, hi) = crate::rate::step_bounds(*rising, *falling, ts);
                            let rate = |key: &str, v: f64, folded: f64| if tuning.is_some() { format!("{} * {}", par.real(key, v), c_real(ts)) } else { c_real(folded) };
                            crate::rate::c_rate(&format!("XD[{}]", od + k), &u(0, k), &rate("falling", *falling, lo), &rate("rising", *rising, hi))
                        }
                        _ => format!("XD[{}]", od + k),
                    };
                    let _ = writeln!(s, "    if (major && {}) {{ H[{at}] = {fresh}; }} y[{at}] = H[{at}];  {comment}", hit(i));
                    continue;
                }
                _ => unreachable!("{} handled above", b.kind.type_name()),
            };
            let _ = writeln!(s, "    y[{at}] = {expr};  {comment}");
        }
    }
    finish(&mut s, &mut close);
    s.push_str(&fill.take().unwrap_or_default());
    let _ = writeln!(s, "}}\n");

    // derivatives()
    let _ = writeln!(s, "static void derivatives(const real_t *x, const real_t *y, real_t *dx)\n{{");
    let _ = writeln!(s, "    (void)x; (void)y; (void)dx;");
    if (0..model.blocks.len()).any(|i| c.cond[i].is_some() && c.block_states(i) > 0) {
        let _ = writeln!(s, "    int i;");
    }
    for (i, b) in model.blocks.iter().enumerate() {
        let o = c.state_offset[i];
        let w = c.width(i);
        let u = |k: usize| format!("y[{}]", c.in_idx(i, 0, k));
        if let (Some(g), n @ 1..) = (c.cond[i], c.block_states(i)) {
            // a disabled subsystem holds its states (see `Compiled::integrates`)
            let stop = if c.trigger_of(i).is_some() {
                let mut en = Vec::new();
                let mut q = Some(g);
                while let Some(cb) = q {
                    if let BlockKind::Condition { control, .. } = model.blocks[cb].kind {
                        if control.has_enable() {
                            en.push(format!("!M[{}]", c.mode_offset[cb]));
                        }
                    }
                    q = c.cond[cb];
                }
                if en.is_empty() { "0".to_string() } else { en.join(" || ") }
            } else {
                format!("y[{}] == 0.0{}", c.out_idx(g, 0), fl())
            };
            let _ = writeln!(s, "    if ({stop}) {{ for (i = {o}; i < {}; ++i) dx[i] = 0.0; }} else {{  /* {} */", o + n, b.id);
        }
        match &b.kind {
            BlockKind::Integrator { lower, upper, .. } => {
                for k in 0..w {
                    let mut held = Vec::new();
                    if let Some(h) = upper {
                        held.push(format!("(x[{}] >= {} && {} > 0.0{})", o + k, c_real(*h), u(k), fl()));
                    }
                    if let Some(l) = lower {
                        held.push(format!("(x[{}] <= {} && {} < 0.0{})", o + k, c_real(*l), u(k), fl()));
                    }
                    if held.is_empty() {
                        let _ = writeln!(s, "    dx[{}] = {};  /* {} */", o + k, u(k), b.id);
                    } else {
                        let _ = writeln!(s, "    dx[{}] = {} ? 0.0 : {};  /* {} (limited) */", o + k, held.join(" || "), u(k), b.id);
                    }
                }
            }
            BlockKind::Pid { n, .. } => {
                for k in 0..w {
                    let _ = writeln!(s, "    dx[{}] = {};  /* {} integral */", o + k, u(k), b.id);
                    let f = o + w + k;
                    let _ = writeln!(s, "    dx[{f}] = {} * ({} - x[{f}]);  /* {} derivative filter */", Params { model: tuning, block: &b.id }.real("n", *n), u(k), b.id);
                }
            }
            BlockKind::PhysicalNetwork(n) => {
                let _ = writeln!(s, "    {{  /* {} */\n        {}", b.id, net_u(i));
                let _ = writeln!(s, "        N{i}_values(u, x + {o}, {});", net_m(i, n));
                for k in 0..n.n_states() {
                    let _ = writeln!(s, "        dx[{}] = {};", o + k, c_float_text(&n.c_derivative(&format!("N{i}"), k)));
                }
                let _ = writeln!(s, "    }}");
            }
            BlockKind::TransferFn { .. } if tf_tuned.contains_key(&i) => {
                let (_, next) = tf_tuned[&i].step_c(&format!("TF{i}"), &|j| format!("x[{}]", o + j), &u(0));
                for (r, e) in next.iter().enumerate() {
                    let _ = writeln!(s, "    dx[{}] = {e};  /* {} */", o + r, b.id);
                }
            }
            BlockKind::TransferFn { .. } | BlockKind::StateSpace { .. } | BlockKind::Heat1d { .. } => {
                let ss = &c.ss[&i];
                for r in 0..ss.n() {
                    let xs = ss.a[r].iter().enumerate().map(|(j, v)| (*v, format!("x[{}]", o + j)));
                    let us = ss.b[r].iter().enumerate().map(|(q, v)| (*v, format!("y[{}]", c.ss_in(i, q))));
                    let _ = writeln!(s, "    dx[{}] = {};  /* {} */", o + r, lin(xs.chain(us)), b.id);
                }
            }
            _ => {}
        }
        if c.cond[i].is_some() && c.block_states(i) > 0 {
            let _ = writeln!(s, "    }}");
        }
    }
    let _ = writeln!(s, "}}\n");

    // init
    let x0 = c.initial_state();
    let xd0 = c.initial_discrete_state();
    if params_changed {
        let mut body = fixed.params_c(&name);
        for (i, l) in &tfs {
            let b = &model.blocks[**i];
            let (BlockKind::TransferFn { num, den } | BlockKind::DiscreteTf { num, den, .. }) = &b.kind else { unreachable!() };
            let field = |key: &str, len: usize, k: usize| format!("{name}_P.{}{}{key}{}", b.id, crate::model::PATH_SEP, if len > 1 { format!("[{k}]") } else { String::new() });
            let _ = writeln!(body, "    {}  /* {} */", l.coefficients_c(&format!("TF{i}"), &|k| field("num", num.len(), k), &|k| field("den", den.len(), k)), b.id);
        }
        let _ = writeln!(s, "void {name}_params_changed(void)\n{{\n{body}}}\n");
    }
    let _ = writeln!(s, "void {name}_init(void)\n{{");
    let _ = writeln!(s, "    K = 0;\n    {name}_fault = 0;");
    let _ = write!(s, "{}", fixed.init_c());
    if params_changed {
        let _ = writeln!(s, "    {name}_params_changed();");
    }
    // inputs start at the model's inport values
    for (i, id, w) in &inports {
        if let BlockKind::Inport { value } = &model.blocks[*i].kind {
            for k in 0..*w {
                let _ = writeln!(s, "    {name}_U.{} = {};", pelem(*i, id, *w, k), c_num(value.get(k)));
            }
        }
    }
    for (k, v) in x0.iter().enumerate() {
        let _ = writeln!(s, "    X[{k}] = {};", c_num(*v));
    }
    for (k, v) in xd0.iter().enumerate() {
        let _ = writeln!(s, "    XD[{k}] = {};", c_num(*v));
    }
    {
        let rs0 = c.initial_run_state();
        for &i in &sb {
            let sg = c.outs[i][0];
            // a delay's state starts at x0, a hold or merge at its initial output
            let v: Vec<f64> = match model.blocks[i].kind {
                BlockKind::UnitDelay { .. } => xd0[c.dstate_offset[i]..c.dstate_offset[i] + c.sig_w[sg]].to_vec(),
                _ => rs0.held[c.sig_off[sg]..c.sig_off[sg] + c.sig_w[sg]].to_vec(),
            };
            let _ = writeln!(s, "   {}", struct_set(&format!("D{i}"), sg, &v));
            let _ = writeln!(s, "   {}", struct_set(&format!("B{sg}"), sg, &rs0.held[c.sig_off[sg]..c.sig_off[sg] + c.sig_w[sg]]));
        }
        for &i in &gb {
            let sg = c.outs[i][0];
            let _ = writeln!(s, "   {}", struct_set(&format!("GB{i}"), sg, &rs0.ghold[c.sig_off[sg]..c.sig_off[sg] + c.sig_w[sg]]));
        }
    }
    for (i, d) in div.iter().enumerate() {
        if *d > 0 {
            for &sg in &c.outs[i] {
                for k in 0..c.sig_w[sg] {
                    let _ = writeln!(s, "    H[{}] = 0.0;", c.sig_off[sg] + k);
                }
            }
        }
    }
    for (i, b) in model.blocks.iter().enumerate() {
        if matches!(b.kind, BlockKind::Relay { .. }) {
            for k in 0..c.width(i) {
                let _ = writeln!(s, "    M[{}] = 0;", c.mode_offset[i] + k);
            }
        }
        if matches!(b.kind, BlockKind::Condition { .. }) {
            let _ = writeln!(s, "    M[{0}] = 0; M[{1}] = 0;", c.mode_offset[i], c.mode_offset[i] + 1);
        }
    }
    if has_cond {
        let rs0 = c.initial_run_state();
        let _ = writeln!(s, "    memset(GH, 0, sizeof GH);");
        for (q, v) in rs0.ghold.iter().enumerate() {
            if *v != 0.0 {
                let _ = writeln!(s, "    GH[{q}] = {};", c_num(*v));
            }
        }
    }
    for &g in &group_resets {
        let _ = writeln!(s, "    GR{g} = 0;");
    }
    // what merges, unit delays, discrete integrators and rate limiters put out before their first hit
    let held0 = c.initial_held();
    for (i, b) in model.blocks.iter().enumerate() {
        if matches!(b.kind, BlockKind::Merge { .. } | BlockKind::UnitDelay { .. } | BlockKind::DiscreteIntegrator { .. } | BlockKind::RateLimiter { .. }) {
            for k in 0..c.width(i) {
                let q = c.out_idx(i, k);
                if held0[q] != 0.0 || matches!(b.kind, BlockKind::Merge { .. }) {
                    let _ = writeln!(s, "    H[{q}] = {};", c_num(held0[q]));
                }
            }
        }
    }
    for j in 0..resets.len() {
        let _ = writeln!(s, "    ZP[{j}] = NAN;");
    }
    for (&i, info) in charts_sorted(&c) {
        let _ = writeln!(s, "    CX{i} = 0;");
        if info.exact {
            let _ = writeln!(s, "    CHF{i} = 0; memset(CF{i}, 0, sizeof CF{i});");
            let _ = writeln!(s, "    {{ int j; for (j = 0; j < {}; ++j) CZ{i}[j] = NAN; }}", info.triggers.len().max(1));
        }
    }
    for (i, b) in model.blocks.iter().enumerate() {
        if matches!(b.kind, BlockKind::TransportDelay { .. } | BlockKind::VariableDelay { .. }) {
            let _ = writeln!(s, "    memset(TD{i}, 0, sizeof TD{i}); TDN = -1;");
            if delay_resets.contains(&i) {
                let _ = writeln!(s, "    TDS{i} = 0.0;");
            }
        }
        if let BlockKind::Derivative { .. } = b.kind {
            let _ = writeln!(s, "    {{ int j; for (j = 0; j < {}; ++j) {{ DTM{i}[j] = NAN; DMU{i}[j] = 0.0; DMD{i}[j] = 0.0; }} }}", c.width(i));
        }
    }
    if !nets.is_empty() {
        let rs0 = c.initial_run_state();
        for (i, n) in &nets {
            let _ = writeln!(s, "    {}  /* {} */", n.c_reset(&format!("N{i}")), model.blocks[*i].id);
            for k in 0..n.n_modes() {
                let at = c.mode_offset[*i] + k;
                let _ = writeln!(s, "    M[{at}] = {};", rs0.modes[at]);
            }
        }
        // as the simulator: the states that the inputs at t = 0 give, twice
        let driven: Vec<&(usize, &crate::physical::Network)> = nets.iter().filter(|(_, n)| n.n_inputs() > 0).collect();
        if !driven.is_empty() {
            let _ = writeln!(s, "    {{  /* physical networks: consistent initial states for the inputs at t = 0 */");
            let _ = writeln!(s, "        real_t y[NY_ALLOC] = {{0}};\n        int pass;\n        for (pass = 0; pass < 2; ++pass) {{\n            outputs(0.0, X, y, 0);");
            for (i, n) in driven {
                let _ = writeln!(s, "            {{ {} N{i}_initial(u, {}, X + {}); }}", net_u(*i), net_m(*i, n), c.state_offset[*i]);
            }
            let _ = writeln!(s, "        }}\n    }}");
        }
    }
    let _ = writeln!(s, "}}\n");

    // step
    // the resets, modes and enablings due at time t, after the outputs y at t: at the start of
    // a step, and for an FMU at a communication point on the grid (then the step that follows
    // finds them done, as its triggers' previous values are up to date)
    let updates: Vec<&(usize, &crate::physical::Network)> = nets.iter().filter(|(_, n)| n.c_has_update()).collect();
    let has_events = !resets.is_empty() || !group_resets.is_empty() || !updates.is_empty();
    if has_events {
        let mut ev = String::new();
        let _ = writeln!(ev, "    {{\n        int reset = 0;");
        if !resets.is_empty() {
            let _ = writeln!(ev, "        real_t z;");
        }
        for &g in &group_resets {
            let x0 = c.initial_state();
            let mut body = String::new();
            for &j in &c.members[&g] {
                for (q, v) in x0.iter().enumerate().skip(c.state_offset[j]).take(c.block_states(j)) {
                    let _ = write!(body, " X[{q}] = {};", c_num(*v));
                }
            }
            let _ = writeln!(ev, "        if (GR{g}) {{{body} GR{g} = 0; reset = 1; }}  /* {} enabled again */", model.blocks[g].id);
        }
        for (i, n) in &updates {
            let _ = writeln!(ev, "        {{ {} if (N{i}_update(u, X + {}, {})) reset = 1; }}  /* {}: modes */", net_u(*i), c.state_offset[*i], net_m(*i, n), model.blocks[*i].id);
        }
        for (j, (bi, k, dir)) in resets.iter().enumerate() {
            let _ = writeln!(ev, "        z = y[{}];  /* {} reset trigger */", c.in_idx(*bi, 1, *k), model.blocks[*bi].id);
            let runs = c.cond[*bi].map_or(String::new(), |g| format!(" && y[{}] != 0.0{}", c.out_idx(g, 0), fl()));
            let _ = writeln!(
                ev,
                "        if ({}{runs}) {{ X[{}] = y[{}]; reset = 1; }}",
                c_fired(*dir, &format!("ZP[{j}]"), "z"),
                c.state_offset[*bi] + k,
                c.in_idx(*bi, 2, *k)
            );
            let _ = writeln!(ev, "        ZP[{j}] = z;");
        }
        let _ = write!(ev, "{}", clamp_c(&c, "        "));
        let _ = writeln!(ev, "        if (reset) outputs(t, X, y, 1);\n    }}");
        let _ = writeln!(s, "/* The resets and mode changes due at time t (y: the outputs at t, updated). */\nstatic void events(double t, real_t *y)\n{{\n    (void)t;\n{ev}}}\n");
    }
    // the exact charts whose triggers fired at time t execute now (y: the outputs at t,
    // updated): in the step, and for an FMU at a communication point, so a trigger there shows
    // in the outputs at once. The step that follows finds the same triggers fired (their
    // previous values are those after the last step) and executes the charts again from the
    // same committed state, with the same result.
    let exact: Vec<usize> = charts_sorted(&c).filter(|(_, info)| info.exact).map(|(&i, _)| i).collect();
    if !exact.is_empty() {
        let mut tr = String::new();
        let _ = writeln!(tr, "    {{  /* exact charts: execute those whose triggers fired */
        int any = 0;");
        for &i in &exact {
            let info = &c.charts[&i];
            let (ins, evs) = chart_ins(&c, i);
            let _ = writeln!(tr, "        {{
            real_t z[{}];", info.triggers.len().max(1));
            let _ = write!(tr, "{}", c_float_text(&crate::chart::emit_c_triggers(info, &model.blocks[i].id, c.dstate_offset[i], &ins, &evs, "z", &format!("nm_cf{i}_"), 3)?));
            for (n, trig) in info.triggers.iter().enumerate() {
                let prev = format!("CZ{i}[{n}]");
                let z = format!("z[{n}]");
                let cond = match info.trigger_rule(n) {
                    Some(d) => c_fired(d, &prev, &z),
                    None => format!("({prev} < 0.0{f} && {z} >= 0.0{f})", f = fl()),
                };
                let ev = match trig {
                    crate::chart::Trigger::Event { port, .. } => format!(" CF{i}[{port}] = 1;"),
                    _ => String::new(),
                };
                let _ = writeln!(tr, "            if ({cond}) {{ CHF{i} = 1; any = 1;{ev} }}");
            }
            let _ = writeln!(tr, "        }}");
        }
        let _ = writeln!(tr, "        if (any) outputs(t, X, y, 1);");
        for &i in &exact {
            let _ = writeln!(tr, "        CHF{i} = 0; memset(CF{i}, 0, sizeof CF{i});");
        }
        let _ = writeln!(tr, "    }}");
        let _ = writeln!(s, "/* Executes the exact charts whose triggers fired at time t (y: the outputs at t, updated). */\nstatic void chart_triggers(double t, real_t *y)\n{{\n    (void)t;\n{tr}}}\n");
    }
    let _ = writeln!(s, "/* Applies the resets and mode changes due now, as the next step would at its start. */\nvoid {name}_events_now(void)\n{{");
    if has_events || !exact.is_empty() {
        let _ = writeln!(s, "    real_t y[NY_ALLOC] = {{0}};\n    const double t = (double)K * {up}_DT;\n    if ({name}_fault) return;\n    outputs(t, X, y, 1);");
    }
    if has_events {
        let _ = writeln!(s, "    events(t, y);");
    }
    if !exact.is_empty() {
        let _ = writeln!(s, "    chart_triggers(t, y);");
    }
    let _ = writeln!(s, "}}\n");
    let _ = writeln!(s, "/* Computes outputs at the current time, then advances the states by one step. */");
    let _ = writeln!(s, "void {name}_step(void)\n{{");
    let _ = writeln!(s, "    const real_t dt = {up}_DT;\n    const double t = (double)K * {up}_DT;  /* time in double also on single-precision boards */");
    let _ = writeln!(s, "    real_t y[NY_ALLOC] = {{0}};\n    real_t k1[NX_ALLOC];\n    int i;\n    (void)i; (void)k1; (void)dt;");
    let _ = writeln!(s, "    if ({name}_fault) return;  /* stopped: see {name}_fault */");
    let _ = writeln!(s, "    outputs(t, X, y, 1);");
    if has_events {
        let _ = writeln!(s, "    events(t, y);");
    }
    if !exact.is_empty() {
        let _ = writeln!(s, "    chart_triggers(t, y);");
    }
    for (i, b) in model.blocks.iter().enumerate() {
        if let BlockKind::TransportDelay { delay, .. } | BlockKind::VariableDelay { max_delay: delay, .. } = b.kind {
            for k in 0..c.width(i) {
                let _ = writeln!(s, "    TD{i}[{k}][K % {}ULL] = y[{}];  /* {} */", delay_len(delay, model.dt), c.in_idx(i, 0, k), b.id);
            }
            let _ = writeln!(s, "    TDN = (long long)K;");
        }
        if let BlockKind::Derivative { .. } = b.kind {
            // in a conditional subsystem: only while it runs
            let runs = c.cond[i].map_or("if (1) ".to_string(), |g| format!("if (y[{}] != 0.0{}) ", c.out_idx(g, 0), fl()));
            for k in 0..c.width(i) {
                let _ = writeln!(
                    s,
                    "    {runs}{{ if (!isnan(DTM{i}[{k}]) && t > DTM{i}[{k}]) {{ DMD{i}[{k}] = ((double){u} - DMU{i}[{k}]) / (t - DTM{i}[{k}]); }} DMU{i}[{k}] = (double){u}; DTM{i}[{k}] = t; }}  /* {} */",
                    b.id,
                    u = format!("y[{}]", c.in_idx(i, 0, k))
                );
            }
        }
    }
    if tuning.is_some() {
        let _ = writeln!(s, "    for (i = 0; i < NY_ALLOC; ++i) {name}_S[i] = {};", if ny > 0 { "y[i]" } else { "0.0" });
    }
    for (i, id, w) in &outports {
        for k in 0..*w {
            let _ = writeln!(s, "    {name}_Y.{} = y[{}];", pelem(*i, id, *w, k), c.in_idx(*i, 0, k));
        }
    }
    // trigger inputs of triggered subsystems, for the next trigger events
    for (i, b) in model.blocks.iter().enumerate() {
        if let BlockKind::Condition { control, .. } = b.kind {
            if control.has_trigger() {
                let _ = writeln!(s, "    XD[{}] = y[{}];  /* {} trigger */", c.dstate_offset[i], c.in_idx(i, control.has_enable() as usize, 0), b.id);
            }
        }
    }
    // discrete state updates
    for (i, b) in model.blocks.iter().enumerate() {
        let od = c.dstate_offset[i];
        let w = c.width(i);
        let u = |k: usize| format!("y[{}]", c.in_idx(i, 0, k));
        if let (Some(ins), BlockKind::UnitDelay { .. }) = (struct_blocks.get(&i), &b.kind) {
            let runs = c.cond[i].map_or(String::new(), |g| format!(" && y[{}] != 0.0{}", c.out_idx(g, 0), fl()));
            let _ = writeln!(s, "    if ({}{runs}) D{i} = {};  /* {}: its state, a struct */", hit(i), ins[0], b.id);
            continue;
        }
        if let Some(up) = fixed.update(&b.id) {
            if !up.is_empty() {
                let _ = writeln!(s, "    if ({}) {{ {} }}  /* {} */", hit(i), up.trim_end().replace('\n', " "), b.id);
            }
            continue;
        }
        let body = match &b.kind {
            BlockKind::UnitDelay { .. } => (0..w).map(|k| format!("XD[{}] = {};", od + k, u(k))).collect::<Vec<_>>().join(" "),
            BlockKind::DiscreteIntegrator { k: g, .. } => (0..w)
                .map(|k| format!("XD[{}] += {} * {} * {};", od + k, Params { model: tuning, block: &b.id }.real("k", *g), c_real(c.sample_time[i].unwrap_or(0.0)), u(k)))
                .collect::<Vec<_>>()
                .join(" "),
            BlockKind::RateLimiter { .. } => (0..w).map(|k| format!("XD[{}] = H[{}];", od + k, c.out_idx(i, k))).collect::<Vec<_>>().join(" "),
            BlockKind::Script { .. } | BlockKind::Chart { .. } => {
                // commit the pending state
                let n = match &b.kind {
                    BlockKind::Script { state, .. } => state.values().map(|v| v.len()).sum(),
                    _ => c.charts[&i].size(),
                };
                if n == 0 || div[i] == 0 {
                    continue;
                }
                match &b.kind {
                    BlockKind::Chart { .. } => format!("int j; {}", crate::chart::c_copy_state(n, od, od + n)),
                    _ => format!("int j; for (j = 0; j < {n}; ++j) XD[{od} + j] = XD[{} + j];", od + n),
                }
            }
            BlockKind::DiscreteTf { .. } if tf_tuned.contains_key(&i) => {
                let (_, next) = tf_tuned[&i].step_c(&format!("TF{i}"), &|j| format!("XD[{}]", od + j), &u(0));
                if next.is_empty() {
                    continue;
                }
                let mut body = String::new();
                for (r, e) in next.iter().enumerate() {
                    let _ = write!(body, "real_t n{r} = {e}; ");
                }
                for r in 0..next.len() {
                    let _ = write!(body, "XD[{}] = n{r}; ", od + r);
                }
                body.trim_end().to_string()
            }
            BlockKind::DiscreteTf { .. } => {
                let ss = &c.ss[&i];
                let n = ss.n();
                if n == 0 {
                    continue;
                }
                let mut body = String::new();
                for r in 0..n {
                    let xs = ss.a[r].iter().enumerate().map(|(j, v)| (*v, format!("XD[{}]", od + j)));
                    let _ = write!(body, "real_t n{r} = {}; ", lin(xs.chain([(ss.b[r][0], u(0))])));
                }
                for r in 0..n {
                    let _ = write!(body, "XD[{}] = n{r}; ", od + r);
                }
                body.trim_end().to_string()
            }
            _ => continue,
        };
        if matches!(b.kind, BlockKind::Chart { .. }) {
            let _ = writeln!(s, "    if (CX{i}) {{ {body} CX{i} = 0; }}  /* {} */", b.id);
            continue;
        }
        let runs = c.cond[i].map_or(String::new(), |g| format!(" && y[{}] != 0.0{}", c.out_idx(g, 0), fl()));
        let _ = writeln!(s, "    if ({}{runs}) {{ {body} }}  /* {} */", hit(i), b.id);
    }
    for &i in &exact {
        let info = &c.charts[&i];
        let (ins, evs) = chart_ins(&c, i);
        let _ = writeln!(s, "    /* {}: trigger values after the step */", model.blocks[i].id);
        let _ = write!(s, "{}", c_float_text(&crate::chart::emit_c_triggers(info, &model.blocks[i].id, c.dstate_offset[i], &ins, &evs, &format!("CZ{i}"), &format!("nm_cf{i}_"), 1)?));
    }
    let _ = writeln!(s, "    derivatives(X, y, k1);");
    match model.solver {
        Solver::Euler => {
            let _ = writeln!(s, "    for (i = 0; i < NX; ++i) X[i] += dt * k1[i];");
        }
        Solver::Ros2 if nx == 0 => {}
        Solver::Ros2 => {
            // as ode::ros2_step: forward-difference Jacobian, W = I - γ dt J, two solves
            let _ = writeln!(s, "    {{  /* ROS2: linearly implicit, L-stable */");
            let _ = writeln!(s, "        static real_t J[NX * NX], W[NX * NX], Wc[NX * NX];\n        real_t xt[NX_ALLOC], fp[NX_ALLOC], r1[NX_ALLOC], r2[NX_ALLOC];\n        int c, r;");
            let _ = writeln!(s, "        for (c = 0; c < NX; ++c) {{");
            // the difference step: the square root of the number format's epsilon (in float the
            // double's step would vanish, leave the Jacobian zero and the matrix singular)
            if in_float() {
                let _ = writeln!(s, "            const real_t d = {} * fmaxf(fabsf(X[c]), 1e-3f);", c_real((f32::EPSILON as f64).sqrt()));
            } else {
                let _ = writeln!(
                    s,
                    "            const real_t d = (sizeof(real_t) == sizeof(float) ? {} : {}) * fmax(fabs(X[c]), 1e-3);",
                    c_num((f32::EPSILON as f64).sqrt()),
                    c_num(f64::EPSILON.sqrt())
                );
            }
            let _ = writeln!(s, "            real_t dp;\n            for (r = 0; r < NX; ++r) xt[r] = X[r];\n            xt[c] = X[c] + d;\n            dp = xt[c] - X[c];");
            let _ = writeln!(s, "            outputs(t, xt, y, 0); derivatives(xt, y, fp);");
            let _ = writeln!(s, "            for (r = 0; r < NX; ++r) J[r * NX + c] = (fp[r] - k1[r]) / dp;\n        }}");
            let _ = writeln!(s, "        for (i = 0; i < NX * NX; ++i) W[i] = (i / NX == i % NX ? 1.0{f} : 0.0{f}) - dt * {} * J[i];", c_real(crate::ode::ROS2_GAMMA), f = fl());
            let _ = writeln!(s, "        for (i = 0; i < NX; ++i) r1[i] = k1[i];\n        memcpy(Wc, W, sizeof W);");
            let _ = writeln!(s, "        if (nm_lu(NX, Wc, r1)) {{");
            let _ = writeln!(s, "            for (i = 0; i < NX; ++i) xt[i] = X[i] + dt * r1[i];");
            let _ = writeln!(s, "            outputs(t + {up}_DT, xt, y, 0); derivatives(xt, y, fp);");
            let f = fl();
            let _ = writeln!(s, "            for (i = 0; i < NX; ++i) r2[i] = fp[i] - 2.0{f} * r1[i];\n            memcpy(Wc, W, sizeof W);");
            let _ = writeln!(s, "            if (nm_lu(NX, Wc, r2)) for (i = 0; i < NX; ++i) X[i] = X[i] + dt * (1.5{f} * r1[i] + 0.5{f} * r2[i]);");
            let _ = writeln!(s, "            else NM_FAIL({up}_FAULT_SINGULAR);\n        }} else NM_FAIL({up}_FAULT_SINGULAR);\n    }}");
        }
        _ => {
            let _ = writeln!(s, "    {{\n        real_t k2[NX_ALLOC], k3[NX_ALLOC], k4[NX_ALLOC], xt[NX_ALLOC];");
            let f = fl();
            let _ = writeln!(s, "        for (i = 0; i < NX; ++i) xt[i] = X[i] + 0.5{f} * dt * k1[i];");
            let _ = writeln!(s, "        outputs(t + 0.5 * {up}_DT, xt, y, 0); derivatives(xt, y, k2);");
            let _ = writeln!(s, "        for (i = 0; i < NX; ++i) xt[i] = X[i] + 0.5{f} * dt * k2[i];");
            let _ = writeln!(s, "        outputs(t + 0.5 * {up}_DT, xt, y, 0); derivatives(xt, y, k3);");
            let _ = writeln!(s, "        for (i = 0; i < NX; ++i) xt[i] = X[i] + dt * k3[i];");
            let _ = writeln!(s, "        outputs(t + {up}_DT, xt, y, 0); derivatives(xt, y, k4);");
            let _ = writeln!(s, "        for (i = 0; i < NX; ++i) X[i] += dt / 6.0{f} * (k1[i] + 2.0{f} * k2[i] + 2.0{f} * k3[i] + k4[i]);\n    }}");
        }
    }
    let _ = write!(s, "{}", clamp_c(&c, "    "));
    // the fault state: a state or an output that is not a finite number stops the model
    // (as the simulator's error), so that no NaN reaches an output pin
    let mut finite: Vec<String> = Vec::new();
    if nx > 0 {
        finite.push("for (i = 0; i < NX; ++i) if (!isfinite(X[i])) NM_FAIL({up}_FAULT_NOT_FINITE);".replace("{up}", &up));
    }
    for (i, id, w) in &outports {
        for k in 0..*w {
            // (a cast, as a field of a bus may be a whole number; in float no conversion to double)
            finite.push(format!("if (!isfinite(({}){name}_Y.{})) NM_FAIL({up}_FAULT_NOT_FINITE);", if in_float() { "real_t" } else { "double" }, pelem(*i, id, *w, k)));
        }
    }
    for line in finite {
        let _ = writeln!(s, "    {line}");
    }
    let _ = writeln!(s, "    ++K;\n}}");
    // the outputs now, for a co-simulation master (an FMU) that reads them between steps
    let _ = writeln!(s, "\n/* The outputs at time t for the current states, without a step (major: as at a step). */\nvoid {name}_output_at(double t, int major)\n{{");
    let _ = writeln!(s, "    real_t y[NY_ALLOC] = {{0}};\n    if ({name}_fault) return;\n    outputs(t, X, y, major);");
    if !exact.is_empty() {
        // a chart executed at its sample time is executed with its triggers, as at the step
        let _ = writeln!(s, "    if (major) chart_triggers(t, y);");
    }
    for (i, id, w) in &outports {
        for k in 0..*w {
            let _ = writeln!(s, "    {name}_Y.{} = y[{}];", pelem(*i, id, *w, k), c.in_idx(*i, 0, k));
        }
    }
    let _ = writeln!(s, "}}");
    let mut s = insert_helpers(s);
    // the same for other values of the parameters
    // with fixed-point subsystems: the version of the same code with their shape, whose text
    // does not depend on the formats (which depend on the values of the parameters)
    let version = match fixed.shape_of() {
        Some(shape) => generate_versioned_with(model, &shape)?.1,
        None => fingerprint(&[&h, &s, if target.is_some_and(|t| t.precision == Precision::Single) { "single" } else { "" }]),
    };
    if tuning.is_some() {
        let values: String = tunables(model)
            .iter()
            .map(|p| format!("\n    .{} = {},", p.field(), if let [v] = p.values[..] { c_num(v) } else { c_array(&p.values) }))
            .collect();
        s = s.replace(VALUES_MARK, &if values.is_empty() { " 0 ".to_string() } else { values + "\n" });
    }

    // ---------- host harness ----------
    // column names as in the simulator's results: `id`, or `id[k]` (1-based) for vectors
    // (bus outports: their element names, as the simulator records them)
    let recorded: HashMap<String, Vec<String>> = c.recorded().into_iter().map(|(id, v)| (id, v.into_iter().map(|p| p.0).collect())).collect();
    let cols: Vec<(String, String)> = outports
        .iter()
        .flat_map(|(i, id, w)| {
            let names = recorded.get(*id).filter(|n| n.len() == *w).cloned();
            let pelem = &pelem;
            (0..*w).map(move |k| {
                let label = match &names {
                    Some(n) => n[k].clone(),
                    None if *w == 1 => id.to_string(),
                    None => format!("{id}[{}]", k + 1),
                };
                (label, pelem(*i, id, *w, k))
            })
        })
        .collect();
    let mut m = String::new();
    let _ = writeln!(m, "/* Host test harness: runs the model and prints outports as CSV.");
    let _ = writeln!(m, " * On a microcontroller, call {name}_init() once and {name}_step() from a");
    let _ = writeln!(m, " * timer interrupt every {up}_DT seconds, writing {name}_U before and reading {name}_Y after. */");
    let _ = writeln!(m, "#include <stdio.h>\n#include \"{name}.h\"\n");
    let _ = writeln!(m, "int main(void)\n{{\n    unsigned long k, n = {};\n    {name}_init();", c.n_steps());
    let _ = writeln!(m, "    printf(\"t{}\\n\");", cols.iter().map(|(l, _)| format!(",{l}")).collect::<String>());
    let _ = writeln!(m, "    for (k = 0; k < n; ++k) {{\n        {name}_step();");
    let _ = writeln!(m, "        if ({name}_fault) {{\n            fprintf(stderr, \"fault %d at step %lu\\n\", {name}_fault, k);\n            return 2;\n        }}");
    let fmt: String = cols.iter().map(|_| ",%.17g").collect();
    let args: String = cols.iter().map(|(_, e)| format!(", (double){name}_Y.{e}")).collect();
    let _ = writeln!(m, "        printf(\"%.17g{fmt}\\n\", (double)k * {up}_DT{args});\n    }}\n    return 0;\n}}");

    let files = vec![(format!("{name}.h"), h), (format!("{name}.c"), s), ("main.c".to_string(), m)];
    Ok((GeneratedCode { files, keep: Vec::new() }, version))
}

const VALUES_MARK: &str = "/* @values@ */";
const HELPERS_MARK: &str = "/* @helpers@ */";

/// Replace the marker with the helper functions that the code calls (C compilers warn
/// about unused static functions).
fn insert_helpers(s: String) -> String {
    let mut all: Vec<(String, String)> = Vec::new();
    // the ones that compute only in real_t: in float with float literals and functions
    let (net, script) = (c_float_text(HELPERS_NET), c_float_text(crate::script::C_HELPERS));
    for part in [crate::firmware::fixed::C_HELPERS, HELPERS_LOOKUP, HELPER_PULSE, HELPER_RATE, HELPER_DELAY, HELPER_VDELAY, HELPER_BUS, HELPER_RANDOM, &net, &script] {
        // one entry per function, named by what precedes its parameter list
        for f in part.split("\nstatic ").map(|f| if f.starts_with("static ") { f.to_string() } else { format!("static {f}") }) {
            let Some(name) = f.split('(').next().and_then(|h| h.split_whitespace().last()) else { continue };
            // the first of two equal helpers (nm_sign is in the network's and the scripts')
            if name.starts_with("nm_") && !all.iter().any(|(n, _)| n == name.trim_start_matches('*')) {
                all.push((name.trim_start_matches('*').to_string(), f.trim_end().to_string() + "\n"));
            }
        }
    }
    // dependencies come first, so decide from the last helper backwards
    let mut used = vec![false; all.len()];
    let mut text = s.replace(HELPERS_MARK, "");
    for j in (0..all.len()).rev() {
        if text.contains(&format!("{}(", all[j].0)) {
            used[j] = true;
            text.push_str(&all[j].1);
        }
    }
    let helpers: String = all.iter().zip(&used).filter(|(_, u)| **u).map(|((_, f), _)| format!("{f}\n")).collect();
    s.replace(HELPERS_MARK, helpers.trim_end())
}

/// A value of a struct port: its C path, its name in logs and its data type.
pub(crate) type PortValue = (String, String, crate::model::DataType);

/// The values of top-level port i when it carries a nonvirtual bus (a C struct): each one's C
/// path below the port's field (`.motion.pos[0]`), its name in logs (`motion.pos[1]`) and its
/// data type, in signal order.
pub(crate) fn port_struct(c: &Compiled, i: usize) -> Result<Option<Vec<PortValue>>, String> {
    let s = match c.model.blocks[i].kind {
        BlockKind::Inport { .. } => c.outs[i][0],
        BlockKind::Outport => c.inputs[i][0],
        _ => return Ok(None),
    };
    let Some(bus) = c.bus[s].as_ref().filter(|b| b.nonvirtual && b.type_name.is_some()) else { return Ok(None) };
    let mut paths = Vec::new();
    struct_leaves(bus, "", &mut paths)?;
    let mut types = Vec::new();
    bus.dtypes(&mut types);
    let label = |p: &str| -> String {
        // `[k]` counts from 1 in names, as the simulation's signal names do
        match p.rfind('[') {
            Some(at) => {
                let k: usize = p[at + 1..p.len() - 1].parse().unwrap_or(0);
                format!("{}[{}]", &p[1..at], k + 1)
            }
            None => p[1..].to_string(),
        }
    };
    Ok(Some(paths.iter().zip(types).map(|(p, d)| (p.clone(), label(p), d)).collect()))
}

/// The C paths of the values of a nonvirtual bus in a struct field `prefix`, in signal order.
pub(crate) fn struct_leaves(bus: &crate::engine::Bus, prefix: &str, out: &mut Vec<String>) -> Result<(), String> {
    for e in bus {
        if C_KEYWORDS.contains(&e.name.as_str()) {
            return Err(format!("bus type {}: the element `{}` becomes a C struct field, and `{}` is a C keyword: rename it", bus.type_name.as_deref().unwrap_or("?"), e.name, e.name));
        }
        let path = format!("{prefix}.{}", e.name);
        match &e.bus {
            Some(sub) => struct_leaves(sub, &path, out)?,
            None if e.width == 1 => out.push(path),
            None => out.extend((0..e.width).map(|k| format!("{path}[{k}]"))),
        }
    }
    Ok(())
}

/// The C typedef of a bus type (after those of its nested types), once per header and once
/// per program (guarded, so headers of several models can be included together).
fn bus_typedefs(bus: &crate::engine::Bus, done: &mut Vec<String>, h: &mut String) {
    let Some(name) = &bus.type_name else { return };
    if done.contains(name) {
        return;
    }
    for e in bus {
        if let Some(sub) = &e.bus {
            bus_typedefs(sub, done, h);
        }
    }
    done.push(name.clone());
    let _ = writeln!(h, "#ifndef NUMERA_BUS_TYPE_{name}
#define NUMERA_BUS_TYPE_{name}
typedef struct {{");
    for e in bus {
        let ty = match &e.bus {
            Some(sub) => sub.type_name.clone().unwrap_or_default(),
            None => e.dtype.c_type().to_string(),
        };
        let dim = if e.bus.is_none() && e.width > 1 { format!("[{}]", e.width) } else { String::new() };
        let _ = writeln!(h, "    {ty} {}{dim};", e.name);
    }
    let _ = writeln!(h, "}} {name};
#endif
");
}

/// The charts of a compiled model, in block order.
fn charts_sorted(c: &Compiled) -> impl Iterator<Item = (&usize, &crate::chart::ChartInfo)> {
    let mut v: Vec<_> = c.charts.iter().collect();
    v.sort_by_key(|(i, _)| **i);
    v.into_iter()
}

/// C expressions of a chart's data inputs and input event signals.
fn chart_ins(c: &Compiled, i: usize) -> (Vec<String>, Vec<String>) {
    let info = &c.charts[&i];
    let ni = info.inputs.len();
    let ins = (0..ni).flat_map(|p| (0..info.in_w[p]).map(move |k| format!("y[{}]", c.in_idx(i, p, k)))).collect();
    let evs = (0..info.in_events.len()).map(|p| format!("y[{}]", c.in_idx(i, ni + p, 0))).collect();
    (ins, evs)
}

/// C for a script block in `outputs()`.
fn script_c(c: &Compiled, i: usize, when: &str, par: &Params) -> Result<String, String> {
    let b = &c.model.blocks[i];
    let BlockKind::Script { inputs, outputs, code, params, state, .. } = &b.kind else { unreachable!() };
    let id = &b.id;
    // every variable with more than one element is a C array (`v_<name>[w]`)
    let mut vectors = HashMap::new();
    let mut note = |n: &str, w: usize| {
        if w > 1 {
            vectors.insert(n.to_string(), w);
        }
    };
    for (p, n) in inputs.iter().enumerate() {
        note(n, c.sig_w[c.inputs[i][p]]);
    }
    for (p, n) in outputs.iter().enumerate() {
        note(n, c.sig_w[c.outs[i][p]]);
    }
    for (n, v) in params.iter() {
        note(n, v.len());
    }
    for (n, v) in state.iter() {
        note(n, v.len());
    }
    let od = c.dstate_offset[i];
    let ns: usize = state.values().map(|v| v.len()).sum();
    let sampled = c.sample_time[i].is_some();
    let mut s = String::new();
    let ind = if sampled { 2 } else { 1 };
    let pad = "    ".repeat(ind);
    if sampled {
        let _ = writeln!(s, "    if (major && {when}) {{  /* {id} (script) */");
    }
    let _ = writeln!(s, "{pad}{{  /* {id} (script) */");
    let mut known = std::collections::HashSet::new();
    // a variable of `w` elements from `elem(k)`
    let decl = |s: &mut String, n: &str, w: usize, elem: &dyn Fn(usize) -> String| {
        if w > 1 {
            let vals: Vec<String> = (0..w).map(elem).collect();
            let _ = writeln!(s, "{pad}    real_t v_{n}[{w}] = {{{}}};", vals.join(", "));
        } else {
            let _ = writeln!(s, "{pad}    real_t v_{n} = {};", elem(0));
        }
    };
    for (p, n) in inputs.iter().enumerate() {
        decl(&mut s, n, c.sig_w[c.inputs[i][p]], &|k| format!("y[{}]", c.in_idx(i, p, k)));
        known.insert(n.clone());
    }
    for (n, v) in params.iter() {
        decl(&mut s, n, v.len(), &|k| par.element(n, v, k));
        known.insert(n.clone());
    }
    let mut at = od;
    for (n, v) in state.iter() {
        let a = at;
        decl(&mut s, n, v.len(), &|k| format!("XD[{}]", a + k));
        known.insert(n.clone());
        at += v.len();
    }
    for (p, n) in outputs.iter().enumerate() {
        decl(&mut s, n, c.sig_w[c.outs[i][p]], &|_| "0.0".into());
        known.insert(n.clone());
    }
    // in name order: the generated C is the same on every run
    let mut names: Vec<&String> = known.iter().collect();
    names.sort();
    let voids: String = names.into_iter().map(|n| format!("(void)v_{n}; ")).collect();
    let _ = writeln!(s, "{pad}    {}", voids.trim_end());
    let stmts = crate::script::parse(code, &format!("{id}: code"))?;
    let funcs = HashMap::new();
    crate::script::CTranslator { known: &known, what: id, vectors: &vectors, funcs: &funcs }.block(&stmts, ind + 1, &mut s)?;
    let elem = |n: &str, k: usize| if vectors.contains_key(n) { format!("v_{n}[{k}]") } else { format!("v_{n}") };
    let dest = if sampled { "H" } else { "y" };
    for (p, n) in outputs.iter().enumerate() {
        let sg = c.outs[i][p];
        for k in 0..c.sig_w[sg] {
            let _ = writeln!(s, "{pad}    {dest}[{}] = {};", c.sig_off[sg] + k, elem(n, k));
        }
    }
    let mut at = od + ns;
    for (n, v) in state.iter() {
        for k in 0..v.len() {
            let _ = writeln!(s, "{pad}    XD[{}] = {};", at + k, elem(n, k));
        }
        at += v.len();
    }
    let _ = writeln!(s, "{pad}}}");
    if sampled {
        let _ = writeln!(s, "    }}");
        for &sg in &c.outs[i] {
            for k in 0..c.sig_w[sg] {
                let _ = writeln!(s, "    y[{0}] = H[{0}];", c.sig_off[sg] + k);
            }
        }
    }
    Ok(s)
}

/// C for [`crate::engine`]'s min/max of a and b.
fn minmax_c(f: MinMaxFn, a: &str, b: &str) -> String {
    match f {
        MinMaxFn::Min => format!("({b} < {a} ? {b} : {a})"),
        MinMaxFn::Max => format!("({b} > {a} ? {b} : {a})"),
    }
}
