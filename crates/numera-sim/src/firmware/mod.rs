//! Firmware projects: a model with hardware blocks and a `target` board becomes a folder that
//! compiles as it is and runs the model on the board.
//!
//! Hardware blocks are *lowered* before a model is compiled: inputs become inports and outputs
//! become outports, so the simulator and the step function need to know nothing about them.
//! [`generate_project`] then adds the start-up code, the drivers and the main loop that connect
//! the ports to the pins.

mod rpi;
mod stm32;

use crate::codegen::{c_name, c_num, generate_c, GeneratedCode};
use crate::model::{flatten, split_port, Block, BlockKind, ByteOrder, CanSignal, Extrap, Interp, LogicOp, Model, Vals, PATH_SEP};
use std::collections::{HashMap, HashSet};
use std::fmt::Write;

/// A board that firmware can be made for, as shown to the user.
pub struct BoardInfo {
    pub id: &'static str,
    pub name: &'static str,
    pub chip: &'static str,
    /// Name, what it can do (`digital`, `analog`, `pwm`) and label of every pin.
    pub pins: Vec<(String, Vec<&'static str>, &'static str)>,
    /// Choices for the CAN pins, as `RX/TX`.
    pub can_pins: &'static [&'static str],
    /// Is there something to gain from 32-bit floats?
    pub single: bool,
}

pub fn boards() -> Vec<BoardInfo> {
    let stm = stm32::BOARDS
        .iter()
        .map(|b| BoardInfo { id: b.id, name: b.name, chip: b.chip, pins: b.pins(), can_pins: b.can_pins, single: true });
    stm.chain([rpi::info()]).collect()
}

