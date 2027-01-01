//! Raspberry Pi Pico (RP2040): a bare-metal project with its own register-level drivers like the
//! STM32 one, its own second-stage boot loader and a UF2 file to copy onto the board.

use super::{check_bus, check_can, check_serial, io_code, serial_pairs, tuning_baud, tuning_port, line_of, mcu_main_c, Access, BoardInfo, BusUse, Io, BUS_H, SERIAL_H, USER_C, USER_H};
use crate::codegen::c_num;
use crate::model::{BlockKind, Model, Precision, Pull, Target};
use std::collections::HashMap;
use std::fmt::Write;

pub const ID: &str = "raspberry_pi_pico";
const NAME: &str = "Raspberry Pi Pico";
/// System and peripheral clock.
const CLOCK: f64 = 125e6;
/// Supply of the converter.
pub const VREF: f64 = 3.3;

/// GP23 to GP25 and GP29 run the board (power supply, USB sense, LED, VSYS); only the LED is offered.
fn pin_numbers() -> impl Iterator<Item = u8> {
    (0..=22).chain([25, 26, 27, 28])
}

fn label(pin: u8) -> &'static str {
    match pin {
        25 => "green LED",
        0 | 1 => "UART0, the Debug Probe's serial port",
        4 | 5 => "I2C0",
        16..=19 => "SPI0",
        26..=28 => "analog input",
        _ => "",
    }
}

pub fn info() -> BoardInfo {
    let pins = pin_numbers()
        .map(|n| {
            let mut can = vec!["digital", "pwm", "encoder"];
            if adc_channel(n).is_some() {
                can.push("analog");
            }
            (format!("GP{n}"), can, label(n))
        })
        .collect();
    BoardInfo { id: ID, name: NAME, chip: "RP2040", pins, can_pins: &[], serial_pins: SERIAL_PINS, i2c_pins: I2C_PINS, spi_pins: SPI_PINS, single: true }
}

/// `RX/TX` pairs of the two UARTs; the first is the default.
const SERIAL_PINS: &[&str] = &["GP1/GP0", "GP5/GP4", "GP9/GP8", "GP13/GP12", "GP17/GP16"];
/// `SCL/SDA` pairs; the first is the default.
const I2C_PINS: &[&str] = &["GP5/GP4", "GP1/GP0", "GP3/GP2", "GP7/GP6", "GP9/GP8", "GP15/GP14", "GP21/GP20", "GP27/GP26"];
/// `SCK/MISO/MOSI`; the first is the default.
const SPI_PINS: &[&str] = &["GP18/GP16/GP19", "GP2/GP4/GP3", "GP10/GP12/GP11", "GP14/GP12/GP15"];

fn adc_channel(pin: u8) -> Option<u8> {
    (26..=28).contains(&pin).then(|| pin - 26)
}

fn pin(text: &str) -> Result<u8, String> {
    match text.strip_prefix("GP").and_then(|n| n.parse::<u8>().ok()) {
        Some(n) if format!("GP{n}") == text => {
            if pin_numbers().any(|p| p == n) {
                Ok(n)
            } else {
                Err(format!("pin {text} is not available on the {NAME}"))
            }
        }
        _ => Err(format!("`{text}` is not a pin name such as GP15")),
    }
}

/// A PWM output: its slice, channel (0 = A, 1 = B), divider in 16ths, and counter top.
#[derive(Clone, Copy, PartialEq)]
struct Pwm {
    slice: u8,
    channel: u8,
    div16: u32,
    top: u32,
}

/// Divider and top for a frequency; the top stays below 65535 so that a duty cycle of 1 fits.
fn pwm_setting(frequency: f64) -> Option<(u32, u32)> {
    let div16 = (CLOCK * 16.0 / (frequency * 65535.0)).ceil().max(16.0);
    let top = (CLOCK * 16.0 / (div16 * frequency)).round() - 1.0;
    (div16 <= 4095.0 && (1.0..=65534.0).contains(&top)).then_some((div16 as u32, top as u32))
}

/// The best SPI clock up to `frequency`: (prescaler, serial clock rate, clock).
fn spi_divider(frequency: f64) -> (u32, u32, f64) {
    let mut best = (254, 255, CLOCK / (254.0 * 256.0));
    for cpsr in (2..=254).step_by(2) {
        let scr = ((CLOCK / (cpsr as f64 * frequency)).ceil() - 1.0).clamp(0.0, 255.0) as u32;
        let clock = CLOCK / (cpsr as f64 * (1 + scr) as f64);
        if clock <= frequency * (1.0 + 1e-9) && clock > best.2 {
            best = (cpsr, scr, clock);
        }
    }
    best
}

pub struct Plan<'a> {
    target: &'a Target,
    ios: &'a [Io],
    pins: HashMap<&'a str, u8>,
    pwm: HashMap<&'a str, Pwm>,
    /// Pins A and B of each encoder, in the order of the blocks.
    encoders: Vec<(&'a str, u8, u8, Option<u8>)>,
    /// RX, TX and the UART.
    serial: Option<(u8, u8, u8)>,
    /// The speed of `serial`.
    serial_baud: u32,
    /// Live tuning's own port (RX, TX, UART), when serial blocks use `serial`.
    pub(super) tuning_serial: Option<(u8, u8, u8)>,
    /// SCL, SDA and the controller.
    i2c: Option<(u8, u8, u8)>,
    spi: Option<SpiPlan<'a>>,
    /// Microseconds between two steps.
    dt_us: u32,
}

struct SpiPlan<'a> {
    /// SCK, MISO, MOSI.
    pins: [u8; 3],
    port: u8,
    /// Chip select, control register 0 and prescaler of each device.
    devices: Vec<(u8, u32, u32)>,
    use_: BusUse<'a>,
}

