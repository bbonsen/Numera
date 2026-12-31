//! Raspberry Pi: a Linux program with a real-time loop. It talks to the kernel's own
//! interfaces (GPIO character device, PWM in sysfs, SocketCAN), so it needs no libraries.

use super::{check_bus, check_can, check_serial, tuning_baud, tuning_port, SerialUse, frame_length, io_code, line_of, message_bytes, Access, BoardInfo, Io, IoCode, BusUse, BUS_H, SERIAL_H, USER_C, USER_H};
use crate::codegen::c_num;
use crate::model::{BlockKind, Model, Pull, Target};
use std::collections::HashMap;
use std::fmt::Write;

pub const ID: &str = "raspberry_pi_4";
const NAME: &str = "Raspberry Pi 4";

/// Hardware PWM: (pin, channel, `func` of the device tree overlay).
const PWM_PINS: &[(u8, u8, u8)] = &[(12, 0, 4), (13, 1, 4), (18, 0, 2), (19, 1, 2)];
/// GPIO0 and GPIO1 belong to the identification chip of add-on boards.
const PINS: std::ops::RangeInclusive<u8> = 2..=27;

fn label(pin: u8) -> &'static str {
    match pin {
        2 | 3 => "I²C",
        7..=11 => "SPI, also used by CAN add-on boards",
        14 | 15 => "serial port",
        25 => "interrupt of many CAN add-on boards",
        _ => "",
    }
}

pub fn info() -> BoardInfo {
    let pins = PINS
        .map(|n| {
            let mut can = vec!["digital", "encoder"];
            if PWM_PINS.iter().any(|p| p.0 == n) {
                can.push("pwm");
            }
            (format!("GPIO{n}"), can, label(n))
        })
        .collect();
    BoardInfo { id: ID, name: NAME, chip: "Linux", pins, can_pins: &[], serial_pins: &[], i2c_pins: &[], spi_pins: &[], single: false }
}

pub struct Plan<'a> {
    target: &'a Target,
    ios: &'a [Io],
    pins: HashMap<&'a str, u8>,
    /// Pin B of each encoder.
    pins_b: HashMap<&'a str, u8>,
    /// The index pin of each encoder that has one.
    pins_z: HashMap<&'a str, u8>,
    /// Number of each digital input, digital output, PWM output and encoder in its C table.
    index: HashMap<&'a str, usize>,
    has_can: bool,
    has_serial: bool,
    /// What the serial ports are for; with both, live tuning has a device of its own.
    pub(super) serial_use: SerialUse,
    bus: BusUse<'a>,
}

impl<'a> Plan<'a> {
    pub fn new(model: &'a Model, ios: &'a [Io]) -> Result<Plan<'a>, String> {
        let target = model.target.as_ref().ok_or("the model has no target board")?;
        let mut errors = Vec::new();
        if !(1e-4..=1.0).contains(&model.dt) {
            errors.push(format!("dt = {} s: the sample time on the {NAME} must be 100 µs to 1 s", model.dt));
        }
        let (has_can, _) = check_can(model, ios, &mut errors);
        let serial_use = check_serial(model, ios, &mut errors);
        let has_serial = serial_use.any();
        let bus = check_bus(model, ios, &|f| f, &mut errors);
        let (mut pins, mut pins_b, mut pins_z, mut index) = (HashMap::new(), HashMap::new(), HashMap::new(), HashMap::new());
        let mut used: HashMap<u8, &str> = HashMap::new();
        if has_serial {
            used.extend([(14, "the serial port"), (15, "the serial port")]);
        }
        if bus.i2c {
            used.extend([(2, "I²C"), (3, "I²C")]);
        }
        if !bus.spi.is_empty() {
            used.extend([(9, "SPI"), (10, "SPI"), (11, "SPI")]);
        }
        for d in &bus.spi {
            match d.cs {
                "GPIO8" if has_can => errors.push(format!("{}: the CAN add-on board uses SPI chip select GPIO8 (CE0); use GPIO7", d.id)),
                "GPIO8" | "GPIO7" => {
                    let n = if d.cs == "GPIO8" { 8 } else { 7 };
                    if let Some(other) = used.insert(n, d.id) {
                        errors.push(format!("pin {} is used by both {other} and {}", d.cs, d.id));
                    }
                }
                _ => errors.push(format!("{}: on the {NAME} the chip select is GPIO8 (CE0) or GPIO7 (CE1)", d.id)),
            }
            if d.frequency > 32e6 {
                errors.push(format!("{}: the SPI clock on the {NAME} is at most 32 MHz", d.id));
            }
        }
        let mut channels: HashMap<u8, &str> = HashMap::new();
        let mut counts = [0usize; 4];
        for io in ios {
            let id = io.id.as_str();
            let (pin, kind) = match &io.kind {
                BlockKind::DigitalIn { pin, .. } => (pin, 0),
                BlockKind::DigitalOut { pin, .. } => (pin, 1),
                BlockKind::PwmOut { pin, .. } => (pin, 2),
                BlockKind::Encoder { pin, .. } => (pin, 3),
                BlockKind::AnalogIn { .. } => {
                    errors.push(format!("{id}: the {NAME} cannot measure voltages; send them over CAN from another board, for example"));
                    continue;
                }
                _ => continue,
            };
            let mut claim = |pin: &str| -> Option<u8> {
                let n = pin.strip_prefix("GPIO").and_then(|n| n.parse::<u8>().ok()).filter(|n| format!("GPIO{n}") == *pin);
                let Some(n) = n else {
                    errors.push(format!("{id}: `{pin}` is not a pin name such as GPIO17"));
                    return None;
                };
                if !PINS.contains(&n) {
                    errors.push(format!("{id}: pin {pin} is not available on the {NAME}"));
                    return None;
                }
                if let Some(other) = used.insert(n, id) {
                    errors.push(format!("pin {pin} is used by both {other} and {id}"));
                }
                Some(n)
            };
            let n = claim(pin);
            if let BlockKind::Encoder { pin_b, index: z, .. } = &io.kind {
                pins_b.extend(claim(pin_b).map(|b| (id, b)));
                if let Some(z) = z {
                    pins_z.extend(claim(z).map(|z| (id, z)));
                }
            }
            let Some(n) = n else { continue };
            if let BlockKind::PwmOut { frequency, .. } = &io.kind {
                match PWM_PINS.iter().find(|p| p.0 == n) {
                    None => errors.push(format!("{id}: pin {pin} has no PWM; use GPIO12, GPIO13, GPIO18 or GPIO19")),
                    Some(p) => {
                        if let Some(other) = channels.insert(p.1, id) {
                            errors.push(format!("{other} and {id} use the same PWM channel; combine GPIO12 or GPIO18 with GPIO13 or GPIO19"));
                        }
                    }
                }
                if !(1.0..=1e5).contains(frequency) {
                    errors.push(format!("{id}: the PWM frequency must be 1 Hz to 100 kHz"));
                }
            }
            pins.insert(id, n);
            index.insert(id, counts[kind]);
            counts[kind] += 1;
        }
        if errors.is_empty() { Ok(Plan { target, ios, pins, pins_b, pins_z, index, has_can, has_serial, serial_use, bus }) } else { Err(errors.join("\n")) }
    }
}

