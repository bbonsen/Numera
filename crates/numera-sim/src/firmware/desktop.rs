//! Desktop computers (macOS, Linux, Windows): a native program with a real-time loop, for
//! rapid prototyping and test benches, and a shared library with a step function.
//!
//! The program waits for each step on the system's high-resolution clock and counts the steps
//! that end late. The model's inports and outports travel over UDP; serial blocks use a serial
//! port of the computer; CAN blocks use SocketCAN on Linux, or CAN frames in UDP datagrams on
//! any system. Live tuning speaks the boards' protocol ([`super::tuning`]) over UDP.

use super::{check_can, check_serial, frame_length, io_code, line_of, message_bytes, Access, BoardInfo, Io, IoCode, SERIAL_H, USER_C, USER_H};
use crate::codegen::{c_num, tunables};
use crate::model::{BlockKind, Model, Target, PATH_SEP};
use std::fmt::Write;

pub const ID: &str = "desktop";
const NAME: &str = "desktop computer";
/// UDP ports the program uses unless told otherwise.
pub const TUNING_PORT: u16 = 17725;
pub const INPUT_PORT: u16 = 17726;
pub const OUTPUT_PORT: u16 = 17727;
pub const CAN_PORT: u16 = 17730;

pub fn info() -> BoardInfo {
    BoardInfo { id: ID, name: "Desktop computer", chip: "macOS, Linux, Windows", pins: Vec::new(), can_pins: &[], serial_pins: &[], i2c_pins: &[], spi_pins: &[], single: false }
}

pub struct Plan<'a> {
    target: &'a Target,
    ios: &'a [Io],
    has_can: bool,
    has_serial: bool,
}

impl<'a> Plan<'a> {
    pub fn new(model: &'a Model, ios: &'a [Io]) -> Result<Plan<'a>, String> {
        let target = model.target.as_ref().ok_or("the model has no target board")?;
        let mut errors = Vec::new();
        if !(1e-5..=10.0).contains(&model.dt) {
            errors.push(format!("dt = {} s: the sample time on a {NAME} must be 10 µs to 10 s", model.dt));
        }
        let (has_can, _) = check_can(model, ios, &mut errors);
        // live tuning goes over UDP here, so it leaves the serial port to the blocks
        let without_tuning = Model { target: Some(Target { tuning: false, ..target.clone() }), ..model.clone() };
        let has_serial = check_serial(&without_tuning, ios, &mut errors).any();
        for io in ios {
            let id = &io.id;
            match io.kind {
                BlockKind::DigitalIn { .. } | BlockKind::DigitalOut { .. } | BlockKind::AnalogIn { .. } | BlockKind::PwmOut { .. } | BlockKind::Encoder { .. } => {
                    errors.push(format!("{id}: a {NAME} has no pins; use an inport or outport (they travel over UDP), CAN or a serial port"))
                }
                BlockKind::I2cRead { .. } | BlockKind::I2cWrite { .. } | BlockKind::SpiRead { .. } | BlockKind::SpiWrite { .. } => {
                    errors.push(format!("{id}: a {NAME} has no I²C or SPI bus; use a Raspberry Pi or an STM32 board"))
                }
                _ => {}
            }
        }
        if errors.is_empty() { Ok(Plan { target, ios, has_can, has_serial }) } else { Err(errors.join("\n")) }
    }
}

fn when(condition: bool, text: &'static str) -> &'static str {
    if condition { text } else { "" }
}

/// `a__b` as `a/b`.
fn path(id: &str) -> String {
    id.replace(PATH_SEP, "/")
}

/// The elements of the inports or outports of a lowered model: their C place in the input or
/// output struct and their name. The ports of hardware blocks are left out with `skip_hw`.
fn elements(c: &crate::Compiled, name: &str, inputs: bool, ios: &[Io], skip_hw: bool) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for (i, b) in c.model.blocks.iter().enumerate() {
        let is_in = matches!(b.kind, BlockKind::Inport { .. });
        if is_in != inputs || !(is_in || matches!(b.kind, BlockKind::Outport)) {
            continue;
        }
        if skip_hw && ios.iter().any(|io| io.ports.iter().flatten().any(|p| *p == b.id)) {
            continue;
        }
        let w = c.width(i);
        let st = if inputs { "U" } else { "Y" };
        // a nonvirtual bus: its values as numbers in a shadow array (see `bus_ports`)
        if let Ok(Some(vals)) = crate::codegen::port_struct(c, i) {
            let shadow = if inputs { "BI" } else { "BO" };
            for (k, (_, label, _)) in vals.iter().enumerate() {
                out.push((format!("{shadow}_{}[{k}]", b.id), format!("{}.{label}", path(&b.id))));
            }
            continue;
        }
        for k in 0..w {
            let (place, label) = if w == 1 { (format!("{name}_{st}.{}", b.id), path(&b.id)) } else { (format!("{name}_{st}.{}[{k}]", b.id), format!("{}[{}]", path(&b.id), k + 1)) };
            out.push((place, label));
        }
    }
    out
}

/// A C table of pointers to `places` and one of their names, each ending in 0.
fn tables(kind: &str, list: &[(String, String)]) -> String {
    let mut s = format!("static real_t *const {kind}[] = {{ ");
    for (p, _) in list {
        let _ = write!(s, "&{p}, ");
    }
    let _ = write!(s, "0 }};\nstatic const char *const {kind}_NAMES[] = {{ ");
    for (_, n) in list {
        let _ = write!(s, "\"{}\", ", n.replace('\\', "\\\\").replace('"', "\\\""));
    }
    // a variable, not a macro: compilers warn about `k < 0u`
    let _ = writeln!(s, "0 }};\nstatic const unsigned N_{kind} = {}u;", list.len());
    s
}

/// The inports and outports that carry a nonvirtual bus are C structs of its type; the
/// program's and library's port tables (numbers) point into a shadow array per port instead:
/// `ports_in` converts the inputs into the structs before a step (as the bus types do: whole
/// numbers truncated and held in range, NaN 0), `ports_out` the outputs out of them after it,
/// and `ports_init` starts the shadows at the initial inputs.
fn bus_ports(c: &crate::Compiled, name: &str) -> Result<String, String> {
    let (mut decl, mut init, mut ins, mut outs) = (String::new(), String::new(), String::new(), String::new());
    let mut ints = false;
    for (i, b) in c.model.blocks.iter().enumerate() {
        let Some(vals) = crate::codegen::port_struct(c, i)? else { continue };
        let id = &b.id;
        let input = matches!(b.kind, BlockKind::Inport { .. });
        let shadow = if input { "BI" } else { "BO" };
        let _ = writeln!(decl, "static real_t {shadow}_{id}[{}];  /* {}: the values of its bus, as numbers */", vals.len(), path(id));
        for (k, (field, _, dt)) in vals.iter().enumerate() {
            if input {
                let v = format!("{shadow}_{id}[{k}]");
                let conv = match dt {
                    crate::model::DataType::Double => v.clone(),
                    crate::model::DataType::Single => format!("(float){v}"),
                    crate::model::DataType::Boolean => format!("(unsigned char)({v} != 0.0)"),
                    _ => {
                        ints = true;
                        let (lo, hi) = dt.int_range().unwrap();
                        format!("({})port_int({v}, {}, {})", dt.c_type(), c_num(lo), c_num(hi))
                    }
                };
                let _ = writeln!(ins, "    {name}_U.{id}{field} = {conv};");
                let _ = writeln!(init, "    {v} = (real_t){name}_U.{id}{field};");
            } else {
                let _ = writeln!(outs, "    {shadow}_{id}[{k}] = (real_t){name}_Y.{id}{field};");
            }
        }
    }
    let mut s = decl;
    if ints {
        s += "static double port_int(double v, double lo, double hi)\n{\n    return v != v ? 0.0 : (v < lo ? lo : (v > hi ? hi : v));\n}\n";
    }
    let _ = write!(s, "static void ports_init(void)\n{{\n{init}}}\nstatic void ports_in(void)\n{{\n{ins}}}\nstatic void ports_out(void)\n{{\n{outs}}}\n");
    Ok(s)
}