impl<'a> Plan<'a> {
    pub fn new(model: &'a Model, ios: &'a [Io]) -> Result<Plan<'a>, String> {
        let target = model.target.as_ref().ok_or("the model has no target board")?;
        let mut errors: Vec<String> = Vec::new();
        let mut used: HashMap<u8, String> = HashMap::new();
        let mut claim = |text: &str, who: &str, errors: &mut Vec<String>| -> Option<u8> {
            match pin(text) {
                Err(e) => {
                    errors.push(format!("{who}: {e}"));
                    None
                }
                Ok(p) => {
                    if let Some(other) = used.insert(p, who.to_string()) {
                        errors.push(format!("pin {text} is used by both {other} and {who}"));
                    }
                    Some(p)
                }
            }
        };
        let dt_us = (model.dt * 1e6).round();
        if !(10.0..=1e6).contains(&dt_us) || (model.dt * 1e6 - dt_us).abs() > 1e-6 * dt_us {
            errors.push(format!("dt = {} s: the sample time on the {NAME} must be a whole number of microseconds, 10 µs to 1 s", model.dt));
        }
        let (has_can, _) = check_can(model, ios, &mut errors);
        if has_can {
            errors.push(format!("the {NAME} has no CAN controller; CAN blocks need another board for now"));
        }
        let serial_use = check_serial(model, ios, &mut errors);
        let bus = check_bus(model, ios, &|f| spi_divider(f).2, &mut errors);
        let (mut pins, mut pwm, mut encoders) = (HashMap::new(), HashMap::<&str, Pwm>::new(), Vec::new());
        for io in ios {
            let id = io.id.as_str();
            match &io.kind {
                BlockKind::DigitalIn { pin, .. } | BlockKind::DigitalOut { pin, .. } => {
                    pins.extend(claim(pin, id, &mut errors).map(|p| (id, p)));
                }
                BlockKind::AnalogIn { pin, scale, offset, .. } => {
                    if let Some(p) = claim(pin, id, &mut errors) {
                        if adc_channel(p).is_none() {
                            errors.push(format!("{id}: pin {pin} cannot measure a voltage (use GP26, GP27 or GP28)"));
                        }
                        pins.insert(id, p);
                    }
                    if !(scale.is_finite() && offset.is_finite()) {
                        errors.push(format!("{id}: scale and offset must be numbers"));
                    }
                }
                BlockKind::PwmOut { pin, frequency, .. } => {
                    let Some(p) = claim(pin, id, &mut errors) else { continue };
                    pins.insert(id, p);
                    let Some((div16, top)) = pwm_setting(*frequency).filter(|_| *frequency <= 1e6) else {
                        errors.push(format!("{id}: the PWM frequency must be 8 Hz to 1 MHz"));
                        continue;
                    };
                    let this = Pwm { slice: (p >> 1) & 7, channel: p & 1, div16, top };
                    for (other, o) in &pwm {
                        if o.slice == this.slice && o.channel == this.channel {
                            errors.push(format!("{other} and {id} are on the same PWM channel ({}{}); choose another pin", o.slice, ["A", "B"][o.channel as usize]));
                        } else if o.slice == this.slice && (o.div16, o.top) != (div16, top) {
                            errors.push(format!("{other} and {id} share PWM slice {} and so its frequency; give them the same frequency or choose another pin", o.slice));
                        }
                    }
                    pwm.insert(id, this);
                }
                BlockKind::Encoder { pin, pin_b, index, .. } => {
                    let z = index.as_deref().map(|z| claim(z, id, &mut errors));
                    if let (Some(a), Some(b), None | Some(Some(_))) = (claim(pin, id, &mut errors), claim(pin_b, id, &mut errors), z) {
                        pins.insert(id, a);
                        encoders.push((id, a, b, z.flatten()));
                    }
                }
                _ => {}
            }
        }
        let pair = |list: &[&str], chosen: &Option<String>, what: &str, errors: &mut Vec<String>| -> Option<Vec<String>> {
            let p = chosen.as_deref().unwrap_or(list[0]);
            if list.contains(&p) {
                Some(p.split('/').map(String::from).collect())
            } else {
                errors.push(format!("{what} pins {p} are not possible on the {NAME}; use {}", list.join(", ")));
                None
            }
        };
        let (first, second) = serial_pairs(target, SERIAL_PINS, NAME, serial_use, &mut errors);
        let mut port = |pair: &str, who: &str, errors: &mut Vec<String>| -> Option<(u8, u8, u8)> {
            let (rx, tx) = pair.split_once('/')?;
            let (rx, tx) = (claim(rx, who, errors)?, claim(tx, who, errors)?);
            Some((rx, tx, ((tx + 4) >> 3) & 1))
        };
        let (who, serial_baud) = if serial_use.blocks { ("the serial port", target.serial_baud) } else { ("live tuning", tuning_baud(target)) };
        let serial = first.and_then(|p| port(p, who, &mut errors));
        let tuning_serial = second.and_then(|p| port(p, "live tuning", &mut errors));
        if let (Some(a), Some(b)) = (serial, tuning_serial) {
            if a.2 == b.2 {
                errors.push(format!(
                    "the serial blocks and live tuning would both use UART{} ({} and {}); choose pins of the other UART for one of them",
                    a.2,
                    first.unwrap_or(""),
                    second.unwrap_or("")
                ));
            }
        }
        let mut i2c = None;
        if bus.i2c {
            if let Some(p) = pair(I2C_PINS, &target.i2c_pins, "I²C", &mut errors) {
                if let (Some(scl), Some(sda)) = (claim(&p[0], "I²C", &mut errors), claim(&p[1], "I²C", &mut errors)) {
                    i2c = Some((scl, sda, (sda >> 1) & 1));
                }
            }
        }
        let mut spi = None;
        if !bus.spi.is_empty() {
            if let Some(p) = pair(SPI_PINS, &target.spi_pins, "SPI", &mut errors) {
                let got: Vec<Option<u8>> = p.iter().map(|x| claim(x, "SPI", &mut errors)).collect();
                let mut devices = Vec::new();
                for d in &bus.spi {
                    let (cpsr, scr, clock) = spi_divider(d.frequency);
                    if clock > d.frequency * (1.0 + 1e-9) {
                        errors.push(format!("{}: the slowest SPI clock is {:.1} kHz", d.id, clock / 1e3));
                    }
                    let cr0 = 7 | (d.mode >> 1) << 6 | (d.mode & 1) << 7 | scr << 8;
                    devices.extend(claim(d.cs, d.id, &mut errors).map(|cs| (cs, cr0, cpsr)));
                }
                if let [Some(sck), Some(miso), Some(mosi)] = got[..] {
                    spi = Some(SpiPlan { pins: [sck, miso, mosi], port: (sck >> 3) & 1, devices, use_: bus });
                }
            }
        }
        if errors.is_empty() {
            Ok(Plan { target, ios, pins, pwm, encoders, serial, serial_baud, tuning_serial, i2c, spi, dt_us: dt_us as u32 })
        } else {
            Err(errors.join("\n"))
        }
    }
}

/// The second-stage boot loader that the chip's ROM copies from the first 256 bytes of flash:
/// it sets up the flash interface for plain `03h` reads (any flash chip), then starts the
/// program through its vector table at 0x10000100. Thumb code, assembled from
///
/// ```text
/// push {lr}; ldr r3, =0x18000000; movs r1, #0; str r1, [r3, #8]; movs r1, #4; str r1, [r3, #0x14]
/// ldr r1, =0x001F0300; str r1, [r3]; ldr r1, =0x03000218; ldr r0, =0x180000F4; str r1, [r0]
/// movs r1, #0; str r1, [r3, #4]; movs r1, #1; str r1, [r3, #8]; pop {r0}; cmp r0, #0; beq 1f; bx r0
/// 1: ldr r0, =0x10000100; ldr r1, =0xE000ED08; str r0, [r1]; ldmia r0, {r0, r1}; msr msp, r0; bx r1
/// ```
#[rustfmt::skip]
const BOOT2_CODE: [u8; 76] = [
    0x00, 0xB5, 0x0C, 0x4B, 0x00, 0x21, 0x99, 0x60, 0x04, 0x21, 0x59, 0x61, 0x0A, 0x49, 0x19, 0x60,
    0x0A, 0x49, 0x0B, 0x48, 0x01, 0x60, 0x00, 0x21, 0x59, 0x60, 0x01, 0x21, 0x99, 0x60, 0x01, 0xBC,
    0x00, 0x28, 0x00, 0xD0, 0x00, 0x47, 0x07, 0x48, 0x07, 0x49, 0x08, 0x60, 0x03, 0xC8, 0x80, 0xF3,
    0x08, 0x88, 0x08, 0x47, 0x00, 0x00, 0x00, 0x18, 0x00, 0x03, 0x1F, 0x00, 0x18, 0x02, 0x00, 0x03,
    0xF4, 0x00, 0x00, 0x18, 0x00, 0x01, 0x00, 0x10, 0x08, 0xED, 0x00, 0xE0,
];

/// CRC-32 as the boot ROM checks it (polynomial 0x04C11DB7, not reflected, no final XOR).
pub fn boot2_crc(data: &[u8]) -> u32 {
    data.iter().fold(0xFFFF_FFFF, |crc, &b| {
        (0..8).fold(crc ^ (u32::from(b) << 24), |c, _| if c & 0x8000_0000 != 0 { (c << 1) ^ 0x04C1_1DB7 } else { c << 1 })
    })
}

/// The 256 bytes of the boot loader, with its checksum at the end.
pub fn boot2() -> [u8; 256] {
    let mut b = [0u8; 256];
    b[..BOOT2_CODE.len()].copy_from_slice(&BOOT2_CODE);
    let crc = boot2_crc(&b[..252]);
    b[252..].copy_from_slice(&crc.to_le_bytes());
    b
}

/// Add the board's files to the model's.
pub fn project(model: &Model, name: &str, plan: &Plan, files: &mut Vec<(String, String)>) {
    let head = format!("/* Generated by Numera from model \"{}\" for the {NAME}. Do not edit by hand. */\n", crate::codegen::c_comment(&model.name));
    let mut add = |f: &str, body: String| files.push((f.to_string(), body));
    add("src/main.c", head.clone() + &main_c(model, name, plan));
    add("src/board.h", head.clone() + BOARD_H);
    add("src/board.c", head.clone() + &board_c(model, plan));
    if plan.i2c.is_some() || plan.spi.is_some() {
        add("src/bus.h", head.clone() + &BUS_H.replace("@init@", "void bus_init(void);"));
        add("src/bus.c", head.clone() + &bus_c(plan));
    }
    if let Some((_, _, uart)) = plan.serial {
        add("src/serial.h", head.clone() + &SERIAL_H.replace("@init@", "void serial_init(void);\nvoid serial_interrupt(void);"));
        add("src/serial.c", head.clone() + &serial_c(plan.serial_baud, uart));
    }
    if let Some((_, _, uart)) = plan.tuning_serial {
        add("src/tuning_serial.h", head.clone() + &tuning_port(&SERIAL_H.replace("@init@", "void serial_init(void);\nvoid serial_interrupt(void);")));
        add("src/tuning_serial.c", head.clone() + &tuning_port(&serial_c(tuning_baud(plan.target), uart)));
    }
    add("src/startup.c", head.clone() + &startup_c(plan));
    add("src/rp2040.h", head.clone() + REGISTERS_H);
    add("src/user.h", head.clone() + &USER_H.replace("@name@", name));
    add("src/user.c", USER_C.to_string());
    add("tools/uf2.c", head.clone() + UF2_C);
    add("rp2040.ld", LINKER_SCRIPT.to_string());
    add("arm-none-eabi.cmake", TOOLCHAIN_CMAKE.to_string());
    add("CMakeLists.txt", cmake(name, plan));
    add("README.md", readme(model, name, plan));
}

