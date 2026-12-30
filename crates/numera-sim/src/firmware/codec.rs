//! The generated C's encodings in Rust, for live data in the app's own real-time run: CAN signals
//! packed into and unpacked from a message's bytes (DBC bit numbering), lines of numbers on a
//! serial port, and the `new` / `timed_out` outputs of the receiving blocks. Each function does
//! what its C twin in `firmware/mod.rs` does, number for number (checked against the compiled C
//! in the tests below), so a model reads the same values from a bus in a real-time run as on its
//! board.

use crate::model::{ByteOrder, CanSignal};

/// The next lower bit of a signal: byte order "big" counts as in DBC files.
fn next_bit(bit: u32, big: bool) -> u32 {
    if !big {
        bit.wrapping_sub(1)
    } else if bit & 7 == 0 {
        bit + 15
    } else {
        bit - 1
    }
}

/// The first (most significant) bit of a signal.
fn first_bit(s: &CanSignal) -> u32 {
    match s.order {
        ByteOrder::Big => s.start,
        ByteOrder::Little => s.start + s.length - 1,
    }
}

/// A signal's value in a message's data: `raw * scale + offset`, as `can_unpack`. Bits past the
/// end of `data` read as 0.
pub fn can_unpack(data: &[u8], s: &CanSignal) -> f64 {
    let big = s.order == ByteOrder::Big;
    let mut raw: u64 = 0;
    let mut bit = first_bit(s);
    for _ in 0..s.length {
        let byte = data.get((bit >> 3) as usize).copied().unwrap_or(0);
        raw = (raw << 1) | u64::from((byte >> (bit & 7)) & 1);
        bit = next_bit(bit, big);
    }
    if s.signed && s.length > 0 && (raw >> (s.length - 1)) & 1 == 1 {
        let mask = if s.length == 64 { u64::MAX } else { (1u64 << s.length) - 1 };
        let magnitude = (!raw).wrapping_add(1) & mask;
        return -(magnitude as f64) * s.scale + s.offset;
    }
    raw as f64 * s.scale + s.offset
}

/// Puts a signal's value into a message's data, rounded to the nearest raw value and limited to
/// the signal's range, as `can_pack`. `data` must hold the signal's bits.
pub fn can_pack(data: &mut [u8], s: &CanSignal, value: f64) {
    let big = s.order == ByteOrder::Big;
    let bits = if s.signed { s.length - 1 } else { s.length };
    let top = 2f64.powi(bits as i32);
    let mut x = (value - s.offset) / s.scale;
    if x.is_nan() {
        x = 0.0;
    }
    x = (x + 0.5).floor();
    let raw: u64 = if x >= top {
        if bits == 64 { u64::MAX } else { (1u64 << bits) - 1 }
    } else if x >= 0.0 {
        x as u64
    } else if !s.signed {
        0
    } else if x <= -top {
        !((1u64 << bits) - 1)
    } else {
        (!((-x) as u64)).wrapping_add(1)
    };
    let mut bit = first_bit(s);
    for k in 0..s.length {
        let mask = 1u8 << (bit & 7);
        let byte = &mut data[(bit >> 3) as usize];
        if (raw >> (s.length - 1 - k)) & 1 == 1 {
            *byte |= mask;
        } else {
            *byte &= !mask;
        }
        bit = next_bit(bit, big);
    }
}

