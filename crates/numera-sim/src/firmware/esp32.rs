//! ESP32 (ESP32-DevKitC and boards like it): an ESP-IDF project. The drivers are Espressif's
//! (GPIO, LEDC, the one-shot ADC with its calibration, PCNT, TWAI, UART, I²C master, SPI master,
//! GPTimer), so the project needs ESP-IDF 5.2 or later; the step runs in a task of its own on the
//! second core, woken by a hardware timer.

use super::{check_bus, check_can, check_serial, io_code, serial_pairs, tuning_baud, tuning_port, line_of, mcu_main_c, message_bytes, Access, BoardInfo, BusUse, Io, BUS_H, SERIAL_H, USER_C, USER_H};
use crate::codegen::c_num;
use crate::model::{BlockKind, Model, Precision, Pull, Target};
use std::collections::HashMap;
use std::fmt::Write;

pub const ID: &str = "esp32_devkitc";
const NAME: &str = "ESP32-DevKitC";
/// The converter's largest reading with 12 dB attenuation, roughly.
pub const FULL_SCALE: f64 = 3.1;
/// The SPI controller's clock; the SPI clock is a whole fraction of it.
const APB: f64 = 80e6;
/// Fastest SPI clock that we offer (reads through the GPIO matrix are slower than writes).
const SPI_MAX: f64 = 20e6;

/// The pins on the board's headers; 6 to 11 belong to the flash, and 37 and 38 are not led out.
const PINS: &[u8] = &[0, 1, 2, 3, 4, 5, 12, 13, 14, 15, 16, 17, 18, 19, 21, 22, 23, 25, 26, 27, 32, 33, 34, 35, 36, 39];

fn input_only(pin: u8) -> bool {
    pin >= 34
}

fn label(pin: u8) -> &'static str {
    match pin {
        0 => "BOOT button, low when pressed; strapping pin",
        1 | 3 => "USB serial port (UART0)",
        2 => "strapping pin; LED on many boards",
        5 | 12 | 15 => "strapping pin",
        21 | 22 => "I²C",
        18 | 19 | 23 => "SPI (VSPI)",
        34..=39 => "input only, no pull resistors",
        _ => "",
    }
}

/// ADC1 channel of a pin (ADC2 is not offered: Wi-Fi takes it).
fn adc_channel(pin: u8) -> Option<u8> {
    match pin {
        32..=35 => Some(pin - 28),
        36..=39 => Some(pin - 36),
        _ => None,
    }
}

pub fn info() -> BoardInfo {
    let pins = PINS
        .iter()
        .map(|&n| {
            let mut can = vec!["digital", "encoder"];
            if !input_only(n) {
                can.push("pwm");
            }
            if adc_channel(n).is_some() {
                can.push("analog");
            }
            (format!("GPIO{n}"), can, label(n))
        })
        .collect();
    BoardInfo { id: ID, name: NAME, chip: "ESP32", pins, can_pins: CAN_PINS, serial_pins: SERIAL_PINS, i2c_pins: I2C_PINS, spi_pins: SPI_PINS, single: true }
}

/// `RX/TX` for the CAN controller (TWAI) and its transceiver; the first is the default.
const CAN_PINS: &[&str] = &["GPIO4/GPIO5", "GPIO26/GPIO27", "GPIO16/GPIO17"];
/// `RX/TX`: UART0 on the USB serial port, or UART2.
const SERIAL_PINS: &[&str] = &["GPIO3/GPIO1", "GPIO16/GPIO17"];
const I2C_PINS: &[&str] = &["GPIO22/GPIO21", "GPIO25/GPIO26", "GPIO17/GPIO16"];
/// `SCK/MISO/MOSI`: VSPI (SPI3) or HSPI (SPI2) on their own pins.
const SPI_PINS: &[&str] = &["GPIO18/GPIO19/GPIO23", "GPIO14/GPIO12/GPIO13"];
const CAN_RATES: &[(u32, &str)] = &[
    (25_000, "25KBITS"),
    (50_000, "50KBITS"),
    (100_000, "100KBITS"),
    (125_000, "125KBITS"),
    (250_000, "250KBITS"),
    (500_000, "500KBITS"),
    (800_000, "800KBITS"),
    (1_000_000, "1MBITS"),
];

fn pin(text: &str) -> Result<u8, String> {
    match text.strip_prefix("GPIO").and_then(|n| n.parse::<u8>().ok()) {
        Some(n) if format!("GPIO{n}") == text => {
            if PINS.contains(&n) {
                Ok(n)
            } else {
                Err(format!("pin {text} is not available on the {NAME}"))
            }
        }
        _ => Err(format!("`{text}` is not a pin name such as GPIO4")),
    }
}

fn spi_clock(frequency: f64) -> f64 {
    APB / (APB / frequency.min(SPI_MAX) * (1.0 - 1e-9)).ceil()
}

/// A PWM output: its LEDC channel and timer, and the bits of its duty cycle.
#[derive(Clone, Copy)]
struct Pwm {
    channel: u8,
    timer: u8,
    bits: u32,
}