fn main_c(model: &Model, name: &str, plan: &Plan) -> String {
    let io = io_code(
        model,
        name,
        plan.ios,
        &Access {
            read_pin: &|id| format!("board_read_pin({}u)", plan.pins[id]),
            write_pin: &|id, on| format!("board_write_pin({}u, {on})", plan.pins[id]),
            read_volts: &|id| format!("board_read_volts({}u)", adc_channel(plan.pins[id]).unwrap_or(0)),
            write_duty: &|id, duty| {
                let p = plan.pwm[id];
                format!("board_write_duty({}u, {}u, {}u, {duty})", p.slice, p.channel, p.top)
            },
            read_counts: &|id| format!("board_read_counts({}u)", plan.encoders.iter().position(|e| e.0 == id).unwrap_or(0)),
            read_counts_index: &|id| format!("board_read_counts_index({}u, &at, &index)", plan.encoders.iter().position(|e| e.0 == id).unwrap_or(0)),
        },
    );
    let mut headers = Vec::new();
    if plan.serial.is_some() {
        headers.push("serial.h");
    }
    if plan.target.tuning {
        headers.push("tuning.h");
    }
    if plan.i2c.is_some() || plan.spi.is_some() {
        headers.push("bus.h");
    }
    mcu_main_c(model, name, &io, "TIMER_IRQ_0_Handler", &headers, plan.target.tuning)
}

/// Pad settings: input on, 4 mA, Schmitt trigger, and the resistor.
fn pads(pull: Pull) -> u32 {
    0x52 | match pull {
        Pull::None => 0,
        Pull::Up => 0x08,
        Pull::Down => 0x04,
    }
}

fn board_c(model: &Model, plan: &Plan) -> String {
    let (mut setup, mut safe, mut slices) = (String::new(), String::new(), String::new());
    let mut resets: u32 = 1 << 5 | 1 << 8 | 1 << 21; // io_bank0, pads_bank0, timer
    let mut started: Vec<u8> = Vec::new();
    let mut has_adc = false;
    for io in plan.ios {
        let id = io.id.as_str();
        let Some(&n) = plan.pins.get(id) else { continue };
        match &io.kind {
            BlockKind::DigitalIn { pull, .. } => {
                let _ = writeln!(setup, "    pin_function({n}u, 5u, 0x{:02X}u);  /* {id}: input */", pads(*pull));
            }
            BlockKind::DigitalOut { invert, safe: v, .. } => {
                let _ = writeln!(safe, "    board_write_pin({n}u, {});  /* {id} */", ((*v != 0.0) != *invert) as u8);
                let _ = writeln!(setup, "    SIO_GPIO_OE_SET = 1u << {n};  /* {id}: output */\n    pin_function({n}u, 5u, 0x52u);");
            }
            BlockKind::AnalogIn { .. } => {
                has_adc = true;
                resets |= 1;
                let _ = writeln!(setup, "    pin_function({n}u, 31u, 0x80u);  /* {id}: analog */");
            }
            BlockKind::PwmOut { frequency, invert, safe: v, .. } => {
                let p = plan.pwm[id];
                resets |= 1 << 14;
                if !started.contains(&p.slice) {
                    started.push(p.slice);
                    let _ = writeln!(slices, "    pwm_slice({}u, {}u, {}u);", p.slice, p.div16, p.top);
                }
                let _ = writeln!(safe, "    board_write_duty({}u, {}u, {}u, {});  /* {id} */", p.slice, p.channel, p.top, c_num(*v));
                let _ = writeln!(
                    setup,
                    "    pwm_channel({}u, {}u, {}u);  /* {id}: {frequency} Hz */\n    pin_function({n}u, 4u, 0x52u);",
                    p.slice, p.channel, *invert as u8
                );
            }
            BlockKind::Encoder { pull, .. } => {
                let Some(&(_, a, b, z)) = plan.encoders.iter().find(|e| e.0 == id) else { continue };
                let pads = pads(*pull);
                let _ = writeln!(setup, "    pin_function({a}u, 5u, 0x{pads:02X}u);  /* {id}: encoder */\n    pin_function({b}u, 5u, 0x{pads:02X}u);");
                if let Some(z) = z {
                    let _ = writeln!(setup, "    pin_function({z}u, 5u, 0x{pads:02X}u);  /* {id}: index */");
                }
            }
            _ => {}
        }
    }
    let mut more = String::new();
    if let Some((rx, tx, uart)) = plan.serial {
        resets |= 1 << (22 + uart);
        let _ = writeln!(more, "    pin_function({rx}u, 2u, 0x5Au);  /* serial RX */\n    pin_function({tx}u, 2u, 0x52u);  /* serial TX */\n    serial_init();");
    }
    if let Some((rx, tx, uart)) = plan.tuning_serial {
        resets |= 1 << (22 + uart);
        let _ = writeln!(more, "    pin_function({rx}u, 2u, 0x5Au);  /* live tuning RX */\n    pin_function({tx}u, 2u, 0x52u);  /* live tuning TX */\n    tuning_serial_init();");
    }
    if let Some((scl, sda, port)) = plan.i2c {
        resets |= 1 << (3 + port);
        // with the weak pull-ups of the pins
        let _ = writeln!(more, "    pin_function({scl}u, 3u, 0x5Au);  /* I²C SCL */\n    pin_function({sda}u, 3u, 0x5Au);  /* I²C SDA */");
    }
    if let Some(sp) = &plan.spi {
        resets |= 1 << (16 + sp.port);
        for (pin, what) in sp.pins.iter().zip(["SCK", "MISO", "MOSI"]) {
            let _ = writeln!(more, "    pin_function({pin}u, 1u, 0x{:02X}u);  /* SPI {what} */", if what == "MISO" { 0x5A } else { 0x52 });
        }
        for ((cs, _, _), d) in sp.devices.iter().zip(&sp.use_.spi) {
            let _ = writeln!(more, "    board_write_pin({cs}u, 1);\n    SIO_GPIO_OE_SET = 1u << {cs};\n    pin_function({cs}u, 5u, 0x52u);  /* {}: chip select */", d.id);
        }
    }
    if plan.i2c.is_some() || plan.spi.is_some() {
        more.push_str("    bus_init();\n");
    }
    let mut counters = String::new();
    let mut edges = String::new();
    for (id, a, b, z) in &plan.encoders {
        let _ = writeln!(counters, "    {{ {a}u, {b}u, 0u, 0, {}u, 0u, 0, 0u }},  /* {id} */", z.unwrap_or(0xFF));
        for p in [Some(a), Some(b), z.as_ref()].into_iter().flatten() {
            // both edges
            let _ = writeln!(edges, "    IO_PROC0_INTE({}u) |= 0xCu << {};", p / 8, 4 * (p % 8));
        }
    }
    if !plan.encoders.is_empty() {
        edges.push_str("    encoder_init();\n");
    }
    let start: String = started.iter().map(|s| format!("    PWM_CSR({s}u) |= 1u;\n")).collect();
    // the watchdog counts microseconds, two at a time (erratum RP2040-E1)
    let dog = ((10.0 * model.dt).clamp(1.0, 8.0) * 2e6).round() as u32;
    let mut s = String::from("#include \"board.h\"\n");
    if plan.serial.is_some() {
        s.push_str("#include \"serial.h\"\n");
    }
    if plan.tuning_serial.is_some() {
        s.push_str("#include \"tuning_serial.h\"\n");
    }
    if plan.i2c.is_some() || plan.spi.is_some() {
        s.push_str("#include \"bus.h\"\n");
    }
    s.push_str(BOARD_C_COMMON);
    if has_adc {
        s.push_str(BOARD_C_ADC);
    }
    if !started.is_empty() {
        s.push_str(BOARD_C_PWM);
    }
    if !plan.encoders.is_empty() {
        s.push_str(BOARD_C_ENCODER);
    }
    s.push_str(BOARD_C_INIT);
    let mut s = s
        .replace("@resets@", &format!("0x{resets:07X}u"))
        .replace("@dog@", &format!("{dog}u"))
        .replace("@dt_us@", &format!("{}u", plan.dt_us))
        .replace("@vref@", &c_num(VREF))
        .replace("@slices@", &slices)
        .replace("@start@", &start)
        .replace("@setup@", &setup)
        .replace("@safe@", &safe)
        .replace("@more@", &more)
        .replace("@counters@", &counters)
        .replace("@edges@", &edges)
        .replace("@adc@", if has_adc { "    adc_init();\n" } else { "" });
    // a model without pins of its own (and without serial or buses) calls no pin_function:
    // leave it out, or a build with -Werror stops at an unused static function
    if s.matches("pin_function(").count() == 1 {
        let start = s.find("/* function: 1 SPI").expect("pin_function's comment");
        let end = start + s[start..].find("\n}\n").expect("pin_function's end") + 3;
        s.replace_range(start..end, "");
    }
    s
}