pub fn project(model: &Model, name: &str, plan: &Plan, files: &mut Vec<(String, String)>) -> Result<(), String> {
    let c = crate::Compiled::new(model)?;
    let buses = bus_ports(&c, name)?;
    let head = format!("/* Generated by Numera from model \"{}\" for a {NAME}. Do not edit by hand. */\n", crate::codegen::c_comment(&model.name));
    let tuning = plan.target.tuning;
    let mut add = |f: &str, body: String| files.push((f.to_string(), body));
    add("src/main.c", head.clone() + &main_c(model, name, plan, &c).replace("@buses@", &buses));
    add("src/platform.h", head.clone() + PLATFORM_H);
    add("src/platform.c", head.clone() + PLATFORM_C);
    if tuning {
        add("src/link.h", head.clone() + LINK_H);
        add("src/link.c", head.clone() + LINK_C);
    }
    if plan.has_serial {
        let init = "/* Returns 0, or -1 after printing what is wrong. What arrived before is dropped. */\nint serial_init(const char *device);\n/* Whether a whole line has arrived and waits to be read (for --lockstep). */\nint serial_line_waiting(void);";
        add("src/serial.h", head.clone() + &SERIAL_H.replace("@init@", init));
        add("src/serial.c", head.clone() + &SERIAL_C.replace("@baud@", &plan.target.serial_baud.to_string()));
    }
    if plan.has_can {
        add("src/can.h", head.clone() + CAN_H);
        add("src/can.c", head.clone() + &can_c(plan));
    }
    add("src/user.h", head.clone() + &USER_H.replace("@name@", name).replace("#include \"board.h\"", "#include \"platform.h\""));
    add("src/user.c", USER_C.to_string());
    add(&format!("src/{name}_lib.h"), head.clone() + &LIB_H.replace("@name@", name).replace("@NAME@", &name.to_uppercase()));
    add("src/lib.c", head.clone() + &lib_c(name, &c, tuning).replace("@buses@", &buses));
    let more = when(tuning, " src/link.c src/tuning.c").to_string() + when(plan.has_serial, " src/serial.c") + when(plan.has_can, " src/can.c");
    add("CMakeLists.txt", CMAKE.replace("@more@", &more).replace("@name@", name).replace("@NAME@", &name.to_uppercase()));
    add("Makefile", MAKEFILE.replace("@more@", &more).replace("@name@", name).replace("@NAME@", &name.to_uppercase()));
    add("README.md", readme(model, name, plan, &c));
    Ok(())
}

fn main_c(model: &Model, name: &str, plan: &Plan, c: &crate::Compiled) -> String {
    let none = |_: &str| String::new();
    let none2 = |_: &str, _: &str| String::new();
    let IoCode { tables: io_tables, reads, writes, n_receive, .. } =
        io_code(model, name, plan.ios, &Access { read_pin: &none, write_pin: &none2, read_volts: &none, write_duty: &none2, read_counts: &none, read_counts_index: &none });
    let (can, serial, tuning) = (plan.has_can, plan.has_serial, plan.target.tuning);
    let inputs = elements(c, name, true, plan.ios, true);
    let outputs = elements(c, name, false, plan.ios, false);
    let options = String::new()
        + when(tuning, "        else if (strcmp(a, \"--tuning\") == 0 && i + 1 < argc) tuning_port = (unsigned)atoi(argv[++i]);\n")
        + when(serial, "        else if (strcmp(a, \"--serial\") == 0 && i + 1 < argc) serial = argv[++i];\n")
        + when(
            can,
            "        else if (strcmp(a, \"--can\") == 0 && i + 1 < argc) can = argv[++i];\n        else if (strcmp(a, \"--can-udp\") == 0 && i + 2 < argc) {\n            can = NULL;\n            can_port = (unsigned)atoi(argv[++i]);\n            can_to = argv[++i];\n        }\n",
        );
    let serial_rx = plan.ios.iter().any(|io| matches!(io.kind, BlockKind::SerialReceive { .. }));
    let can_rx = plan.ios.iter().any(|io| matches!(io.kind, BlockKind::CanReceive { .. }));
    let lock = serial_rx || can_rx;
    let ready = match (serial_rx, can_rx) {
        (true, true) => "serial_line_waiting() && can_all_waiting()",
        (true, false) => "serial_line_waiting()",
        _ => "can_all_waiting()",
    };
    let lockwait = if lock { LOCKWAIT.replace("@ready@", ready) } else { String::new() };
    let options = options + when(lock, "        else if (strcmp(a, \"--lockstep\") == 0) lockstep = 1;\n");
    let usage = String::new() + when(lock, " [--lockstep]") + when(tuning, " [--tuning PORT]") + when(serial, " [--serial DEVICE]") + when(can, " [--can INTERFACE | --can-udp PORT HOST:PORT]");
    let vars = String::new()
        + when(tuning, TUNING_VAR)
        + when(serial, "    const char *serial = SERIAL_DEVICE;\n")
        + when(can, CAN_VARS);
    let init = String::new()
        + when(tuning, "    if (tuning_port != 0u && link_init(tuning_port, any) != 0) {\n        fprintf(stderr, \"@name@: cannot receive live tuning on UDP port %u (is the program running twice?)\\n\", tuning_port);\n        return 1;\n    }\n")
        + when(serial, "    if (serial_init(serial) != 0) return 1;\n")
        + when(can, "    if (can_init(can, can_port, can_to, any) != 0) return 1;\n");
    MAIN_C
        .replace("@include@", &(String::new() + when(can, "#include \"can.h\"\n") + when(serial, "#include \"serial.h\"\n") + when(tuning, "#include \"link.h\"\n#include \"tuning.h\"\n")))
        .replace("@lockwait@", &lockwait)
        .replace("@period@", &format!("{}LL", (model.dt * 1e9).round() as i64))
        .replace("@dt@", &c_num(model.dt))
        .replace("@tables@", &io_tables)
        .replace("@ports@", &(tables("INPUTS", &inputs) + &tables("OUTPUTS", &outputs)))
        .replace("@data@", if n_receive > 0 { "    uint8_t data[64];\n" } else { "" })
        .replace("@reads@", &reads)
        .replace("@writes@", &writes)
        .replace("@vars@", &vars)
        .replace("@options@", &options)
        .replace("@usage@", &usage)
        .replace("@init@", &init)
        .replace("@tune@", when(tuning, "        tuning_receive();\n"))
        .replace("@show@", when(tuning, "        tuning_send();\n"))
        .replace("@in_port@", &INPUT_PORT.to_string())
        .replace("@out_port@", &OUTPUT_PORT.to_string())
        .replace("@tuning_port@", &TUNING_PORT.to_string())
        .replace("@can_port@", &CAN_PORT.to_string())
        .replace("@can_to@", &(CAN_PORT + 1).to_string())
        .replace("@NAME@", &name.to_uppercase())
        .replace("@name@", name)
}

const TUNING_VAR: &str = "    unsigned tuning_port = TUNING_PORT;\n";
const CAN_VARS: &str = "    const char *can = CAN_INTERFACE;\n    unsigned can_port = CAN_PORT;\n    const char *can_to = CAN_TO;\n";

/// What `ip link set … type can` needs on top of the bit rate for CAN FD.
pub(super) fn fd_link(target: &Target) -> String {
    if target.can_fd {
        format!(" dbitrate {} fd on", target.can_data_bitrate.unwrap_or(super::DATA_BITRATE))
    } else {
        String::new()
    }
}

fn can_c(plan: &Plan) -> String {
    let (mut rx, mut tx) = (String::new(), String::new());
    let (mut nrx, mut ntx) = (0, 0);
    for io in plan.ios {
        let (message, extended, bytes) = match &io.kind {
            BlockKind::CanReceive { message, extended, signals, .. } => (message, extended, message_bytes(signals)),
            BlockKind::CanTransmit { message, extended, signals, bytes, .. } => (message, extended, bytes.unwrap_or_else(|| frame_length(message_bytes(signals)))),
            _ => continue,
        };
        let flag = if *extended { " | CAN_EXTENDED" } else { "" };
        let line = format!("    {{ 0x{message:X}u{flag}, {bytes}u }},  /* {} */\n", io.id);
        if matches!(io.kind, BlockKind::CanReceive { .. }) {
            rx.push_str(&line);
            nrx += 1;
        } else {
            tx.push_str(&line);
            ntx += 1;
        }
    }
    let or_none = |t: String| if t.is_empty() { "    { 0u, 0u }\n".to_string() } else { t };
    CAN_C.replace("@fd@", if plan.target.can_fd { "1" } else { "0" }).replace("@nrx@", &format!("{nrx}u")).replace("@ntx@", &format!("{ntx}u")).replace("@rx@", &or_none(rx)).replace("@tx@", &or_none(tx))
}