pub fn project(model: &Model, name: &str, plan: &Plan, files: &mut Vec<(String, String)>) {
    let head = format!("/* Generated by Numera from model \"{}\" for the {NAME}. Do not edit by hand. */\n", crate::codegen::c_comment(&model.name));
    let mut add = |f: &str, body: String| files.push((f.to_string(), body));
    add("src/main.c", head.clone() + &main_c(model, name, plan));
    add("src/board.h", head.clone() + BOARD_H);
    add("src/board.c", head.clone() + &board_c(plan));
    if plan.has_can {
        add("src/can.h", head.clone() + CAN_H);
        add("src/can.c", head.clone() + &can_c(plan));
    }
    if plan.has_serial {
        let init = "/* Returns 0, or -1 after printing what is wrong. */\nint serial_init(const char *device);";
        add("src/serial.h", head.clone() + &SERIAL_H.replace("@init@", init));
        let baud = if plan.serial_use.blocks { plan.target.serial_baud } else { tuning_baud(plan.target) };
        add("src/serial.c", head.clone() + &SERIAL_C.replace("@baud@", &baud.to_string()));
    }
    if plan.serial_use.two() {
        let init = "/* Returns 0, or -1 after printing what is wrong. */\nint serial_init(const char *device);";
        add("src/tuning_serial.h", head.clone() + &tuning_port(&SERIAL_H.replace("@init@", init)));
        add("src/tuning_serial.c", head.clone() + &tuning_port(&SERIAL_C.replace("@baud@", &tuning_baud(plan.target).to_string())));
    }
    let has_bus = plan.bus.i2c || !plan.bus.spi.is_empty();
    if has_bus {
        let init = "/* Returns 0, or -1 after printing what is wrong. */\nint bus_init(void);";
        add("src/bus.h", head.clone() + &BUS_H.replace("@init@", init));
        add("src/bus.c", head.clone() + &bus_c(plan));
    }
    add("src/user.h", head.clone() + &USER_H.replace("@name@", name));
    add("src/user.c", USER_C.to_string());
    add("CMakeLists.txt", CMAKE.replace("@name@", name).replace("@can@", &(when(plan.has_can, " src/can.c").to_string() + when(plan.has_serial, " src/serial.c") + when(plan.serial_use.two(), " src/tuning_serial.c") + when(plan.target.tuning, " src/tuning.c") + when(has_bus, " src/bus.c"))));
    add("aarch64-linux-gnu.cmake", TOOLCHAIN_CMAKE.to_string());
    let up = if plan.has_can {
        let loopback = if plan.target.can_loopback { " loopback on" } else { "" };
        // "-": the interface may be up already
        format!("ExecStartPre=-/sbin/ip link set can0 up type can bitrate {}{}{loopback} restart-ms 100\n", plan.target.can_bitrate, super::desktop::fd_link(plan.target))
    } else {
        String::new()
    };
    add(&format!("{name}.service"), SERVICE.replace("@name@", name).replace("@can@", &up));
    add("README.md", readme(model, name, plan));
}

fn when(condition: bool, text: &'static str) -> &'static str {
    if condition { text } else { "" }
}

fn main_c(model: &Model, name: &str, plan: &Plan) -> String {
    let IoCode { tables, reads, writes, n_receive, init } = io_code(
        model,
        name,
        plan.ios,
        &Access {
            read_pin: &|id| format!("board_read_pin({}u)", plan.index[id]),
            write_pin: &|id, on| format!("board_write_pin({}u, {on})", plan.index[id]),
            read_volts: &|_| unreachable!("the plan refuses analog inputs"),
            write_duty: &|id, duty| format!("board_write_duty({}u, {duty})", plan.index[id]),
            read_counts: &|id| format!("board_read_counts({}u)", plan.index[id]),
            read_counts_index: &|id| format!("board_read_counts_index({}u, &at, &index)", plan.index[id]),
        },
    );
    let (can, serial, tuning) = (plan.has_can, plan.has_serial, plan.target.tuning);
    let two = plan.serial_use.two();
    let bus = plan.bus.i2c || !plan.bus.spi.is_empty();
    let encoders = !plan.pins_b.is_empty();
    let both = |a: &'static str, b: &'static str| when(can, a).to_string() + when(serial, b);
    MAIN_C
        .replace("@NAME@", &name.to_uppercase())
        .replace("@period@", &format!("{}L", (model.dt * 1e9).round() as i64))
        .replace("@dt@", &c_num(model.dt))
        .replace("@include@", &(both("#include \"can.h\"\n", "#include \"serial.h\"\n") + when(two, "#include \"tuning_serial.h\"\n") + when(tuning, "#include \"tuning.h\"\n") + when(bus, "#include \"bus.h\"\n")))
        .replace("@tune@", when(tuning, "        tuning_receive();\n"))
        .replace("@show@", when(tuning, "        tuning_send();\n"))
        .replace("@usage@", &(both(" [--can INTERFACE]", " [--serial DEVICE]") + when(two, " [--tuning DEVICE]")))
        .replace("@var@", &(both("    const char *can = \"can0\";\n", "    const char *serial = \"/dev/serial0\";\n") + when(two, "    const char *tuning = \"/dev/ttyUSB0\";\n")))
        .replace(
            "@arg@",
            &(both(
                "        else if (strcmp(argv[i], \"--can\") == 0 && i + 1 < argc) can = argv[++i];\n",
                "        else if (strcmp(argv[i], \"--serial\") == 0 && i + 1 < argc) serial = argv[++i];\n",
            ) + when(two, "        else if (strcmp(argv[i], \"--tuning\") == 0 && i + 1 < argc) tuning = argv[++i];\n")),
        )
        .replace(
            "@init@",
            &(both("    if (can_init(can) != 0) return 1;\n", "    if (serial_init(serial) != 0) return 1;\n")
                + when(
                    two,
                    "    if (strcmp(serial, tuning) == 0) {\n        fprintf(stderr, \"the serial blocks and live tuning need a serial port each, but both are %s: give live tuning another with --tuning DEVICE\\n\", serial);\n        return 1;\n    }\n    if (tuning_serial_init(tuning) != 0) return 1;\n",
                )
                + when(bus, "    if (bus_init() != 0) return 1;\n")
                + if init.is_empty() { "" } else { "    devices_init();\n" }),
        )
        .replace(
            "@lost@",
            when(encoders, "    if (encoder_lost) printf(\"@name@: lost encoder edges %lu times, so the angles are off\\n\", (unsigned long)encoder_lost);\n"),
        )
        .replace("@tables@", &tables)
        .replace("@data@", if n_receive > 0 { "    uint8_t data[64];\n" } else { "" })
        .replace("@reads@", &reads)
        .replace("@writes@", &writes)
        .replace("@name@", name)
}

fn bias(pull: Pull) -> &'static str {
    match pull {
        Pull::None => "GPIO_V2_LINE_FLAG_BIAS_DISABLED",
        Pull::Up => "GPIO_V2_LINE_FLAG_BIAS_PULL_UP",
        Pull::Down => "GPIO_V2_LINE_FLAG_BIAS_PULL_DOWN",
    }
}

