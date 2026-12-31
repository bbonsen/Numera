//! Live tuning: the computer changes parameters and watches signals over the serial port
//! while the program runs.
//!
//! Boards use their serial port; a program on a desktop computer ([`super::desktop`]) uses UDP,
//! one line per datagram. Both sides send lines `$<text>*<CRC-16>\n`; everything else on the port is ignored. Numbers
//! are hexadecimal with a fixed number of digits, and values are the bits of a floating-point
//! number, so they arrive exactly and cost the board little time.
//!
//! | To the board | Meaning |
//! |---|---|
//! | `c` connection:4 | a new connection, with a number other than 0 |
//! | `?` | who are you? |
//! | `r` index:4 | read a parameter |
//! | `w` version:8 index:4 value:16 | change a parameter |
//! | `s` number:2 every:8 (index:4)… | send these signals every so many steps (0: stop) |
//! | `t` number:2 depth:4 pre:4 every:4 edge:1 trigger:4 level:16 (index:4)… | capture (below); depth 0 cancels |
//! | `q` number:2 | how far is the capture? |
//! | `g` number:2 sample:4 | send this sample of the finished capture |
//!
//! | From the board | Meaning |
//! |---|---|
//! | `i` version:8 step:8 connection:4 | the program's version, the number of steps done, and the connection (0 after a restart) |
//! | `p` index:4 value:16 | the parameter has this value |
//! | `e` index:4 | the value is refused |
//! | `s` number:2 | request `number` for signals is accepted |
//! | `d` step:8 (value:8)… | the signals of a step |
//! | `f` code:2 step:8 | the model has stopped in its fault state (see `<model>_fault`), at this step |
//! | `t` number:2 ok:1 | the capture request is taken (1) or refused (0) |
//! | `T` number:2 state:1 step:8 | the capture's state (0 none, 1 waiting for the trigger, 2 triggered, 3 complete) and the trigger's step |
//! | `b` number:2 sample:4 (value:8)… | a sample of the capture |
//!
//! A **capture** is a scope on the board: up to [`CAPTURE_SIGNALS`] signals, every `every` steps
//! (1: every step, which the stream of `d` lines cannot do over a serial port), kept in a ring
//! of `depth` samples until the trigger signal crosses `level` (edge 1 rising, 2 falling, 3
//! either; 0: at once) with `pre` samples before it, then `depth − pre − 1` after it. The
//! computer then fetches the samples one by one at its own pace and asks again for what got
//! lost, so a slow serial port costs time but no data.
//!
//! The version identifies the generated code apart from the values of the parameters. So the
//! names of parameters and signals need not be on the board, and a program that does not
//! belong to the model is noticed.

use super::lower;
use crate::codegen::{c_num, generate_versioned_with, tunables};
use crate::model::{flatten, BlockKind, Model, Precision, PATH_SEP};

/// Signals that can be watched at the same time.
pub const MAX_WATCHED: usize = 16;
/// Signals in one capture.
pub const CAPTURE_SIGNALS: usize = 8;