fn lib_c(name: &str, c: &crate::Compiled, tuning: bool) -> String {
    let inputs = elements(c, name, true, &[], false);
    let outputs = elements(c, name, false, &[], false);
    let mut params = String::from("static const struct {\n    const char *name;\n    real_t *at;\n    double least, most;\n} PARAMETERS[] = {\n");
    let mut n = 0;
    if tuning {
        for p in tunables(&c.model) {
            for k in 0..p.values.len() {
                let (element, label) = if p.values.len() > 1 { (format!("[{k}]"), format!("[{}]", k + 1)) } else { (String::new(), String::new()) };
                let _ = writeln!(
                    params,
                    "    {{ \"{}.{}{label}\", &{name}_P.{}{element}, {}, {} }},",
                    path(&p.block),
                    p.key,
                    p.field(),
                    c_num(p.range_of(k).0),
                    c_num(p.range_of(k).1)
                );
                n += 1;
            }
        }
    }
    params += "    { 0, 0, 0.0, 0.0 }\n};\n";
    let _ = writeln!(params, "static const unsigned N_PARAMETERS = {n}u;");
    LIB_C.replace("@ports@", &(tables("INPUTS", &inputs) + &tables("OUTPUTS", &outputs))).replace("@parameters@", &params).replace("@name@", name).replace("@NAME@", &name.to_uppercase())
}

fn readme(model: &Model, name: &str, plan: &Plan, c: &crate::Compiled) -> String {
    let inputs = elements(c, name, true, plan.ios, true);
    let outputs = elements(c, name, false, plan.ios, false);
    let list = |v: &[(String, String)]| if v.is_empty() { "none".to_string() } else { v.iter().map(|(_, n)| format!("`{n}`")).collect::<Vec<_>>().join(", ") };
    let mut s = format!(
        "# {} on a desktop computer\n\nGenerated by Numera: a program that runs the model every {} s in real time on macOS, Linux or\nWindows, and a shared library with a step function.\n\n- Inputs over UDP, in this order: {}.\n- Outputs (UDP and log), in this order: {}.\n",
        model.name,
        model.dt,
        list(&inputs),
        list(&outputs)
    );
    let mut hw = String::new();
    for io in plan.ios {
        let what = match &io.kind {
            BlockKind::SerialReceive { signals, .. } => format!("serial port: receives {}", line_of(signals)),
            BlockKind::SerialTransmit { signals, .. } => format!("serial port: sends {}", line_of(signals)),
            BlockKind::CanReceive { message, .. } => format!("CAN: receives message 0x{message:X}"),
            BlockKind::CanTransmit { message, .. } => format!("CAN: sends message 0x{message:X}"),
            _ => continue,
        };
        let _ = writeln!(hw, "| {} | {what} |", io.id);
    }
    if !hw.is_empty() {
        let _ = write!(s, "\n| Block | Connection |\n|---|---|\n{hw}");
    }
    s += &README.replace("@name@", name).replace("@dt@", &model.dt.to_string());
    if plan.has_serial {
        let _ = write!(
            s,
            "\n## Serial port\n\nThe serial blocks use one port at {} bit/s, 8 data bits, no parity, 1 stop bit: `--serial /dev/cu.usbserial-…`\non macOS, `--serial /dev/ttyUSB0` on Linux (with your account in the group `dialout`), `--serial COM3` on Windows.\n{}\n",
            plan.target.serial_baud,
            super::SERIAL_README
        );
    }
    if plan.has_can {
        let _ = write!(
            s,
            "\n## CAN\n\nOn Linux `--can can0` uses a CAN interface (SocketCAN), for example a USB adapter; set its bit rate first with\n`sudo ip link set can0 up type can bitrate {}{}`, or try it on a virtual bus (`sudo modprobe vcan`,\n`sudo ip link add vcan0 type vcan`, `sudo ip link set vcan0 up`, then `--can vcan0`).\n\nOn every system the frames can travel in UDP datagrams instead, which is the default off Linux: `--can-udp PORT HOST:PORT`\nreceives on PORT and sends to HOST:PORT (default {CAN_PORT} and 127.0.0.1:{}). A datagram holds one frame in 16 bytes,\nas Linux's `struct can_frame`: the identifier as a 32-bit little-endian number (bit 31 set for a 29-bit identifier),\nthe data length, three bytes 0, and 8 data bytes.{}\n",
            plan.target.can_bitrate,
            fd_link(plan.target),
            CAN_PORT + 1,
            if plan.target.can_fd {
                "\n\nThe messages are CAN FD frames (`struct canfd_frame`, a datagram of 72 bytes: flags 0x05 in the sixth byte and\n64 data bytes); a virtual bus takes them after `sudo ip link set vcan0 mtu 72`."
            } else {
                ""
            }
        );
    }
    if plan.ios.iter().any(|io| matches!(io.kind, BlockKind::SerialReceive { .. } | BlockKind::CanReceive { .. })) {
        s += "\n## Lock-step\n\n`--lockstep` takes a step when a new line (ending in a line feed) or a new frame of every received CAN message\nhas arrived, instead of on the clock: the other side's steps then pace this program, as on a test bench\n(`numera hil`). It takes one line at a time, and stops with exit code 4 when nothing comes for 1 s (10 s\nbefore the first step).\n";
    }
    if plan.target.tuning {
        let _ = write!(s, "{}", TUNING_README.replace("@tuning_port@", &TUNING_PORT.to_string()));
    }
    s
}

const README: &str = r#"
## Build

With CMake (macOS, Linux, Windows with Visual Studio or MinGW):

```bash
cmake -B build
cmake --build build --config Release
```

Or without CMake, on macOS and Linux: `make`.

This makes the program `@name@` (`@name@.exe` on Windows) and the shared library `@name@_lib`
(`lib@name@_lib.dylib`, `lib@name@_lib.so` or `@name@_lib.dll`).

## Run

```bash
./build/@name@ --duration 10 --log run.csv
```

| Option | |
|---|---|
| `--speed X` | model seconds per second (2: twice as fast as real time) |
| `--fast` | do not wait: as fast as the computer can |
| `--duration S`, `--steps N` | stop after so many model seconds or steps (default: at Ctrl+C) |
| `--log FILE` | write the time and all outputs of every step to a CSV file |
| `--in PORT` | receive the inputs on this UDP port |
| `--out HOST:PORT` | send the time and the outputs to this UDP address |
| `--out-every N` | send every N steps (default 1) |
| `--any` | take UDP datagrams from other computers too (default: from this computer only) |
| `--quiet` | print nothing but errors |

The program asks the system to run it on time (real-time priority on Linux, which needs `sudo` or the
capability `CAP_SYS_NICE`; a time-constraint thread on macOS; a high timer resolution and priority on
Windows). A desktop system is not a hard real-time system: now and then a step can end after its period.
The program counts such *overruns* and does not hurry to catch up; when it stops it prints the number of
steps, the overruns, the latest step and the longest computing time of a step.

## Inputs and outputs over UDP

A datagram with the inputs holds the numbers as 8-byte floating-point numbers in the order above
(little-endian, as on x86 and Arm computers), or as text such as `1.5,20` (so `nc -u 127.0.0.1 PORT` works).
Inputs keep their values until the next datagram; at the start they have the inport values of the model.

A datagram with the outputs holds the time of the step and then the outputs, as 8-byte floating-point
numbers.

## Shared library

`src/@name@_lib.h` declares the step function and its companions, for C, C++, Python (`ctypes`) or any
language that can call C:

```c
@name@_lib_reset();
for (;;) {
    double t = @name@_lib_step(inputs, outputs);  /* the inputs in, the outputs of time t out */
}
```

`@name@_lib_inputs()` and `@name@_lib_outputs()` give the numbers of elements, `@name@_lib_input_name(k)`
and `@name@_lib_output_name(k)` their names, and `@name@_lib_dt()` the step (@dt@ s). With live tuning on,
`@name@_lib_parameters()`, `@name@_lib_parameter_name(k)`, `@name@_lib_get_parameter(k)` and
`@name@_lib_set_parameter(k, value)` read and change the parameters between steps. The library does
not wait: the caller decides when to step. `@name@_lib_fault()` is 0, or the code of the fault that
stopped the model (a state or output that is NaN or infinite, a singular solve, or a physical network
that could not be solved); the steps then do nothing until `@name@_lib_reset()`.

## What is in here

- `src/@name@.c`, `src/@name@.h`: the model.
- `src/main.c`: the real-time loop and its connections; `src/platform.c`: clock, waiting and UDP per system.
- `src/lib.c`: the shared library.
- `src/user.c`: **your own code**. Generating again keeps this file and replaces all others.
- `host_test/main.c`: runs the model without waiting and prints its outports.
"#;