pub struct Plan<'a> {
    target: &'a Target,
    ios: &'a [Io],
    pins: HashMap<&'a str, u8>,
    pwm: HashMap<&'a str, Pwm>,
    /// The frequency of each LEDC timer.
    timers: Vec<u32>,
    /// Pins A and B of each encoder, in the order of the blocks.
    encoders: Vec<(&'a str, u8, u8, Option<u8>)>,
    /// RX and TX.
    can: Option<(u8, u8, &'static str)>,
    /// RX, TX and the UART.
    serial: Option<(u8, u8, u8)>,
    /// The speed of `serial`.
    serial_baud: u32,
    /// Live tuning's own port (RX, TX, UART), when serial blocks use `serial`.
    pub(super) tuning_serial: Option<(u8, u8, u8)>,
    /// SCL, SDA and the addresses of the devices.
    i2c: Option<(u8, u8, Vec<u32>)>,
    spi: Option<SpiPlan<'a>>,
    dt_us: u32,
}

struct SpiPlan<'a> {
    /// SCK, MISO, MOSI.
    pins: [u8; 3],
    host: &'static str,
    /// Chip select, mode and clock of each device.
    devices: Vec<(u8, u32, f64)>,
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
        let output = |p: u8, id: &str, errors: &mut Vec<String>| {
            if input_only(p) {
                errors.push(format!("{id}: GPIO{p} can only be an input"));
            }
        };
        let pulls = |p: u8, pull: Pull, id: &str, errors: &mut Vec<String>| {
            if input_only(p) && pull != Pull::None {
                errors.push(format!("{id}: GPIO{p} has no pull resistor; use an external one"));
            }
        };
        let dt_us = (model.dt * 1e6).round();
        if !(100.0..=1e6).contains(&dt_us) || (model.dt * 1e6 - dt_us).abs() > 1e-6 * dt_us {
            errors.push(format!("dt = {} s: the sample time on the {NAME} must be a whole number of microseconds, 100 µs to 1 s", model.dt));
        }
        let (has_can, _) = check_can(model, ios, &mut errors);
        let serial_use = check_serial(model, ios, &mut errors);
        let bus = check_bus(model, ios, &spi_clock, &mut errors);
        let (mut pins, mut pwm, mut timers, mut encoders) = (HashMap::new(), HashMap::new(), Vec::<u32>::new(), Vec::new());
        for io in ios {
            let id = io.id.as_str();
            match &io.kind {
                BlockKind::DigitalIn { pin, pull, .. } => {
                    if let Some(p) = claim(pin, id, &mut errors) {
                        pulls(p, *pull, id, &mut errors);
                        pins.insert(id, p);
                    }
                }
                BlockKind::DigitalOut { pin, .. } => {
                    if let Some(p) = claim(pin, id, &mut errors) {
                        output(p, id, &mut errors);
                        pins.insert(id, p);
                    }
                }
                BlockKind::AnalogIn { pin, scale, offset, .. } => {
                    if let Some(p) = claim(pin, id, &mut errors) {
                        if adc_channel(p).is_none() {
                            errors.push(format!("{id}: pin {pin} cannot measure a voltage (use GPIO32 to GPIO36 or GPIO39)"));
                        }
                        pins.insert(id, p);
                    }
                    if !(scale.is_finite() && offset.is_finite()) {
                        errors.push(format!("{id}: scale and offset must be numbers"));
                    }
                }
                BlockKind::PwmOut { pin, frequency, .. } => {
                    let Some(p) = claim(pin, id, &mut errors) else { continue };
                    output(p, id, &mut errors);
                    pins.insert(id, p);
                    if !(*frequency >= 5.0 && *frequency <= 1e6) || frequency.fract() != 0.0 {
                        errors.push(format!("{id}: the PWM frequency must be a whole number of hertz, 5 Hz to 1 MHz"));
                        continue;
                    }
                    let f = *frequency as u32;
                    let timer = match timers.iter().position(|&t| t == f) {
                        Some(t) => t,
                        None => {
                            timers.push(f);
                            timers.len() - 1
                        }
                    };
                    // as many bits as the 80 MHz clock gives at this frequency
                    let bits = ((APB / f as f64).log2().floor() as u32).min(14);
                    pwm.insert(id, Pwm { channel: pwm.len() as u8, timer: timer as u8, bits });
                }
                BlockKind::Encoder { pin, pin_b, pull, index, .. } => {
                    let z = index.as_deref().map(|z| claim(z, id, &mut errors));
                    if let (Some(a), Some(b), None | Some(Some(_))) = (claim(pin, id, &mut errors), claim(pin_b, id, &mut errors), z) {
                        let z = z.flatten();
                        for p in [Some(a), Some(b), z].into_iter().flatten() {
                            pulls(p, *pull, id, &mut errors);
                        }
                        pins.insert(id, a);
                        encoders.push((id, a, b, z));
                    }
                }
                _ => {}
            }
        }
        if pwm.len() > 8 {
            errors.push(format!("{} PWM outputs; the {NAME} has 8", pwm.len()));
        }
        if timers.len() > 4 {
            errors.push(format!("the PWM outputs have {} different frequencies; the {NAME} makes at most 4", timers.len()));
        }
        if encoders.len() > 8 {
            errors.push(format!("{} encoders; the {NAME} counts at most 8", encoders.len()));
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
        let mut can = None;
        if has_can {
            let rate = CAN_RATES.iter().find(|r| r.0 == target.can_bitrate);
            if rate.is_none() {
                errors.push(format!(
                    "a CAN bit rate of {} bit/s is not possible on the {NAME}; use {}",
                    target.can_bitrate,
                    CAN_RATES.iter().map(|r| r.0.to_string()).collect::<Vec<_>>().join(", ")
                ));
            }
            if let Some(p) = pair(CAN_PINS, &target.can_pins, "CAN", &mut errors) {
                if let (Some(rx), Some(tx), Some(r)) = (claim(&p[0], "CAN", &mut errors), claim(&p[1], "CAN", &mut errors), rate) {
                    can = Some((rx, tx, r.1));
                }
            }
        }
        // the two pairs are the two UARTs: different pairs never share one
        let (first, second) = serial_pairs(target, SERIAL_PINS, NAME, serial_use, &mut errors);
        let mut port = |pair: &str, who: &str, errors: &mut Vec<String>| -> Option<(u8, u8, u8)> {
            let (rx, tx) = pair.split_once('/')?;
            let (rx, tx) = (claim(rx, who, errors)?, claim(tx, who, errors)?);
            Some((rx, tx, if rx == 3 { 0 } else { 2 }))
        };
        let (who, serial_baud) = if serial_use.blocks { ("the serial port", target.serial_baud) } else { ("live tuning", tuning_baud(target)) };
        let serial = first.and_then(|p| port(p, who, &mut errors));
        let tuning_serial = second.and_then(|p| port(p, "live tuning", &mut errors));
        let mut i2c = None;
        if bus.i2c {
            if let Some(p) = pair(I2C_PINS, &target.i2c_pins, "I²C", &mut errors) {
                if let (Some(scl), Some(sda)) = (claim(&p[0], "I²C", &mut errors), claim(&p[1], "I²C", &mut errors)) {
                    let mut addresses = Vec::new();
                    for io in ios {
                        if let BlockKind::I2cRead { address, .. } | BlockKind::I2cWrite { address, .. } = &io.kind {
                            if !addresses.contains(address) {
                                addresses.push(*address);
                            }
                        }
                    }
                    i2c = Some((scl, sda, addresses));
                }
            }
        }
        let mut spi = None;
        if !bus.spi.is_empty() {
            if let Some(p) = pair(SPI_PINS, &target.spi_pins, "SPI", &mut errors) {
                let got: Vec<Option<u8>> = p.iter().map(|x| claim(x, "SPI", &mut errors)).collect();
                let mut devices = Vec::new();
                for d in &bus.spi {
                    if d.frequency > SPI_MAX {
                        errors.push(format!("{}: the SPI clock on the {NAME} is at most {} MHz", d.id, SPI_MAX / 1e6));
                    }
                    if let Some(cs) = claim(d.cs, d.id, &mut errors) {
                        output(cs, d.id, &mut errors);
                        devices.push((cs, d.mode, spi_clock(d.frequency)));
                    }
                }
                if devices.len() > 3 {
                    errors.push(format!("{} SPI devices; the {NAME}'s SPI controller takes 3", devices.len()));
                }
                if let [Some(sck), Some(miso), Some(mosi)] = got[..] {
                    let host = if sck == 18 { "SPI3_HOST" } else { "SPI2_HOST" };
                    spi = Some(SpiPlan { pins: [sck, miso, mosi], host, devices, use_: bus });
                }
            }
        }
        if errors.is_empty() {
            Ok(Plan { target, ios, pins, pwm, timers, encoders, can, serial, serial_baud, tuning_serial, i2c, spi, dt_us: dt_us as u32 })
        } else {
            Err(errors.join("\n"))
        }
    }
}