/// Exactly `n` numbers separated by commas, semicolons or spaces, as `parse_numbers`; `None` if
/// the text is anything else.
pub fn parse_numbers(line: &[u8], n: usize) -> Option<Vec<f64>> {
    let at = |i: usize| line.get(i).copied().unwrap_or(0);
    let mut i = 0;
    let mut x = Vec::with_capacity(n);
    for k in 0..n {
        let mut value = 0.0f64;
        let (mut digits, mut shift) = (0, 0i32);
        while matches!(at(i), b' ' | b'\t') {
            i += 1;
        }
        if k > 0 && matches!(at(i), b',' | b';') {
            i += 1;
        }
        while matches!(at(i), b' ' | b'\t') {
            i += 1;
        }
        let negative = at(i) == b'-';
        if matches!(at(i), b'-' | b'+') {
            i += 1;
        }
        while at(i).is_ascii_digit() {
            value = 10.0 * value + f64::from(at(i) - b'0');
            i += 1;
            digits += 1;
        }
        if at(i) == b'.' {
            i += 1;
            while at(i).is_ascii_digit() {
                value = 10.0 * value + f64::from(at(i) - b'0');
                i += 1;
                digits += 1;
                shift -= 1;
            }
        }
        if digits == 0 {
            return None;
        }
        if matches!(at(i), b'e' | b'E') {
            i += 1;
            let down = at(i) == b'-';
            if matches!(at(i), b'-' | b'+') {
                i += 1;
            }
            if !at(i).is_ascii_digit() {
                return None;
            }
            let mut power = 0i32;
            while at(i).is_ascii_digit() {
                if power < 1000 {
                    power = 10 * power + i32::from(at(i) - b'0');
                }
                i += 1;
            }
            shift += if down { -power } else { power };
        }
        // C's pow, so that the digits give the same number
        value = if shift < 0 { value / 10f64.powf(f64::from(-shift)) } else { value * 10f64.powf(f64::from(shift)) };
        if value.is_nan() || value > 1e300 {
            return None;
        }
        x.push(if negative { -value } else { value });
    }
    while matches!(at(i), b' ' | b'\t') {
        i += 1;
    }
    (i >= line.len() || at(i) == 0).then_some(x)
}

/// `x` with at most 7 digits, as `put_number`.
pub fn put_number(mut x: f64) -> String {
    if x.is_nan() {
        return "nan".into();
    }
    if x < 1e-300 && x > -1e-300 {
        return "0".into();
    }
    let mut to = String::new();
    if x < 0.0 {
        to.push('-');
        x = -x;
    }
    if x > 1e300 {
        to.push_str("inf");
        return to;
    }
    let mut e = x.log10().floor() as i32;
    let mut m = (x / 10f64.powf(f64::from(e - 6)) + 0.5).floor() as u32;
    if m < 1_000_000 {
        // log10 was rounded up
        e -= 1;
        m = (x / 10f64.powf(f64::from(e - 6)) + 0.5).floor() as u32;
    }
    if m >= 10_000_000 {
        m /= 10;
        e += 1;
    }
    let mut digits = [b'0'; 7];
    for k in (0..7).rev() {
        digits[k] = b'0' + (m % 10) as u8;
        m /= 10;
    }
    let mut used = 7;
    while used > 1 && digits[used - 1] == b'0' {
        used -= 1;
    }
    let d = |k: usize| digits[k] as char;
    if !(-5..=6).contains(&e) {
        to.push(d(0));
        if used > 1 {
            to.push('.');
        }
        (1..used).for_each(|k| to.push(d(k)));
        to.push('e');
        if e < 0 {
            to.push('-');
            e = -e;
        }
        if e >= 100 {
            to.push((b'0' + (e / 100) as u8) as char);
        }
        if e >= 10 {
            to.push((b'0' + (e / 10 % 10) as u8) as char);
        }
        to.push((b'0' + (e % 10) as u8) as char);
        return to;
    }
    if e < 0 {
        to.push_str("0.");
        for _ in e..-1 {
            to.push('0');
        }
        (0..used).for_each(|k| to.push(d(k)));
        return to;
    }
    let mut k = 0;
    while k < used || k as i32 <= e {
        if k as i32 == e + 1 {
            to.push('.');
        }
        to.push(if k < used { d(k) } else { '0' });
        k += 1;
    }
    to
}

/// A line of numbers as `serial_transmit` sends it: separated by commas, ending in a line feed.
pub fn line_of(values: &[f64]) -> String {
    let mut s: String = values.iter().map(|v| put_number(*v)).collect::<Vec<_>>().join(",");
    s.push('\n');
    s
}

/// The receiving side of a serial port, as `serial_receive`: it collects the characters that
/// arrive and gives the numbers of the newest valid line. The text before the first line end is
/// skipped (the rest of a line that began before the run did).
#[derive(Debug, Clone)]
pub struct LineReader {
    n: usize,
    line: Vec<u8>,
    skip: bool,
}

impl LineReader {
    /// For lines of `n` numbers.
    pub fn new(n: usize) -> LineReader {
        LineReader { n, line: Vec::new(), skip: true }
    }

    /// The text broke off (the port was opened again, or bytes were lost): skip to the next line end.
    pub fn broken(&mut self) {
        self.skip = true;
    }