const TUNING_README: &str = r#"
## Live tuning

The program answers Numera's live tuning on UDP port @tuning_port@ (`--tuning PORT` to change it, `--tuning 0`
to switch it off). In the diagram editor press **Live tuning** and connect to `udp://127.0.0.1:@tuning_port@`,
or run:

```bash
numera tune MODEL.nsim --port udp://127.0.0.1:@tuning_port@
```

Changed parameters last until the program ends; generate and build again to make them permanent.
"#;

/// The wait of a step in lock-step: for every receive block's message, at most 10 s for the
/// first and 1 s for the others.
const LOCKWAIT: &str = r#"        if (lockstep) {
            const int64_t since = pf_now_ns(), most_wait = steps == 0u ? 10000000000LL : 1000000000LL;
            while (!stop && !(@ready@)) {
                if (pf_now_ns() - since > most_wait) {
                    fprintf(stderr, "@name@: no message for %g s in lock-step; stopped\n", (double)most_wait * 1e-9);
                    stop = 2;
                }
                pf_sleep_until(pf_now_ns() + 50000);
            }
            if (stop) break;
        }
"#;

const MAIN_C: &str = r#"/* The model in a real-time loop, with its inputs and outputs. */
#include "@name@.h"
#include "platform.h"
#include "user.h"
@include@#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define PERIOD_NS @period@  /* @dt@ s */
#define TUNING_PORT @tuning_port@u
#define CAN_PORT @can_port@u
#define CAN_TO "127.0.0.1:@can_to@"
#define CAN_INTERFACE NULL  /* CAN frames over UDP unless --can names an interface */
#if defined(__linux__)
#define SERIAL_DEVICE "/dev/ttyUSB0"
#elif defined(_WIN32)
#define SERIAL_DEVICE "COM3"
#else
#define SERIAL_DEVICE "/dev/cu.usbserial"
#endif
static int lockstep;  /* --lockstep: a step when the messages have arrived, not on the clock */
#define SERIAL_ONE_LINE lockstep
@tables@
@buses@@ports@
uint64_t steps;     /* steps done */
uint64_t overruns;  /* steps that ended after their period */
static volatile int stop;
static int udp_in = -1, udp_out = -1;
static pf_address_t out_to;
static FILE *log_file;

static void on_stop(void)
{
    stop = 1;
}

static void read_inputs(void)
{
@data@@reads@}

static void write_outputs(void)
{
@writes@}

/* The newest inputs that arrived over UDP. */
static void receive_inputs(void)
{
    char data[2048];
    int n;
    unsigned k;
    if (udp_in < 0) return;
    while ((n = pf_udp_receive(udp_in, data, sizeof data - 1u, NULL)) >= 0) {
        if (N_INPUTS > 0u && (unsigned)n == 8u * N_INPUTS) {
            for (k = 0; k < N_INPUTS; ++k) {
                double x;
                memcpy(&x, data + 8u * k, sizeof x);
                *INPUTS[k] = (real_t)x;
            }
        } else {
            /* numbers as text, separated by commas, semicolons or white space */
            char *at = data, *end;
            data[n] = '\0';
            for (k = 0; k < N_INPUTS; ++k) {
                double x;
                while (*at == ',' || *at == ';' || *at == ' ' || *at == '\t' || *at == '\r' || *at == '\n') ++at;
                x = strtod(at, &end);
                if (end == at) break;
                *INPUTS[k] = (real_t)x;
                at = end;
            }
        }
    }
}

static void send_outputs(double t)
{
    double data[sizeof OUTPUTS / sizeof OUTPUTS[0]];  /* the time and the outputs */
    unsigned k;
    data[0] = t;
    for (k = 0; k < N_OUTPUTS; ++k) data[k + 1u] = (double)*OUTPUTS[k];
    pf_udp_send(udp_out, data, (unsigned)sizeof data, &out_to);
}

static void log_outputs(double t)
{
    unsigned k;
    fprintf(log_file, "%.17g", t);
    for (k = 0; k < N_OUTPUTS; ++k) fprintf(log_file, ",%.17g", (double)*OUTPUTS[k]);
    fputc('\n', log_file);
}

static int usage(const char *program)
{
    fprintf(stderr, "usage: %s [--speed X] [--fast] [--duration S] [--steps N] [--log FILE] [--in PORT] [--out HOST:PORT]\n"
                    "       [--out-every N] [--any] [--quiet]@usage@\n", program);
    return 2;
}

int main(int argc, char **argv)
{
    double speed = 1.0, duration = -1.0;
    uint64_t most = 0, every = 1, wait = 0;
    int fast = 0, quiet = 0, any = 0, i;
    unsigned in_port = 0;
    const char *out = NULL, *log_name = NULL;
    int64_t period, next, longest = 0, latest = 0;
@vars@    for (i = 1; i < argc; ++i) {
        const char *a = argv[i];
        if (strcmp(a, "--speed") == 0 && i + 1 < argc) speed = atof(argv[++i]);
        else if (strcmp(a, "--fast") == 0) fast = 1;
        else if (strcmp(a, "--duration") == 0 && i + 1 < argc) duration = atof(argv[++i]);
        else if (strcmp(a, "--steps") == 0 && i + 1 < argc) most = (uint64_t)strtod(argv[++i], NULL);
        else if (strcmp(a, "--log") == 0 && i + 1 < argc) log_name = argv[++i];
        else if (strcmp(a, "--in") == 0 && i + 1 < argc) in_port = (unsigned)atoi(argv[++i]);
        else if (strcmp(a, "--out") == 0 && i + 1 < argc) out = argv[++i];
        else if (strcmp(a, "--out-every") == 0 && i + 1 < argc) every = (uint64_t)strtod(argv[++i], NULL);
        else if (strcmp(a, "--any") == 0) any = 1;
        else if (strcmp(a, "--quiet") == 0) quiet = 1;
@options@        else return usage(argv[0]);
    }
    if (!(speed > 0.0) || every == 0u) return usage(argv[0]);
    if (duration >= 0.0) most = (uint64_t)floor(duration / @NAME@_DT + 0.5);
    period = (int64_t)((double)PERIOD_NS / speed);
    if (period < 1) period = 1;

    @name@_init();
    ports_init();
    if (in_port != 0u && (udp_in = pf_udp_open(in_port, any)) < 0) {
        fprintf(stderr, "@name@: cannot receive on UDP port %u (is it in use?)\n", in_port);
        return 1;
    }
    if (out != NULL && ((udp_out = pf_udp_open(0u, 0)) < 0 || pf_address(out, &out_to) != 0)) {
        fprintf(stderr, "@name@: cannot send to %s; write HOST:PORT, such as 127.0.0.1:@out_port@\n", out);
        return 1;
    }
    if (log_name != NULL) {
        unsigned k;
        log_file = fopen(log_name, "w");
        if (log_file == NULL) {
            fprintf(stderr, "@name@: cannot write %s\n", log_name);
            return 1;
        }
        fputs("t", log_file);
        for (k = 0; k < N_OUTPUTS; ++k) fprintf(log_file, ",%s", OUTPUTS_NAMES[k]);
        fputc('\n', log_file);
    }
@init@    user_init();
    pf_on_stop(on_stop);
    if (!fast && pf_real_time(period) != 0 && !quiet) {
        fprintf(stderr, "@name@: the system gives no real-time priority (see README.md); steps may be less steady\n");
    }
    if (!quiet) {
        unsigned k;
        printf("@name@: a step every %.6g s%s; Ctrl+C stops\n", (double)period * 1e-9, fast ? " of model time, without waiting" : "");
        if (udp_in >= 0) {
            printf("@name@: inputs on UDP port %u:", in_port);
            for (k = 0; k < N_INPUTS; ++k) printf(" %s", INPUTS_NAMES[k]);
            printf("\n");
        }
        fflush(stdout);
    }

    next = pf_now_ns();
    while (!stop && (most == 0u || steps < most)) {
        const int64_t began = pf_now_ns();
        const double t = (double)steps * @NAME@_DT;
        int64_t now;
@lockwait@@tune@        receive_inputs();
        if (!@name@_fault) {
            read_inputs();
            ports_in();
            user_before_step();
            @name@_step();
            user_after_step();
            ports_out();
            /* the fault state: no more steps or outputs */
            if (@name@_fault) fprintf(stderr, "@name@: fault %d at t = %g s; the model has stopped\n", @name@_fault, t);
        }
        if (!@name@_fault) {
            write_outputs();
            if (udp_out >= 0) {
                if (wait == 0u) {
                    send_outputs(t);
                    wait = every;
                }
                --wait;
            }
            if (log_file != NULL) log_outputs(t);
        }
@show@        ++steps;
        user_idle();
        now = pf_now_ns();
        if (now - began > longest) longest = now - began;
        if (fast || lockstep) continue;
        next += period;
        if (now > next) {
            ++overruns;
            if (now - next > latest) latest = now - next;
            next = now;  /* do not hurry to catch up */
        } else {
            pf_sleep_until(next);
        }
    }
    pf_end_real_time();
    if (log_file != NULL) fclose(log_file);
    if (!quiet) {
        printf("@name@: %llu steps, %llu overruns (latest %.3f ms), longest step %.3f ms\n", (unsigned long long)steps,
               (unsigned long long)overruns, (double)latest * 1e-6, (double)longest * 1e-6);
    }
    return @name@_fault ? 3 : (stop == 2 ? 4 : 0);
}
"#;