fn serial_c(baud: u32, uart: u8) -> String {
    let bits = baud;
    let baud = baud as f64;
    // as the PL011 divides: 64ths of a step of 16 clocks
    let div = (8.0 * CLOCK / baud).floor() as u32;
    let (ibrd, fbrd) = (div >> 7, (div & 0x7F).div_ceil(2));
    SERIAL_C
        .replace("@uart@", &format!("UART{uart}"))
        .replace("@irq@", &format!("{}u", 20 + uart as u32))
        .replace("@ibrd@", &format!("{ibrd}u"))
        .replace("@fbrd@", &format!("{fbrd}u"))
        .replace("@baud@", &bits.to_string())
}

fn bus_c(plan: &Plan) -> String {
    let i2c = match plan.i2c {
        None => super::stm32::I2C_NONE.to_string(),
        Some((_, _, port)) => {
            // as the Pico SDK sets the controller up
            let speed = plan.target.i2c_speed as f64;
            let period = ((CLOCK + speed / 2.0) / speed).floor() as u32;
            let lcnt = period * 3 / 5;
            let hcnt = period - lcnt;
            I2C_C
                .replace("@i2c@", &format!("I2C{port}"))
                .replace("@hcnt@", &format!("{hcnt}u"))
                .replace("@lcnt@", &format!("{lcnt}u"))
                .replace("@spklen@", &format!("{}u", if lcnt < 16 { 1 } else { lcnt / 16 }))
                .replace("@hold@", &format!("{}u", (CLOCK as u32 * 3) / 10_000_000 + 1))
                .replace("@speed@", &plan.target.i2c_speed.to_string())
        }
    };
    let spi = match &plan.spi {
        None => super::stm32::SPI_NONE.to_string(),
        Some(sp) => {
            let table: String = sp
                .devices
                .iter()
                .zip(&sp.use_.spi)
                .map(|((cs, cr0, cpsr), d)| format!("    {{ {cs}u, {cpsr}u, 0x{cr0:04X}u }},  /* {}: mode {}, {:.0} kHz */\n", d.id, d.mode, spi_divider(d.frequency).2 / 1e3))
                .collect();
            SPI_C.replace("@spi@", &format!("SPI{}", sp.port)).replace("@devices@", &table)
        }
    };
    format!(
        "{}{i2c}{spi}\nvoid bus_init(void)\n{{\n{}{}}}\n",
        super::stm32::BUS_C_HEAD,
        if plan.i2c.is_some() { "    i2c_init();\n" } else { "" },
        if plan.spi.is_some() { "    spi_init();\n" } else { "" }
    )
}

fn startup_c(plan: &Plan) -> String {
    let (mut decl, mut vec) = (String::new(), String::new());
    if let Some((_, _, uart)) = plan.serial {
        decl.push_str("void serial_interrupt(void);\n");
        let _ = writeln!(vec, "    [16 + {}] = serial_interrupt,", 20 + uart);
    }
    if let Some((_, _, uart)) = plan.tuning_serial {
        decl.push_str("void tuning_serial_interrupt(void);\n");
        let _ = writeln!(vec, "    [16 + {}] = tuning_serial_interrupt,", 20 + uart);
    }
    if !plan.encoders.is_empty() {
        decl.push_str("void IO_IRQ_BANK0_Handler(void);\n");
        vec.push_str("    [16 + 13] = IO_IRQ_BANK0_Handler,\n");
    }
    let boot2: String = boot2().chunks(16).map(|c| format!("    {},\n", c.iter().map(|b| format!("0x{b:02X}")).collect::<Vec<_>>().join(", "))).collect();
    STARTUP_C.replace("@decl@", &decl).replace("@vec@", &vec).replace("@boot2@", &boot2)
}