    /// Takes the characters that arrived: the numbers of the newest valid line among them, if
    /// any. With `one_line` it stops after the first valid line and returns how many bytes it
    /// used, so the rest can wait for the next step (lock-step).
    pub fn push(&mut self, bytes: &[u8], one_line: bool) -> (Option<Vec<f64>>, usize) {
        let mut got = None;
        for (k, &c) in bytes.iter().enumerate() {
            if c == b'\n' || c == b'\r' {
                if !self.skip && !self.line.is_empty() {
                    if let Some(x) = parse_numbers(&self.line, self.n) {
                        got = Some(x);
                    }
                }
                self.line.clear();
                self.skip = false;
                if got.is_some() && one_line {
                    return (got, k + 1);
                }
            } else if self.line.len() < 255 {
                self.line.push(c);
            } else {
                self.skip = true;
            }
        }
        (got, bytes.len())
    }
}

/// The `new` and `timed_out` outputs of a receiving block, step by step, as the generated C
/// counts them: `timed_out` once no message came for `timeout` (at least one step).
#[derive(Debug, Clone)]
pub struct Freshness {
    age: u32,
    limit: u32,
    timed_out: bool,
}

impl Freshness {
    pub fn new(timeout: f64, dt: f64) -> Freshness {
        Freshness { age: 0, limit: (timeout / dt).round().max(1.0) as u32, timed_out: false }
    }

    /// One step, with whether a message arrived since the last: `(new, timed_out)`.
    pub fn step(&mut self, arrived: bool) -> (bool, bool) {
        if arrived {
            self.age = 0;
            self.timed_out = false;
        } else {
            if self.age < self.limit {
                self.age += 1;
            }
            if self.age >= self.limit {
                self.timed_out = true;
            }
        }
        (arrived, self.timed_out)
    }
}

/// Steps between two messages of a sending block with `period` (none: every step), as the
/// generated C rounds it.
pub fn period_steps(period: Option<f64>, dt: f64) -> u32 {
    super::steps_of(period.unwrap_or(dt), dt).unwrap_or(1)
}

/// When a sending block sends, as the generated C counts: at the first step and then every
/// `period` steps.
#[derive(Debug, Clone)]
pub struct Every {
    wait: u32,
    n: u32,
}

impl Every {
    pub fn new(steps: u32) -> Every {
        Every { wait: 0, n: steps.max(1) }
    }

    /// One step: whether to send in it.
    pub fn step(&mut self) -> bool {
        let now = self.wait == 0;
        if now {
            self.wait = self.n;
        }
        self.wait -= 1;
        now
    }
}