const PLATFORM_H: &str = r#"#ifndef PLATFORM_H
#define PLATFORM_H

#include <stdint.h>

/* Nanoseconds on a clock that only goes forward. */
int64_t pf_now_ns(void);
/* Returns when pf_now_ns() has reached `at`. */
void pf_sleep_until(int64_t at);
/* Asks the system to run this thread every `period` nanoseconds. Returns 0, or -1 if it refuses. */
int pf_real_time(int64_t period);
void pf_end_real_time(void);
/* Calls `handler` at Ctrl+C. */
void pf_on_stop(void (*handler)(void));

/* An IPv4 address and port, in the computer's byte order. */
typedef struct {
    uint32_t ip;
    uint16_t port;
} pf_address_t;

/* Opens a UDP socket that never waits, bound to `port` (0: any port). It takes datagrams from this
 * computer only, unless `any`. Returns its number, or -1. */
int pf_udp_open(unsigned port, int any);
/* "HOST:PORT", or "PORT" on this computer. Returns 0, or -1 if there is no such host. */
int pf_address(const char *text, pf_address_t *address);
/* Takes the next datagram: returns its size, or -1 if none waits. `from` may be NULL. */
int pf_udp_receive(int socket_number, void *data, unsigned size, pf_address_t *from);
void pf_udp_send(int socket_number, const void *data, unsigned n, const pf_address_t *to);

#endif
"#;

const PLATFORM_C: &str = r#"/* What depends on the system: clock, waiting, priority, Ctrl+C and UDP. */
#if defined(__linux__)
#define _GNU_SOURCE
#elif defined(__APPLE__)
#define _DARWIN_C_SOURCE
#elif defined(_WIN32) && !defined(_WIN32_WINNT)
#define _WIN32_WINNT 0x0601  /* Windows 7 or later */
#endif
#include "platform.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#if defined(_WIN32)
#define WIN32_LEAN_AND_MEAN
#include <winsock2.h>
#include <ws2tcpip.h>
#include <windows.h>
#include <mmsystem.h>
#ifndef CREATE_WAITABLE_TIMER_HIGH_RESOLUTION
#define CREATE_WAITABLE_TIMER_HIGH_RESOLUTION 0x00000002
#endif
typedef SOCKET socket_t;
#define NO_SOCKET INVALID_SOCKET
#else
#include <arpa/inet.h>
#include <errno.h>
#include <fcntl.h>
#include <netdb.h>
#include <netinet/in.h>
#include <signal.h>
#include <sys/socket.h>
#include <time.h>
#include <unistd.h>
typedef int socket_t;
#define NO_SOCKET (-1)
#if defined(__APPLE__)
#include <mach/mach.h>
#include <mach/mach_time.h>
#include <mach/thread_policy.h>
#else
#include <sched.h>
#include <sys/mman.h>
#endif
#endif

/* ---------------------------------------------------------------- clock and waiting */
#if defined(_WIN32)

static LARGE_INTEGER frequency;
static HANDLE timer;

int64_t pf_now_ns(void)
{
    LARGE_INTEGER now;
    if (frequency.QuadPart == 0) QueryPerformanceFrequency(&frequency);
    QueryPerformanceCounter(&now);
    return (int64_t)(now.QuadPart / frequency.QuadPart) * 1000000000LL
        + (int64_t)(now.QuadPart % frequency.QuadPart) * 1000000000LL / (int64_t)frequency.QuadPart;
}

void pf_sleep_until(int64_t at)
{
    const int64_t left = at - pf_now_ns();
    /* the timer for all but the last half millisecond, then wait actively */
    if (left > 1000000LL) {
        if (timer == NULL) timer = CreateWaitableTimerExW(NULL, NULL, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS);
        if (timer == NULL) timer = CreateWaitableTimerExW(NULL, NULL, 0, TIMER_ALL_ACCESS);
        if (timer != NULL) {
            LARGE_INTEGER due;
            due.QuadPart = -(left - 500000LL) / 100;  /* from now, in 100 ns */
            if (SetWaitableTimer(timer, &due, 0, NULL, NULL, FALSE)) WaitForSingleObject(timer, INFINITE);
        } else {
            Sleep((DWORD)((left - 1000000LL) / 1000000LL));
        }
    }
    while (pf_now_ns() < at) YieldProcessor();
}

int pf_real_time(int64_t period)
{
    (void)period;
    timeBeginPeriod(1);
    return SetPriorityClass(GetCurrentProcess(), HIGH_PRIORITY_CLASS) && SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL) ? 0 : -1;
}

void pf_end_real_time(void)
{
    timeEndPeriod(1);
}

#elif defined(__APPLE__)

static mach_timebase_info_data_t timebase;

static void know_timebase(void)
{
    if (timebase.denom == 0) mach_timebase_info(&timebase);
}

static uint64_t to_ticks(uint64_t ns)
{
    know_timebase();
    return ns / timebase.numer * timebase.denom + ns % timebase.numer * timebase.denom / timebase.numer;
}

int64_t pf_now_ns(void)
{
    const uint64_t t = mach_absolute_time();
    know_timebase();
    return (int64_t)(t / timebase.denom * timebase.numer + t % timebase.denom * timebase.numer / timebase.denom);
}

void pf_sleep_until(int64_t at)
{
    if (at > pf_now_ns()) mach_wait_until(to_ticks((uint64_t)at));
}

int pf_real_time(int64_t period)
{
    thread_time_constraint_policy_data_t p;
    int64_t computation = period / 2;
    if (period > 50000000LL) return 0;  /* slow enough without */
    if (computation < 50000LL) computation = 50000LL;
    if (computation > period) computation = period;
    p.period = (uint32_t)to_ticks((uint64_t)period);
    p.computation = (uint32_t)to_ticks((uint64_t)computation);
    p.constraint = (uint32_t)to_ticks((uint64_t)period);
    p.preemptible = 1;
    return thread_policy_set(mach_thread_self(), THREAD_TIME_CONSTRAINT_POLICY, (thread_policy_t)&p,
                             THREAD_TIME_CONSTRAINT_POLICY_COUNT) == KERN_SUCCESS ? 0 : -1;
}

void pf_end_real_time(void) { }

#else

int64_t pf_now_ns(void)
{
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return (int64_t)t.tv_sec * 1000000000LL + t.tv_nsec;
}

void pf_sleep_until(int64_t at)
{
    struct timespec t;
    t.tv_sec = (time_t)(at / 1000000000LL);
    t.tv_nsec = (long)(at % 1000000000LL);
    while (clock_nanosleep(CLOCK_MONOTONIC, TIMER_ABSTIME, &t, NULL) == EINTR) { }
}

int pf_real_time(int64_t period)
{
    struct sched_param p;
    (void)period;
    memset(&p, 0, sizeof p);
    p.sched_priority = 50;
    if (sched_setscheduler(0, SCHED_FIFO, &p) != 0) return -1;
    (void)mlockall(MCL_CURRENT | MCL_FUTURE);
    return 0;
}

void pf_end_real_time(void) { }

#endif

/* ---------------------------------------------------------------- Ctrl+C */
static void (*stopping)(void);

#if defined(_WIN32)
static BOOL WINAPI console(DWORD event)
{
    (void)event;
    if (stopping != NULL) stopping();
    return TRUE;
}

void pf_on_stop(void (*handler)(void))
{
    stopping = handler;
    SetConsoleCtrlHandler(console, TRUE);
}
#else
static void caught(int signal_number)
{
    (void)signal_number;
    if (stopping != NULL) stopping();
}

void pf_on_stop(void (*handler)(void))
{
    stopping = handler;
    signal(SIGINT, caught);
    signal(SIGTERM, caught);
}
#endif