/// The checked settings of a project, by kind of board.
enum Plan<'a> {
    Stm32(stm32::Plan<'a>),
    Rpi(rpi::Plan<'a>),
}

fn plan<'a>(model: &'a Model, ios: &'a [Io]) -> Result<Plan<'a>, String> {
    let id = &model.target.as_ref().ok_or("the model has no target board")?.board;
    if let Some(b) = stm32::board(id) {
        Ok(Plan::Stm32(stm32::Plan::new(model, b, ios)?))
    } else if id == rpi::ID {
        Ok(Plan::Rpi(rpi::Plan::new(model, ios)?))
    } else {
        Err(format!("unknown board `{id}`; supported: {}", boards().iter().map(|b| b.id).collect::<Vec<_>>().join(", ")))
    }
}

/// A hardware block of a lowered model, with the names of its ports in the generated input or
/// output struct. A port is `None` if the firmware does not use it.
#[derive(Clone, Debug)]
pub struct Io {
    pub id: String,
    pub kind: BlockKind,
    pub ports: Vec<Option<String>>,
}

const STATUS_PORTS: [&str; 2] = ["new", "timed_out"];

/// Replace the hardware blocks of a flattened model by what stands for them in simulation.
pub fn lower_for_simulation(model: &Model) -> Result<Model, String> {
    Ok(lower(model, false)?.0)
}

/// Replace the hardware blocks of a flattened model by inports and outports. For firmware, the
/// scopes and everything that reaches no output are left out, such as a model of the plant that
/// only feeds the hardware inputs' simulation ports.
fn lower(model: &Model, firmware: bool) -> Result<(Model, Vec<Io>), String> {
    let is_hw = |k: &BlockKind| {
        matches!(
            k,
            BlockKind::DigitalIn { .. }
                | BlockKind::DigitalOut { .. }
                | BlockKind::AnalogIn { .. }
                | BlockKind::PwmOut { .. }
                | BlockKind::CanReceive { .. }
                | BlockKind::CanTransmit { .. }
        )
    };
    if !firmware && !model.blocks.iter().any(|b| is_hw(&b.kind)) {
        return Ok((model.clone(), Vec::new()));
    }
    let mut blocks = Vec::new();
    let mut ios: Vec<Io> = Vec::new();
    // hardware block id -> its index in `ios` and whether it is an input of the model
    let mut hw: HashMap<&str, (usize, bool)> = HashMap::new();
    for b in &model.blocks {
        if !is_hw(&b.kind) {
            if !(firmware && matches!(b.kind, BlockKind::Scope)) {
                blocks.push(b.clone());
            }
            continue;
        }
        let mut ports = Vec::new();
        let mut add = |name: String, kind: BlockKind| {
            blocks.push(Block::new(&name, kind));
            ports.push(Some(name));
        };
        let inport = |v: f64| BlockKind::Inport { value: Vals::One(v) };
        let gain = || BlockKind::Gain { k: Vals::One(1.0) };
        let input = match &b.kind {
            BlockKind::DigitalIn { value, sim_input, .. } => {
                let on = if *value != 0.0 { 1.0 } else { 0.0 };
                // 1 or 0, like the pin
                add(b.id.clone(), if *sim_input && !firmware { BlockKind::Logic { op: LogicOp::Or, inputs: 1 } } else { inport(on) });
                true
            }
            BlockKind::AnalogIn { value, scale, offset, sim_input, .. } => {
                // the simulated signal is the voltage on the pin
                let measured = if *offset == 0.0 {
                    BlockKind::Gain { k: Vals::One(*scale) }
                } else {
                    BlockKind::Lookup1d {
                        breakpoints: vec![0.0, 1.0],
                        table: vec![*offset, *offset + *scale],
                        interp: Interp::Linear,
                        extrap: Extrap::Linear,
                    }
                };
                add(b.id.clone(), if *sim_input && !firmware { measured } else { inport(*value) });
                true
            }
            BlockKind::CanReceive { signals, status, sim_input, .. } => {
                check_signals(&b.id, &b.kind)?;
                for s in signals {
                    add(format!("{}{PATH_SEP}{}", b.id, s.name), if *sim_input && !firmware { gain() } else { inport(s.value) });
                }
                if *status {
                    // in simulation a message arrives at every step; firmware starts without one
                    add(format!("{}{PATH_SEP}{}", b.id, STATUS_PORTS[0]), inport(if firmware { 0.0 } else { 1.0 }));
                    add(format!("{}{PATH_SEP}{}", b.id, STATUS_PORTS[1]), inport(if firmware { 1.0 } else { 0.0 }));
                }
                true
            }
            BlockKind::CanTransmit { signals, .. } => {
                check_signals(&b.id, &b.kind)?;
                for s in signals {
                    add(format!("{}{PATH_SEP}{}", b.id, s.name), BlockKind::Outport);
                }
                false
            }
            _ => {
                add(b.id.clone(), BlockKind::Outport);
                false
            }
        };
        hw.insert(&b.id, (ios.len(), input));
        ios.push(Io { id: b.id.clone(), kind: b.kind.clone(), ports });
    }
    let port_name = |io: &Io, port: usize, what: &str| -> Result<String, String> {
        io.ports.get(port.wrapping_sub(1)).cloned().flatten().ok_or_else(|| {
            format!("block `{}` ({}) has {} {what}(s); port {port} does not exist", io.id, io.kind.type_name(), io.ports.len())
        })
    };
    let mut connections = Vec::new();
    for (src, dst) in &model.connections {
        let (s, sp) = split_port(src)?;
        let (d, dp) = split_port(dst)?;
        let from = match hw.get(s) {
            Some(&(i, true)) => port_name(&ios[i], sp, "output")?,
            Some(_) => return Err(format!("block `{s}` ({}) has no output", ios[hw[s].0].kind.type_name())),
            None => src.clone(),
        };
        let to = match hw.get(d) {
            Some(&(i, true)) => {
                let n = ios[i].kind.n_inputs();
                if dp == 0 || dp > n {
                    return Err(format!("block `{d}` ({}) has {n} input(s); port {dp} does not exist", ios[i].kind.type_name()));
                }
                if firmware {
                    continue; // only for simulation
                }
                port_name(&ios[i], dp, "input")?
            }
            Some(&(i, false)) => port_name(&ios[i], dp, "input")?,
            None => dst.clone(),
        };
        connections.push((from, to));
    }
    if firmware {
        // keep what reaches an output
        let mut feeds: HashMap<&str, Vec<&str>> = HashMap::new();
        for (s, d) in &connections {
            feeds.entry(split_port(d)?.0).or_default().push(split_port(s)?.0);
        }
        let mut todo: Vec<&str> = blocks.iter().filter(|b| matches!(b.kind, BlockKind::Outport)).map(|b| b.id.as_str()).collect();
        let mut keep: HashSet<String> = HashSet::new();
        while let Some(id) = todo.pop() {
            if keep.insert(id.to_string()) {
                todo.extend(feeds.get(id).into_iter().flatten());
            }
        }
        blocks.retain(|b| keep.contains(&b.id));
        connections.retain(|(_, d)| split_port(d).is_ok_and(|(d, _)| keep.contains(d)));
        for io in &mut ios {
            for p in &mut io.ports {
                if p.as_ref().is_some_and(|n| !keep.contains(n)) {
                    *p = None;
                }
            }
        }
        ios.retain(|io| io.ports.iter().any(Option::is_some));
    }
    Ok((Model { blocks, connections, ..model.clone() }, ios))
}

/// The bit positions of a signal in the 64 data bits (bit 0 is the first byte's lowest), most
/// significant first.
fn signal_bits(s: &CanSignal) -> Vec<u32> {
    match s.order {
        ByteOrder::Little => (0..s.length).rev().map(|k| s.start + k).collect(),
        ByteOrder::Big => {
            let mut at = s.start;
            (0..s.length)
                .map(|_| {
                    let bit = at;
                    at = if at.is_multiple_of(8) { at + 15 } else { at - 1 };
                    bit
                })
                .collect()
        }
    }
}

/// Number of data bytes that a message needs for its signals.
fn message_bytes(signals: &[CanSignal]) -> u32 {
    signals.iter().flat_map(signal_bits).max().map_or(0, |b| b / 8 + 1)
}

fn check_signals(id: &str, kind: &BlockKind) -> Result<(), String> {
    let (message, extended, signals, bytes, status) = match kind {
        BlockKind::CanReceive { message, extended, signals, status, .. } => (*message, *extended, signals, 8, *status),
        BlockKind::CanTransmit { message, extended, signals, bytes, .. } => (*message, *extended, signals, bytes.unwrap_or(8), false),
        _ => return Ok(()),
    };
    let max = if extended { 0x1FFF_FFFF } else { 0x7FF };
    if message > max {
        return Err(format!("{id}: message id 0x{message:X} is above 0x{max:X}{}", if extended { "" } else { "; set `extended` for 29-bit ids" }));
    }
    if signals.is_empty() {
        return Err(format!("{id}: a CAN message needs at least one signal"));
    }
    if !(1..=8).contains(&bytes) {
        return Err(format!("{id}: a CAN message has 1 to 8 bytes"));
    }
    let mut names = HashSet::new();
    let mut used: HashMap<u32, &str> = HashMap::new();
    for s in signals {
        let n = &s.name;
        let valid = n.starts_with(|c: char| c.is_ascii_alphabetic()) && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        if !valid || n.contains(PATH_SEP) {
            return Err(format!("{id}: `{n}` is not a valid signal name"));
        }
        if !names.insert(n.as_str()) || (status && STATUS_PORTS.contains(&n.as_str())) {
            return Err(format!("{id}: signal name `{n}` is used twice"));
        }
        if !(1..=64).contains(&s.length) || s.start > 63 {
            return Err(format!("{id}: signal `{n}` must start at bit 0 to 63 and have 1 to 64 bits"));
        }
        if !(s.scale != 0.0 && s.scale.is_finite() && s.offset.is_finite()) {
            return Err(format!("{id}: signal `{n}` needs a scale that is not 0"));
        }
        for bit in signal_bits(s) {
            if bit >= 8 * bytes {
                return Err(format!("{id}: signal `{n}` does not fit in {bytes} byte(s)"));
            }
            if matches!(kind, BlockKind::CanTransmit { .. }) {
                if let Some(other) = used.insert(bit, n) {
                    return Err(format!("{id}: signals `{other}` and `{n}` overlap"));
                }
            }
        }
    }
    Ok(())
}

/// Check a model against its board, without writing code: pins, timers and CAN settings.
/// Returns a summary for the user, or `None` if the model has no target.
pub fn check(model: &Model) -> Result<Option<String>, String> {
    let Some(t) = &model.target else { return Ok(None) };
    let (m, ios) = lower(&flatten(model)?, true)?;
    plan(&m, &ios)?;
    let name = boards().iter().find(|b| b.id == t.board).map_or("", |b| b.name);
    Ok(Some(format!("{name}: {} hardware block{}", ios.len(), if ios.len() == 1 { "" } else { "s" })))
}

/// Generate the complete firmware project of a model with a `target`.
pub fn generate_project(model: &Model) -> Result<GeneratedCode, String> {
    let (m, ios) = lower(&flatten(model)?, true)?;
    if m.blocks.is_empty() {
        return Err("the firmware would do nothing: add a hardware output or an outport".into());
    }
    let plan = plan(&m, &ios)?;
    let code = generate_c(&m)?;
    let compiled = crate::Compiled::new(&m)?;
    for io in &ios {
        for p in io.ports.iter().flatten() {
            let i = compiled.model.blocks.iter().position(|b| &b.id == p).ok_or("lost a hardware port")?;
            if compiled.width(i) != 1 {
                return Err(format!("{}: hardware blocks take scalar signals (got width {})", io.id, compiled.width(i)));
            }
        }
    }
    let name = c_name(&m);
    let mut files = Vec::new();
    for (f, body) in code.files {
        // the test harness for this computer stays available next to the firmware
        files.push((if f == "main.c" { "host_test/main.c".to_string() } else { format!("src/{f}") }, body));
    }
    match &plan {
        Plan::Stm32(p) => stm32::project(&m, &name, p, &mut files),
        Plan::Rpi(p) => rpi::project(&m, &name, p, &mut files),
    }
    Ok(GeneratedCode { files, keep: vec!["src/user.c".into()] })
}

/// Portable C that packs and unpacks CAN signals.
const CAN_SIGNALS_C: &str = r#"
/* A signal in a message: value = raw * scale + offset. */
typedef struct {
    uint8_t start, length, big, is_signed;
    double scale, offset;
} can_signal_t;

/* The next lower bit of a signal: byte order "big" counts as in DBC files. */
static unsigned next_bit(unsigned bit, int big)
{
    if (!big) return bit - 1u;
    return (bit & 7u) == 0u ? bit + 15u : bit - 1u;
}

static double can_unpack(const uint8_t *data, const can_signal_t *s)
{
    uint64_t raw = 0;
    unsigned k, bit = s->big ? s->start : (unsigned)s->start + s->length - 1u;
    for (k = 0; k < s->length; ++k) {
        raw = (raw << 1) | ((data[bit >> 3] >> (bit & 7u)) & 1u);
        bit = next_bit(bit, s->big);
    }
    if (s->is_signed && ((raw >> (s->length - 1u)) & 1u)) {
        const uint64_t magnitude = (~raw + 1u) & (s->length == 64u ? ~(uint64_t)0 : (((uint64_t)1 << s->length) - 1u));
        return -(double)magnitude * s->scale + s->offset;
    }
    return (double)raw * s->scale + s->offset;
}

/* Rounds to the nearest raw value and limits it to the range of the signal. */
static void can_pack(uint8_t *data, const can_signal_t *s, double value)
{
    const unsigned bits = s->is_signed ? s->length - 1u : s->length;
    const double top = ldexp(1.0, (int)bits);
    double x = (value - s->offset) / s->scale;
    uint64_t raw;
    unsigned k, bit = s->big ? s->start : (unsigned)s->start + s->length - 1u;
    if (!(x == x)) x = 0.0;  /* not a number */
    x = floor(x + 0.5);
    if (x >= top) {
        raw = bits == 64u ? ~(uint64_t)0 : ((uint64_t)1 << bits) - 1u;
    } else if (x >= 0.0) {
        raw = (uint64_t)x;
    } else if (!s->is_signed) {
        raw = 0;
    } else if (x <= -top) {
        raw = ~(((uint64_t)1 << bits) - 1u);
    } else {
        raw = ~(uint64_t)(-x) + 1u;
    }
    for (k = 0; k < s->length; ++k) {
        const uint8_t mask = (uint8_t)(1u << (bit & 7u));
        if ((raw >> (s->length - 1u - k)) & 1u) data[bit >> 3] |= mask;
        else data[bit >> 3] &= (uint8_t)~mask;
        bit = next_bit(bit, s->big);
    }
}
"#;

/// `seconds` as a whole number of steps.
fn steps_of(seconds: f64, dt: f64) -> Result<u32, String> {
    let n = (seconds / dt).round();
    if (1.0..4e9).contains(&n) && (seconds - n * dt).abs() <= 1e-6 * seconds {
        Ok(n as u32)
    } else {
        Err(format!("({seconds} s) must be a whole number of steps of dt = {dt} s"))
    }
}

fn signal_c(s: &CanSignal) -> String {
    format!(
        "{{ {}u, {}u, {}, {}, {}, {} }}",
        s.start,
        s.length,
        (s.order == ByteOrder::Big) as u8,
        s.signed as u8,
        c_num(s.scale),
        c_num(s.offset)
    )
}

/// Check the CAN blocks' identifiers and times. Returns whether there are any, and the number
/// of messages to receive.
fn check_can(model: &Model, ios: &[Io], errors: &mut Vec<String>) -> (bool, usize) {
    let (mut any, mut n_receive) = (false, 0);
    let mut ids: HashMap<(u32, bool, bool), &str> = HashMap::new();
    for io in ios {
        let id = io.id.as_str();
        match &io.kind {
            BlockKind::CanReceive { message, extended, timeout, .. } => {
                any = true;
                n_receive += 1;
                if let Some(other) = ids.insert((*message, *extended, false), id) {
                    errors.push(format!("{other} and {id} both receive message 0x{message:X}; use one block with all signals"));
                }
                if !(*timeout > 0.0 && *timeout / model.dt <= 4e9) {
                    errors.push(format!("{id}: the time-out must be above 0 s"));
                }
            }
            BlockKind::CanTransmit { message, extended, period, .. } => {
                any = true;
                if let Some(other) = ids.insert((*message, *extended, true), id) {
                    errors.push(format!("{other} and {id} both send message 0x{message:X}"));
                }
                if let Err(e) = steps_of(period.unwrap_or(model.dt), model.dt) {
                    errors.push(format!("{id}: the period {e}"));
                }
            }
            _ => {}
        }
    }
    (any, n_receive)
}

/// How a board's C reaches the pin of a block, given the block's id (and a C expression).
struct Access<'a> {
    read_pin: &'a dyn Fn(&str) -> String,
    write_pin: &'a dyn Fn(&str, &str) -> String,
    read_volts: &'a dyn Fn(&str) -> String,
    write_duty: &'a dyn Fn(&str, &str) -> String,
}