/// The data bytes of a message with these signals (classic CAN: up to 8; FD: the next frame
/// length), as the generated C sizes its frames.
pub fn message_length(signals: &[CanSignal]) -> usize {
    super::frame_length(super::message_bytes(signals)) as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sig(start: u32, length: u32, big: bool, signed: bool, scale: f64, offset: f64) -> CanSignal {
        CanSignal { name: "s".into(), start, length, order: if big { ByteOrder::Big } else { ByteOrder::Little }, signed, scale, offset, value: 0.0 }
    }

    /// Signals of every kind: both byte orders, signed, odd lengths, across bytes, 64 bits.
    fn signals() -> Vec<CanSignal> {
        vec![
            sig(0, 8, false, false, 1.0, 0.0),
            sig(4, 12, false, true, 0.1, -5.0),
            sig(7, 16, true, false, 0.01, 0.0),
            sig(13, 11, true, true, 0.5, 2.0),
            sig(16, 32, false, true, 1e-4, 0.0),
            sig(0, 64, false, false, 1.0, 0.0),
            sig(0, 64, false, true, 1.0, 0.0),
            sig(39, 3, true, false, 2.0, 1.0),
            sig(60, 4, false, true, 1.0, 0.0),
        ]
    }

    #[test]
    fn packing_round_trips() {
        for s in signals().iter().filter(|s| s.length < 32) {
            let mut data = [0u8; 8];
            let v = 3.0 * s.scale + s.offset;
            can_pack(&mut data, s, v);
            assert!((can_unpack(&data, s) - v).abs() < 1e-9, "{s:?}");
        }
        // out of range: saturated; not a number: 0
        let s = sig(0, 8, false, true, 1.0, 0.0);
        let mut data = [0u8; 8];
        can_pack(&mut data, &s, 1000.0);
        assert_eq!(can_unpack(&data, &s), 127.0);
        can_pack(&mut data, &s, -1000.0);
        assert_eq!(can_unpack(&data, &s), -128.0);
        can_pack(&mut data, &s, f64::NAN);
        assert_eq!(can_unpack(&data, &s), 0.0);
    }

    #[test]
    fn lines_of_numbers() {
        assert_eq!(parse_numbers(b"1.5, -2e3;7", 3), Some(vec![1.5, -2000.0, 7.0]));
        assert_eq!(parse_numbers(b"1 2", 2), Some(vec![1.0, 2.0]));
        assert_eq!(parse_numbers(b"1,2,3", 2), None);
        assert_eq!(parse_numbers(b"abc", 1), None);
        assert_eq!(put_number(1.5), "1.5");
        assert_eq!(put_number(-0.000125), "-0.000125");
        assert_eq!(put_number(12345678.0), "1.234568e7");
        assert_eq!(line_of(&[1.0, 20.0]), "1,20\n");
        // the start of the text is skipped up to its first line end; then the newest valid line
        let mut r = LineReader::new(2);
        assert_eq!(r.push(b"9,9\n1,2\n3,4\nbad\n", false).0, Some(vec![3.0, 4.0]));
        // one line at a time, the rest for later; \r\n ends a line as \n does
        let mut r = LineReader::new(1);
        let (got, used) = r.push(b"\r\n5\r\n6\n", true);
        assert_eq!((got, used), (Some(vec![5.0]), 4));
    }

    #[test]
    fn status_as_the_c_counts_it() {
        let mut f = Freshness::new(0.03, 0.01);
        let seen: Vec<(bool, bool)> = [true, false, false, false, false, true].iter().map(|a| f.step(*a)).collect();
        assert_eq!(seen, [(true, false), (false, false), (false, false), (false, true), (false, true), (true, false)]);
        let mut e = Every::new(3);
        let sent: Vec<bool> = (0..7).map(|_| e.step()).collect();
        assert_eq!(sent, [true, false, false, true, false, false, true]);
    }

    /// The same bytes give the same numbers here as in the generated C, and the same numbers
    /// the same bytes and text.
    #[test]
    fn the_same_numbers_as_the_generated_c() {
        let Some(cc) = ["cc", "gcc", "clang"].into_iter().find(|c| std::process::Command::new(c).arg("--version").output().is_ok()) else {
            assert!(std::env::var_os("NUMERA_REQUIRE_CC").is_none(), "NUMERA_REQUIRE_CC is set, but there is no C compiler");
            return;
        };
        // bytes from a fixed pseudo-random sequence, and values in and beyond each range
        let mut seed = 0x2545_F491_4F6C_DD1Du64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let frames: Vec<[u8; 8]> = (0..40).map(|_| next().to_le_bytes()).collect();
        let values: Vec<f64> = (0..40).map(|k| ((next() % 2_000_001) as f64 - 1e6) * 10f64.powi(k % 9 - 4)).chain([f64::NAN, 0.5, -0.5, 1e300, -1e300]).collect();
        let numbers: Vec<f64> = values.iter().copied().chain([1e-7, 123456.75, 0.1, 2.0 / 3.0, 1e15, -9.99999951]).collect();
        let lines = ["1.5", " -2.25e-3 ", "7;8", "1e400", "+.5", "12345678901234567890", "0.000001234"];
        let sigs = signals();
        let mut c = String::from("#include <math.h>\n#include <stdint.h>\n#include <stdio.h>\n#include <string.h>\n/* a double's bits: compared exactly */\nstatic unsigned long long bits(double v) { unsigned long long u; memcpy(&u, &v, sizeof u); return u; }\n");
        c += super::super::CAN_SIGNALS_C;
        c += super::super::SERIAL_TRANSMIT_C;
        c += &super::super::SERIAL_RECEIVE_C.replace("static int serial_receive", "static int serial_read(void) { return -1; }\nint serial_receive_unused");
        c += "\nstatic const can_signal_t sigs[] = {\n";
        for s in &sigs {
            c += &format!("    {},\n", super::super::signal_c(s));
        }
        c += "};\nstatic const uint8_t frames[][8] = {\n";
        for f in &frames {
            c += &format!("    {{ {} }},\n", f.iter().map(|b| b.to_string()).collect::<Vec<_>>().join(", "));
        }
        let lit = |v: &f64| if v.is_nan() { "NAN".to_string() } else { format!("{v:e}") };
        c += &format!("}};\nstatic const double values[] = {{ {} }};\n", values.iter().map(lit).collect::<Vec<_>>().join(", "));
        c += &format!("static const double numbers[] = {{ {} }};\n", numbers.iter().map(lit).collect::<Vec<_>>().join(", "));
        c += &format!("static const char *lines[] = {{ {} }};\n", lines.iter().map(|l| format!("{l:?}")).collect::<Vec<_>>().join(", "));
        c += &format!(
            "int main(void)\n{{\n    unsigned s, f, k;\n    char text[16];\n    (void)serial_receive_unused;\n\
             for (s = 0; s < {ns}u; ++s) for (f = 0; f < {nf}u; ++f) printf(\"u %llu\\n\", bits(can_unpack(frames[f], &sigs[s])));\n\
             for (s = 0; s < {ns}u; ++s) for (k = 0; k < {nv}u; ++k) {{ uint8_t d[8] = {{ 0 }}; can_pack(d, &sigs[s], values[k]); printf(\"p\"); for (f = 0; f < 8u; ++f) printf(\" %u\", d[f]); printf(\"\\n\"); }}\n\
             for (k = 0; k < {nn}u; ++k) {{ text[put_number(text, numbers[k])] = 0; printf(\"n %s\\n\", text); }}\n\
             for (k = 0; k < {nl}u; ++k) {{ double x[2] = {{ 0, 0 }}; int ok = parse_numbers(lines[k], x, k == 2u ? 2u : 1u); printf(\"l %d %llu %llu\\n\", ok, bits(x[0]), bits(x[1])); }}\n\
             return 0;\n}}\n",
            ns = sigs.len(),
            nf = frames.len(),
            nv = values.len(),
            nn = numbers.len(),
            nl = lines.len()
        );
        let d = std::env::temp_dir().join(format!("numera_codec_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("codec.c"), c).unwrap();
        // without fused multiply-adds, as GCC compiles ISO C: clang fuses `raw * scale + offset`
        // by default, which can change the last bit of a value (Rust does not fuse)
        let out = std::process::Command::new(cc).args(["-std=c99", "-O2", "-ffp-contract=off", "-o"]).arg(d.join("codec")).arg(d.join("codec.c")).arg("-lm").output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let run = std::process::Command::new(d.join("codec")).output().unwrap();
        std::fs::remove_dir_all(&d).unwrap();
        let text = String::from_utf8(run.stdout).unwrap();
        let mut want = String::new();
        for s in &sigs {
            for f in &frames {
                want += &format!("u {}\n", can_unpack(f, s).to_bits());
            }
        }
        for s in &sigs {
            for v in &values {
                let mut d = [0u8; 8];
                can_pack(&mut d, s, *v);
                want += &format!("p {}\n", d.iter().map(|b| b.to_string()).collect::<Vec<_>>().join(" "));
            }
        }
        for v in &numbers {
            want += &format!("n {}\n", put_number(*v));
        }
        for (k, l) in lines.iter().enumerate() {
            let x = parse_numbers(l.as_bytes(), if k == 2 { 2 } else { 1 });
            let (ok, a, b) = match &x {
                Some(v) => (1, v[0], v.get(1).copied().unwrap_or(0.0)),
                None => (0, 0.0, 0.0),
            };
            // (C leaves the numbers it read before failing; only `ok` and good lines count)
            want += &format!("l {ok} {} {}\n", a.to_bits(), b.to_bits());
        }
        let (got, want): (Vec<&str>, Vec<&str>) = (text.lines().collect(), want.lines().collect());
        assert_eq!(got.len(), want.len());
        for (k, (g, w)) in got.iter().zip(&want).enumerate() {
            if w.starts_with("l 0") {
                assert!(g.starts_with("l 0"), "line {k}: C {g}, Rust {w}");
                continue;
            }
            assert_eq!(g, w, "line {k}");
        }
    }
}