/// Add the board's files to the model's: the program goes in the ESP-IDF project's `main`
/// component instead of `src`.
pub fn project(model: &Model, name: &str, plan: &Plan, files: &mut Vec<(String, String)>) {
    for f in files.iter_mut() {
        if let Some(rest) = f.0.strip_prefix("src/") {
            f.0 = format!("main/{rest}");
        }
    }
    let head = format!("/* Generated by Numera from model \"{}\" for the {NAME}. Do not edit by hand. */\n", crate::codegen::c_comment(&model.name));
    let mut add = |f: &str, body: String| files.push((f.to_string(), body));
    add("main/main.c", head.clone() + &main_c(model, name, plan));
    add("main/board.h", head.clone() + BOARD_H);
    add("main/board.c", head.clone() + &board_c(plan));
    if plan.can.is_some() {
        add("main/can.h", head.clone() + super::stm32::CAN_H);
        add("main/can.c", head.clone() + &can_c(plan));
    }
    if plan.i2c.is_some() || plan.spi.is_some() {
        add("main/bus.h", head.clone() + &BUS_H.replace("@init@", "void bus_init(void);"));
        add("main/bus.c", head.clone() + &bus_c(plan));
    }
    if plan.serial.is_some() {
        add("main/serial.h", head.clone() + &SERIAL_H.replace("@init@", "void serial_init(void);"));
        add("main/serial.c", head.clone() + &serial_c(plan.serial, plan.serial_baud));
    }
    if plan.tuning_serial.is_some() {
        add("main/tuning_serial.h", head.clone() + &tuning_port(&SERIAL_H.replace("@init@", "void serial_init(void);")));
        add("main/tuning_serial.c", head.clone() + &tuning_port(&serial_c(plan.tuning_serial, tuning_baud(plan.target))));
    }
    add("main/user.h", head.clone() + &USER_H.replace("@name@", name));
    add("main/user.c", USER_C.to_string());
    add("main/CMakeLists.txt", component_cmake(name, plan));
    add("CMakeLists.txt", PROJECT_CMAKE.replace("@name@", name));
    add("sdkconfig.defaults", sdkconfig(model, plan));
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
                format!("board_write_duty({}u, {}u, {duty})", p.channel, p.bits)
            },
            read_counts: &|id| format!("board_read_counts({}u)", plan.encoders.iter().position(|e| e.0 == id).unwrap_or(0)),
            read_counts_index: &|id| format!("board_read_counts_index({}u, &at, &index)", plan.encoders.iter().position(|e| e.0 == id).unwrap_or(0)),
        },
    );
    let mut headers = Vec::new();
    if plan.can.is_some() {
        headers.push("can.h");
    }
    if plan.serial.is_some() {
        headers.push("serial.h");
    }
    if plan.target.tuning {
        headers.push("tuning.h");
    }
    if plan.i2c.is_some() || plan.spi.is_some() {
        headers.push("bus.h");
    }
    // ESP-IDF starts the program at app_main, in a task of its own
    mcu_main_c(model, name, &io, "model_tick", &headers, plan.target.tuning).replace("int main(void)\n{", "void app_main(void)\n{")
}

fn pull_mode(pull: Pull) -> &'static str {
    match pull {
        Pull::None => "GPIO_FLOATING",
        Pull::Up => "GPIO_PULLUP_ONLY",
        Pull::Down => "GPIO_PULLDOWN_ONLY",
    }
}

fn board_c(plan: &Plan) -> String {
    let (mut setup, mut safe) = (String::new(), String::new());
    let mut has_adc = false;
    let mut adc = String::new();
    let mut counters = String::new();
    for io in plan.ios {
        let id = io.id.as_str();
        let Some(&n) = plan.pins.get(id) else { continue };
        match &io.kind {
            BlockKind::DigitalIn { pull, .. } => {
                let _ = writeln!(setup, "    pin_input({n}u, {});  /* {id} */", pull_mode(*pull));
            }
            BlockKind::DigitalOut { invert, safe: v, .. } => {
                let level = ((*v != 0.0) != *invert) as u8;
                let _ = writeln!(safe, "    board_write_pin({n}u, {level});  /* {id} */");
                let _ = writeln!(setup, "    pin_output({n}u, {level});  /* {id} */");
            }
            BlockKind::AnalogIn { .. } => {
                has_adc = true;
                let _ = writeln!(adc, "    adc_channel({}u);  /* {id}: GPIO{n} */", adc_channel(n).unwrap_or(0));
            }
            BlockKind::PwmOut { invert, safe: v, .. } => {
                let p = plan.pwm[id];
                let _ = writeln!(safe, "    board_write_duty({}u, {}u, {});  /* {id} */", p.channel, p.bits, c_num(*v));
                let _ = writeln!(setup, "    pwm_channel({}u, {}u, {n}u, {}u);  /* {id} */", p.channel, p.timer, *invert as u8);
            }
            BlockKind::Encoder { pull, .. } => {
                let Some(&(_, a, b, z)) = plan.encoders.iter().find(|e| e.0 == id) else { continue };
                let k = plan.encoders.iter().position(|e| e.0 == id).unwrap_or(0);
                let _ = writeln!(counters, "    encoder_init({k}u, {a}, {b}, {});  /* {id} */", pull_mode(*pull));
                if let Some(z) = z {
                    let _ = writeln!(counters, "    index_init({k}u, {z}, {});  /* {id}: index */", pull_mode(*pull));
                }
            }
            _ => {}
        }
    }
    let mut timers = String::new();
    for (t, f) in plan.timers.iter().enumerate() {
        let bits = plan.pwm.values().find(|p| p.timer as usize == t).map_or(10, |p| p.bits);
        let _ = writeln!(timers, "    pwm_timer({t}u, {f}u, {bits}u);  /* {f} Hz */");
    }
    let mut more = String::new();
    if plan.serial.is_some() {
        more.push_str("    serial_init();\n");
    }
    if plan.tuning_serial.is_some() {
        more.push_str("    tuning_serial_init();\n");
    }
    if plan.can.is_some() {
        more.push_str("    can_init();\n");
    }
    if plan.i2c.is_some() || plan.spi.is_some() {
        more.push_str("    bus_init();\n");
    }
    let mut s = String::from("#include \"board.h\"\n");
    if plan.serial.is_some() {
        s.push_str("#include \"serial.h\"\n");
    }
    if plan.tuning_serial.is_some() {
        s.push_str("#include \"tuning_serial.h\"\n");
    }
    if plan.can.is_some() {
        s.push_str("#include \"can.h\"\n");
    }
    if plan.i2c.is_some() || plan.spi.is_some() {
        s.push_str("#include \"bus.h\"\n");
    }
    s.push_str(BOARD_C_COMMON);
    if has_adc {
        s.push_str(BOARD_C_ADC);
    }
    if !plan.pwm.is_empty() {
        s.push_str(BOARD_C_PWM);
    }
    if !plan.encoders.is_empty() {
        s.push_str(&BOARD_C_ENCODER.replace("@n@", &plan.encoders.len().to_string()));
        if plan.encoders.iter().any(|e| e.3.is_some()) {
            s.push_str(&BOARD_C_INDEX.replace("@n@", &plan.encoders.len().to_string()));
        }
    }
    s.push_str(BOARD_C_INIT);
    s.replace("@dt_us@", &format!("{}u", plan.dt_us))
        .replace("@full@", &c_num(FULL_SCALE))
        .replace("@timers@", &timers)
        .replace("@setup@", &setup)
        .replace("@safe@", &safe)
        .replace("@adc@", &if has_adc { format!("    adc_init();\n{adc}") } else { String::new() })
        .replace("@counters@", &counters)
        .replace("@more@", &more)
}