/// C that connects the model's input and output structs to the hardware.
struct IoCode {
    /// CAN helpers and signal tables.
    tables: String,
    reads: String,
    writes: String,
    n_receive: usize,
}

fn io_code(model: &Model, name: &str, ios: &[Io], access: &Access) -> IoCode {
    let (mut can_tables, mut reads, mut writes) = (String::new(), String::new(), String::new());
    let (mut n_rx, mut n_tx) = (0, 0);
    for io in ios {
        let id = &io.id;
        let port = |k: usize| io.ports[k].as_deref();
        match &io.kind {
            BlockKind::DigitalIn { pin, invert, .. } => {
                let not = if *invert { "!" } else { "" };
                let _ = writeln!(reads, "    {name}_U.{id} = {not}{} ? 1.0 : 0.0;  /* {pin} */", (access.read_pin)(id));
            }
            BlockKind::AnalogIn { pin, scale, offset, .. } => {
                let _ = writeln!(
                    reads,
                    "    {name}_U.{id} = (real_t)({} * {} + {});  /* {pin} */",
                    (access.read_volts)(id),
                    c_num(*scale),
                    c_num(*offset)
                );
            }
            BlockKind::DigitalOut { pin, invert, .. } => {
                let op = if *invert { "==" } else { "!=" };
                let _ = writeln!(writes, "    {};  /* {pin} */", (access.write_pin)(id, &format!("{name}_Y.{id} {op} 0.0")));
            }
            BlockKind::PwmOut { pin, .. } => {
                let _ = writeln!(writes, "    {};  /* {pin} */", (access.write_duty)(id, &format!("(double){name}_Y.{id}")));
            }
            BlockKind::CanReceive { signals, status, timeout, .. } => {
                let _ = writeln!(can_tables, "static const can_signal_t {id}_signals[] = {{  /* message {id} */");
                for s in signals {
                    let _ = writeln!(can_tables, "    {},  /* {} */", signal_c(s), s.name);
                }
                let _ = writeln!(can_tables, "}};");
                let _ = writeln!(reads, "    if (can_receive({n_rx}u, data)) {{  /* {id} */");
                for (k, _) in signals.iter().enumerate() {
                    if let Some(p) = port(k) {
                        let _ = writeln!(reads, "        {name}_U.{p} = (real_t)can_unpack(data, &{id}_signals[{k}]);");
                    }
                }
                let (new, late) = if *status { (port(signals.len()), port(signals.len() + 1)) } else { (None, None) };
                if let Some(p) = new {
                    let _ = writeln!(reads, "        {name}_U.{p} = 1.0;");
                }
                if let Some(p) = late {
                    let _ = writeln!(reads, "        {name}_U.{p} = 0.0;\n        {id}_age = 0;");
                }
                let _ = writeln!(reads, "    }} else {{");
                if let Some(p) = new {
                    let _ = writeln!(reads, "        {name}_U.{p} = 0.0;");
                }
                if let Some(p) = late {
                    let limit = (timeout / model.dt).round().max(1.0) as u32;
                    let _ = writeln!(can_tables, "static uint32_t {id}_age;  /* steps since the last message */");
                    let _ = writeln!(reads, "        if ({id}_age < {limit}u) ++{id}_age;\n        if ({id}_age >= {limit}u) {name}_U.{p} = 1.0;");
                }
                let _ = writeln!(reads, "    }}");
                // nothing to do without a message
                reads = reads.replace(" else {\n    }\n", "\n");
                n_rx += 1;
            }
            BlockKind::CanTransmit { signals, period, .. } => {
                let _ = writeln!(can_tables, "static const can_signal_t {id}_signals[] = {{  /* message {id} */");
                for s in signals {
                    let _ = writeln!(can_tables, "    {},  /* {} */", signal_c(s), s.name);
                }
                let _ = writeln!(can_tables, "}};");
                let n = steps_of(period.unwrap_or(model.dt), model.dt).unwrap_or(1);
                let ind = if n > 1 {
                    let _ = writeln!(can_tables, "static uint32_t {id}_wait;  /* steps until the next message */");
                    let _ = writeln!(writes, "    if ({id}_wait == 0u) {{  /* {id} */\n        {id}_wait = {n}u;");
                    "        "
                } else {
                    let _ = writeln!(writes, "    {{  /* {id} */");
                    "        "
                };
                let _ = writeln!(writes, "{ind}uint8_t data[8] = {{ 0 }};");
                for (k, _) in signals.iter().enumerate() {
                    if let Some(p) = port(k) {
                        let _ = writeln!(writes, "{ind}can_pack(data, &{id}_signals[{k}], (double){name}_Y.{p});");
                    }
                }
                let _ = writeln!(writes, "{ind}can_send({n_tx}u, data);\n    }}");
                if n > 1 {
                    let _ = writeln!(writes, "    --{id}_wait;");
                }
                n_tx += 1;
            }
            _ => {}
        }
    }
    let mut tables = String::new();
    if n_rx + n_tx > 0 {
        tables = CAN_SIGNALS_C.to_string();
        // the helpers come as a pair
        for (n, head) in [(n_rx, "static double can_unpack("), (n_tx, "static void can_pack(")] {
            if n == 0 {
                tables = tables.replace(head, &format!("__attribute__((unused)) {head}"));
            }
        }
        let _ = writeln!(tables, "\n{can_tables}");
    }
    IoCode { tables, reads, writes, n_receive: n_rx }
}

const USER_H: &str = r#"/* Places for your own code; write it in user.c, or in more files named src/user*.c. */
#ifndef USER_H
#define USER_H

#include "@name@.h"
#include "board.h"

void user_init(void);         /* once, before the first step */
void user_before_step(void);  /* inputs are read: set @name@_U.<inport> here */
void user_after_step(void);   /* outputs are computed, not yet on the pins: use @name@_Y.<outport> here */
void user_idle(void);         /* between the steps; must return often */

#endif
"#;

const USER_C: &str = r#"/* Your own code. Numera writes this file once and never changes it again. */
#include "user.h"

void user_init(void) { }

void user_before_step(void) { }

void user_after_step(void) { }

void user_idle(void) { }
"#;