fn cmake(name: &str, plan: &Plan) -> String {
    let mut drivers = String::new();
    if plan.serial.is_some() {
        drivers.push_str(" src/serial.c");
    }
    if plan.tuning_serial.is_some() {
        drivers.push_str(" src/tuning_serial.c");
    }
    if plan.target.tuning {
        drivers.push_str(" src/tuning.c");
    }
    if plan.i2c.is_some() || plan.spi.is_some() {
        drivers.push_str(" src/bus.c");
    }
    let single = if plan.target.precision == Precision::Single {
        format!(
            "# signals are 32-bit floats, which this chip computes faster than 64-bit ones (neither in hardware)
target_compile_definitions({name}.elf PRIVATE REAL_T=float)
# the model's C is float throughout (float literals, sqrtf, powf); time stays double
set_source_files_properties(src/{name}.c PROPERTIES COMPILE_OPTIONS \"-Wdouble-promotion\")
"
        )
    } else {
        String::new()
    };
    CMAKE.replace("@name@", name).replace("@drivers@", &drivers).replace("@single@", &single)
}

fn readme(model: &Model, name: &str, plan: &Plan) -> String {
    let mut s = format!(
        "# {} on the {NAME}\n\nGenerated by Numera. The program runs the model every {} s.\n\n| Block | Pin | Function |\n|---|---|---|\n",
        model.name, model.dt
    );
    for io in plan.ios {
        let both;
        let (pin, what) = match &io.kind {
            BlockKind::DigitalIn { pin, .. } => (pin.as_str(), "digital input".to_string()),
            BlockKind::DigitalOut { pin, .. } => (pin.as_str(), "digital output".into()),
            BlockKind::AnalogIn { pin, .. } => (pin.as_str(), format!("analog input, 0 to {VREF} V")),
            BlockKind::PwmOut { pin, frequency, .. } => {
                let p = plan.pwm[io.id.as_str()];
                (pin.as_str(), format!("PWM, {frequency} Hz (slice {}{})", p.slice, ["A", "B"][p.channel as usize]))
            }
            BlockKind::Encoder { pin, pin_b, counts, index, index_mode, .. } => {
                both = format!("{pin}, {pin_b}") + &index.as_ref().map(|z| format!(", {z}")).unwrap_or_default();
                let z = super::index_text(index.is_some(), *index_mode);
                (both.as_str(), format!("encoder{z}, {counts} counts per turn (edge interrupts)"))
            }
            BlockKind::SerialReceive { signals, .. } => ("serial", format!("receives {}", line_of(signals))),
            BlockKind::SerialTransmit { signals, .. } => ("serial", format!("sends {}", line_of(signals))),
            BlockKind::I2cRead { address, .. } => ("I²C", format!("reads device 0x{address:02X}")),
            BlockKind::I2cWrite { address, .. } => ("I²C", format!("writes device 0x{address:02X}")),
            BlockKind::SpiRead { cs, .. } => (cs.as_str(), "SPI device (chip select), read".to_string()),
            BlockKind::SpiWrite { cs, .. } => (cs.as_str(), "SPI device (chip select), written".to_string()),
            _ => continue,
        };
        let _ = writeln!(s, "| {} | {pin} | {what} |", io.id);
    }
    if !plan.encoders.is_empty() {
        s.push_str("\nEncoders are counted in an interrupt on every edge of both signals, up to about 200 000 edges a second in all.\n");
    }
    if let Some((scl, sda, port)) = plan.i2c {
        let _ = writeln!(
            s,
            "\nI²C runs at {} bit/s with SCL on GP{scl} and SDA on GP{sda} (I2C{port}). The pins pull up only weakly: put a\n4.7 kΩ resistor from each to 3.3 V, unless the device's board has them. A device that does not answer\nmakes its block's `new` output 0 and counts in `bus_errors`; the other blocks go on.",
            plan.target.i2c_speed
        );
    }
    if let Some(sp) = &plan.spi {
        let [k, mi, mo] = sp.pins;
        let _ = writeln!(s, "\nSPI (SPI{}) has SCK on GP{k}, MISO on GP{mi} and MOSI on GP{mo}; each device has its own chip select pin.", sp.port);
    }
    let ports = [(plan.serial, plan.serial_baud, plan.tuning_serial.is_none() && plan.target.tuning), (plan.tuning_serial, tuning_baud(plan.target), true)];
    for (p, baud, tuning) in ports {
        let Some((rx, tx, uart)) = p else { continue };
        let which = if plan.tuning_serial.is_some() && tuning { "Live tuning's serial port" } else { "The serial port" };
        let _ = writeln!(
            s,
            "\n{which} (UART{uart}) runs at {baud} bit/s with RX on GP{rx} and TX on GP{tx}. The Pico's USB port is not a serial\nport for this program: connect a 3.3 V serial adapter, or the Raspberry Pi Debug Probe's UART, to GP{rx}\n(to the adapter's TX), GP{tx} (to its RX) and ground.\n{}",
            super::serial_readme(tuning)
        );
    }
    s + &README.replace("@name@", name)
}

const BOARD_H: &str = r#"#ifndef BOARD_H
#define BOARD_H

#include "rp2040.h"

void board_init(void);
void board_start(void);
void board_safe_outputs(void);

/* For the step: set the alarm for the next one; has the next step come due already? */
void board_step_begin(void);
int board_step_late(void);

void board_watchdog(void);
void board_sleep(void);

int board_read_pin(uint32_t pin);
void board_write_pin(uint32_t pin, int high);
double board_read_volts(uint32_t channel);
void board_write_duty(uint32_t slice, uint32_t channel, uint32_t top, double duty);
/* Counts of encoder k since the last call. */
int32_t board_read_counts(uint32_t k);
/* The same for an encoder with an index pin; *index: a pulse came, *at counts after the last call. */
int32_t board_read_counts_index(uint32_t k, int32_t *at, int32_t *index);

extern volatile uint32_t steps;     /* steps done */
extern volatile uint32_t overruns;  /* steps that took longer than the sample time */

#endif
"#;

const REGISTERS_H: &str = r#"/* The registers of the RP2040 that this program uses (RP2040 datasheet). */
#ifndef RP2040_H
#define RP2040_H

#include <stdint.h>

#ifndef REG
#define REG(address) (*(volatile uint32_t *)(address))
#endif

#define RESETS_RESET        REG(0x4000C000u)
#define RESETS_DONE         REG(0x4000C008u)
#define PSM_WDSEL           REG(0x40010008u)

#define CLK_REF_CTRL        REG(0x40008030u)
#define CLK_REF_SELECTED    REG(0x40008038u)
#define CLK_SYS_CTRL        REG(0x4000803Cu)
#define CLK_SYS_SELECTED    REG(0x40008044u)
#define CLK_PERI_CTRL       REG(0x40008048u)
#define CLK_ADC_CTRL        REG(0x40008060u)
#define CLK_SYS_RESUS_CTRL  REG(0x40008078u)

#define XOSC_CTRL           REG(0x40024000u)
#define XOSC_STATUS         REG(0x40024004u)
#define XOSC_STARTUP        REG(0x4002400Cu)

#define PLL_SYS             0x40028000u
#define PLL_USB             0x4002C000u
#define PLL_CS(p)           REG((p) + 0x0u)
#define PLL_PWR(p)          REG((p) + 0x4u)
#define PLL_FBDIV(p)        REG((p) + 0x8u)
#define PLL_PRIM(p)         REG((p) + 0xCu)

#define WATCHDOG_CTRL       REG(0x40058000u)
#define WATCHDOG_LOAD       REG(0x40058004u)
#define WATCHDOG_TICK       REG(0x4005802Cu)

#define TIMER_ALARM0        REG(0x40054010u)
#define TIMER_RAWL          REG(0x40054028u)
#define TIMER_INTR          REG(0x40054034u)
#define TIMER_INTE          REG(0x40054038u)

#define IO_GPIO_CTRL(n)     REG(0x40014004u + 8u * (n))
#define IO_INTR(k)          REG(0x400140F0u + 4u * (k))
#define IO_PROC0_INTE(k)    REG(0x40014100u + 4u * (k))
#define PADS_GPIO(n)        REG(0x4001C004u + 4u * (n))

#define SIO_GPIO_IN         REG(0xD0000004u)
#define SIO_GPIO_OUT_SET    REG(0xD0000014u)
#define SIO_GPIO_OUT_CLR    REG(0xD0000018u)
#define SIO_GPIO_OE_SET     REG(0xD0000024u)

#define PWM_CSR(s)          REG(0x40050000u + 0x14u * (s))
#define PWM_DIV(s)          REG(0x40050004u + 0x14u * (s))
#define PWM_CC(s)           REG(0x4005000Cu + 0x14u * (s))
#define PWM_TOP(s)          REG(0x40050010u + 0x14u * (s))

#define ADC_CS              REG(0x4004C000u)
#define ADC_RESULT          REG(0x4004C004u)

#define UART0               0x40034000u
#define UART1               0x40038000u
#define UART_DR(u)          REG((u) + 0x00u)
#define UART_FR(u)          REG((u) + 0x18u)
#define UART_IBRD(u)        REG((u) + 0x24u)
#define UART_FBRD(u)        REG((u) + 0x28u)
#define UART_LCR_H(u)       REG((u) + 0x2Cu)
#define UART_CR(u)          REG((u) + 0x30u)
#define UART_IMSC(u)        REG((u) + 0x38u)
#define UART_ICR(u)         REG((u) + 0x44u)

#define I2C0                0x40044000u
#define I2C1                0x40048000u
#define I2C_CON(i)          REG((i) + 0x00u)
#define I2C_TAR(i)          REG((i) + 0x04u)
#define I2C_DATA_CMD(i)     REG((i) + 0x10u)
#define I2C_FS_SCL_HCNT(i)  REG((i) + 0x1Cu)
#define I2C_FS_SCL_LCNT(i)  REG((i) + 0x20u)
#define I2C_RAW_INTR(i)     REG((i) + 0x34u)
#define I2C_RX_TL(i)        REG((i) + 0x38u)
#define I2C_TX_TL(i)        REG((i) + 0x3Cu)
#define I2C_CLR_TX_ABRT(i)  REG((i) + 0x54u)
#define I2C_CLR_STOP_DET(i) REG((i) + 0x60u)
#define I2C_ENABLE(i)       REG((i) + 0x6Cu)
#define I2C_RXFLR(i)        REG((i) + 0x78u)
#define I2C_SDA_HOLD(i)     REG((i) + 0x7Cu)
#define I2C_FS_SPKLEN(i)    REG((i) + 0xA0u)

#define SPI0                0x4003C000u
#define SPI1                0x40040000u
#define SPI_CR0(s)          REG((s) + 0x00u)
#define SPI_CR1(s)          REG((s) + 0x04u)
#define SPI_DR(s)           REG((s) + 0x08u)
#define SPI_SR(s)           REG((s) + 0x0Cu)
#define SPI_CPSR(s)         REG((s) + 0x10u)

#define NVIC_ISER           REG(0xE000E100u)
#define NVIC_IPR(n)         REG(0xE000E400u + 4u * (n))

#ifdef __arm__
#define WAIT_FOR_INTERRUPT() __asm__ volatile("wfi")
static inline uint32_t irq_lock(void)
{
    uint32_t state;
    __asm__ volatile("mrs %0, primask\n\tcpsid i" : "=r"(state) : : "memory");
    return state;
}
static inline void irq_unlock(uint32_t state)
{
    __asm__ volatile("msr primask, %0" : : "r"(state) : "memory");
}
#else  /* tests on a computer */
#define WAIT_FOR_INTERRUPT() ((void)0)
static inline uint32_t irq_lock(void) { return 0u; }
static inline void irq_unlock(uint32_t state) { (void)state; }
#endif

/* Priorities 0 (most urgent) to 3; the Cortex-M0+ has two bits of them. */
static inline void irq_enable(uint32_t irq, uint32_t priority)
{
    const uint32_t shift = 8u * (irq & 3u) + 6u;
    NVIC_IPR(irq >> 2) = (NVIC_IPR(irq >> 2) & ~(3u << shift)) | (priority << shift);
    NVIC_ISER = 1u << irq;
}

#endif
"#;

const BOARD_C_COMMON: &str = r#"
#define TIMEOUT 1000000u

static uint32_t next_step;  /* timer microseconds when the next step is due */

/* Takes peripherals out of reset. */
static void unreset(uint32_t bits)
{
    uint32_t n;
    RESETS_RESET &= ~bits;
    for (n = 0; n < TIMEOUT && (RESETS_DONE & bits) != bits; ++n) { }
}

/* function: 1 SPI, 2 UART, 3 I2C, 4 PWM, 5 software (SIO), 31 none (analog). */
static void pin_function(uint32_t pin, uint32_t function, uint32_t pads)
{
    PADS_GPIO(pin) = pads;
    IO_GPIO_CTRL(pin) = function;
}

int board_read_pin(uint32_t pin)
{
    return (int)((SIO_GPIO_IN >> pin) & 1u);
}

void board_write_pin(uint32_t pin, int high)
{
    if (high) SIO_GPIO_OUT_SET = 1u << pin;
    else SIO_GPIO_OUT_CLR = 1u << pin;
}

static void pll_init(uint32_t pll, uint32_t feedback, uint32_t post1, uint32_t post2)
{
    PLL_CS(pll) = 1u;
    PLL_FBDIV(pll) = feedback;
    PLL_PWR(pll) = (1u << 2) | (1u << 3);  /* oscillator on */
    while (!(PLL_CS(pll) & (1u << 31))) { }
    PLL_PRIM(pll) = (post1 << 16) | (post2 << 12);
    PLL_PWR(pll) = 1u << 2;  /* dividers on */
}

/* 125 MHz from the 12 MHz crystal, for the processor and the peripherals, and 48 MHz for the
 * converter. If the crystal does not start, the watchdog restarts the board. */
static void clock_init(void)
{
    CLK_SYS_RESUS_CTRL = 0u;
    CLK_SYS_CTRL &= ~1u;  /* on the ring oscillator while the rest changes */
    while (CLK_SYS_SELECTED != 1u) { }
    CLK_REF_CTRL &= ~3u;
    while (CLK_REF_SELECTED != 1u) { }
    XOSC_CTRL = 0xAA0u;
    XOSC_STARTUP = 47u;   /* 1 ms */
    XOSC_CTRL = 0xAA0u | (0xFABu << 12);
    while (!(XOSC_STATUS & (1u << 31))) { }
    RESETS_RESET |= (1u << 12) | (1u << 13);
    unreset((1u << 12) | (1u << 13));
    pll_init(PLL_SYS, 125u, 6u, 2u);  /* 12 MHz * 125 / 6 / 2 */
    pll_init(PLL_USB, 40u, 5u, 2u);   /* 12 MHz * 40 / 5 / 2 */
    CLK_REF_CTRL = 2u;
    while (CLK_REF_SELECTED != 4u) { }
    WATCHDOG_TICK = 12u | (1u << 9);  /* microseconds from the crystal */
    CLK_SYS_CTRL = 0u;
    CLK_SYS_CTRL = 1u;
    while (CLK_SYS_SELECTED != 2u) { }
    CLK_PERI_CTRL = 1u << 11;
    CLK_ADC_CTRL = 1u << 11;
}

void board_watchdog(void)
{
    WATCHDOG_LOAD = @dog@;
}

static void watchdog_init(void)
{
    PSM_WDSEL = 0x1FFFCu;  /* a restart resets all but the oscillators */
    WATCHDOG_TICK = 6u | (1u << 9);  /* about 1 MHz from the ring oscillator, until the crystal runs */
    board_watchdog();
    WATCHDOG_CTRL = (1u << 30) | (7u << 24);  /* on; paused while a debugger holds the processor */
}

void board_step_begin(void)
{
    uint32_t now;
    TIMER_INTR = 1u;
    next_step += @dt_us@;
    now = TIMER_RAWL;
    if ((int32_t)(next_step - now) <= 0) next_step = now + @dt_us@;  /* far behind: go on from now */
    TIMER_ALARM0 = next_step;
}

int board_step_late(void)
{
    return (int32_t)(TIMER_RAWL - next_step) >= 0;
}

void board_sleep(void)
{
    WAIT_FOR_INTERRUPT();
}
"#;

const BOARD_C_ADC: &str = r#"
static void adc_init(void)
{
    uint32_t n;
    ADC_CS = 1u;
    for (n = 0; n < 10000u && !(ADC_CS & (1u << 8)); ++n) { }
}

double board_read_volts(uint32_t channel)
{
    uint32_t n;
    ADC_CS = 1u | (channel << 12) | (1u << 2);  /* 2 us per measurement */
    for (n = 0; n < 10000u && !(ADC_CS & (1u << 8)); ++n) { }
    return (double)(ADC_RESULT & 0xFFFu) * (@vref@ / 4095.0);
}
"#;

const BOARD_C_PWM: &str = r#"
/* div16: the clock divider in 16ths; the counter runs from 0 to top. */
static void pwm_slice(uint32_t slice, uint32_t div16, uint32_t top)
{
    PWM_DIV(slice) = div16;
    PWM_TOP(slice) = top;
}

static void pwm_channel(uint32_t slice, uint32_t channel, uint32_t inverted)
{
    if (inverted) PWM_CSR(slice) |= 1u << (2u + channel);
}

void board_write_duty(uint32_t slice, uint32_t channel, uint32_t top, double duty)
{
    const uint32_t shift = 16u * channel;
    uint32_t level;
    if (!(duty > 0.0)) duty = 0.0;  /* also when it is not a number */
    if (duty > 1.0) duty = 1.0;
    level = (uint32_t)(duty * (double)(top + 1u) + 0.5);
    PWM_CC(slice) = (PWM_CC(slice) & ~(0xFFFFu << shift)) | (level << shift);
}
"#;

const BOARD_C_ENCODER: &str = r#"
/* Pins A and B, their last state and the counts not yet read; the index pin (0xFF: none), its
 * level, and the counts not yet read at its last pulse. */
static struct {
    uint8_t a, b, state;
    volatile int32_t count;
    uint8_t z, z_level;
    volatile int32_t at;
    volatile uint8_t index;
} encoders[] = {
@counters@};

#define N_ENCODERS (sizeof encoders / sizeof encoders[0])

/* A step of the state (A, B) to the next, by old * 4 + new: +1 when A leads. */
static const int8_t STEPS[16] = { 0, -1, 1, 0, 1, 0, 0, -1, -1, 0, 0, 1, 0, 1, -1, 0 };

static void encoder_states(void)
{
    const uint32_t in = SIO_GPIO_IN;
    uint32_t k;
    for (k = 0; k < N_ENCODERS; ++k) {
        const uint8_t now = (uint8_t)(((in >> encoders[k].a) & 1u) << 1 | ((in >> encoders[k].b) & 1u));
        encoders[k].count += STEPS[encoders[k].state << 2 | now];
        encoders[k].state = now;
        if (encoders[k].z != 0xFFu) {
            const uint8_t level = (uint8_t)((in >> encoders[k].z) & 1u);
            if (level && !encoders[k].z_level) {  /* the index pulse begins */
                encoders[k].at = encoders[k].count;
                encoders[k].index = 1u;
            }
            encoders[k].z_level = level;
        }
    }
}

static void encoder_init(void)
{
    uint32_t k;
    encoder_states();
    for (k = 0; k < N_ENCODERS; ++k) encoders[k].count = 0, encoders[k].index = 0u;
    irq_enable(13u, 0u);
}

/* Every edge of an encoder's pins. */
void IO_IRQ_BANK0_Handler(void)
{
    uint32_t k;
    for (k = 0; k < 4u; ++k) IO_INTR(k) = IO_INTR(k);
    encoder_states();
}

int32_t board_read_counts(uint32_t k)
{
    const uint32_t lock = irq_lock();
    const int32_t moved = encoders[k].count;
    encoders[k].count = 0;
    irq_unlock(lock);
    return moved;
}

int32_t board_read_counts_index(uint32_t k, int32_t *at, int32_t *index)
{
    const uint32_t lock = irq_lock();
    const int32_t moved = encoders[k].count;
    *at = encoders[k].at;
    *index = encoders[k].index;
    encoders[k].count = 0;
    encoders[k].index = 0u;
    irq_unlock(lock);
    return moved;
}
"#;

const BOARD_C_INIT: &str = r#"
/* The outputs' safe values, at the start and in the fault state. Weak: a function of the same
 * name in your own code replaces it. */
#if defined(_WIN32)
/* (a host build on Windows only, for tests: PE/COFF has no usable weak definitions) */
void board_safe_outputs(void)
#else
__attribute__((weak)) void board_safe_outputs(void)
#endif
{
@safe@}

void board_init(void)
{
    watchdog_init();
    /* everything but the flash, the PLLs (the clock may run from one) and USB */
    RESETS_RESET |= 0x1FFFFFFu & ~((1u << 6) | (1u << 9) | (1u << 12) | (1u << 13) | (1u << 18) | (1u << 24));
    clock_init();
    unreset(@resets@);
@slices@    board_safe_outputs();
@setup@@start@@adc@@more@@edges@}

/* Starts the steps; everything else is ready. */
void board_start(void)
{
    next_step = TIMER_RAWL + @dt_us@;
    TIMER_ALARM0 = next_step;
    TIMER_INTE = 1u;
    irq_enable(0u, 2u);
    board_watchdog();
}
"#;

const SERIAL_C: &str = r#"#include "serial.h"
#include "rp2040.h"

#define UART @uart@
#define SIZE 512u  /* a power of 2 */

/* The counters run on; their difference is the number of characters in the queue. */
static volatile uint8_t received[SIZE], sending[SIZE];
static volatile uint32_t rx_in, rx_out, rx_lost, tx_in, tx_out;
volatile uint32_t serial_lost;

/* @baud@ bit/s, 8 data bits, no parity, 1 stop bit. */
void serial_init(void)
{
    UART_IBRD(UART) = @ibrd@;
    UART_FBRD(UART) = @fbrd@;
    UART_LCR_H(UART) = (3u << 5) | (1u << 4);  /* 8 bits, with the queues of the UART */
    UART_IMSC(UART) = (1u << 4) | (1u << 6);   /* received; silence after a character */
    UART_CR(UART) = 1u | (1u << 8) | (1u << 9);
    irq_enable(@irq@, 1u);
}

/* Moves characters into the UART's queue; with interrupts locked. */
static void pump(void)
{
    while (tx_out != tx_in && !(UART_FR(UART) & (1u << 5))) {
        UART_DR(UART) = sending[tx_out % SIZE];
        ++tx_out;
    }
    if (tx_out != tx_in) UART_IMSC(UART) |= 1u << 5;
    else UART_IMSC(UART) &= ~(1u << 5);
}

void serial_interrupt(void)
{
    uint32_t n;
    for (n = 0; n < 64u && !(UART_FR(UART) & (1u << 4)); ++n) {
        const uint32_t c = UART_DR(UART);
        /* after a loss nothing more is taken until serial_read has reported it */
        if ((c & 0xF00u) || rx_in - rx_out == SIZE) rx_lost = 1u;
        if (!rx_lost) {
            received[rx_in % SIZE] = (uint8_t)c;
            ++rx_in;
        }
    }
    UART_ICR(UART) = 0x7C0u;  /* time-out and errors */
    pump();
}

int serial_read(void)
{
    const uint32_t lock = irq_lock();
    int c = -1;
    if (rx_out != rx_in) {
        c = received[rx_out % SIZE];
        ++rx_out;
    } else if (rx_lost) {
        rx_lost = 0u;
        c = -2;
    }
    irq_unlock(lock);
    return c;
}

void serial_write(const char *text, unsigned n)
{
    const uint32_t lock = irq_lock();
    if (SIZE - (tx_in - tx_out) < n) {
        ++serial_lost;
    } else {
        unsigned k;
        for (k = 0; k < n; ++k) {
            sending[tx_in % SIZE] = (uint8_t)text[k];
            ++tx_in;
        }
        pump();
    }
    irq_unlock(lock);
}
"#;

/* The DesignWare I²C controller of the RP2040, polled. */
const I2C_C: &str = r#"
#define I2C @i2c@
#define TX_EMPTY (1u << 4)
#define TX_ABRT  (1u << 6)
#define STOP_DET (1u << 9)
#define READ     (1u << 8)
#define STOP     (1u << 9)
#define RESTART  (1u << 10)

static void i2c_init(void)  /* @speed@ bit/s */
{
    I2C_ENABLE(I2C) = 0u;
    /* master, fast mode timing registers, repeated starts, no slave, empty means sent */
    I2C_CON(I2C) = 1u | (2u << 1) | (1u << 5) | (1u << 6) | (1u << 8);
    I2C_FS_SCL_HCNT(I2C) = @hcnt@;
    I2C_FS_SCL_LCNT(I2C) = @lcnt@;
    I2C_FS_SPKLEN(I2C) = @spklen@;
    I2C_SDA_HOLD(I2C) = @hold@;
    I2C_TX_TL(I2C) = 0u;
    I2C_RX_TL(I2C) = 0u;
    I2C_ENABLE(I2C) = 1u;
}

int i2c_transfer(uint8_t address, const uint8_t *out, unsigned n_out, uint8_t *in, unsigned n_in)
{
    unsigned k;
    uint32_t w = 0;
    int fault = 0;
    I2C_ENABLE(I2C) = 0u;
    I2C_TAR(I2C) = address;
    I2C_ENABLE(I2C) = 1u;
    for (k = 0; k < n_out && !fault; ++k) {
        I2C_DATA_CMD(I2C) = out[k] | (k + 1u == n_out && n_in == 0u ? STOP : 0u);
        for (w = 0; w < WAIT && !(I2C_RAW_INTR(I2C) & (TX_EMPTY | TX_ABRT)); ++w) { }
        fault = w == WAIT || (I2C_RAW_INTR(I2C) & TX_ABRT);
    }
    for (k = 0; k < n_in && !fault; ++k) {
        I2C_DATA_CMD(I2C) = READ | (k == 0u && n_out > 0u ? RESTART : 0u) | (k + 1u == n_in ? STOP : 0u);
        for (w = 0; w < WAIT && !I2C_RXFLR(I2C) && !(I2C_RAW_INTR(I2C) & TX_ABRT); ++w) { }
        if (I2C_RXFLR(I2C)) in[k] = (uint8_t)I2C_DATA_CMD(I2C);
        else fault = 1;
    }
    /* the controller ends with a stop condition, also after a fault */
    (void)I2C_CLR_TX_ABRT(I2C);
    for (w = 0; w < WAIT && !(I2C_RAW_INTR(I2C) & STOP_DET); ++w) { }
    (void)I2C_CLR_STOP_DET(I2C);
    if (fault) {
        ++bus_errors;
        return -1;
    }
    return 0;
}
"#;

const SPI_C: &str = r#"
#define SPI @spi@

/* Chip select pin, clock prescaler and settings of each device. */
static const struct { uint8_t pin, cpsr; uint16_t cr0; } devices[] = {
@devices@};

static void spi_init(void)
{
    SPI_CR1(SPI) = 0u;
}

int spi_transfer(unsigned k, const uint8_t *out, uint8_t *in, unsigned n)
{
    unsigned i;
    uint32_t w;
    int ok = 0;
    SPI_CR1(SPI) = 0u;
    SPI_CR0(SPI) = devices[k].cr0;
    SPI_CPSR(SPI) = devices[k].cpsr;
    SPI_CR1(SPI) = 2u;
    for (w = 0; w < 16u && (SPI_SR(SPI) & 4u); ++w) (void)SPI_DR(SPI);  /* old bytes */
    board_write_pin(devices[k].pin, 0);
    for (i = 0; i < n && ok == 0; ++i) {
        for (w = 0; w < WAIT && !(SPI_SR(SPI) & 2u); ++w) { }
        SPI_DR(SPI) = out ? out[i] : 0u;
        for (w = 0; w < WAIT && !(SPI_SR(SPI) & 4u); ++w) { }
        if (w == WAIT) ok = -1;
        else if (in) in[i] = (uint8_t)SPI_DR(SPI);
        else (void)SPI_DR(SPI);
    }
    for (w = 0; w < WAIT && (SPI_SR(SPI) & 0x10u); ++w) { }
    board_write_pin(devices[k].pin, 1);
    if (ok != 0) ++bus_errors;
    return ok;
}
"#;

const STARTUP_C: &str = r#"#include "board.h"

extern uint32_t _estack, _sidata, _sdata, _edata, _sbss, _ebss;
int main(void);
void Reset_Handler(void);
void TIMER_IRQ_0_Handler(void);
@decl@
/* A crash: make the outputs safe; the watchdog then restarts the board. */
static void Fault_Handler(void)
{
    (void)irq_lock();
    board_safe_outputs();
    for (;;) { }
}

typedef void (*handler_t)(void);

/* The boot loader at the start of the flash (see the Numera source for its instructions). */
__attribute__((section(".boot2"), used))
static const uint8_t boot2[256] = {
@boot2@};

__attribute__((section(".isr_vector"), used))
static const handler_t vectors[16 + 32] = {
    [0] = (handler_t)&_estack,
    [1] = Reset_Handler,
    [2] = Fault_Handler,
    [3] = Fault_Handler,
    [11] = Fault_Handler,
    [14] = Fault_Handler,
    [15] = Fault_Handler,
    [16 + 0] = TIMER_IRQ_0_Handler,
@vec@};

void Reset_Handler(void)
{
    volatile uint32_t *to = &_sdata;
    const uint32_t *from = &_sidata;
    while (to < &_edata) *to++ = *from++;
    for (to = &_sbss; to < &_ebss; ++to) *to = 0u;
    (void)main();
    Fault_Handler();
}
"#;

const LINKER_SCRIPT: &str = r#"/* RP2040 on the Raspberry Pi Pico: 2 MB flash, 264 KB RAM. */
ENTRY(Reset_Handler)

MEMORY
{
    FLASH (rx)  : ORIGIN = 0x10000000, LENGTH = 2048K
    RAM   (rwx) : ORIGIN = 0x20000000, LENGTH = 264K
}

_estack = ORIGIN(RAM) + LENGTH(RAM);
_min_stack = 4K;  /* the linker complains if less is left */

SECTIONS
{
    .boot2 : { KEEP(*(.boot2)) } > FLASH
    .isr_vector : { KEEP(*(.isr_vector)) } > FLASH
    .text : { *(.text .text.*) *(.rodata .rodata.*) . = ALIGN(4); } > FLASH
    .ARM.exidx : { *(.ARM.exidx* .gnu.linkonce.armexidx.*) . = ALIGN(4); } > FLASH
    .data : { . = ALIGN(4); _sdata = .; *(.data .data.*) . = ALIGN(4); _edata = .; } > RAM AT > FLASH
    _sidata = LOADADDR(.data);
    .bss (NOLOAD) : { . = ALIGN(4); _sbss = .; *(.bss .bss.* COMMON) . = ALIGN(4); _ebss = .; } > RAM
    end = _ebss;
    /DISCARD/ : { *(.ARM.extab* .gnu.linkonce.armextab.*) }
}

ASSERT(SIZEOF(.boot2) == 256, "the boot loader must be 256 bytes")
ASSERT(ADDR(.isr_vector) == 0x10000100, "the vectors must follow the boot loader")
ASSERT(_ebss + _min_stack <= _estack, "not enough RAM")
"#;

const TOOLCHAIN_CMAKE: &str = r#"set(CMAKE_SYSTEM_NAME Generic)
set(CMAKE_SYSTEM_PROCESSOR arm)
set(CMAKE_C_COMPILER arm-none-eabi-gcc)
set(CMAKE_OBJCOPY arm-none-eabi-objcopy)
set(CMAKE_SIZE arm-none-eabi-size)
set(CMAKE_TRY_COMPILE_TARGET_TYPE STATIC_LIBRARY)
"#;

const CMAKE: &str = r#"# Generated by Numera. See README.md.
cmake_minimum_required(VERSION 3.16)
if(NOT CMAKE_TOOLCHAIN_FILE)
  set(CMAKE_TOOLCHAIN_FILE ${CMAKE_CURRENT_SOURCE_DIR}/arm-none-eabi.cmake)
endif()
if(NOT CMAKE_BUILD_TYPE)
  set(CMAKE_BUILD_TYPE Release)
endif()
project(@name@ C)

# your own files: src/user*.c
file(GLOB USER_SOURCES CONFIGURE_DEPENDS src/user*.c)
add_executable(@name@.elf src/main.c src/board.c src/startup.c src/@name@.c@drivers@ ${USER_SOURCES})
set(CPU -mcpu=cortex-m0plus -mthumb)
target_compile_options(@name@.elf PRIVATE ${CPU} -std=c99 -O2 -g -Wall -Wextra -ffunction-sections -fdata-sections)
@single@target_link_options(@name@.elf PRIVATE ${CPU} -nostartfiles -specs=nano.specs -specs=nosys.specs
  -T${CMAKE_CURRENT_SOURCE_DIR}/rp2040.ld -Wl,--gc-sections -Wl,-Map=@name@.map)
target_link_libraries(@name@.elf PRIVATE m)
set_target_properties(@name@.elf PROPERTIES LINK_DEPENDS ${CMAKE_CURRENT_SOURCE_DIR}/rp2040.ld)
add_custom_command(TARGET @name@.elf POST_BUILD
  COMMAND ${CMAKE_OBJCOPY} -O binary $<TARGET_FILE:@name@.elf> @name@.bin
  COMMAND ${CMAKE_SIZE} $<TARGET_FILE:@name@.elf>)

# The UF2 file to copy onto the board, made by a small program for this computer.
find_program(HOST_CC NAMES cc gcc clang)
if(HOST_CC)
  add_custom_command(OUTPUT uf2conv
    COMMAND ${HOST_CC} -O2 -o ${CMAKE_CURRENT_BINARY_DIR}/uf2conv ${CMAKE_CURRENT_SOURCE_DIR}/tools/uf2.c
    DEPENDS ${CMAKE_CURRENT_SOURCE_DIR}/tools/uf2.c)
  add_custom_command(OUTPUT @name@.uf2
    COMMAND ${CMAKE_CURRENT_BINARY_DIR}/uf2conv @name@.bin @name@.uf2
    DEPENDS @name@.elf uf2conv)
  add_custom_target(uf2 ALL DEPENDS @name@.uf2)
else()
  message(WARNING "no C compiler for this computer: no UF2 file; flash the .elf with a debug probe")
endif()

add_custom_target(flash
  COMMAND openocd -f interface/cmsis-dap.cfg -f target/rp2040.cfg -c "adapter speed 5000" -c "program @name@.elf verify reset exit"
  DEPENDS @name@.elf)
"#;

const UF2_C: &str = r#"/* Turns the program's binary image for the RP2040's flash into a UF2 file, which the board takes
 * when it shows up as a USB drive. */
#include <stdio.h>
#include <stdint.h>
#include <string.h>

static void put32(unsigned char *p, uint32_t v)
{
    p[0] = (unsigned char)v;
    p[1] = (unsigned char)(v >> 8);
    p[2] = (unsigned char)(v >> 16);
    p[3] = (unsigned char)(v >> 24);
}

int main(int argc, char **argv)
{
    static unsigned char image[2u << 20];
    unsigned char block[512];
    FILE *in, *out;
    size_t n;
    uint32_t k, blocks;
    if (argc != 3) {
        fprintf(stderr, "usage: uf2conv program.bin program.uf2\n");
        return 2;
    }
    in = fopen(argv[1], "rb");
    if (!in) {
        perror(argv[1]);
        return 1;
    }
    n = fread(image, 1, sizeof image, in);
    if (!feof(in)) {
        fprintf(stderr, "%s: larger than the 2 MB of flash\n", argv[1]);
        return 1;
    }
    fclose(in);
    out = fopen(argv[2], "wb");
    if (!out) {
        perror(argv[2]);
        return 1;
    }
    blocks = (uint32_t)((n + 255u) / 256u);
    for (k = 0; k < blocks; ++k) {
        const size_t at = 256u * k, size = n - at < 256u ? n - at : 256u;
        memset(block, 0, sizeof block);
        put32(block, 0x0A324655u);           /* "UF2\n" */
        put32(block + 4, 0x9E5D5157u);
        put32(block + 8, 0x00002000u);       /* the family is given */
        put32(block + 12, 0x10000000u + (uint32_t)at);
        put32(block + 16, 256u);
        put32(block + 20, k);
        put32(block + 24, blocks);
        put32(block + 28, 0xE48BFF56u);      /* RP2040 */
        memcpy(block + 32, image + at, size);
        put32(block + 508, 0x0AB16F30u);
        if (fwrite(block, 1, sizeof block, out) != sizeof block) {
            perror(argv[2]);
            return 1;
        }
    }
    return fclose(out) == 0 ? 0 : 1;
}
"#;

const README: &str = r#"
## Build and flash

You need CMake and the Arm compiler (`arm-none-eabi-gcc` with newlib).

```bash
cmake -B build
cmake --build build
```

Then hold the Pico's BOOTSEL button while you plug it in: it shows up as a USB drive named RPI-RP2.
Copy `build/@name@.uf2` onto it; the board restarts with the program. With a Raspberry Pi Debug
Probe and OpenOCD, `cmake --build build --target flash` does it without the button.

## What is in here

- `src/@name@.c`, `src/@name@.h`: the model.
- `src/main.c`: connects the model to the pins and runs it from a timer interrupt.
- `src/board.c`, `src/startup.c`, `rp2040.ld`: clocks, drivers, the boot loader, start-up and memory layout.
- `tools/uf2.c`: makes the UF2 file; the build compiles it for your computer.
- `src/user.c`: **your own code**. Generating again keeps this file and replaces all others.
- `host_test/main.c`: runs the model on your computer and prints its outports.

The processor has no floating-point unit, so a step costs more time than on boards that have one:
32-bit numbers (the model's precision setting) help. If steps stop (a crash, or steps that take too
long), the watchdog restarts the board; the outputs have their safe values from the start. `steps`
and `overruns` can be watched in a debugger: `overruns` counts the steps that took longer than the
sample time.
"#;