fn can_c(plan: &Plan) -> String {
    let (mut rx, mut tx) = (Vec::new(), Vec::new());
    for io in plan.ios {
        match &io.kind {
            BlockKind::CanReceive { message, extended, signals, .. } => rx.push((&io.id, *message, *extended, message_bytes(signals))),
            BlockKind::CanTransmit { message, extended, signals, bytes, .. } => tx.push((&io.id, *message, *extended, bytes.unwrap_or_else(|| message_bytes(signals)))),
            _ => {}
        }
    }
    let table = |t: &[(&String, u32, bool, u32)]| -> String {
        if t.is_empty() {
            return "    { 0u, 0u, 0u }\n".into();
        }
        t.iter().map(|(id, m, ext, n)| format!("    {{ 0x{m:X}u, {}u, {n}u }},  /* {id} */\n", *ext as u8)).collect()
    };
    let Some((rx_pin, tx_pin, rate)) = plan.can else { return String::new() };
    let loopback = plan.target.can_loopback;
    CAN_C
        .replace("@nrx@", &format!("{}u", rx.len()))
        .replace("@ntx@", &format!("{}u", tx.len()))
        .replace("@rx@", &table(&rx))
        .replace("@tx@", &table(&tx))
        .replace("@rx_pin@", &rx_pin.to_string())
        .replace("@tx_pin@", &tx_pin.to_string())
        .replace("@timing@", &format!("TWAI_TIMING_CONFIG_{rate}()"))
        .replace("@mode@", if loopback { "TWAI_MODE_NO_ACK" } else { "TWAI_MODE_NORMAL" })
        .replace("@self@", if loopback { "TWAI_MSG_FLAG_SELF" } else { "0u" })
        .replace("@rate@", &format!("{} bit/s{}", plan.target.can_bitrate, if loopback { ", receiving its own messages" } else { "" }))
}

fn serial_c(port: Option<(u8, u8, u8)>, baud: u32) -> String {
    let Some((rx, tx, uart)) = port else { return String::new() };
    SERIAL_C
        .replace("@uart@", &format!("UART_NUM_{uart}"))
        .replace("@rx@", &rx.to_string())
        .replace("@tx@", &tx.to_string())
        .replace("@baud@", &baud.to_string())
}

fn bus_c(plan: &Plan) -> String {
    let mut s = String::from(BUS_C_HEAD);
    match &plan.i2c {
        None => s.push_str(super::stm32::I2C_NONE),
        Some((scl, sda, addresses)) => {
            let list = addresses.iter().map(|a| format!("0x{a:02X}u")).collect::<Vec<_>>().join(", ");
            s.push_str(
                &I2C_C
                    .replace("@scl@", &scl.to_string())
                    .replace("@sda@", &sda.to_string())
                    .replace("@n@", &addresses.len().to_string())
                    .replace("@addresses@", &list)
                    .replace("@speed@", &format!("{}u", plan.target.i2c_speed)),
            );
        }
    }
    match &plan.spi {
        None => s.push_str(super::stm32::SPI_NONE),
        Some(sp) => {
            let table: String = sp
                .devices
                .iter()
                .zip(&sp.use_.spi)
                .map(|((cs, mode, clock), d)| format!("    {{ {cs}, {mode}u, {}u }},  /* {}: {:.0} kHz */\n", clock.round() as u32, d.id, clock / 1e3))
                .collect();
            let [sck, miso, mosi] = sp.pins;
            s.push_str(
                &SPI_C
                    .replace("@host@", sp.host)
                    .replace("@sck@", &sck.to_string())
                    .replace("@miso@", &miso.to_string())
                    .replace("@mosi@", &mosi.to_string())
                    .replace("@n@", &sp.devices.len().to_string())
                    .replace("@devices@", &table),
            );
        }
    }
    let _ = write!(
        s,
        "\nvoid bus_init(void)\n{{\n{}{}}}\n",
        if plan.i2c.is_some() { "    i2c_init();\n" } else { "" },
        if plan.spi.is_some() { "    spi_init();\n" } else { "" }
    );
    s
}