/* ---------------------------------------------------------------- UDP */
#define SOCKETS 8
static socket_t sockets[SOCKETS];
static int n_sockets;

int pf_udp_open(unsigned port, int any)
{
    struct sockaddr_in a;
    socket_t s;
#if defined(_WIN32)
    static int started;
    WSADATA w;
    u_long on = 1;
    if (!started && WSAStartup(MAKEWORD(2, 2), &w) != 0) return -1;
    started = 1;
#endif
    if (n_sockets == SOCKETS) return -1;
    s = socket(AF_INET, SOCK_DGRAM, IPPROTO_UDP);
    if (s == NO_SOCKET) return -1;
#if defined(_WIN32)
    if (ioctlsocket(s, FIONBIO, &on) != 0) {
        closesocket(s);
        return -1;
    }
#else
    if (fcntl(s, F_SETFL, fcntl(s, F_GETFL) | O_NONBLOCK) != 0) {
        close(s);
        return -1;
    }
#endif
    memset(&a, 0, sizeof a);
    a.sin_family = AF_INET;
    a.sin_addr.s_addr = htonl(any ? INADDR_ANY : INADDR_LOOPBACK);
    a.sin_port = htons((unsigned short)port);
    if (port != 0u && bind(s, (const struct sockaddr *)&a, sizeof a) != 0) {
#if defined(_WIN32)
        closesocket(s);
#else
        close(s);
#endif
        return -1;
    }
    sockets[n_sockets] = s;
    return n_sockets++;
}

int pf_address(const char *text, pf_address_t *address)
{
    char host[256];
    const char *colon = strrchr(text, ':');
    struct addrinfo hints, *found = NULL;
    long port;
    size_t n = colon == NULL ? 0u : (size_t)(colon - text);
    if (n >= sizeof host) return -1;
    memcpy(host, text, n);
    host[n] = '\0';
    port = strtol(colon == NULL ? text : colon + 1, NULL, 10);
    if (port <= 0 || port > 65535) return -1;
    if (n == 0u) strcpy(host, "127.0.0.1");
    memset(&hints, 0, sizeof hints);
    hints.ai_family = AF_INET;
    hints.ai_socktype = SOCK_DGRAM;
    if (getaddrinfo(host, NULL, &hints, &found) != 0 || found == NULL) return -1;
    address->ip = ntohl(((const struct sockaddr_in *)(const void *)found->ai_addr)->sin_addr.s_addr);
    address->port = (uint16_t)port;
    freeaddrinfo(found);
    return 0;
}

int pf_udp_receive(int socket_number, void *data, unsigned size, pf_address_t *from)
{
    struct sockaddr_in a;
    if (socket_number < 0 || socket_number >= n_sockets) return -1;
    for (;;) {
#if defined(_WIN32)
        int length = (int)sizeof a;
        const int n = recvfrom(sockets[socket_number], (char *)data, (int)size, 0, (struct sockaddr *)&a, &length);
        /* an earlier datagram found nobody: Windows reports it here */
        if (n < 0 && WSAGetLastError() == WSAECONNRESET) continue;
#else
        socklen_t length = (socklen_t)sizeof a;
        const int n = (int)recvfrom(sockets[socket_number], data, size, 0, (struct sockaddr *)&a, &length);
        if (n < 0 && errno == EINTR) continue;
#endif
        if (n < 0) return -1;
        if (from != NULL) {
            from->ip = ntohl(a.sin_addr.s_addr);
            from->port = ntohs(a.sin_port);
        }
        return n;
    }
}

void pf_udp_send(int socket_number, const void *data, unsigned n, const pf_address_t *to)
{
    struct sockaddr_in a;
    if (socket_number < 0 || socket_number >= n_sockets) return;
    memset(&a, 0, sizeof a);
    a.sin_family = AF_INET;
    a.sin_addr.s_addr = htonl(to->ip);
    a.sin_port = htons(to->port);
#if defined(_WIN32)
    (void)sendto(sockets[socket_number], (const char *)data, (int)n, 0, (const struct sockaddr *)&a, (int)sizeof a);
#else
    (void)sendto(sockets[socket_number], data, n, 0, (const struct sockaddr *)&a, sizeof a);
#endif
}
"#;

const LINK_H: &str = r#"#ifndef LINK_H
#define LINK_H

#include <stdint.h>

/* Live tuning over UDP: answers go to the computer that spoke last. Returns 0, or -1. */
int link_init(unsigned port, int any);
/* The next character that arrived, or -1 if there is none. */
int link_read(void);
void link_write(const char *text, unsigned n);

#endif
"#;

const LINK_C: &str = r#"/* Live tuning over UDP: the characters of the datagrams, as if from a serial port. */
#include "link.h"
#include "platform.h"

static int socket_number = -1;
static pf_address_t peer;
static int have_peer;
static unsigned char got[1500];
static int used, have;

int link_init(unsigned port, int any)
{
    socket_number = pf_udp_open(port, any);
    return socket_number < 0 ? -1 : 0;
}

int link_read(void)
{
    if (socket_number < 0) return -1;
    if (used >= have) {
        pf_address_t from;
        const int n = pf_udp_receive(socket_number, got, sizeof got, &from);
        if (n <= 0) return -1;
        peer = from;
        have_peer = 1;
        have = n;
        used = 0;
    }
    return got[used++];
}

void link_write(const char *text, unsigned n)
{
    if (socket_number >= 0 && have_peer) pf_udp_send(socket_number, text, n, &peer);
}
"#;

const SERIAL_C: &str = r#"/* The serial port: @baud@ bit/s, 8 data bits, no parity, 1 stop bit. */
#if defined(__linux__)
#define _GNU_SOURCE
#elif defined(__APPLE__)
#define _DARWIN_C_SOURCE
#endif
#include "serial.h"
#include <stdio.h>
#include <string.h>

volatile uint32_t serial_lost;

/* An empty line first: the other side skips what comes before its first line end, which
 * could be the rest of a line, so this program's first line arrives whole. */
static int started(void)
{
    serial_write("\n", 1u);
    return 0;
}

#if defined(_WIN32)
#define WIN32_LEAN_AND_MEAN
#include <windows.h>

static HANDLE port = INVALID_HANDLE_VALUE;

int serial_init(const char *device)
{
    char path[64];
    DCB dcb;
    COMMTIMEOUTS timeouts;
    snprintf(path, sizeof path, "\\\\.\\%s", device);
    port = CreateFileA(path, GENERIC_READ | GENERIC_WRITE, 0, NULL, OPEN_EXISTING, 0, NULL);
    if (port != INVALID_HANDLE_VALUE) {
        memset(&dcb, 0, sizeof dcb);
        dcb.DCBlength = sizeof dcb;
        memset(&timeouts, 0, sizeof timeouts);
        timeouts.ReadIntervalTimeout = MAXDWORD;  /* reads return at once */
        timeouts.WriteTotalTimeoutConstant = 2;
        if (GetCommState(port, &dcb)) {
            dcb.BaudRate = @baud@;
            dcb.ByteSize = 8;
            dcb.Parity = NOPARITY;
            dcb.StopBits = ONESTOPBIT;
            dcb.fBinary = TRUE;
            dcb.fParity = FALSE;
            dcb.fOutxCtsFlow = FALSE;
            dcb.fOutxDsrFlow = FALSE;
            dcb.fOutX = FALSE;
            dcb.fInX = FALSE;
            dcb.fDtrControl = DTR_CONTROL_ENABLE;
            dcb.fRtsControl = RTS_CONTROL_ENABLE;
            if (SetCommState(port, &dcb) && SetCommTimeouts(port, &timeouts) && PurgeComm(port, PURGE_RXCLEAR)) return started();
        }
    }
    fprintf(stderr, "serial port %s: cannot use it (error %lu; see README.md)\n", device, (unsigned long)GetLastError());
    return -1;
}

static size_t take(unsigned char *to, size_t most)
{
    DWORD n = 0;
    return ReadFile(port, to, (DWORD)most, &n, NULL) ? (size_t)n : 0u;
}

void serial_write(const char *text, unsigned n)
{
    DWORD sent = 0;
    if (!WriteFile(port, text, n, &sent, NULL) || sent != n) ++serial_lost;
}

#else
#include <errno.h>
#include <fcntl.h>
#include <sys/ioctl.h>
#include <termios.h>
#include <unistd.h>
#if defined(__APPLE__) && !defined(IOSSIOSPEED)
#define IOSSIOSPEED _IOW('T', 2, speed_t)
#endif

static int fd = -1;