fn board_c(plan: &Plan) -> String {
    let (mut ins, mut outs, mut pwms, mut encoders) = (String::new(), String::new(), String::new(), String::new());
    for io in plan.ios {
        let id = &io.id;
        match &io.kind {
            BlockKind::DigitalIn { pull, .. } => {
                let _ = writeln!(ins, "    {{ {}u, {}, -1 }},  /* {id} */", plan.pins[id.as_str()], bias(*pull));
            }
            BlockKind::Encoder { pull, .. } => {
                let (a, b) = (plan.pins[id.as_str()], plan.pins_b[id.as_str()]);
                let z = plan.pins_z.get(id.as_str()).map_or(-1, |z| *z as i32);
                let _ = writeln!(encoders, "    {{ {a}u, {b}u, {}, -1, 0, 0, 0u, {z}, 0 }},  /* {id} */", bias(*pull));
            }
            BlockKind::DigitalOut { invert, safe, .. } => {
                let _ = writeln!(outs, "    {{ {}u, {}, -1 }},  /* {id} */", plan.pins[id.as_str()], ((*safe != 0.0) != *invert) as u8);
            }
            BlockKind::PwmOut { frequency, invert, safe, .. } => {
                let ch = PWM_PINS.iter().find(|p| p.0 == plan.pins[id.as_str()]).map_or(0, |p| p.1);
                let period = (1e9 / frequency).round() as u64;
                let _ = writeln!(pwms, "    {{ {ch}u, {period}u, {}, {}, -1 }},  /* {id}: {frequency} Hz */", *invert as u8, c_num(*safe));
            }
            _ => {}
        }
    }
    let mut s = String::from(BOARD_C_HEAD);
    let single = !ins.is_empty() || !outs.is_empty();
    let (gpio, pwm) = (single || !encoders.is_empty(), !pwms.is_empty());
    if gpio {
        s.push_str(BOARD_C_CHIP);
    }
    if single {
        s.push_str(BOARD_C_GPIO);
    }
    if !encoders.is_empty() {
        s.push_str(&BOARD_C_ENCODER.replace("@table@", &encoders));
    }
    if !ins.is_empty() {
        s.push_str(&BOARD_C_IN.replace("@table@", &ins));
    }
    if !outs.is_empty() {
        s.push_str(&BOARD_C_OUT.replace("@table@", &outs));
    }
    if pwm {
        s.push_str(&BOARD_C_PWM.replace("@table@", &pwms));
    }
    s + &BOARD_C_INIT
        .replace("@chip@", when(gpio, "    if (open_chip() != 0) return -1;\n"))
        .replace("@in@", when(!ins.is_empty(), "    if (inputs_init() != 0) return -1;\n"))
        .replace("@encoders@", when(!encoders.is_empty(), "    if (encoders_init() != 0) return -1;\n"))
        .replace("@out@", when(!outs.is_empty(), "    if (outputs_init() != 0) return -1;\n"))
        .replace("@pwm@", when(pwm, "    if (pwm_init() != 0) return -1;\n"))
        .replace("@close@", when(gpio, "    close(chip);\n"))
        .replace(
            "@safe_out@",
            when(!outs.is_empty(), "    for (k = 0; k < sizeof outputs / sizeof outputs[0]; ++k) board_write_pin(k, outputs[k].safe);\n"),
        )
        .replace("@safe_pwm@", when(pwm, "    for (k = 0; k < sizeof pwms / sizeof pwms[0]; ++k) board_write_duty(k, pwms[k].safe);\n"))
        .replace("@k@", if outs.is_empty() && !pwm { "" } else { "    unsigned k;\n" })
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
        let flag = if *extended { " | CAN_EFF_FLAG" } else { "" };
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

fn bus_c(plan: &Plan) -> String {
    let devices: String = plan
        .bus
        .spi
        .iter()
        .map(|d| format!("    {{ \"/dev/spidev0.{}\", {}u, {}u }},  /* {} */\n", (d.cs == "GPIO7") as u8, d.mode, d.frequency.round() as u32, d.id))
        .collect();
    let devices = if devices.is_empty() { "    { \"\", 0u, 0u }\n".to_string() } else { devices };
    BUS_C
        .replace("@i2c@", if plan.bus.i2c { "1" } else { "0" })
        .replace("@n@", &format!("{}u", plan.bus.spi.len()))
        .replace("@devices@", &devices)
}

fn readme(model: &Model, name: &str, plan: &Plan) -> String {
    let mut s = format!(
        "# {} on the {NAME}\n\nGenerated by Numera. The program runs the model every {} s.\n\n| Block | Pin | Function |\n|---|---|---|\n",
        model.name, model.dt
    );
    let mut pwm: Vec<(u8, u8, u8)> = Vec::new();
    for io in plan.ios {
        let both;
        let (pin, what) = match &io.kind {
            BlockKind::DigitalIn { pin, .. } => (pin.as_str(), "digital input, 3.3 V at most".to_string()),
            BlockKind::DigitalOut { pin, .. } => (pin.as_str(), "digital output".into()),
            BlockKind::PwmOut { pin, frequency, .. } => {
                pwm.extend(PWM_PINS.iter().find(|p| p.0 == plan.pins[io.id.as_str()]));
                (pin.as_str(), format!("PWM, {frequency} Hz"))
            }
            BlockKind::Encoder { pin, pin_b, counts, index, index_mode, .. } => {
                both = format!("{pin}, {pin_b}") + &index.as_ref().map(|z| format!(", {z}")).unwrap_or_default();
                let z = super::index_text(index.is_some(), *index_mode);
                (both.as_str(), format!("encoder{z}, {counts} counts per turn, 3.3 V at most"))
            }
            BlockKind::SerialReceive { signals, .. } => ("serial", format!("receives {}", line_of(signals))),
            BlockKind::SerialTransmit { signals, .. } => ("serial", format!("sends {}", line_of(signals))),
            BlockKind::CanReceive { message, .. } => ("CAN", format!("receives message 0x{message:X}")),
            BlockKind::CanTransmit { message, .. } => ("CAN", format!("sends message 0x{message:X}")),
            BlockKind::I2cRead { address, .. } => ("I²C", format!("reads device 0x{address:02X}")),
            BlockKind::I2cWrite { address, .. } => ("I²C", format!("writes device 0x{address:02X}")),
            BlockKind::SpiRead { cs, .. } => (cs.as_str(), "SPI device (chip select), read".to_string()),
            BlockKind::SpiWrite { cs, .. } => (cs.as_str(), "SPI device (chip select), written".to_string()),
            _ => continue,
        };
        let _ = writeln!(s, "| {} | {pin} | {what} |", io.id);
    }
    let has_bus = plan.bus.i2c || !plan.bus.spi.is_empty();
    if !pwm.is_empty() || plan.has_can || plan.has_serial || has_bus {
        s.push_str("\n## Once: set up the Pi\n");
    }
    pwm.sort_by_key(|p| p.1);
    let overlay = match pwm.as_slice() {
        [a] => format!("pwm,pin={},func={}", a.0, a.2),
        [a, b] => format!("pwm-2chan,pin={},func={},pin2={},func2={}", a.0, a.2, b.0, b.2),
        _ => String::new(),
    };
    if !overlay.is_empty() {
        let _ = writeln!(
            s,
            "\nPWM: add these lines to `/boot/firmware/config.txt` and restart (the headphone output uses the same\nhardware, so it is switched off):\n\n```\ndtparam=audio=off\ndtoverlay={overlay}\n```"
        );
    }
    if plan.has_can {
        let _ = writeln!(
            s,
            "\nCAN needs an add-on board, for example one with an {}, and its line in `/boot/firmware/config.txt`\n(see the board's manual for the crystal and the interrupt pin):\n\n```\ndtparam=spi=on\n{}\n```\n\nThe service below starts the bus. By hand:\n\n```bash\nsudo ip link set can0 up type can bitrate {}{}\n```\n\nWithout an add-on board you can try the program on a virtual bus: `sudo modprobe vcan`,\n`sudo ip link add vcan0 type vcan`, `sudo ip link set vcan0 up`, and start it with `--can vcan0`.",
            if plan.target.can_fd { "MCP2518FD (CAN FD)" } else { "MCP2515" },
            if plan.target.can_fd { "dtoverlay=mcp251xfd,spi0-0,oscillator=40000000,interrupt=25" } else { "dtoverlay=mcp2515-can0,oscillator=12000000,interrupt=25" },
            plan.target.can_bitrate,
            super::desktop::fd_link(plan.target)
        );
    }
    if plan.has_serial {
        let two = plan.serial_use.two();
        let baud = if plan.serial_use.blocks { plan.target.serial_baud } else { tuning_baud(plan.target) };
        let _ = writeln!(
            s,
            "\nSerial port: it runs at {baud} bit/s with RX on GPIO15 and TX on GPIO14 (3.3 V). In `sudo raspi-config`, under\nInterface Options, Serial Port: switch the login shell off and the port hardware on, then restart. For a USB\nadapter instead, start the program with `--serial /dev/ttyUSB0`.\n{}",
            super::serial_readme(plan.target.tuning && !two)
        );
        if two {
            let _ = writeln!(
                s,
                "\nLive tuning has a serial port of its own, at {} bit/s: by default a USB serial adapter, `/dev/ttyUSB0`;\nname another with `--tuning DEVICE`. It must not be the serial blocks' port.\n{}",
                tuning_baud(plan.target),
                super::serial_readme(true)
            );
        }
    }
    if has_bus {
        let mut lines = String::new();
        if plan.bus.i2c {
            let _ = writeln!(lines, "dtparam=i2c_arm=on\ndtparam=i2c_arm_baudrate={}", plan.target.i2c_speed);
        }
        if !plan.bus.spi.is_empty() {
            lines.push_str("dtparam=spi=on\n");
        }
        let _ = writeln!(
            s,
            "\nI²C and SPI: add these lines to `/boot/firmware/config.txt` and restart (or switch them on in `sudo raspi-config`,\nunder Interface Options):\n\n```\n{lines}```\n\nI²C uses SDA on GPIO2 and SCL on GPIO3 (`/dev/i2c-1`, with pull-up resistors on the Pi). SPI uses SCLK on GPIO11,\nMISO on GPIO9 and MOSI on GPIO10, with chip select GPIO8 (`/dev/spidev0.0`) or GPIO7 (`/dev/spidev0.1`).\n`i2cdetect -y 1` lists the devices on the I²C bus. A device that does not answer makes its block's `new` output 0."
        );
    }
    if !plan.pins_b.is_empty() {
        s.push_str("\nEncoders are counted by Linux, up to 1024 edges per step. The program counts how often edges got lost, and\nprints it when it stops; use an STM32 board for fast encoders.\n");
    }
    s + &README.replace("@name@", name)
}

const MAIN_C: &str = r#"#define _GNU_SOURCE
#include "@name@.h"
#include "board.h"
#include "user.h"
@include@#include <errno.h>
#include <math.h>
#include <sched.h>
#include <signal.h>
#include <stdio.h>
#include <string.h>
#include <sys/mman.h>
#include <time.h>

#define PERIOD_NS @period@  /* @dt@ s */
@tables@
volatile uint32_t steps;     /* steps done */
volatile uint32_t overruns;  /* steps that took longer than @NAME@_DT */
static volatile sig_atomic_t stop;

static void read_inputs(void)
{
@data@@reads@}

static void write_outputs(void)
{
@writes@}

static void on_stop(int signal_number)
{
    (void)signal_number;
    stop = 1;
}

/* A crash: make the outputs safe, then end as usual for this signal. */
static void on_fault(int signal_number)
{
    board_safe_outputs();
    signal(signal_number, SIG_DFL);
    raise(signal_number);
}

/* Nanoseconds from a to b. */
static long long elapsed(const struct timespec *a, const struct timespec *b)
{
    return (long long)(b->tv_sec - a->tv_sec) * 1000000000LL + (b->tv_nsec - a->tv_nsec);
}

static void real_time(void)
{
    struct sched_param p;
    memset(&p, 0, sizeof p);
    p.sched_priority = 50;
    if (sched_setscheduler(0, SCHED_FIFO, &p) != 0 || mlockall(MCL_CURRENT | MCL_FUTURE) != 0) {
        fprintf(stderr, "@name@: no real-time priority (%s); run as root for steady steps\n", strerror(errno));
    }
}

int main(int argc, char **argv)
{
    static const int faults[] = { SIGSEGV, SIGBUS, SIGFPE, SIGILL, SIGABRT };
    struct timespec next, now;
    unsigned k;
    int i, safe_only = 0;
@var@    for (i = 1; i < argc; ++i) {
        if (strcmp(argv[i], "--safe") == 0) safe_only = 1;
@arg@        else {
            fprintf(stderr, "usage: %s [--safe]@usage@\n", argv[0]);
            return 2;
        }
    }
    if (board_init() != 0) return 1;  /* the outputs have their safe values from here */
    if (safe_only) return 0;
@init@    signal(SIGINT, on_stop);
    signal(SIGTERM, on_stop);
    for (k = 0; k < sizeof faults / sizeof faults[0]; ++k) signal(faults[k], on_fault);
    @name@_init();
    user_init();
    real_time();

    clock_gettime(CLOCK_MONOTONIC, &next);
    while (!stop) {
@tune@        if (!@name@_fault) {
            read_inputs();
            user_before_step();
            @name@_step();
            user_after_step();
            /* the fault state: safe outputs, no more steps */
            if (@name@_fault) {
                board_safe_outputs();
                fprintf(stderr, "@name@: fault %d after %lu steps; the outputs are safe and the model has stopped\n", @name@_fault, (unsigned long)steps);
            } else {
                write_outputs();
            }
        }
@show@        ++steps;
        board_watchdog();
        user_idle();
        next.tv_nsec += PERIOD_NS;
        while (next.tv_nsec >= 1000000000L) {
            next.tv_nsec -= 1000000000L;
            ++next.tv_sec;
        }
        clock_gettime(CLOCK_MONOTONIC, &now);
        if (elapsed(&next, &now) > 0) {
            ++overruns;
            if (elapsed(&next, &now) > PERIOD_NS) next = now;  /* do not hurry to catch up */
        }
        while (!stop && clock_nanosleep(CLOCK_MONOTONIC, TIMER_ABSTIME, &next, NULL) == EINTR) { }
    }
    board_safe_outputs();
    printf("@name@: %lu steps, %lu too long\n", (unsigned long)steps, (unsigned long)overruns);
@lost@    return 0;
}
"#;

const BOARD_H: &str = r#"#ifndef BOARD_H
#define BOARD_H

#include <stdint.h>

/* Returns 0, or -1 after printing what is wrong. */
int board_init(void);
void board_safe_outputs(void);
/* Tells systemd that the steps go on. */
void board_watchdog(void);

/* k counts the blocks of a kind, in the order of the tables in board.c. */
int board_read_pin(unsigned k);
void board_write_pin(unsigned k, int high);
void board_write_duty(unsigned k, double duty);
/* Counts of encoder k since the last call. */
int32_t board_read_counts(unsigned k);
/* The same for an encoder with an index pin; *index: a pulse came, *at counts after the last call. */
int32_t board_read_counts_index(unsigned k, int32_t *at, int32_t *index);

extern volatile uint32_t encoder_lost;  /* times that edges came too fast to count */
extern volatile uint32_t steps;     /* steps done */
extern volatile uint32_t overruns;  /* steps that took longer than the sample time */

#endif
"#;

const BOARD_C_HEAD: &str = r#"#define _GNU_SOURCE
#include "board.h"
#include <errno.h>
#include <fcntl.h>
#include <linux/gpio.h>
#include <stddef.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <time.h>
#include <unistd.h>
"#;

const BOARD_C_CHIP: &str = r#"
static int chip = -1;

/* The GPIO chip of the 40-pin header; its number differs between kernels. */
static int open_chip(void)
{
    int n;
    for (n = 0; n < 16; ++n) {
        char path[32];
        struct gpiochip_info info;
        snprintf(path, sizeof path, "/dev/gpiochip%d", n);
        chip = open(path, O_RDWR | O_CLOEXEC);
        if (chip < 0) continue;
        memset(&info, 0, sizeof info);
        if (ioctl(chip, GPIO_GET_CHIPINFO_IOCTL, &info) == 0 && strncmp(info.label, "pinctrl-bcm2", 12) == 0) return 0;
        close(chip);
    }
    fprintf(stderr, "no GPIO pins found: is this a Raspberry Pi 4, and may this user open /dev/gpiochip0?\n");
    return -1;
}
"#;

const BOARD_C_GPIO: &str = r#"
static int request_line(unsigned pin, uint64_t flags, int value)
{
    struct gpio_v2_line_request r;
    memset(&r, 0, sizeof r);
    r.offsets[0] = pin;
    r.num_lines = 1;
    strcpy(r.consumer, "numera");
    r.config.flags = flags;
    if (flags & GPIO_V2_LINE_FLAG_OUTPUT) {
        r.config.num_attrs = 1;
        r.config.attrs[0].mask = 1;
        r.config.attrs[0].attr.id = GPIO_V2_LINE_ATTR_ID_OUTPUT_VALUES;
        r.config.attrs[0].attr.values = value ? 1u : 0u;
    }
    if (ioctl(chip, GPIO_V2_GET_LINE_IOCTL, &r) != 0) {
        fprintf(stderr, "GPIO%u: %s\n", pin, strerror(errno));
        return -1;
    }
    return r.fd;
}
"#;

const BOARD_C_ENCODER: &str = r#"
volatile uint32_t encoder_lost;

static struct {
    unsigned a, b;  /* pins */
    uint64_t bias;
    int fd;
    int level_a, level_b;
    uint32_t seen;  /* number of the last edge */
    int z, level_z;  /* the index pin (-1: none) */
} encoders[] = {
@table@};

/* Linux keeps the last 1024 edges of each encoder. */
static int encoders_init(void)
{
    unsigned k;
    for (k = 0; k < sizeof encoders / sizeof encoders[0]; ++k) {
        struct gpio_v2_line_request r;
        struct gpio_v2_line_values v;
        memset(&r, 0, sizeof r);
        r.offsets[0] = encoders[k].a;
        r.offsets[1] = encoders[k].b;
        r.offsets[2] = encoders[k].z < 0 ? 0u : (unsigned)encoders[k].z;
        r.num_lines = encoders[k].z < 0 ? 2u : 3u;
        r.event_buffer_size = 1024;
        strcpy(r.consumer, "numera");
        r.config.flags = GPIO_V2_LINE_FLAG_INPUT | GPIO_V2_LINE_FLAG_EDGE_RISING | GPIO_V2_LINE_FLAG_EDGE_FALLING | encoders[k].bias;
        v.mask = encoders[k].z < 0 ? 3u : 7u;
        v.bits = 0;
        if (ioctl(chip, GPIO_V2_GET_LINE_IOCTL, &r) != 0 || fcntl(r.fd, F_SETFL, O_NONBLOCK) != 0
            || ioctl(r.fd, GPIO_V2_LINE_GET_VALUES_IOCTL, &v) != 0) {
            fprintf(stderr, "encoder on GPIO%u and GPIO%u: %s\n", encoders[k].a, encoders[k].b, strerror(errno));
            return -1;
        }
        encoders[k].fd = r.fd;
        encoders[k].level_a = (int)(v.bits & 1u);
        encoders[k].level_b = (int)(v.bits >> 1 & 1u);
        encoders[k].level_z = (int)(v.bits >> 2 & 1u);
    }
    return 0;
}

/* The index pulses too: *index when one began, after *at of the counts. */
int32_t board_read_counts_index(unsigned k, int32_t *at, int32_t *index)
{
    struct gpio_v2_line_event e[64];
    int32_t moved = 0;
    *at = 0;
    *index = 0;
    ssize_t n;
    do {
        size_t i;
        n = read(encoders[k].fd, e, sizeof e);
        for (i = 0; n > 0 && i < (size_t)n / sizeof e[0]; ++i) {
            const int level = e[i].id == GPIO_V2_LINE_EVENT_RISING_EDGE;
            if (e[i].seqno != ++encoders[k].seen) {
                ++encoder_lost;
                encoders[k].seen = e[i].seqno;
            }
            if ((int)e[i].offset == encoders[k].z) {
                if (level && !encoders[k].level_z) {
                    *at = moved;
                    *index = 1;
                }
                encoders[k].level_z = level;
            } else if (e[i].offset == encoders[k].a) {
                if (level == encoders[k].level_a) continue;
                encoders[k].level_a = level;
                moved += level != encoders[k].level_b ? 1 : -1;
            } else {
                if (level == encoders[k].level_b) continue;
                encoders[k].level_b = level;
                moved += level == encoders[k].level_a ? 1 : -1;
            }
        }
    } while (n == (ssize_t)sizeof e);
    return moved;
}

int32_t board_read_counts(unsigned k)
{
    int32_t at, index;
    return board_read_counts_index(k, &at, &index);
}
"#;

const BOARD_C_IN: &str = r#"
static struct {
    unsigned pin;
    uint64_t bias;
    int fd;
} inputs[] = {
@table@};

static int inputs_init(void)
{
    unsigned k;
    for (k = 0; k < sizeof inputs / sizeof inputs[0]; ++k) {
        inputs[k].fd = request_line(inputs[k].pin, GPIO_V2_LINE_FLAG_INPUT | inputs[k].bias, 0);
        if (inputs[k].fd < 0) return -1;
    }
    return 0;
}

int board_read_pin(unsigned k)
{
    struct gpio_v2_line_values v;
    v.mask = 1;
    v.bits = 0;
    (void)ioctl(inputs[k].fd, GPIO_V2_LINE_GET_VALUES_IOCTL, &v);
    return (int)(v.bits & 1u);
}
"#;

const BOARD_C_OUT: &str = r#"
static struct {
    unsigned pin;
    int safe;
    int fd;
} outputs[] = {
@table@};

static int outputs_init(void)
{
    unsigned k;
    for (k = 0; k < sizeof outputs / sizeof outputs[0]; ++k) {
        outputs[k].fd = request_line(outputs[k].pin, GPIO_V2_LINE_FLAG_OUTPUT, outputs[k].safe);
        if (outputs[k].fd < 0) return -1;
    }
    return 0;
}

void board_write_pin(unsigned k, int high)
{
    struct gpio_v2_line_values v;
    v.mask = 1;
    v.bits = high ? 1u : 0u;
    if (outputs[k].fd >= 0) (void)ioctl(outputs[k].fd, GPIO_V2_LINE_SET_VALUES_IOCTL, &v);
}
"#;

const BOARD_C_PWM: &str = r#"
#define PWM_DIR "/sys/class/pwm/pwmchip0"

static struct {
    unsigned channel;
    unsigned period;  /* ns */
    int inverted;
    double safe;
    int fd;  /* of its duty_cycle file */
} pwms[] = {
@table@};

static int write_text(const char *path, const char *text)
{
    const int fd = open(path, O_WRONLY | O_CLOEXEC);
    ssize_t n;
    if (fd < 0) return -1;
    n = write(fd, text, strlen(text));
    close(fd);
    return n < 0 ? -1 : 0;
}

static int pwm_init(void)
{
    unsigned k;
    for (k = 0; k < sizeof pwms / sizeof pwms[0]; ++k) {
        char dir[64], path[96], text[32];
        const struct timespec wait = { 0, 10000000L };
        int tries;
        snprintf(dir, sizeof dir, PWM_DIR "/pwm%u", pwms[k].channel);
        if (access(dir, F_OK) != 0) {
            snprintf(text, sizeof text, "%u", pwms[k].channel);
            if (write_text(PWM_DIR "/export", text) != 0) {
                fprintf(stderr, "PWM channel %u: %s (see README.md for the line in config.txt)\n", pwms[k].channel, strerror(errno));
                return -1;
            }
        }
        snprintf(path, sizeof path, "%s/duty_cycle", dir);
        for (tries = 0; tries < 100 && access(path, W_OK) != 0; ++tries) nanosleep(&wait, NULL);
        /* stop first: the polarity cannot change while it runs, nor the period drop below the duty cycle */
        snprintf(path, sizeof path, "%s/enable", dir);
        (void)write_text(path, "0");
        snprintf(path, sizeof path, "%s/duty_cycle", dir);
        (void)write_text(path, "0");
        snprintf(path, sizeof path, "%s/period", dir);
        snprintf(text, sizeof text, "%u", pwms[k].period);
        if (write_text(path, text) != 0) {
            fprintf(stderr, "%s: %s\n", path, strerror(errno));
            return -1;
        }
        snprintf(path, sizeof path, "%s/polarity", dir);
        if (write_text(path, pwms[k].inverted ? "inversed" : "normal") != 0 && pwms[k].inverted) {
            fprintf(stderr, "%s: %s\n", path, strerror(errno));
            return -1;
        }
        snprintf(path, sizeof path, "%s/duty_cycle", dir);
        pwms[k].fd = open(path, O_WRONLY | O_CLOEXEC);
        if (pwms[k].fd < 0) {
            fprintf(stderr, "%s: %s\n", path, strerror(errno));
            return -1;
        }
        board_write_duty(k, pwms[k].safe);
        snprintf(path, sizeof path, "%s/enable", dir);
        if (write_text(path, "1") != 0) {
            fprintf(stderr, "%s: %s\n", path, strerror(errno));
            return -1;
        }
    }
    return 0;
}

/* Without printf: also called when the program crashes. */
void board_write_duty(unsigned k, double duty)
{
    char text[12];
    unsigned at = sizeof text, ns;
    ssize_t n;
    if (!(duty > 0.0)) duty = 0.0;  /* also when it is not a number */
    if (duty > 1.0) duty = 1.0;
    ns = (unsigned)(duty * pwms[k].period + 0.5);
    do {
        text[--at] = (char)('0' + ns % 10u);
        ns /= 10u;
    } while (ns);
    if (pwms[k].fd < 0) return;
    n = pwrite(pwms[k].fd, text + at, sizeof text - at, 0);
    (void)n;
}
"#;

const BOARD_C_INIT: &str = r#"
/* The outputs' safe values, at the start, at the end and in the fault state. Weak: a function
 * of the same name in your own code replaces it. */
#if defined(_WIN32)
/* (a host build on Windows only, for tests: PE/COFF has no usable weak definitions) */
void board_safe_outputs(void)
#else
__attribute__((weak)) void board_safe_outputs(void)
#endif
{
@k@@safe_out@@safe_pwm@}

int board_init(void)
{
@chip@@out@@pwm@@in@@encoders@@close@    return 0;
}

void board_watchdog(void)
{
    static int fd = -2;
    static struct sockaddr_un to;
    static socklen_t size;
    static struct timespec last;
    struct timespec now;
    if (fd == -2) {
        const char *path = getenv("NOTIFY_SOCKET");
        fd = -1;
        if (path && strlen(path) < sizeof to.sun_path) {
            to.sun_family = AF_UNIX;
            strcpy(to.sun_path, path);
            size = (socklen_t)(offsetof(struct sockaddr_un, sun_path) + strlen(path));
            if (path[0] == '@') to.sun_path[0] = '\0';
            fd = socket(AF_UNIX, SOCK_DGRAM | SOCK_CLOEXEC, 0);
        }
    }
    if (fd < 0) return;
    clock_gettime(CLOCK_MONOTONIC, &now);
    if (now.tv_sec == last.tv_sec) return;  /* once a second is enough */
    last = now;
    (void)sendto(fd, "WATCHDOG=1", 10, MSG_DONTWAIT | MSG_NOSIGNAL, (const struct sockaddr *)&to, size);
}
"#;

const CAN_H: &str = r#"#ifndef CAN_H
#define CAN_H

#include <stdint.h>

/* Returns 0, or -1 after printing what is wrong. */
int can_init(const char *interface);
/* Copies the data of receive message k and returns 1 if it arrived since the last call. */
int can_receive(uint32_t k, uint8_t *data);
/* Sends transmit message k. */
void can_send(uint32_t k, const uint8_t *data);

extern volatile uint32_t can_lost;  /* messages that could not be sent */

#endif
"#;

const CAN_C: &str = r#"#define _GNU_SOURCE
#include "can.h"
#include <errno.h>
#include <fcntl.h>
#include <linux/can.h>
#include <linux/can/raw.h>
#include <net/if.h>
#include <stdio.h>
#include <string.h>
#include <sys/socket.h>
#include <unistd.h>

#ifndef CANFD_FDF
#define CANFD_FDF 0x04  /* headers before Linux 6.0 */
#endif
#define FD @fd@  /* CAN FD: frames of up to 64 bytes */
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
static int fd = -1;
volatile uint32_t can_lost;

int can_init(const char *interface)
{
    struct sockaddr_can address;
    struct can_filter filters[NRX + 1u];
    const int on = 1;
    uint32_t k;
    memset(filters, 0, sizeof filters);
    for (k = 0; k != NRX; ++k) {
        filters[k].can_id = RX[k].id;
        filters[k].can_mask = CAN_EFF_FLAG | CAN_RTR_FLAG | ((RX[k].id & CAN_EFF_FLAG) ? CAN_EFF_MASK : CAN_SFF_MASK);
    }
    memset(&address, 0, sizeof address);
    address.can_family = AF_CAN;
    address.can_ifindex = (int)if_nametoindex(interface);
    fd = socket(PF_CAN, SOCK_RAW | SOCK_NONBLOCK | SOCK_CLOEXEC, CAN_RAW);
    if (fd < 0 || address.can_ifindex == 0
        || setsockopt(fd, SOL_CAN_RAW, CAN_RAW_FILTER, filters, (socklen_t)(NRX * sizeof filters[0])) != 0
        || (FD && setsockopt(fd, SOL_CAN_RAW, CAN_RAW_FD_FRAMES, &on, sizeof on) != 0)
        || bind(fd, (const struct sockaddr *)&address, sizeof address) != 0) {
        fprintf(stderr, "CAN interface %s: %s (see README.md)\n", interface, strerror(errno));
        return -1;
    }
    return 0;
}

int can_receive(uint32_t k, uint8_t *data)
{
    struct canfd_frame f;  /* a classic frame has the same layout up to its 8 bytes */
    ssize_t n;
    int was;
    while ((n = read(fd, &f, sizeof f)) == (ssize_t)CAN_MTU || n == (ssize_t)CANFD_MTU) {
        uint32_t j;
        for (j = 0; j != NRX; ++j) {
            if (RX[j].id == f.can_id && f.len >= RX[j].bytes) {
                memset(received[j].data, 0, sizeof received[j].data);
                memcpy(received[j].data, f.data, f.len <= 64 ? f.len : 64);
                received[j].waiting = 1;
            }
        }
    }
    was = received[k].waiting;
    received[k].waiting = 0;
    memcpy(data, received[k].data, 64);
    return was;
}

void can_send(uint32_t k, const uint8_t *data)
{
    struct canfd_frame f;
    const size_t size = FD ? CANFD_MTU : CAN_MTU;
    memset(&f, 0, sizeof f);
    f.can_id = TX[k].id;
    f.len = (uint8_t)TX[k].bytes;
    f.flags = FD ? CANFD_BRS | CANFD_FDF : 0u;  /* the data at the faster bit rate */
    memcpy(f.data, data, TX[k].bytes);
    if (write(fd, &f, size) != (ssize_t)size) ++can_lost;
}
"#;

const SERIAL_C: &str = r#"#define _GNU_SOURCE
#include "serial.h"
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <string.h>
#include <termios.h>
#include <unistd.h>

static int fd = -1;
volatile uint32_t serial_lost;

/* @baud@ bit/s, 8 data bits, no parity, 1 stop bit. */
int serial_init(const char *device)
{
    struct termios t;
    fd = open(device, O_RDWR | O_NOCTTY | O_NONBLOCK | O_CLOEXEC);
    if (fd >= 0 && tcgetattr(fd, &t) == 0) {
        cfmakeraw(&t);
        t.c_cflag |= CLOCAL | CREAD;
        if (cfsetispeed(&t, B@baud@) == 0 && cfsetospeed(&t, B@baud@) == 0 && tcsetattr(fd, TCSANOW, &t) == 0) return 0;
    }
    fprintf(stderr, "serial port %s: %s (see README.md)\n", device, strerror(errno));
    return -1;
}

int serial_read(void)
{
    static unsigned char buffer[256];
    static ssize_t have, next;
    if (next >= have) {
        next = 0;
        have = read(fd, buffer, sizeof buffer);
        if (have <= 0) {
            have = 0;
            return -1;
        }
    }
    return buffer[next++];
}

void serial_write(const char *text, unsigned n)
{
    static char rest[512];  /* what Linux did not take yet */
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
"#;

const TOOLCHAIN_CMAKE: &str = r#"# For building on another Linux computer instead of on the Pi (64-bit Raspberry Pi OS).
set(CMAKE_SYSTEM_NAME Linux)
set(CMAKE_SYSTEM_PROCESSOR aarch64)
set(CMAKE_C_COMPILER aarch64-linux-gnu-gcc)
"#;

const CMAKE: &str = r#"# Generated by Numera. See README.md.
cmake_minimum_required(VERSION 3.16)
if(NOT CMAKE_BUILD_TYPE)
  set(CMAKE_BUILD_TYPE Release)
endif()
project(@name@ C)

# your own files: src/user*.c
file(GLOB USER_SOURCES CONFIGURE_DEPENDS src/user*.c)
add_executable(@name@ src/main.c src/board.c src/@name@.c@can@ ${USER_SOURCES})
target_compile_options(@name@ PRIVATE -std=c99 -O2 -g -Wall -Wextra)
target_link_libraries(@name@ PRIVATE m)

install(TARGETS @name@ DESTINATION /usr/local/bin)
install(FILES @name@.service DESTINATION /etc/systemd/system)
"#;

const SERVICE: &str = r#"# Generated by Numera: runs the model from the start of the Pi.
[Unit]
Description=@name@ (Numera model)

[Service]
@can@ExecStart=/usr/local/bin/@name@
# however the program ended: make the outputs safe
ExecStopPost=/usr/local/bin/@name@ --safe
NotifyAccess=main
WatchdogSec=5
Restart=always
RestartSec=1

[Install]
WantedBy=multi-user.target
"#;

const README: &str = r#"
## Build and run

On the Pi (with `sudo apt install cmake gcc` done once):

```bash
cmake -B build
cmake --build build
sudo ./build/@name@
```

Ctrl+C stops the program and gives the outputs their safe values. Once the program has ended, some
Linux versions turn digital outputs back into inputs: where a machine depends on the level, add a
pull-up or pull-down resistor. To run it from the start of the Pi:

```bash
sudo cmake --install build
sudo systemctl enable --now @name@
```

To build on another Linux computer, install `gcc-aarch64-linux-gnu` and add
`--toolchain aarch64-linux-gnu.cmake` to the first command.

## What is in here

- `src/@name@.c`, `src/@name@.h`: the model.
- `src/main.c`: connects the model to the pins and runs it in a real-time loop.
- `src/board.c`: the drivers.
- `src/user.c`: **your own code**. Generating again keeps this file and replaces all others.
- `@name@.service`: starts the program with the Pi, and again if it stops or hangs.
- `host_test/main.c`: runs the model without hardware and prints its outports.

Linux is not a hard real-time system: steps of 1 ms are usually fine, but a step can come late now and
then. The program counts steps that took too long and prints their number when it stops.
"#;

const BUS_C: &str = r#"#define _GNU_SOURCE
#include "bus.h"
#include <errno.h>
#include <fcntl.h>
#include <linux/i2c.h>
#include <linux/i2c-dev.h>
#include <linux/spi/spidev.h>
#include <stdio.h>
#include <string.h>
#include <sys/ioctl.h>
#include <unistd.h>

#define USE_I2C @i2c@
#define N_SPI @n@

volatile uint32_t bus_errors;
static int i2c = -1;
static int spi[N_SPI + 1u];

/* SPI devices: file, mode and clock in Hz. */
static const struct { const char *device; uint8_t mode; uint32_t speed; } devices[] = {
@devices@};

int bus_init(void)
{
    unsigned k;
    if (USE_I2C) {
        i2c = open("/dev/i2c-1", O_RDWR | O_CLOEXEC);
        if (i2c < 0) {
            fprintf(stderr, "/dev/i2c-1: %s; switch I2C on (see README.md)\n", strerror(errno));
            return -1;
        }
    }
    for (k = 0; k < N_SPI; ++k) {
        uint8_t mode = devices[k].mode;
        uint32_t speed = devices[k].speed;
        spi[k] = open(devices[k].device, O_RDWR | O_CLOEXEC);
        if (spi[k] < 0 || ioctl(spi[k], SPI_IOC_WR_MODE, &mode) < 0 || ioctl(spi[k], SPI_IOC_WR_MAX_SPEED_HZ, &speed) < 0) {
            fprintf(stderr, "%s: %s; switch SPI on (see README.md)\n", devices[k].device, strerror(errno));
            return -1;
        }
    }
    return 0;
}

int i2c_transfer(uint8_t address, const uint8_t *out, unsigned n_out, uint8_t *in, unsigned n_in)
{
    struct i2c_msg m[2];
    struct i2c_rdwr_ioctl_data d;
    unsigned n = 0;
    memset(m, 0, sizeof m);
    if (n_out > 0u || n_in == 0u) {
        m[n].addr = address;
        m[n].len = (uint16_t)n_out;
        m[n].buf = (uint8_t *)(uintptr_t)out;
        ++n;
    }
    if (n_in > 0u) {
        m[n].addr = address;
        m[n].flags = I2C_M_RD;
        m[n].len = (uint16_t)n_in;
        m[n].buf = in;
        ++n;
    }
    d.msgs = m;
    d.nmsgs = n;
    if (i2c < 0 || ioctl(i2c, I2C_RDWR, &d) < 0) {
        ++bus_errors;
        return -1;
    }
    return 0;
}

int spi_transfer(unsigned k, const uint8_t *out, uint8_t *in, unsigned n)
{
    struct spi_ioc_transfer t;
    memset(&t, 0, sizeof t);
    t.tx_buf = (uintptr_t)out;
    t.rx_buf = (uintptr_t)in;
    t.len = n;
    t.speed_hz = devices[k].speed;
    t.bits_per_word = 8;
    if (k >= N_SPI || ioctl(spi[k], SPI_IOC_MESSAGE(1), &t) < 0) {
        ++bus_errors;
        return -1;
    }
    return 0;
}
"#;