fn component_cmake(name: &str, plan: &Plan) -> String {
    let mut sources = format!("\"main.c\" \"board.c\" \"{name}.c\"");
    for (on, f) in [(plan.can.is_some(), "can.c"), (plan.serial.is_some(), "serial.c"), (plan.tuning_serial.is_some(), "tuning_serial.c"), (plan.target.tuning, "tuning.c"), (plan.i2c.is_some() || plan.spi.is_some(), "bus.c")] {
        if on {
            let _ = write!(sources, " \"{f}\"");
        }
    }
    let single = if plan.target.precision == Precision::Single {
        format!(
            "# signals are 32-bit floats, which the ESP32 computes in hardware
target_compile_definitions(${{COMPONENT_LIB}} PRIVATE REAL_T=float)
# the model's C is float throughout (float literals, sqrtf, powf); time stays double
set_source_files_properties({name}.c PROPERTIES COMPILE_OPTIONS \"-Wdouble-promotion\")
"
        )
    } else {
        String::new()
    };
    format!(
        "# Generated by Numera. Your own files: user*.c in this folder (run `idf.py reconfigure` after adding one).
# ESP-IDF also reads this file as a script, where CONFIGURE_DEPENDS is not allowed.
file(GLOB USER_SOURCES ${{CMAKE_CURRENT_LIST_DIR}}/user*.c)
idf_component_register(SRCS {sources} ${{USER_SOURCES}}
                       INCLUDE_DIRS \".\"
                       REQUIRES driver esp_adc)
{single}"
    )
}

fn sdkconfig(model: &Model, plan: &Plan) -> String {
    let dog = (10.0 * model.dt).ceil().max(1.0) as u32;
    let mut s = format!(
        "# Generated by Numera: the settings that the program needs. Delete sdkconfig after changing this file.
CONFIG_IDF_TARGET=\"esp32\"
CONFIG_FREERTOS_HZ=1000
CONFIG_COMPILER_OPTIMIZATION_PERF=y
# the watchdog restarts the board when the steps stop
CONFIG_ESP_TASK_WDT_EN=y
CONFIG_ESP_TASK_WDT_INIT=y
CONFIG_ESP_TASK_WDT_PANIC=y
CONFIG_ESP_TASK_WDT_TIMEOUT_S={dog}
# the step keeps the second core busy
CONFIG_ESP_TASK_WDT_CHECK_IDLE_TASK_CPU1=n
"
    );
    if plan.serial.is_some_and(|s| s.2 == 0) || plan.tuning_serial.is_some_and(|s| s.2 == 0) {
        s.push_str("# the program's serial port is UART0: no messages of the system on it\nCONFIG_ESP_CONSOLE_NONE=y\nCONFIG_LOG_DEFAULT_LEVEL_NONE=y\nCONFIG_BOOTLOADER_LOG_LEVEL_NONE=y\n");
    }
    s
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
            BlockKind::AnalogIn { pin, .. } => (pin.as_str(), format!("analog input, 0 to about {FULL_SCALE} V")),
            BlockKind::PwmOut { pin, frequency, .. } => {
                let p = plan.pwm[io.id.as_str()];
                (pin.as_str(), format!("PWM, {frequency} Hz, {} bits (LEDC channel {})", p.bits, p.channel))
            }
            BlockKind::Encoder { pin, pin_b, counts, index, index_mode, .. } => {
                both = format!("{pin}, {pin_b}") + &index.as_ref().map(|z| format!(", {z}")).unwrap_or_default();
                let z = super::index_text(index.is_some(), *index_mode);
                (both.as_str(), format!("encoder{z}, {counts} counts per turn (pulse counter)"))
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
    if plan.ios.iter().any(|io| matches!(io.kind, BlockKind::AnalogIn { .. })) {
        s.push_str("\nAnalog inputs use the chip's calibration where the chip has one (most do); without it the volts are\nonly roughly right. The converter does not reach 0 V and its top exactly: about 0.1 to 3.1 V.\n");
    }
    if let Some((scl, sda, _)) = &plan.i2c {
        let _ = writeln!(
            s,
            "\nI²C runs at {} bit/s with SCL on GPIO{scl} and SDA on GPIO{sda}. The pins pull up only weakly: put a 4.7 kΩ\nresistor from each to 3.3 V, unless the device's board has them. A device that does not answer makes its\nblock's `new` output 0 and counts in `bus_errors`; the other blocks go on.",
            plan.target.i2c_speed
        );
    }
    if let Some(sp) = &plan.spi {
        let [k, mi, mo] = sp.pins;
        let _ = writeln!(s, "\nSPI ({}) has SCK on GPIO{k}, MISO on GPIO{mi} and MOSI on GPIO{mo}; each device has its own chip select pin.", sp.host.trim_end_matches("_HOST"));
    }
    if let Some((rx, tx, _)) = plan.can {
        let _ = writeln!(
            s,
            "\nCAN (the TWAI controller) runs at {} bit/s with RX on GPIO{rx} and TX on GPIO{tx}. The chip needs a 3.3 V CAN\ntransceiver (for example an SN65HVD230 module) between these pins and the bus, and the bus a 120 Ω resistor at\nboth ends. After bus-off the controller joins the bus again by itself.",
            plan.target.can_bitrate
        );
    }
    let ports = [(plan.serial, plan.serial_baud, plan.tuning_serial.is_none() && plan.target.tuning), (plan.tuning_serial, tuning_baud(plan.target), true)];
    for (p, baud, tuning) in ports {
        let Some((rx, tx, uart)) = p else { continue };
        let place = if uart == 0 {
            "These pins reach your computer through the board's USB cable; the system's own messages are switched off.".to_string()
        } else {
            format!("Connect GPIO{rx} to the TX and GPIO{tx} to the RX pin of a 3.3 V serial adapter, and both grounds.")
        };
        let which = if plan.tuning_serial.is_some() && tuning { "Live tuning's serial port" } else { "The serial port" };
        let _ = writeln!(s, "\n{which} (UART{uart}) runs at {baud} bit/s with RX on GPIO{rx} and TX on GPIO{tx}. {place}\n{}", super::serial_readme(tuning));
    }
    s + &README.replace("@name@", name)
}

const BOARD_H: &str = r#"#ifndef BOARD_H
#define BOARD_H

#include <stdint.h>

void board_init(void);
void board_start(void);
void board_safe_outputs(void);

/* For the step: has the next step come due already? */
void board_step_begin(void);
int board_step_late(void);

void board_watchdog(void);
void board_sleep(void);

int board_read_pin(uint32_t pin);
void board_write_pin(uint32_t pin, int high);
double board_read_volts(uint32_t channel);
void board_write_duty(uint32_t channel, uint32_t bits, double duty);
/* Counts of encoder k since the last call. */
int32_t board_read_counts(uint32_t k);
/* The same for an encoder with an index pin; *index: a pulse came, *at counts after the last call. */
int32_t board_read_counts_index(uint32_t k, int32_t *at, int32_t *index);

/* One step of the model: main.c. */
void model_tick(void);

extern volatile uint32_t steps;     /* steps done */
extern volatile uint32_t overruns;  /* steps that took longer than the sample time */

#endif
"#;

const BOARD_C_COMMON: &str = r#"#include "freertos/FreeRTOS.h"
#include "freertos/task.h"
#include "driver/gpio.h"
#include "driver/gptimer.h"
#include "esp_attr.h"
#include "esp_system.h"
#include "esp_task_wdt.h"

static TaskHandle_t step_task;
static gptimer_handle_t step_timer;

__attribute__((unused)) static void pin_input(uint32_t pin, gpio_pull_mode_t pull)
{
    gpio_reset_pin((gpio_num_t)pin);
    gpio_set_direction((gpio_num_t)pin, GPIO_MODE_INPUT);
    gpio_set_pull_mode((gpio_num_t)pin, pull);
}

/* An output that starts at `level`. */
__attribute__((unused)) static void pin_output(uint32_t pin, int level)
{
    gpio_reset_pin((gpio_num_t)pin);
    gpio_set_level((gpio_num_t)pin, (uint32_t)level);
    gpio_set_direction((gpio_num_t)pin, GPIO_MODE_OUTPUT);
}

int board_read_pin(uint32_t pin)
{
    return gpio_get_level((gpio_num_t)pin);
}

void board_write_pin(uint32_t pin, int high)
{
    gpio_set_level((gpio_num_t)pin, high ? 1u : 0u);
}

void board_watchdog(void)
{
    esp_task_wdt_reset();
}

/* The main task lets the others run for a millisecond. */
void board_sleep(void)
{
    vTaskDelay(1);
}

void board_step_begin(void)
{
}

/* The timer has asked for the next step already. */
int board_step_late(void)
{
    return ulTaskNotifyValueClear(NULL, 0) != 0u;
}

/* The timer's alarm wakes the step task; the step is too much work for an interrupt. */
static bool IRAM_ATTR step_due(gptimer_handle_t timer, const gptimer_alarm_event_data_t *event, void *context)
{
    BaseType_t woken = pdFALSE;
    (void)timer;
    (void)event;
    (void)context;
    vTaskNotifyGiveFromISR(step_task, &woken);
    return woken == pdTRUE;
}

static void step_loop(void *context)
{
    (void)context;
    for (;;) {
        (void)ulTaskNotifyTake(pdTRUE, portMAX_DELAY);
        model_tick();
    }
}
"#;

const BOARD_C_ADC: &str = r#"
#include "esp_adc/adc_oneshot.h"
#include "esp_adc/adc_cali.h"
#include "esp_adc/adc_cali_scheme.h"

static adc_oneshot_unit_handle_t adc;
static adc_cali_handle_t calibration[8];

static void adc_init(void)
{
    const adc_oneshot_unit_init_cfg_t unit = { .unit_id = ADC_UNIT_1 };
    ESP_ERROR_CHECK(adc_oneshot_new_unit(&unit, &adc));
}

/* 12 bits, 0 to about 3.1 V, with the chip's calibration if it has one. */
static void adc_channel(uint32_t channel)
{
    const adc_oneshot_chan_cfg_t settings = { .atten = ADC_ATTEN_DB_12, .bitwidth = ADC_BITWIDTH_12 };
    const adc_cali_line_fitting_config_t fit = { .unit_id = ADC_UNIT_1, .atten = ADC_ATTEN_DB_12, .bitwidth = ADC_BITWIDTH_12, .default_vref = 1100 };
    ESP_ERROR_CHECK(adc_oneshot_config_channel(adc, (adc_channel_t)channel, &settings));
    if (adc_cali_create_scheme_line_fitting(&fit, &calibration[channel]) != ESP_OK) calibration[channel] = NULL;
}

double board_read_volts(uint32_t channel)
{
    int raw = 0, mv = 0;
    if (adc_oneshot_read(adc, (adc_channel_t)channel, &raw) != ESP_OK) return 0.0;
    if (calibration[channel] && adc_cali_raw_to_voltage(calibration[channel], raw, &mv) == ESP_OK) return 1e-3 * mv;
    return (double)raw * (@full@ / 4095.0);
}
"#;

const BOARD_C_PWM: &str = r#"
#include "driver/ledc.h"

static void pwm_timer(uint32_t timer, uint32_t frequency, uint32_t bits)
{
    const ledc_timer_config_t t = {
        .speed_mode = LEDC_LOW_SPEED_MODE,
        .duty_resolution = (ledc_timer_bit_t)bits,
        .timer_num = (ledc_timer_t)timer,
        .freq_hz = frequency,
        .clk_cfg = LEDC_AUTO_CLK,
    };
    ESP_ERROR_CHECK(ledc_timer_config(&t));
}

static void pwm_channel(uint32_t channel, uint32_t timer, uint32_t pin, uint32_t inverted)
{
    const ledc_channel_config_t c = {
        .gpio_num = (int)pin,
        .speed_mode = LEDC_LOW_SPEED_MODE,
        .channel = (ledc_channel_t)channel,
        .timer_sel = (ledc_timer_t)timer,
        .duty = 0,
        .hpoint = 0,
        .flags.output_invert = inverted,
    };
    ESP_ERROR_CHECK(ledc_channel_config(&c));
}

void board_write_duty(uint32_t channel, uint32_t bits, double duty)
{
    if (!(duty > 0.0)) duty = 0.0;  /* also when it is not a number */
    if (duty > 1.0) duty = 1.0;
    ledc_set_duty(LEDC_LOW_SPEED_MODE, (ledc_channel_t)channel, (uint32_t)(duty * (double)(1u << bits) + 0.5));
    ledc_update_duty(LEDC_LOW_SPEED_MODE, (ledc_channel_t)channel);
}
"#;

const BOARD_C_ENCODER: &str = r#"
#include "driver/pulse_cnt.h"

static pcnt_unit_handle_t counters[@n@];
static int last_count[@n@];

/* Every edge of both signals counts, up when A leads (as Espressif's rotary encoder example). */
static void encoder_init(uint32_t k, int a, int b, gpio_pull_mode_t pull)
{
    pcnt_unit_config_t unit = { .high_limit = 30000, .low_limit = -30000 };
    const pcnt_glitch_filter_config_t filter = { .max_glitch_ns = 1000 };
    pcnt_chan_config_t first = { .edge_gpio_num = a, .level_gpio_num = b };
    pcnt_chan_config_t second = { .edge_gpio_num = b, .level_gpio_num = a };
    pcnt_channel_handle_t ca, cb;
    unit.flags.accum_count = 1;
    ESP_ERROR_CHECK(pcnt_new_unit(&unit, &counters[k]));
    ESP_ERROR_CHECK(pcnt_unit_set_glitch_filter(counters[k], &filter));
    ESP_ERROR_CHECK(pcnt_new_channel(counters[k], &first, &ca));
    ESP_ERROR_CHECK(pcnt_new_channel(counters[k], &second, &cb));
    pcnt_channel_set_edge_action(ca, PCNT_CHANNEL_EDGE_ACTION_DECREASE, PCNT_CHANNEL_EDGE_ACTION_INCREASE);
    pcnt_channel_set_level_action(ca, PCNT_CHANNEL_LEVEL_ACTION_KEEP, PCNT_CHANNEL_LEVEL_ACTION_INVERSE);
    pcnt_channel_set_edge_action(cb, PCNT_CHANNEL_EDGE_ACTION_INCREASE, PCNT_CHANNEL_EDGE_ACTION_DECREASE);
    pcnt_channel_set_level_action(cb, PCNT_CHANNEL_LEVEL_ACTION_KEEP, PCNT_CHANNEL_LEVEL_ACTION_INVERSE);
    /* the counter goes on past its limits */
    pcnt_unit_add_watch_point(counters[k], unit.high_limit);
    pcnt_unit_add_watch_point(counters[k], unit.low_limit);
    gpio_set_pull_mode((gpio_num_t)a, pull);
    gpio_set_pull_mode((gpio_num_t)b, pull);
    ESP_ERROR_CHECK(pcnt_unit_enable(counters[k]));
    ESP_ERROR_CHECK(pcnt_unit_clear_count(counters[k]));
    ESP_ERROR_CHECK(pcnt_unit_start(counters[k]));
}

int32_t board_read_counts(uint32_t k)
{
    int now = last_count[k];
    int32_t moved;
    (void)pcnt_unit_get_count(counters[k], &now);
    moved = (int32_t)((uint32_t)now - (uint32_t)last_count[k]);
    last_count[k] = now;
    return moved;
}

"#;

const BOARD_C_INDEX: &str = r#"
/* Index pulses: whether one came since the last read. The interrupt only notes it: it does not
 * read the counter (ESP-IDF's pulse counter is read from the step's task only), so the index is
 * taken where the count is at the next step, at most the counts of one step after the pulse. */
static portMUX_TYPE index_lock = portMUX_INITIALIZER_UNLOCKED;
static volatile uint8_t index_seen[@n@];

static void index_pulse(void *context)
{
    const uint32_t k = (uint32_t)(uintptr_t)context;
    portENTER_CRITICAL_ISR(&index_lock);
    index_seen[k] = 1u;
    portEXIT_CRITICAL_ISR(&index_lock);
}

/* An interrupt at the start of each index pulse. */
static void index_init(uint32_t k, int z, gpio_pull_mode_t pull)
{
    static int service;
    ESP_ERROR_CHECK(gpio_reset_pin((gpio_num_t)z));
    ESP_ERROR_CHECK(gpio_set_direction((gpio_num_t)z, GPIO_MODE_INPUT));
    gpio_set_pull_mode((gpio_num_t)z, pull);
    ESP_ERROR_CHECK(gpio_set_intr_type((gpio_num_t)z, GPIO_INTR_POSEDGE));
    if (!service) {
        ESP_ERROR_CHECK(gpio_install_isr_service(0));
        service = 1;
    }
    ESP_ERROR_CHECK(gpio_isr_handler_add((gpio_num_t)z, index_pulse, (void *)(uintptr_t)k));
}

int32_t board_read_counts_index(uint32_t k, int32_t *at, int32_t *index)
{
    int now = last_count[k];
    int32_t moved;
    (void)pcnt_unit_get_count(counters[k], &now);
    portENTER_CRITICAL(&index_lock);
    *index = index_seen[k];
    index_seen[k] = 0u;
    portEXIT_CRITICAL(&index_lock);
    moved = (int32_t)((uint32_t)now - (uint32_t)last_count[k]);
    *at = moved;  /* the pulse is taken where the count is now */
    last_count[k] = now;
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
@timers@@setup@    board_safe_outputs();
@adc@@counters@@more@    esp_register_shutdown_handler(board_safe_outputs);
}

/* Starts the steps: a task on the second core with the highest priority, woken every
 * @dt_us@ microseconds by a hardware timer. The main task stays with the watchdog. */
void board_start(void)
{
    const gptimer_config_t timer = { .clk_src = GPTIMER_CLK_SRC_DEFAULT, .direction = GPTIMER_COUNT_UP, .resolution_hz = 1000000 };
    const gptimer_event_callbacks_t callbacks = { .on_alarm = step_due };
    gptimer_alarm_config_t alarm = { .alarm_count = @dt_us@, .reload_count = 0 };
    alarm.flags.auto_reload_on_alarm = true;
    ESP_ERROR_CHECK(esp_task_wdt_add(NULL));
    xTaskCreatePinnedToCore(step_loop, "model", 8192, NULL, configMAX_PRIORITIES - 1, &step_task, 1);
    ESP_ERROR_CHECK(gptimer_new_timer(&timer, &step_timer));
    ESP_ERROR_CHECK(gptimer_register_event_callbacks(step_timer, &callbacks, NULL));
    ESP_ERROR_CHECK(gptimer_enable(step_timer));
    ESP_ERROR_CHECK(gptimer_set_alarm_action(step_timer, &alarm));
    ESP_ERROR_CHECK(gptimer_start(step_timer));
}
"#;

const CAN_C: &str = r#"#include <string.h>
#include "can.h"
#include "driver/twai.h"

#define NRX @nrx@
#define NTX @ntx@

/* Identifier, whether it has 29 bits, and the number of data bytes. */
typedef struct {
    uint32_t id;
    uint8_t extended, bytes;
} message_t;

static const message_t RX[] = {
@rx@};
static const message_t TX[] = {
@tx@};
static uint8_t received[NRX + 1u][8], waiting[NRX + 1u];
volatile uint32_t can_lost;

/* @rate@. */
void can_init(void)
{
    twai_general_config_t general = TWAI_GENERAL_CONFIG_DEFAULT((gpio_num_t)@tx_pin@, (gpio_num_t)@rx_pin@, @mode@);
    const twai_timing_config_t timing = @timing@;
    const twai_filter_config_t filter = TWAI_FILTER_CONFIG_ACCEPT_ALL();
    general.rx_queue_len = 32;
    if (twai_driver_install(&general, &timing, &filter) == ESP_OK) (void)twai_start();
}

/* Takes the messages that arrived, and brings the controller back after bus-off. */
static void can_poll(void)
{
    twai_message_t m;
    twai_status_info_t status;
    uint32_t k;
    while (twai_receive(&m, 0) == ESP_OK) {
        for (k = 0; k != NRX; ++k) {
            if (RX[k].id == m.identifier && RX[k].extended == ((m.flags & TWAI_MSG_FLAG_EXTD) != 0u) && m.data_length_code >= RX[k].bytes) {
                memcpy(received[k], m.data, 8);
                waiting[k] = 1u;
            }
        }
    }
    if (twai_get_status_info(&status) == ESP_OK) {
        can_lost = status.rx_missed_count + status.rx_overrun_count;
        if (status.state == TWAI_STATE_BUS_OFF) (void)twai_initiate_recovery();
        else if (status.state == TWAI_STATE_STOPPED) (void)twai_start();
    }
}

int can_receive(uint32_t k, uint8_t *data)
{
    int got;
    if (k == 0u) can_poll();  /* once a step, before the first message */
    memcpy(data, received[k], 8);
    got = waiting[k];
    waiting[k] = 0u;
    return got;
}

void can_send(uint32_t k, const uint8_t *data)
{
    twai_message_t m;
    if (NRX == 0u) can_poll();
    memset(&m, 0, sizeof m);
    m.flags = (TX[k].extended ? TWAI_MSG_FLAG_EXTD : 0u) | @self@;
    m.identifier = TX[k].id;
    m.data_length_code = TX[k].bytes;
    memcpy(m.data, data, 8);
    (void)twai_transmit(&m, 0);  /* dropped if the queue is full */
}
"#;

const SERIAL_C: &str = r#"#include "serial.h"
#include "driver/uart.h"

#define UART @uart@

static uint8_t chunk[64];
static int chunk_at, chunk_n;
volatile uint32_t serial_lost;

/* @baud@ bit/s, 8 data bits, no parity, 1 stop bit, RX on GPIO@rx@ and TX on GPIO@tx@. */
void serial_init(void)
{
    const uart_config_t settings = {
        .baud_rate = @baud@,
        .data_bits = UART_DATA_8_BITS,
        .parity = UART_PARITY_DISABLE,
        .stop_bits = UART_STOP_BITS_1,
        .flow_ctrl = UART_HW_FLOWCTRL_DISABLE,
        .source_clk = UART_SCLK_DEFAULT,
    };
    ESP_ERROR_CHECK(uart_driver_install(UART, 1024, 1024, 0, NULL, 0));
    ESP_ERROR_CHECK(uart_param_config(UART, &settings));
    ESP_ERROR_CHECK(uart_set_pin(UART, @tx@, @rx@, UART_PIN_NO_CHANGE, UART_PIN_NO_CHANGE));
}

int serial_read(void)
{
    if (chunk_at == chunk_n) {
        const int n = uart_read_bytes(UART, chunk, sizeof chunk, 0);
        chunk_at = 0;
        chunk_n = n > 0 ? n : 0;
        if (chunk_n == 0) return -1;
    }
    return chunk[chunk_at++];
}

void serial_write(const char *text, unsigned n)
{
    size_t room = 0;
    if (uart_get_tx_buffer_free_size(UART, &room) != ESP_OK || room < n) ++serial_lost;
    else if (n > 0u) (void)uart_write_bytes(UART, text, n);
}
"#;

const BUS_C_HEAD: &str = r#"#include "bus.h"
#include "board.h"

volatile uint32_t bus_errors;
"#;

const I2C_C: &str = r#"
#include "driver/i2c_master.h"

#define WAIT_MS 2  /* a device that does not answer costs this much of a step, at most */

static const uint32_t addresses[@n@] = { @addresses@ };
static i2c_master_bus_handle_t i2c_bus;
static i2c_master_dev_handle_t i2c_devices[@n@];

static void i2c_init(void)
{
    i2c_master_bus_config_t bus = {
        .i2c_port = I2C_NUM_0,
        .sda_io_num = @sda@,
        .scl_io_num = @scl@,
        .clk_source = I2C_CLK_SRC_DEFAULT,
        .glitch_ignore_cnt = 7,
    };
    unsigned k;
    bus.flags.enable_internal_pullup = true;
    ESP_ERROR_CHECK(i2c_new_master_bus(&bus, &i2c_bus));
    for (k = 0; k < @n@u; ++k) {
        const i2c_device_config_t device = { .dev_addr_length = I2C_ADDR_BIT_LEN_7, .device_address = (uint16_t)addresses[k], .scl_speed_hz = @speed@ };
        ESP_ERROR_CHECK(i2c_master_bus_add_device(i2c_bus, &device, &i2c_devices[k]));
    }
}

int i2c_transfer(uint8_t address, const uint8_t *out, unsigned n_out, uint8_t *in, unsigned n_in)
{
    esp_err_t e = ESP_FAIL;
    unsigned k;
    for (k = 0; k < @n@u && addresses[k] != address; ++k) { }
    if (k == @n@u) e = ESP_ERR_NOT_FOUND;
    else if (n_in == 0u) e = i2c_master_transmit(i2c_devices[k], out, n_out, WAIT_MS);
    else if (n_out == 0u) e = i2c_master_receive(i2c_devices[k], in, n_in, WAIT_MS);
    else e = i2c_master_transmit_receive(i2c_devices[k], out, n_out, in, n_in, WAIT_MS);
    if (e != ESP_OK) {
        ++bus_errors;
        return -1;
    }
    return 0;
}
"#;

const SPI_C: &str = r#"
#include <string.h>
#include "driver/spi_master.h"

/* Chip select, mode and clock of each device. */
static const struct { int cs; uint32_t mode, clock; } devices[@n@] = {
@devices@};
static spi_device_handle_t spi_devices[@n@];

static void spi_init(void)
{
    const spi_bus_config_t bus = { .mosi_io_num = @mosi@, .miso_io_num = @miso@, .sclk_io_num = @sck@, .quadwp_io_num = -1, .quadhd_io_num = -1, .max_transfer_sz = 64 };
    unsigned k;
    ESP_ERROR_CHECK(spi_bus_initialize(@host@, &bus, SPI_DMA_DISABLED));
    for (k = 0; k < @n@u; ++k) {
        spi_device_interface_config_t d;
        memset(&d, 0, sizeof d);
        d.mode = (uint8_t)devices[k].mode;
        d.clock_speed_hz = (int)devices[k].clock;
        d.spics_io_num = devices[k].cs;
        d.queue_size = 1;
        ESP_ERROR_CHECK(spi_bus_add_device(@host@, &d, &spi_devices[k]));
    }
}

int spi_transfer(unsigned k, const uint8_t *out, uint8_t *in, unsigned n)
{
    static const uint8_t zeros[32];
    spi_transaction_t t;
    memset(&t, 0, sizeof t);
    t.length = 8u * n;
    t.tx_buffer = out ? out : zeros;
    t.rx_buffer = in;
    if (spi_device_polling_transmit(spi_devices[k], &t) != ESP_OK) {
        ++bus_errors;
        return -1;
    }
    return 0;
}
"#;

const PROJECT_CMAKE: &str = r#"# Generated by Numera. See README.md.
cmake_minimum_required(VERSION 3.16)
include($ENV{IDF_PATH}/tools/cmake/project.cmake)
project(@name@)
"#;

const README: &str = r#"
## Build and flash

You need ESP-IDF 5.2 or later (Espressif's installer sets it up), and in its shell:

```bash
idf.py build
idf.py -p PORT flash
```

with the board's USB port as PORT (`/dev/ttyUSB0`, `/dev/cu.usbserial-…` or `COM3`). Settings of the
system that the program needs are in `sdkconfig.defaults`; `idf.py menuconfig` shows the rest.

## What is in here

- `main/@name@.c`, `main/@name@.h`: the model.
- `main/main.c`: connects the model to the pins; `app_main` starts it.
- `main/board.c` and the other files in `main`: the pins and the step, with ESP-IDF's drivers.
- `main/user.c`: **your own code**. Generating again keeps this file and replaces all others.
- `host_test/main.c`: runs the model on your computer and prints its outports.

A hardware timer wakes a task on the second core for each step; the first core keeps Wi-Fi and
Bluetooth if you add them in your own code. If steps stop, the task watchdog restarts the board.
The outputs have their safe values from the start, and again when the program restarts on purpose
(`esp_restart`); during a crash and a restart the pins float, so give an output that must stay off
a pull resistor to its safe level. `steps` and `overruns` count the steps and those that took
longer than the sample time.
"#;