int serial_init(const char *device)
{
    struct termios t;
    fd = open(device, O_RDWR | O_NOCTTY | O_NONBLOCK);
    if (fd >= 0 && tcgetattr(fd, &t) == 0) {
        cfmakeraw(&t);
        t.c_cflag |= CLOCAL | CREAD;
#if defined(__APPLE__)
        {
            /* any speed: set after the other settings (a pseudo-terminal has none to set) */
            speed_t speed = @baud@;
            if (tcsetattr(fd, TCSANOW, &t) == 0 && (ioctl(fd, IOSSIOSPEED, &speed) == 0 || errno == ENOTTY) && tcflush(fd, TCIFLUSH) == 0) return started();
        }
#else
        if (cfsetispeed(&t, B@baud@) == 0 && cfsetospeed(&t, B@baud@) == 0 && tcsetattr(fd, TCSANOW, &t) == 0 && tcflush(fd, TCIFLUSH) == 0) return started();
#endif
    }
    fprintf(stderr, "serial port %s: %s (see README.md)\n", device, strerror(errno));
    return -1;
}

static size_t take(unsigned char *to, size_t most)
{
    const ssize_t n = read(fd, to, most);
    return n > 0 ? (size_t)n : 0u;
}

void serial_write(const char *text, unsigned n)
{
    static char rest[512];  /* what the system did not take yet */
    static size_t waiting;
    ssize_t sent;
    if (waiting > 0) {
        sent = write(fd, rest, waiting);
        if (sent > 0) {
            waiting -= (size_t)sent;
            memmove(rest, rest + sent, waiting);
        }
    }
    if (waiting > 0 || n > sizeof rest) {
        ++serial_lost;
        return;
    }
    sent = write(fd, text, n);
    if (sent < 0) sent = 0;
    waiting = n - (size_t)sent;
    memcpy(rest, text + sent, waiting);
}
#endif

/* What arrived and is not read yet: buffer[next] to buffer[have - 1]. */
static unsigned char buffer[1024];
static size_t have, next;

static void fill(void)
{
    if (next == have) {
        next = have = 0;
    } else if (have == sizeof buffer && next > 0) {
        memmove(buffer, buffer + next, have - next);
        have -= next;
        next = 0;
    }
    if (have < sizeof buffer) have += take(buffer + have, sizeof buffer - have);
}

int serial_read(void)
{
    if (next >= have) fill();
    return next < have ? buffer[next++] : -1;
}

int serial_line_waiting(void)
{
    fill();
    return memchr(buffer + next, '\n', have - next) != NULL;
}
"#;

const CAN_H: &str = r#"#ifndef CAN_H
#define CAN_H

#include <stdint.h>

#define CAN_EXTENDED 0x80000000u  /* a 29-bit identifier */

/* A CAN interface of Linux (SocketCAN), or with `interface` NULL frames in UDP datagrams: received
 * on `port` and sent to `address`. Returns 0, or -1 after printing what is wrong. */
int can_init(const char *interface, unsigned port, const char *address, int any);
/* Copies the data of receive message k and returns 1 if it arrived since the last call. */
int can_receive(uint32_t k, uint8_t *data);
/* Whether a new frame of every received message waits to be read (for --lockstep). */
int can_all_waiting(void);
/* Sends transmit message k. */
void can_send(uint32_t k, const uint8_t *data);

extern volatile uint32_t can_lost;  /* messages that could not be sent */

#endif
"#;

const CAN_C: &str = r#"/* CAN: SocketCAN on Linux, or frames in UDP datagrams. */
#if defined(__linux__)
#define _GNU_SOURCE
#endif
#include "can.h"
#include "platform.h"
#include <stdio.h>
#include <string.h>
#if defined(__linux__)
#include <errno.h>
#include <linux/can.h>
#include <linux/can/raw.h>
#include <net/if.h>
#include <sys/socket.h>
#include <unistd.h>
#ifndef CANFD_FDF
#define CANFD_FDF 0x04  /* headers before Linux 6.0 */
#endif
#endif

#define FD @fd@  /* CAN FD: frames of up to 64 bytes */
#define CAN_FD_FLAGS 0x05u  /* in a datagram: CANFD_BRS | CANFD_FDF of Linux */
#define NRX @nrx@
#define NTX @ntx@

typedef struct {
    uint32_t id, bytes;
} message_t;

static const message_t RX[] = {
@rx@};
static const message_t TX[] = {
@tx@};
static struct {
    uint8_t data[64];
    int waiting;
} received[NRX + 1u];
static int udp = -1;
static pf_address_t to;
#if defined(__linux__)
static int fd = -1;
#endif
volatile uint32_t can_lost;

int can_init(const char *interface, unsigned port, const char *address, int any)
{
    if (interface != NULL) {
#if defined(__linux__)
        struct sockaddr_can a;
        struct can_filter filters[NRX + 1u];
        uint32_t k;
        memset(filters, 0, sizeof filters);
        for (k = 0; k != NRX; ++k) {
            const int extended = (RX[k].id & CAN_EXTENDED) != 0u;
            filters[k].can_id = (RX[k].id & ~CAN_EXTENDED) | (extended ? CAN_EFF_FLAG : 0u);
            filters[k].can_mask = CAN_EFF_FLAG | CAN_RTR_FLAG | (extended ? CAN_EFF_MASK : CAN_SFF_MASK);
        }
        memset(&a, 0, sizeof a);
        a.can_family = AF_CAN;
        a.can_ifindex = (int)if_nametoindex(interface);
        const int on = 1;
        fd = socket(PF_CAN, SOCK_RAW | SOCK_NONBLOCK | SOCK_CLOEXEC, CAN_RAW);
        if (fd < 0 || a.can_ifindex == 0 || setsockopt(fd, SOL_CAN_RAW, CAN_RAW_FILTER, filters, (socklen_t)(NRX * sizeof filters[0])) != 0
            || (FD && setsockopt(fd, SOL_CAN_RAW, CAN_RAW_FD_FRAMES, &on, sizeof on) != 0)
            || bind(fd, (const struct sockaddr *)&a, sizeof a) != 0) {
            fprintf(stderr, "CAN interface %s: %s (see README.md)\n", interface, strerror(errno));
            return -1;
        }
        return 0;
#else
        fprintf(stderr, "CAN interface %s: only Linux has CAN interfaces; use --can-udp (see README.md)\n", interface);
        return -1;
#endif
    }
    udp = pf_udp_open(port, any);
    if (udp < 0 || pf_address(address, &to) != 0) {
        fprintf(stderr, "CAN over UDP from port %u to %s is not possible (see README.md)\n", port, address);
        return -1;
    }
    return 0;
}

static void take(uint32_t id, unsigned length, const uint8_t *data)
{
    uint32_t j;
    for (j = 0; j != NRX; ++j) {
        if (RX[j].id == id && length >= RX[j].bytes) {
            memset(received[j].data, 0, sizeof received[j].data);
            memcpy(received[j].data, data, length <= 64u ? length : 64u);
            received[j].waiting = 1;
        }
    }
}

/* Takes the frames that arrived. */
static void drain(void)
{
#if defined(__linux__)
    if (fd >= 0) {
        struct canfd_frame f;  /* a classic frame has the same layout up to its 8 bytes */
        ssize_t n;
        while ((n = read(fd, &f, sizeof f)) == (ssize_t)CAN_MTU || n == (ssize_t)CANFD_MTU) {
            const uint32_t id = (f.can_id & CAN_EFF_FLAG) ? (f.can_id & CAN_EFF_MASK) | CAN_EXTENDED : f.can_id & CAN_SFF_MASK;
            if (!(f.can_id & CAN_RTR_FLAG)) take(id, f.len, f.data);
        }
    } else
#endif
    {
        uint8_t frame[72];
        int n;
        while ((n = pf_udp_receive(udp, frame, sizeof frame, NULL)) >= 0) {
            if (n == 16 || n == 72) {
                const uint32_t id = (uint32_t)frame[0] | (uint32_t)frame[1] << 8 | (uint32_t)frame[2] << 16 | (uint32_t)frame[3] << 24;
                take((id & CAN_EXTENDED) != 0u ? id & 0x9FFFFFFFu : id & 0x7FFu, (unsigned)frame[4] <= (unsigned)n - 8u ? (unsigned)frame[4] : (unsigned)n - 8u, frame + 8);
            }
        }
    }
}

int can_all_waiting(void)
{
    uint32_t j;
    drain();
    for (j = 0; j != NRX; ++j) {
        if (!received[j].waiting) return 0;
    }
    return 1;
}