/// What the computer knows about the program on the board.
#[derive(Clone, Debug, PartialEq)]
pub struct TuningInfo {
    pub version: u32,
    pub dt: f64,
    /// Speed of the serial port; 0 for a program on a desktop computer, which talks over UDP.
    pub baud: u32,
    /// The board calculates with 32-bit numbers.
    pub single: bool,
    pub parameters: Vec<Parameter>,
    pub signals: Vec<Signal>,
    /// The scopes of the model with their signals (indices in `signals`), and the outputs.
    pub views: Vec<(String, Vec<usize>)>,
    /// Values the board keeps for a capture: samples times signals.
    pub capture_values: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Parameter {
    /// Path of the block, with `__` between the subsystems.
    pub block: String,
    pub key: String,
    /// The element, for a vector.
    pub element: Option<usize>,
    pub value: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Signal {
    pub name: String,
    /// Its place in the board's array of signals.
    pub index: usize,
}

/// `a__b` as `a/b`.
fn path(id: &str) -> String {
    id.replace(PATH_SEP, "/")
}

impl Parameter {
    /// The name for the user: `controller/gain.k`, with `[1]` for the first element of a vector.
    pub fn name(&self) -> String {
        let name = format!("{}.{}", path(&self.block), self.key);
        self.element.map_or(name.clone(), |k| format!("{name}[{}]", k + 1))
    }
}

impl TuningInfo {
    /// What the program of `model` offers.
    pub fn new(model: &Model) -> Result<TuningInfo, String> {
        let target = model.target.as_ref().ok_or("the model has no target board")?;
        if !target.tuning {
            return Err("live tuning is off: switch it on in the model's board settings, then generate and flash the program".into());
        }
        let (m, ios, scopes) = lower(&flatten(model)?, true)?;
        let capture_values = super::capture_values(&super::plan(&m, &ios)?);
        // the version of the board's code (fixed-point subsystems as their shape: see FixedCodegen)
        let (_, version) = generate_versioned_with(&m, &super::fixed::FixedCodegen::shape(model)?)?;
        let c = crate::Compiled::new(&m)?;
        let parameters = tunables(&c.model)
            .into_iter()
            .flat_map(|p| {
                let many = p.values.len() > 1;
                p.values.into_iter().enumerate().map(move |(k, value)| Parameter {
                    block: p.block.clone(),
                    key: p.key.clone(),
                    element: many.then_some(k),
                    value,
                })
            })
            .collect();
        let mut signals = Vec::new();
        let mut views: Vec<(String, Vec<usize>)> = Vec::new();
        let mut outputs = Vec::new();
        // (block, output port) -> its signals
        let mut ports: std::collections::HashMap<(&str, usize), std::ops::Range<usize>> = Default::default();
        let mut add = |name: String, at: usize, width: usize| {
            let first = signals.len();
            for k in 0..width {
                let name = if width == 1 { name.clone() } else { format!("{name}[{}]", k + 1) };
                signals.push(Signal { name, index: at + k });
            }
            first..signals.len()
        };
        for (i, b) in c.model.blocks.iter().enumerate() {
            if matches!(b.kind, BlockKind::Outport) {
                let s = c.inputs[i][0];
                outputs.extend(add(path(&b.id), c.sig_off[s], c.sig_w[s]));
                continue;
            }
            for (p, &s) in c.outs[i].iter().enumerate() {
                let name = if c.outs[i].len() == 1 { path(&b.id) } else { format!("{}:{}", path(&b.id), p + 1) };
                ports.insert((&b.id, p + 1), add(name, c.sig_off[s], c.sig_w[s]));
            }
        }
        for (scope, source) in &scopes {
            let (id, port) = crate::model::split_port(source)?;
            let Some(s) = ports.get(&(id, port)) else { continue }; // not in the firmware
            let name = path(scope);
            match views.iter_mut().find(|v| v.0 == name) {
                Some(v) => v.1.extend(s.clone()),
                None => views.push((name, s.clone().collect())),
            }
        }
        if !outputs.is_empty() {
            views.push(("outputs".into(), outputs));
        }
        let baud = if target.board == super::desktop::ID { 0 } else { super::tuning_baud(target) };
        Ok(TuningInfo { version, dt: model.dt, baud, single: target.precision == Precision::Single, parameters, signals, views, capture_values })
    }

    /// The signals to show at first: those on scopes, then the outputs.
    pub fn first_choice(&self) -> Vec<usize> {
        let mut all: Vec<usize> = Vec::new();
        for s in self.views.iter().flat_map(|v| &v.1) {
            if !all.contains(s) && all.len() < MAX_WATCHED {
                all.push(*s);
            }
        }
        all
    }

    /// `x` as the board stores it.
    pub fn stored(&self, x: f64) -> f64 {
        if self.single { x as f32 as f64 } else { x }
    }

    /// The shortest number that the board stores as `x`.
    pub fn shortest(&self, x: f64) -> f64 {
        if self.single { (x as f32).to_string().parse().unwrap_or(x) } else { x }
    }
}

/// CRC-16/CCITT-FALSE.
fn crc16(text: &str) -> u16 {
    text.bytes().fold(0xFFFF, |crc, b| {
        (0..8).fold(crc ^ ((b as u16) << 8), |c, _| if c & 0x8000 != 0 { (c << 1) ^ 0x1021 } else { c << 1 })
    })
}

/// `text` as a line of the protocol.
pub fn frame(text: &str) -> String {
    format!("${text}*{:04X}\n", crc16(text))
}

/// The text in a line of the protocol, if the line is intact.
pub fn unframe(line: &str) -> Option<&str> {
    // what precedes the last `$` is the rest of another line
    let (text, crc) = line.rsplit_once('$')?.1.trim_end().split_once('*')?;
    (crc.len() == 4 && u16::from_str_radix(crc, 16) == Ok(crc16(text))).then_some(text)
}

pub(super) const TUNING_H: &str = r#"#ifndef TUNING_H
#define TUNING_H

void tuning_receive(void);  /* before a step: changes parameters and answers the computer */
void tuning_send(void);     /* after a step: sends the signals that the computer watches */

#endif
"#;

/// The board's side of the protocol, for a lowered model.
pub(super) fn tuning_c(model: &Model, name: &str, version: u32, capture_values: usize) -> String {
    let mut table = String::new();
    let mut n = 0;
    let all = tunables(model);
    // pairs of parameters of one block that must stay in order (index of the one that must
    // not be above the other), as the simulator checks them
    let index = |block: &str, key: &str| -> Option<usize> {
        let mut at = 0;
        for p in &all {
            if p.block == block && p.key == key {
                return Some(at);
            }
            at += p.values.len();
        }
        None
    };
    let mut orders = String::new();
    let mut n_orders = 0;
    for b in &model.blocks {
        let pair = match b.kind {
            BlockKind::Saturation { .. } => ("lower", "upper"),
            BlockKind::DeadZone { .. } => ("start", "end"),
            BlockKind::Relay { .. } => ("off_point", "on_point"),
            _ => continue,
        };
        if let (Some(lo), Some(hi)) = (index(&b.id, pair.0), index(&b.id, pair.1)) {
            orders += &format!("    {{ {lo}u, {hi}u }},  /* {}: {} <= {} */\n", b.id, pair.0, pair.1);
            n_orders += 1;
        }
    }
    if n_orders == 0 {
        orders = "    { 0u, 0u }\n".into();
    }
    for p in &all {
        for k in 0..p.values.len() {
            let element = if p.values.len() > 1 { format!("[{k}]") } else { String::new() };
            let (lo, hi) = p.range_of(k);
            table += &format!("    {{ &{name}_P.{}{element}, {}, {} }},\n", p.field(), c_num(lo), c_num(hi));
            n += 1;
        }
    }
    if n == 0 {
        table = "    { 0, 0.0, 0.0 }\n".into();
    }
    TUNING_C
        .replace("@name@", name)
        .replace("@NAME@", &name.to_uppercase())
        .replace("@version@", &format!("0x{version:08X}u"))
        .replace("@parameters@", &n.to_string())
        .replace("@most@", &MAX_WATCHED.to_string())
        .replace("@capture@", &capture_values.to_string())
        .replace("@capture_most@", &CAPTURE_SIGNALS.to_string())
        .replace("@table@", &table)
        .replace("@n_orders@", &n_orders.to_string())
        .replace("@orders@", &orders)
}

const TUNING_C: &str = r#"/* Live tuning: Numera changes parameters and watches signals over the serial port. */
#include "tuning.h"
#include "@name@.h"
#include "serial.h"
#include <math.h>
#include <string.h>

#define VERSION @version@  /* of the model, apart from the values of its parameters */
#define PARAMETERS @parameters@
#define MOST @most@  /* signals at the same time */

static const struct {
    real_t *at;
    double least, most;
} parameters[] = {
@table@};

/* Pairs of parameters of one block whose first must not be above the second (a saturation's
 * lower and upper limits, …): a change is refused if it would break one. */
#define ORDERS @n_orders@
static const uint16_t orders[][2] = {
@orders@};

static uint32_t step;           /* steps done */
static uint16_t connection;     /* 0 after a restart, so the computer notices one */
static uint32_t every, wait;    /* steps between two messages with signals; 0: none */
static uint16_t watched[MOST];
static unsigned n_watched;

#define CAPTURE_VALUES @capture@  /* samples times signals that a capture can keep */
#define CAPTURE_MOST @capture_most@  /* signals in a capture */
static struct {
    uint8_t number, state, edge;  /* state: 0 none, 1 waiting for the trigger, 2 triggered, 3 complete */
    uint16_t signals[CAPTURE_MOST], trigger;
    uint32_t n, depth, pre, every, wait, at, count, left, step;
    double level, last;
    int have_last;
} capture;
static float captured[CAPTURE_VALUES];

static uint16_t crc16(const char *s, unsigned n)
{
    static const uint16_t table[16] = {
        0x0000u, 0x1021u, 0x2042u, 0x3063u, 0x4084u, 0x50A5u, 0x60C6u, 0x70E7u,
        0x8108u, 0x9129u, 0xA14Au, 0xB16Bu, 0xC18Cu, 0xD1ADu, 0xE1CEu, 0xF1EFu
    };
    uint16_t crc = 0xFFFFu;
    for (; n > 0u; --n, ++s) {
        const uint8_t c = (uint8_t)*s;
        crc = (uint16_t)((crc << 4) ^ table[(crc >> 12) ^ (c >> 4)]);
        crc = (uint16_t)((crc << 4) ^ table[(crc >> 12) ^ (c & 15u)]);
    }
    return crc;
}

static unsigned put_hex(char *to, uint64_t x, unsigned digits)
{
    unsigned k;
    for (k = digits; k > 0u; x >>= 4) to[--k] = "0123456789ABCDEF"[x & 15u];
    return digits;
}

/* Returns 0 if these are not hexadecimal digits. */
static int get_hex(const char *s, unsigned digits, uint64_t *x)
{
    for (*x = 0; digits > 0u; --digits, ++s) {
        unsigned d;
        if (*s >= '0' && *s <= '9') d = (unsigned)(*s - '0');
        else if (*s >= 'A' && *s <= 'F') d = (unsigned)(*s - 'A') + 10u;
        else return 0;
        *x = (*x << 4) | d;
    }
    return 1;
}

/* line[0] is free for the `$`, the text has n characters, and there is room for 6 more. */
static void send_line(char *line, unsigned n)
{
    const uint16_t crc = crc16(line + 1, n);
    line[0] = '$';
    line[n + 1u] = '*';
    put_hex(line + n + 2u, crc, 4u);
    line[n + 6u] = '\n';
    serial_write(line, n + 7u);
}

static void send_version(void)
{
    char line[28];
    line[1] = 'i';
    put_hex(line + 2, VERSION, 8u);
    put_hex(line + 10, step, 8u);
    put_hex(line + 18, connection, 4u);
    send_line(line, 21u);
}

/* The fault state, once it is set: after it begins and when asked who we are. */
static void send_fault(void)
{
    char line[20];
    if (@name@_fault == 0) return;
    line[1] = 'f';
    put_hex(line + 2, (uint64_t)@name@_fault, 2u);
    put_hex(line + 4, step, 8u);
    send_line(line, 11u);
}

static void send_parameter(unsigned k)
{
    char line[28];
    const double x = (double)*parameters[k].at;
    uint64_t bits;
    memcpy(&bits, &x, sizeof bits);
    line[1] = 'p';
    put_hex(line + 2, k, 4u);
    put_hex(line + 6, bits, 16u);
    send_line(line, 21u);
}

static void set_parameter(unsigned k, uint64_t bits)
{
    double x;
    real_t value;
    memcpy(&x, &bits, sizeof x);
    value = (real_t)x;
    /* nothing but finite numbers that the block can work with */
    int ok = isfinite(x) && isfinite(value) && (double)value >= parameters[k].least && (double)value <= parameters[k].most;
#if ORDERS > 0
    unsigned j;
    for (j = 0; j < ORDERS; ++j) {
        const double lo = orders[j][0] == k ? (double)value : (double)*parameters[orders[j][0]].at;
        const double hi = orders[j][1] == k ? (double)value : (double)*parameters[orders[j][1]].at;
        if (!(lo <= hi)) ok = 0;
    }
#else
    (void)orders;
#endif
    if (ok) {
        *parameters[k].at = value;
#ifdef @NAME@_PARAMS_CHANGED
        @NAME@_PARAMS_CHANGED();  /* coefficients of transfer functions, integers of fixed-point subsystems */
#endif
        send_parameter(k);
    } else {
        char line[12];
        line[1] = 'e';
        put_hex(line + 2, k, 4u);
        send_line(line, 5u);
    }
}

static void watch(const char *s, unsigned n, uint64_t number, uint64_t steps)
{
    uint16_t wanted[MOST];
    char line[10];
    unsigned k;
    uint64_t x;
    if (n % 4u != 0u || n / 4u > MOST) return;
    for (k = 0; k < n / 4u; ++k) {
        if (!get_hex(s + 4u * k, 4u, &x) || x >= @NAME@_SIGNALS) return;
        wanted[k] = (uint16_t)x;
    }
    for (k = 0; k < n / 4u; ++k) watched[k] = wanted[k];
    n_watched = n / 4u;
    every = (uint32_t)steps;
    wait = 0;
    line[1] = 's';
    put_hex(line + 2, number, 2u);
    send_line(line, 3u);
}

static void send_capture_state(void)
{
    char line[20];
    line[1] = 'T';
    put_hex(line + 2, capture.number, 2u);
    put_hex(line + 4, capture.state, 1u);
    put_hex(line + 5, capture.step, 8u);
    send_line(line, 12u);
}

/* s: the request after its `t`, n characters. */
static void arm(const char *s, unsigned n)
{
    uint64_t number, depth, pre, thin, edge, trigger, level, x;
    uint16_t wanted[CAPTURE_MOST];
    unsigned k, count;
    int ok;
    char line[12];
    if (n < 35u || (n - 35u) % 4u != 0u || !get_hex(s, 2u, &number) || !get_hex(s + 2, 4u, &depth) || !get_hex(s + 6, 4u, &pre)
        || !get_hex(s + 10, 4u, &thin) || !get_hex(s + 14, 1u, &edge) || !get_hex(s + 15, 4u, &trigger) || !get_hex(s + 19, 16u, &level)) {
        return;
    }
    count = (n - 35u) / 4u;
    if (number == capture.number && capture.state != 0u && depth != 0u) {
        ok = 1;  /* asked again: the answer got lost */
    } else if (depth == 0u) {
        capture.state = 0;
        capture.number = (uint8_t)number;
        ok = 1;
    } else {
        ok = count >= 1u && count <= CAPTURE_MOST && depth * count <= CAPTURE_VALUES && pre < depth && thin >= 1u && edge <= 3u
            && trigger < @NAME@_SIGNALS;
        for (k = 0; ok && k < count; ++k) {
            ok = get_hex(s + 35u + 4u * k, 4u, &x) && x < @NAME@_SIGNALS;
            wanted[k] = (uint16_t)x;
        }
        if (ok) {
            for (k = 0; k < count; ++k) capture.signals[k] = wanted[k];
            capture.number = (uint8_t)number;
            capture.n = count;
            capture.depth = (uint32_t)depth;
            capture.pre = (uint32_t)pre;
            capture.every = (uint32_t)thin;
            capture.edge = (uint8_t)edge;
            capture.trigger = (uint16_t)trigger;
            memcpy(&capture.level, &level, sizeof capture.level);
            capture.wait = 0;
            capture.at = 0;
            capture.count = 0;
            capture.step = 0;
            capture.have_last = 0;
            capture.state = 1;
        }
    }
    line[1] = 't';
    put_hex(line + 2, number, 2u);
    line[4] = ok ? '1' : '0';
    send_line(line, 4u);
}

/* Keeps the values of this step if they are due, and watches the trigger. */
static void record(void)
{
    uint32_t k;
    double x;
    int fire = 0;
    if (capture.state != 1u && capture.state != 2u) return;
    if (capture.wait > 0u) {
        --capture.wait;
        return;
    }
    capture.wait = capture.every - 1u;
    for (k = 0; k < capture.n; ++k) captured[capture.at * capture.n + k] = (float)@name@_S[capture.signals[k]];
    capture.at = capture.at + 1u == capture.depth ? 0u : capture.at + 1u;
    if (capture.count < capture.depth) ++capture.count;
    x = (double)@name@_S[capture.trigger];
    if (capture.state == 1u) {
        /* the sample just kept is the trigger's, with `pre` before it */
        if (capture.count > capture.pre) {
            const int up = capture.have_last && capture.last < capture.level && x >= capture.level;
            const int down = capture.have_last && capture.last > capture.level && x <= capture.level;
            fire = capture.edge == 0u || (capture.edge == 1u && up) || (capture.edge == 2u && down) || (capture.edge == 3u && (up || down));
        }
        if (fire) {
            capture.state = 2;
            capture.step = step;
            capture.left = capture.depth - capture.pre - 1u;
            send_capture_state();
        }
    } else {
        --capture.left;
    }
    if (capture.state == 2u && capture.left == 0u) {
        capture.state = 3;
        send_capture_state();
    }
    capture.last = x;
    capture.have_last = 1;
}

/* Sample k of the finished capture, the oldest first. */
static void send_sample(uint64_t number, uint64_t k)
{
    char line[16 + 8 * CAPTURE_MOST];
    unsigned n = 2, j;
    uint32_t at;
    if (number != capture.number || capture.state != 3u || k >= capture.depth) return;
    at = (uint32_t)((capture.at + k) % capture.depth);
    line[1] = 'b';
    n += put_hex(line + n, number, 2u);
    n += put_hex(line + n, k, 4u);
    for (j = 0; j < capture.n; ++j) {
        uint32_t bits;
        memcpy(&bits, &captured[at * capture.n + j], sizeof bits);
        n += put_hex(line + n, bits, 8u);
    }
    send_line(line, n - 1u);
}

static void obey(const char *s, unsigned n)
{
    uint64_t a, b, c;
    if (n == 1u && s[0] == '?') {
        send_version();
        send_fault();
    } else if (n == 5u && s[0] == 'c' && get_hex(s + 1, 4u, &a)) {
        connection = (uint16_t)a;
        send_version();
        send_fault();
    } else if (n == 5u && s[0] == 'r' && get_hex(s + 1, 4u, &a)) {
        if ((int)a < PARAMETERS) send_parameter((unsigned)a);
    } else if (n == 29u && s[0] == 'w' && get_hex(s + 1, 8u, &a) && get_hex(s + 9, 4u, &b) && get_hex(s + 13, 16u, &c)) {
        if (a == VERSION && (int)b < PARAMETERS) set_parameter((unsigned)b, c);
        else send_version();  /* meant for another program */
    } else if (n >= 11u && s[0] == 's' && get_hex(s + 1, 2u, &a) && get_hex(s + 3, 8u, &b)) {
        watch(s + 11, n - 11u, a, b);
    } else if (s[0] == 't') {
        arm(s + 1, n - 1u);
    } else if (n == 3u && s[0] == 'q' && get_hex(s + 1, 2u, &a)) {
        send_capture_state();
    } else if (n == 7u && s[0] == 'g' && get_hex(s + 1, 2u, &a) && get_hex(s + 3, 4u, &b)) {
        send_sample(a, b);
    }
}

void tuning_receive(void)
{
    static char line[96];
    static unsigned used;
    static int inside;  /* after a `$` */
    uint64_t crc;
    int c;
    while ((c = serial_read()) != -1) {
        if (c == '$') {
            inside = 1;
            used = 0;
        } else if (c == '\n' || c == '\r') {
            if (inside && used > 5u && line[used - 5u] == '*' && get_hex(line + used - 4u, 4u, &crc)
                && crc == crc16(line, used - 5u)) {
                obey(line, used - 5u);
            }
            inside = 0;
        } else if (c == -2 || used == sizeof line) {
            inside = 0;  /* some characters were lost, or this is something else */
        } else if (inside) {
            line[used++] = (char)c;
        }
    }
}

void tuning_send(void)
{
    static int faulted;
    if (@name@_fault && !faulted) {
        faulted = 1;
        send_fault();
    }
    if (!@name@_fault) record();
    if (every > 0u && !@name@_fault) {
        if (wait == 0u) {
            char line[16 + 8 * MOST];
            unsigned n = 2, k;
            line[1] = 'd';
            n += put_hex(line + n, step, 8u);
            for (k = 0; k < n_watched; ++k) {
                const float x = (float)@name@_S[watched[k]];
                uint32_t bits;
                memcpy(&bits, &x, sizeof bits);
                n += put_hex(line + n, bits, 8u);
            }
            send_line(line, n - 1u);
            wait = every;
        }
        --wait;
    }
    ++step;
}
"#;

pub(super) const README: &str = "
Live tuning uses the serial port, so nothing else can use it. With the board connected, press
**Live tuning** in Numera's diagram editor, or run:

```bash
numera tune MODEL.nsim
```

Changed parameters last until the board restarts; generate and flash again to make them permanent.";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_survive_and_damage_is_noticed() {
        assert_eq!(crc16("123456789"), 0x29B1); // the standard's check value
        let line = frame("r0001");
        assert_eq!(unframe(&line), Some("r0001"));
        assert_eq!(unframe(&format!("rest of a li$12{line}")), Some("r0001"));
        assert_eq!(unframe(&line.replace("r0001", "r0002")), None);
        assert_eq!(unframe("1.5,20\n"), None);
        assert_eq!(unframe("$r0001"), None);
    }
}