int can_receive(uint32_t k, uint8_t *data)
{
    int was;
    drain();
    was = received[k].waiting;
    received[k].waiting = 0;
    memcpy(data, received[k].data, 64);
    return was;
}

void can_send(uint32_t k, const uint8_t *data)
{
#if defined(__linux__)
    if (fd >= 0) {
        struct canfd_frame f;
        const size_t size = FD ? CANFD_MTU : CAN_MTU;
        memset(&f, 0, sizeof f);
        f.can_id = (TX[k].id & CAN_EXTENDED) != 0u ? (TX[k].id & CAN_EFF_MASK) | CAN_EFF_FLAG : TX[k].id;
        f.len = (uint8_t)TX[k].bytes;
        f.flags = FD ? CANFD_BRS | CANFD_FDF : 0u;  /* the data at the faster bit rate */
        memcpy(f.data, data, TX[k].bytes);
        if (write(fd, &f, size) != (ssize_t)size) ++can_lost;
        return;
    }
#endif
    {
        uint8_t frame[8 + (FD ? 64 : 8)];
        const uint32_t id = TX[k].id;
        memset(frame, 0, sizeof frame);
        frame[0] = (uint8_t)id;
        frame[1] = (uint8_t)(id >> 8);
        frame[2] = (uint8_t)(id >> 16);
        frame[3] = (uint8_t)(id >> 24);
        frame[4] = (uint8_t)TX[k].bytes;
        frame[5] = FD ? CAN_FD_FLAGS : 0u;
        memcpy(frame + 8, data, TX[k].bytes);
        pf_udp_send(udp, frame, sizeof frame, &to);
    }
}
"#;

const LIB_H: &str = r#"/* The model as a shared library: a step function and its companions. */
#ifndef @NAME@_LIB_H
#define @NAME@_LIB_H

#if defined(_WIN32)
#if defined(@NAME@_LIB_EXPORTS)
#define @NAME@_API __declspec(dllexport)
#else
#define @NAME@_API __declspec(dllimport)
#endif
#else
#define @NAME@_API __attribute__((visibility("default")))
#endif

#ifdef __cplusplus
extern "C" {
#endif

/* The step in seconds. */
@NAME@_API double @name@_lib_dt(void);
/* The elements of all inports and outports, and their names (k from 0). */
@NAME@_API unsigned @name@_lib_inputs(void);
@NAME@_API unsigned @name@_lib_outputs(void);
@NAME@_API const char *@name@_lib_input_name(unsigned k);
@NAME@_API const char *@name@_lib_output_name(unsigned k);
/* Back to the start: states, time and the inports' values of the model. */
@NAME@_API void @name@_lib_reset(void);
/* One step: takes the inputs (NULL: keep them), gives the outputs (NULL: none) and returns their
 * time. The next step's outputs are one step later. */
@NAME@_API double @name@_lib_step(const double *inputs, double *outputs);
/* 0, or the fault code that stopped the model (see @NAME@_FAULT_* in @name@.h); reset clears it. */
@NAME@_API int @name@_lib_fault(void);
/* The parameters, with live tuning on (0 without). Setting returns 0, or -1 for a value that
 * the block cannot work with. */
@NAME@_API unsigned @name@_lib_parameters(void);
@NAME@_API const char *@name@_lib_parameter_name(unsigned k);
@NAME@_API double @name@_lib_get_parameter(unsigned k);
@NAME@_API int @name@_lib_set_parameter(unsigned k, double value);

#ifdef __cplusplus
}
#endif

#endif
"#;

const LIB_C: &str = r#"/* The shared library: the model behind a step function. */
#include "@name@_lib.h"
#include "@name@.h"
#include <math.h>
#include <stddef.h>

@buses@@ports@
@parameters@
static unsigned long long done;  /* steps since the reset */
static int ready;

double @name@_lib_dt(void) { return @NAME@_DT; }
unsigned @name@_lib_inputs(void) { return N_INPUTS; }
int @name@_lib_fault(void) { return @name@_fault; }
unsigned @name@_lib_outputs(void) { return N_OUTPUTS; }
const char *@name@_lib_input_name(unsigned k) { return k < N_INPUTS ? INPUTS_NAMES[k] : NULL; }
const char *@name@_lib_output_name(unsigned k) { return k < N_OUTPUTS ? OUTPUTS_NAMES[k] : NULL; }

void @name@_lib_reset(void)
{
    @name@_init();
    ports_init();
    done = 0;
    ready = 1;
}

double @name@_lib_step(const double *inputs, double *outputs)
{
    unsigned k;
    const double t = (double)done * @NAME@_DT;
    if (!ready) @name@_lib_reset();
    if (inputs != NULL) {
        for (k = 0; k < N_INPUTS; ++k) *INPUTS[k] = (real_t)inputs[k];
    }
    ports_in();
    @name@_step();
    ports_out();
    if (outputs != NULL) {
        for (k = 0; k < N_OUTPUTS; ++k) outputs[k] = (double)*OUTPUTS[k];
    }
    ++done;
    return t;
}

unsigned @name@_lib_parameters(void) { return N_PARAMETERS; }
const char *@name@_lib_parameter_name(unsigned k) { return k < N_PARAMETERS ? PARAMETERS[k].name : NULL; }
double @name@_lib_get_parameter(unsigned k) { return k < N_PARAMETERS ? (double)*PARAMETERS[k].at : NAN; }

int @name@_lib_set_parameter(unsigned k, double value)
{
    real_t v;
    if (k >= N_PARAMETERS || !isfinite(value)) return -1;
    v = (real_t)value;
    if (!isfinite((double)v) || (double)v < PARAMETERS[k].least || (double)v > PARAMETERS[k].most) return -1;
    *PARAMETERS[k].at = v;
#ifdef @NAME@_PARAMS_CHANGED
    @NAME@_PARAMS_CHANGED();
#endif
    return 0;
}
"#;

const CMAKE: &str = r#"# Generated by Numera. See README.md.
cmake_minimum_required(VERSION 3.16)
if(NOT CMAKE_BUILD_TYPE AND NOT CMAKE_CONFIGURATION_TYPES)
  set(CMAKE_BUILD_TYPE Release)
endif()
project(@name@ C)
set(CMAKE_C_STANDARD 99)
set(CMAKE_C_STANDARD_REQUIRED ON)

# your own files: src/user*.c
file(GLOB USER_SOURCES CONFIGURE_DEPENDS src/user*.c)
add_executable(@name@ src/main.c src/platform.c src/@name@.c@more@ ${USER_SOURCES})

# the shared library with the step function
add_library(@name@_lib SHARED src/lib.c src/@name@.c)
target_compile_definitions(@name@_lib PRIVATE @NAME@_LIB_EXPORTS)
set_target_properties(@name@_lib PROPERTIES C_VISIBILITY_PRESET hidden)

if(MSVC)
  target_compile_options(@name@ PRIVATE /W3)
  target_compile_options(@name@_lib PRIVATE /W3)
  target_compile_definitions(@name@ PRIVATE _CRT_SECURE_NO_WARNINGS)
else()
  target_compile_options(@name@ PRIVATE -Wall -Wextra)
  target_compile_options(@name@_lib PRIVATE -Wall -Wextra)
  target_link_libraries(@name@ PRIVATE m)
  target_link_libraries(@name@_lib PRIVATE m)
endif()
if(WIN32)
  target_link_libraries(@name@ PRIVATE ws2_32 winmm)
endif()
"#;

const MAKEFILE: &str = r#"# Generated by Numera: builds without CMake on macOS and Linux. See README.md.
CC ?= cc
CFLAGS ?= -O2 -g -Wall -Wextra
CFLAGS += -std=c99
SOURCES = src/main.c src/platform.c src/@name@.c@more@ $(wildcard src/user*.c)
ifeq ($(shell uname -s),Darwin)
LIBRARY = lib@name@_lib.dylib
SHARED = -dynamiclib -install_name @rpath/$(LIBRARY)
else
LIBRARY = lib@name@_lib.so
SHARED = -shared
endif

all: @name@ $(LIBRARY)

@name@: $(SOURCES) src/*.h
	$(CC) $(CFLAGS) -o $@ $(SOURCES) -lm

$(LIBRARY): src/lib.c src/@name@.c src/@name@.h src/@name@_lib.h
	$(CC) $(CFLAGS) -fPIC -fvisibility=hidden $(SHARED) -D@NAME@_LIB_EXPORTS -o $@ src/lib.c src/@name@.c -lm

clean:
	rm -f @name@ $(LIBRARY)

.PHONY: all clean
"#;
