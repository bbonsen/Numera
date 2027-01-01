//! STM32F4 boards: pin and timer planning, and a project with its own register-level drivers,
//! so that it needs nothing but the compiler.

use super::{check_bus, check_can, check_serial, io_code, serial_pairs, tuning_baud, tuning_port, mcu_main_c, message_bytes, Access, BusUse, Io, BUS_H, SERIAL_H, USER_C, USER_H};
use crate::codegen::c_num;
use super::line_of;
use crate::model::{BlockKind, Model, Precision, Pull, Target};
use std::collections::HashMap;
use std::fmt::Write;

pub struct Board {
    /// Name in the model file.
    pub id: &'static str,
    pub name: &'static str,
    pub chip: &'static str,
    /// Pins per port letter, as a bit mask (reserved pins are left out).
    ports: &'static [(char, u16)],
    /// Pins with something on the board.
    pub labels: &'static [(&'static str, &'static str)],
    flash_kb: u32,
    ram_kb: u32,
    /// The 8 MHz clock comes from outside (not a crystal).
    hse_bypass: bool,
    /// Supply of the analog part, in volts.
    pub(crate) vdda: f64,
    /// CAN1 pins, `RX/TX`; the first is the default.
    pub can_pins: &'static [&'static str],
    /// Serial pins, `RX/TX`; the first is the default.
    pub serial_pins: &'static [&'static str],
    /// I²C pins, `SCL/SDA`; the first is the default.
    pub i2c_pins: &'static [&'static str],
    /// SPI pins, `SCK/MISO/MOSI`; the first is the default.
    pub spi_pins: &'static [&'static str],
}

// PA13 and PA14 (debugger) and PC14/PC15/PH0/PH1 (clocks) are not offered.
pub const BOARDS: &[Board] = &[
    Board {
        id: "nucleo_f446re",
        name: "Nucleo-F446RE",
        chip: "STM32F446RE",
        ports: &[('A', 0x9FFF), ('B', 0xF7FF), ('C', 0x3FFF), ('D', 0x0004)],
        labels: &[
            ("PA5", "green LED"),
            ("PC13", "blue button, low when pressed"),
            ("PA2", "ST-LINK serial"),
            ("PA3", "ST-LINK serial"),
        ],
        flash_kb: 512,
        ram_kb: 128,
        hse_bypass: true,
        vdda: 3.3,
        can_pins: &["PB8/PB9", "PA11/PA12"],
        serial_pins: &["PA3/PA2", "PA10/PA9", "PC11/PC10"],
        i2c_pins: &["PB8/PB9", "PB6/PB7", "PA8/PC9"],
        spi_pins: &["PB13/PB14/PB15", "PA5/PA6/PA7", "PC10/PC11/PC12"],
    },
    Board {
        id: "stm32f4discovery",
        name: "STM32F4DISCOVERY",
        chip: "STM32F407VG",
        ports: &[('A', 0x9FFF), ('B', 0xFFFF), ('C', 0x3FFF), ('D', 0xFFFF), ('E', 0xFFFF)],
        labels: &[
            ("PD12", "green LED"),
            ("PD13", "orange LED"),
            ("PD14", "red LED"),
            ("PD15", "blue LED"),
            ("PA0", "blue button, high when pressed"),
        ],
        flash_kb: 1024,
        ram_kb: 128,
        hse_bypass: false,
        vdda: 3.0,
        can_pins: &["PB8/PB9", "PD0/PD1", "PA11/PA12"],
        serial_pins: &["PA3/PA2", "PD6/PD5", "PD9/PD8"],
        i2c_pins: &["PB6/PB7", "PB8/PB9", "PA8/PC9"],
        spi_pins: &["PB13/PB14/PB15", "PA5/PA6/PA7", "PC10/PC11/PC12"],
    },
];

pub fn board(id: &str) -> Option<&'static Board> {
    BOARDS.iter().find(|b| b.id == id)
}

/// Timer channels on pins: (pin, timer, channel, alternate function).
#[rustfmt::skip]
const PWM_PINS: &[(&str, u8, u8, u8)] = &[
    ("PA8", 1, 1, 1), ("PA9", 1, 2, 1), ("PA10", 1, 3, 1), ("PA11", 1, 4, 1),
    ("PE9", 1, 1, 1), ("PE11", 1, 2, 1), ("PE13", 1, 3, 1), ("PE14", 1, 4, 1),
    ("PA0", 2, 1, 1), ("PA1", 2, 2, 1), ("PA2", 2, 3, 1), ("PA3", 2, 4, 1),
    ("PA5", 2, 1, 1), ("PA15", 2, 1, 1), ("PB3", 2, 2, 1), ("PB10", 2, 3, 1), ("PB11", 2, 4, 1),
    ("PA6", 3, 1, 2), ("PA7", 3, 2, 2), ("PB0", 3, 3, 2), ("PB1", 3, 4, 2), ("PB4", 3, 1, 2), ("PB5", 3, 2, 2),
    ("PC6", 3, 1, 2), ("PC7", 3, 2, 2), ("PC8", 3, 3, 2), ("PC9", 3, 4, 2),
    ("PB6", 4, 1, 2), ("PB7", 4, 2, 2), ("PB8", 4, 3, 2), ("PB9", 4, 4, 2),
    ("PD12", 4, 1, 2), ("PD13", 4, 2, 2), ("PD14", 4, 3, 2), ("PD15", 4, 4, 2),
    ("PA0", 5, 1, 2), ("PA1", 5, 2, 2), ("PA2", 5, 3, 2), ("PA3", 5, 4, 2),
    ("PC6", 8, 1, 3), ("PC7", 8, 2, 3), ("PC8", 8, 3, 3), ("PC9", 8, 4, 3),
    ("PA2", 9, 1, 3), ("PA3", 9, 2, 3), ("PE5", 9, 1, 3), ("PE6", 9, 2, 3),
    ("PB14", 12, 1, 9), ("PB15", 12, 2, 9),
];

/// Can the timer count an encoder on its channels 1 and 2?
fn counts_encoders(timer: u8) -> bool {
    matches!(timer, 1..=5 | 8)
}

/// Serial port on an `RX/TX` pair, alternate function 7: (number, interrupt).
fn usart(pair: &str) -> (u8, u32) {
    match pair {
        "PA10/PA9" => (1, 37),
        "PA3/PA2" | "PD6/PD5" => (2, 38),
        _ => (3, 39),
    }
}

/// I²C controller on an `SCL/SDA` pair (alternate function 4): its number.
fn i2c_port(pair: &str) -> u8 {
    if pair == "PA8/PC9" { 3 } else { 1 }
}

/// SPI controller on `SCK/MISO/MOSI` pins: number and alternate function.
fn spi_port(pins: &str) -> (u8, u32) {
    match pins {
        "PA5/PA6/PA7" => (1, 5),
        "PB13/PB14/PB15" => (2, 5),
        _ => (3, 6),
    }
}

/// The SPI clock divider (0 for /2 … 7 for /256) for at most `frequency`, and the clock it gives.
fn spi_divider(port: u8, frequency: f64) -> (u32, f64) {
    let clock = if port == 1 { 84e6 } else { 42e6 };
    let br = (0..8).find(|&b| clock / f64::from(2u32 << b) <= frequency * (1.0 + 1e-9)).unwrap_or(8);
    (br, clock / f64::from(2u32 << br.min(7)))
}

/// ADC1 channel of a pin.
fn adc_channel(pin: (char, u8)) -> Option<u8> {
    match pin {
        ('A', n @ 0..=7) => Some(n),
        ('B', n @ 0..=1) => Some(8 + n),
        ('C', n @ 0..=5) => Some(10 + n),
        _ => None,
    }
}

const TIMER_CLOCK: f64 = 84e6; // APB1 timers; the APB2 timers run at twice this
const CAN_CLOCK: u32 = 42_000_000;

impl Board {
    fn pin(&self, text: &str) -> Result<(char, u8), String> {
        let mut ch = text.chars();
        let pin = match (ch.next(), ch.next(), ch.as_str().parse::<u8>()) {
            (Some('P'), Some(port), Ok(n)) if n < 16 && format!("P{port}{n}") == text => Some((port, n)),
            _ => None,
        };
        let Some((port, n)) = pin else { return Err(format!("`{text}` is not a pin name such as PA5")) };
        if self.ports.iter().any(|(p, mask)| *p == port && mask >> n & 1 == 1) {
            Ok((port, n))
        } else {
            Err(format!("pin {text} is not available on the {}", self.name))
        }
    }

    /// Every pin with what it can do (`digital`, `analog`, `pwm`, `encoder`) and its label.
    pub fn pins(&self) -> Vec<(String, Vec<&'static str>, &'static str)> {
        let mut out = Vec::new();
        for (port, mask) in self.ports {
            for n in (0..16).filter(|n| mask >> n & 1 == 1) {
                let name = format!("P{port}{n}");
                let mut can = vec!["digital"];
                if adc_channel((*port, n)).is_some() {
                    can.push("analog");
                }
                if PWM_PINS.iter().any(|p| p.0 == name) {
                    can.push("pwm");
                }
                if PWM_PINS.iter().any(|p| p.0 == name && p.2 <= 2 && counts_encoders(p.1)) {
                    can.push("encoder");
                }
                let label = self.labels.iter().find(|l| l.0 == name).map_or("", |l| l.1);
                out.push((name, can, label));
            }
        }
        out
    }
}

#[derive(Clone, Copy)]
struct Pwm {
    timer: u8,
    channel: u8,
    af: u8,
    prescaler: u32,
    period: u32,
}

#[derive(Clone, Copy)]
struct Encoder {
    b: (char, u8),
    timer: u8,
    af: u8,
    /// Pin A is on channel 2: the timer counts the other way.
    swapped: bool,
    /// The index pin, on the interrupt line of its number (EXTI).
    index: Option<(char, u8)>,
}

/// The interrupt of EXTI line `n` and the name of its handler.
fn exti_irq(n: u8) -> (u32, &'static str) {
    match n {
        0 => (6, "EXTI0_IRQHandler"),
        1 => (7, "EXTI1_IRQHandler"),
        2 => (8, "EXTI2_IRQHandler"),
        3 => (9, "EXTI3_IRQHandler"),
        4 => (10, "EXTI4_IRQHandler"),
        5..=9 => (23, "EXTI9_5_IRQHandler"),
        _ => (40, "EXTI15_10_IRQHandler"),
    }
}

/// What every hardware block uses, checked for clashes.
pub struct Plan<'a> {
    board: &'static Board,
    target: &'a Target,
    ios: &'a [Io],
    pins: HashMap<&'a str, (char, u8)>,
    pwm: HashMap<&'a str, Pwm>,
    /// In the order of the blocks.
    encoders: Vec<(&'a str, Encoder)>,
    can: Option<CanPlan>,
    serial: Option<SerialPlan>,
    /// Live tuning's own port, when serial blocks use `serial`.
    pub(super) tuning_serial: Option<SerialPlan>,
    i2c: Option<I2cPlan>,
    spi: Option<SpiPlan<'a>>,
    /// Prescaler and period of the timer that starts each step.
    tick: (u32, u32),
}

pub(super) struct SerialPlan {
    rx: (char, u8),
    tx: (char, u8),
    port: u8,
    irq: u32,
    baud: u32,
}

struct I2cPlan {
    scl: (char, u8),
    sda: (char, u8),
    port: u8,
}

struct SpiPlan<'a> {
    pins: [(char, u8); 3],
    port: u8,
    af: u32,
    /// Chip select pin, mode and clock divider of each device.
    devices: Vec<((char, u8), u32, u32)>,
    use_: BusUse<'a>,
}

struct CanPlan {
    rx: (char, u8),
    tx: (char, u8),
    /// The bit timing register.
    btr: u32,
}

impl<'a> Plan<'a> {
    pub fn new(model: &'a Model, board: &'static Board, ios: &'a [Io]) -> Result<Plan<'a>, String> {
        let target = model.target.as_ref().ok_or("the model has no target board")?;
        let mut errors: Vec<String> = Vec::new();
        let mut used: HashMap<(char, u8), String> = HashMap::new();
        let mut pins = HashMap::new();
        let mut wanted: Vec<(&str, &str, f64)> = Vec::new();
        let mut wanted_encoders: Vec<(&str, Vec<Encoder>)> = Vec::new();
        let mut index_lines: Vec<(&str, (char, u8))> = Vec::new();
        let mut claim = |pin: &str, who: &str, errors: &mut Vec<String>| -> Option<(char, u8)> {
            match board.pin(pin) {
                Err(e) => {
                    errors.push(format!("{who}: {e}"));
                    None
                }
                Ok(p) => {
                    if let Some(other) = used.insert(p, who.to_string()) {
                        errors.push(format!("pin {pin} is used by both {other} and {who}"));
                    }
                    Some(p)
                }
            }
        };
        let (has_can, n_receive) = check_can(model, ios, &mut errors);
        let serial_use = check_serial(model, ios, &mut errors);
        let spi_pins = target.spi_pins.as_deref().unwrap_or(board.spi_pins[0]);
        let spi_number = spi_port(spi_pins).0;
        let bus = check_bus(model, ios, &|f| spi_divider(spi_number, f).1, &mut errors);
        for io in ios {
            let id = io.id.as_str();
            match &io.kind {
                BlockKind::DigitalIn { pin, .. } => {
                    pins.extend(claim(pin, id, &mut errors).map(|p| (id, p)));
                }
                BlockKind::DigitalOut { pin, .. } => {
                    pins.extend(claim(pin, id, &mut errors).map(|p| (id, p)));
                }
                BlockKind::AnalogIn { pin, scale, offset, .. } => {
                    if let Some(p) = claim(pin, id, &mut errors) {
                        if adc_channel(p).is_none() {
                            errors.push(format!("{id}: pin {pin} cannot measure a voltage (use PA0–PA7, PB0, PB1 or PC0–PC5)"));
                        }
                        pins.insert(id, p);
                    }
                    if !(scale.is_finite() && offset.is_finite()) {
                        errors.push(format!("{id}: scale and offset must be numbers"));
                    }
                }
                BlockKind::PwmOut { pin, frequency, .. } => {
                    if let Some(p) = claim(pin, id, &mut errors) {
                        pins.insert(id, p);
                        if !PWM_PINS.iter().any(|t| t.0 == pin) {
                            errors.push(format!("{id}: pin {pin} has no timer output for PWM"));
                        } else if !(*frequency >= 1.0 && *frequency <= 1e6) {
                            errors.push(format!("{id}: the PWM frequency must be 1 Hz to 1 MHz"));
                        } else {
                            wanted.push((id, pin, *frequency));
                        }
                    }
                }
                BlockKind::Encoder { pin, pin_b, index, .. } => {
                    let z = index.as_deref().map(|z| claim(z, id, &mut errors));
                    if let Some(Some(z)) = z {
                        // one interrupt line per pin number, whatever the port
                        if let Some((other, o)) = index_lines.iter().find(|(_, o)| o.1 == z.1) {
                            errors.push(format!(
                                "the index pins of {other} (P{}{}) and {id} (P{}{}) share interrupt line EXTI{}; give them pins with different numbers",
                                o.0, o.1, z.0, z.1, z.1
                            ));
                        }
                        index_lines.push((id, z));
                    }
                    if let (Some(a), Some(b), None | Some(Some(_))) = (claim(pin, id, &mut errors), claim(pin_b, id, &mut errors), z) {
                        pins.insert(id, a);
                        let index = z.flatten();
                        let mut options = Vec::new();
                        for ta in PWM_PINS.iter().filter(|t| t.0 == pin && t.2 <= 2 && counts_encoders(t.1)) {
                            if PWM_PINS.iter().any(|tb| tb.0 == pin_b && tb.1 == ta.1 && tb.2 == 3 - ta.2) {
                                options.push(Encoder { b, timer: ta.1, af: ta.3, swapped: ta.2 == 2, index });
                            }
                        }
                        if options.is_empty() {
                            errors.push(format!("{id}: no timer counts an encoder on {pin} and {pin_b}; use a pair such as PA0 and PA1, PA6 and PA7, PB6 and PB7 or PC6 and PC7"));
                        }
                        wanted_encoders.push((id, options));
                    }
                }
                _ => {}
            }
        }
        if n_receive > 28 {
            errors.push(format!("{n_receive} CAN messages to receive; the chip filters at most 28"));
        }
        let mut can = None;
        if has_can {
            let pair = target.can_pins.as_deref().unwrap_or(board.can_pins[0]);
            match (board.can_pins.contains(&pair), pair.split_once('/')) {
                (true, Some((rx, tx))) => {
                    let (rx, tx) = (claim(rx, "CAN", &mut errors), claim(tx, "CAN", &mut errors));
                    match (bit_timing(target.can_bitrate), rx, tx) {
                        (Some(btr), Some(rx), Some(tx)) => can = Some(CanPlan { rx, tx, btr }),
                        (None, ..) => errors.push(format!("a CAN bit rate of {} bit/s is not possible; try 125000, 250000, 500000 or 1000000", target.can_bitrate)),
                        _ => {}
                    }
                }
                _ => errors.push(format!("CAN pins {pair} are not possible on the {}; use {}", board.name, board.can_pins.join(" or "))),
            }
        }
        let (first, second) = serial_pairs(target, board.serial_pins, board.name, serial_use, &mut errors);
        let mut port = |pair: &str, who: &str, baud: u32, errors: &mut Vec<String>| -> Option<SerialPlan> {
            let (rx, tx) = pair.split_once('/')?;
            let (rx, tx) = (claim(rx, who, errors), claim(tx, who, errors));
            let (port, irq) = usart(pair);
            Some(SerialPlan { rx: rx?, tx: tx?, port, irq, baud })
        };
        let (who, baud) = if serial_use.blocks { ("the serial port", target.serial_baud) } else { ("live tuning", tuning_baud(target)) };
        let serial = first.and_then(|p| port(p, who, baud, &mut errors));
        let tuning_serial = second.and_then(|p| port(p, "live tuning", tuning_baud(target), &mut errors));
        if let (Some(a), Some(b)) = (&serial, &tuning_serial) {
            if a.port == b.port {
                errors.push(format!(
                    "the serial blocks and live tuning would both use USART{} ({} and {}); choose pins of another serial port for one of them",
                    a.port,
                    first.unwrap_or(""),
                    second.unwrap_or("")
                ));
            }
        }
        let mut i2c = None;
        if bus.i2c {
            let pair = target.i2c_pins.as_deref().unwrap_or(board.i2c_pins[0]);
            match (board.i2c_pins.contains(&pair), pair.split_once('/')) {
                (true, Some((scl, sda))) => {
                    if let (Some(scl), Some(sda)) = (claim(scl, "I²C", &mut errors), claim(sda, "I²C", &mut errors)) {
                        i2c = Some(I2cPlan { scl, sda, port: i2c_port(pair) });
                    }
                }
                _ => errors.push(format!("I²C pins {pair} are not possible on the {}; use {}", board.name, board.i2c_pins.join(" or "))),
            }
        }
        let mut spi = None;
        if !bus.spi.is_empty() {
            if !board.spi_pins.contains(&spi_pins) {
                errors.push(format!("SPI pins {spi_pins} are not possible on the {}; use {}", board.name, board.spi_pins.join(" or ")));
            } else {
                let pins: Vec<Option<(char, u8)>> = spi_pins.split('/').map(|p| claim(p, "SPI", &mut errors)).collect();
                let (port, af) = spi_port(spi_pins);
                let mut devices = Vec::new();
                for d in &bus.spi {
                    let (br, clock) = spi_divider(port, d.frequency);
                    if br > 7 {
                        errors.push(format!("{}: the slowest SPI clock on these pins is {:.0} kHz", d.id, clock / 1e3));
                    }
                    devices.extend(claim(d.cs, d.id, &mut errors).map(|cs| (cs, d.mode, br.min(7))));
                }
                if let [Some(a), Some(b), Some(c)] = pins[..] {
                    spi = Some(SpiPlan { pins: [a, b, c], port, af, devices, use_: bus });
                }
            }
        }
        let (mut pwm, mut encoders) = (HashMap::new(), Vec::new());
        if wanted_encoders.iter().all(|e| !e.1.is_empty()) && !assign_encoders(&wanted_encoders, &wanted, &mut encoders, &mut pwm) {
            errors.push(
                "the encoders and PWM outputs do not fit on the timers: outputs of one timer share its frequency, and a timer channel drives one pin. An encoder needs a timer of its own. Choose other pins or equal frequencies"
                    .into(),
            );
        }
        let tick = match tick_timer(model.dt) {
            Ok(t) => t,
            Err(e) => {
                errors.push(e);
                (1, 1)
            }
        };
        if errors.is_empty() { Ok(Plan { board, target, ios, pins, pwm, encoders, can, serial, tuning_serial, i2c, spi, tick }) } else { Err(errors.join("\n")) }
    }
}

/// Prescaler and period for a step every `dt`, exact where the clock allows it.
fn tick_timer(dt: f64) -> Result<(u32, u32), String> {
    if !(1e-5..=1.0).contains(&dt) {
        return Err(format!("dt = {dt} s: the sample time on the board must be 10 µs to 1 s"));
    }
    let total = (dt * TIMER_CLOCK).round() as u32;
    let first = total.div_ceil(65536).max(1);
    let exact = (first..=65536.min(total)).find(|p| total.is_multiple_of(*p) && total / p >= 2);
    let p = exact.unwrap_or(first);
    Ok((p, ((dt * TIMER_CLOCK) / p as f64).round() as u32))
}

/// Give every encoder a timer, and the PWM outputs what is left (backtracking).
fn assign_encoders<'a>(
    wanted: &[(&'a str, Vec<Encoder>)],
    pwm: &[(&'a str, &'a str, f64)],
    done: &mut Vec<(&'a str, Encoder)>,
    pwm_done: &mut HashMap<&'a str, Pwm>,
) -> bool {
    let Some(((id, options), rest)) = wanted.split_first() else {
        let taken: Vec<u8> = done.iter().map(|e| e.1.timer).collect();
        return assign_timers(pwm, &taken, pwm_done);
    };
    for e in options {
        if done.iter().all(|o| o.1.timer != e.timer) {
            done.push((id, *e));
            if assign_encoders(rest, pwm, done, pwm_done) {
                return true;
            }
            done.pop();
        }
    }
    false
}

/// Give every PWM output a channel of a timer that is not `taken` (backtracking).
fn assign_timers<'a>(wanted: &[(&'a str, &'a str, f64)], taken: &[u8], done: &mut HashMap<&'a str, Pwm>) -> bool {
    let Some(((id, pin, freq), rest)) = wanted.split_first() else { return true };
    for &(_, timer, channel, af) in PWM_PINS.iter().filter(|t| t.0 == *pin && !taken.contains(&t.1)) {
        let clock = if matches!(timer, 1 | 8 | 9) { 2.0 * TIMER_CLOCK } else { TIMER_CLOCK };
        let prescaler = (clock / freq / 65535.0).ceil().max(1.0);
        let period = (clock / prescaler / freq).round();
        let p = Pwm { timer, channel, af, prescaler: prescaler as u32, period: period as u32 };
        let fits = done.values().all(|o| o.timer != timer || (o.channel != channel && (o.prescaler, o.period) == (p.prescaler, p.period)));
        if fits {
            done.insert(id, p);
            if assign_timers(rest, taken, done) {
                return true;
            }
            done.remove(id);
        }
    }
    false
}

/// bxCAN bit timing register for an exact bit rate, sampling as near to 87.5 % as possible.
fn bit_timing(bitrate: u32) -> Option<u32> {
    if bitrate == 0 || bitrate > 1_000_000 || !CAN_CLOCK.is_multiple_of(bitrate) {
        return None;
    }
    let clocks = CAN_CLOCK / bitrate;
    let mut best: Option<(f64, u32)> = None;
    for quanta in 8..=25u32 {
        if !clocks.is_multiple_of(quanta) || clocks / quanta > 1024 {
            continue;
        }
        for ts2 in 2..=8u32 {
            let ts1 = quanta - 1 - ts2.min(quanta - 2);
            if !(1..=16).contains(&ts1) || 1 + ts1 + ts2 != quanta {
                continue;
            }
            let off = ((1 + ts1) as f64 / quanta as f64 - 0.875).abs();
            if best.is_none_or(|(b, _)| off < b - 1e-9) {
                let sjw = ts2.min(4);
                best = Some((off, (sjw - 1) << 24 | (ts2 - 1) << 20 | (ts1 - 1) << 16 | (clocks / quanta - 1)));
            }
        }
    }
    best.map(|b| b.1)
}

fn port_index(p: char) -> u32 {
    p as u32 - 'A' as u32
}

/// Add the board's files to the model's.
pub fn project(model: &Model, name: &str, plan: &Plan, files: &mut Vec<(String, String)>) {
    let head = format!("/* Generated by Numera from model \"{}\" for the {}. Do not edit by hand. */\n", crate::codegen::c_comment(&model.name), plan.board.name);
    let mut add = |f: &str, body: String| files.push((f.to_string(), body));
    add("src/main.c", head.clone() + &main_c(model, name, plan));
    add("src/board.h", head.clone() + BOARD_H);
    add("src/board.c", head.clone() + &board_c(model, plan));
    if plan.can.is_some() {
        add("src/can.h", head.clone() + CAN_H);
        add("src/can.c", head.clone() + &can_c(plan));
    }
    if plan.i2c.is_some() || plan.spi.is_some() {
        add("src/bus.h", head.clone() + &BUS_H.replace("@init@", "void bus_init(void);"));
        add("src/bus.c", head.clone() + &bus_c(plan));
    }
    if let Some(p) = &plan.serial {
        let init = "void serial_init(void);\nvoid serial_interrupt(void);";
        add("src/serial.h", head.clone() + &SERIAL_H.replace("@init@", init));
        add("src/serial.c", head.clone() + &serial_c(p));
    }
    if let Some(p) = &plan.tuning_serial {
        let init = "void serial_init(void);\nvoid serial_interrupt(void);";
        add("src/tuning_serial.h", head.clone() + &tuning_port(&SERIAL_H.replace("@init@", init)));
        add("src/tuning_serial.c", head.clone() + &tuning_port(&serial_c(p)));
    }
    add("src/startup.c", head.clone() + &startup_c(plan));
    add("src/stm32f4.h", head.clone() + REGISTERS_H);
    add("src/user.h", head.clone() + &USER_H.replace("@name@", name));
    add("src/user.c", USER_C.to_string());
    add("stm32.ld", linker_script(plan.board));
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
            read_pin: &|id| {
                let (p, n) = plan.pins[id];
                format!("board_read_pin({}u, {n}u)", port_index(p))
            },
            write_pin: &|id, on| {
                let (p, n) = plan.pins[id];
                format!("board_write_pin({}u, {n}u, {on})", port_index(p))
            },
            read_volts: &|id| format!("board_read_volts({}u)", adc_channel(plan.pins[id]).unwrap_or(0)),
            write_duty: &|id, duty| {
                let p = plan.pwm[id];
                format!("board_write_duty(TIM{}, {}u, {}u, {duty})", p.timer, p.channel, p.period)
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
    mcu_main_c(model, name, &io, "TIM6_DAC_IRQHandler", &headers, plan.target.tuning)
}

fn pull_bits(pull: Pull) -> u32 {
    match pull {
        Pull::None => 0,
        Pull::Up => 1,
        Pull::Down => 2,
    }
}

fn board_c(model: &Model, plan: &Plan) -> String {
    let b = plan.board;
    let (mut setup, mut safe) = (String::new(), String::new());
    let mut ports = 0u32;
    let mut timers: Vec<Pwm> = Vec::new();
    let mut counters = String::new();
    let mut has_adc = false;
    for io in plan.ios {
        let id = io.id.as_str();
        let Some(&(p, n)) = plan.pins.get(id) else { continue };
        let pi = port_index(p);
        ports |= 1 << pi;
        match &io.kind {
            BlockKind::DigitalIn { pull, .. } => {
                let pull = pull_bits(*pull);
                let _ = writeln!(setup, "    pin_mode({pi}u, {n}u, 0u, {pull}u, 0u);  /* {id}: input */");
            }
            BlockKind::DigitalOut { invert, safe: v, .. } => {
                let _ = writeln!(safe, "    board_write_pin({pi}u, {n}u, {});  /* {id} */", ((*v != 0.0) != *invert) as u8);
                let _ = writeln!(setup, "    pin_mode({pi}u, {n}u, 1u, 0u, 0u);  /* {id}: output */");
            }
            BlockKind::AnalogIn { .. } => {
                has_adc = true;
                let _ = writeln!(setup, "    pin_mode({pi}u, {n}u, 3u, 0u, 0u);  /* {id}: analog */");
            }
            BlockKind::PwmOut { frequency, invert, safe: v, .. } => {
                let t = plan.pwm[id];
                if !timers.iter().any(|o| o.timer == t.timer) {
                    timers.push(t);
                }
                let _ = writeln!(safe, "    board_write_duty(TIM{}, {}u, {}u, {});  /* {id} */", t.timer, t.channel, t.period, c_num(*v));
                let _ = writeln!(
                    setup,
                    "    pwm_channel(TIM{}, {}u, {}u);  /* {id}: {frequency} Hz */\n    pin_mode({pi}u, {n}u, 2u, 0u, {}u);",
                    t.timer, t.channel, *invert as u8, t.af
                );
            }
            BlockKind::Encoder { pull, .. } => {
                let Some((_, e)) = plan.encoders.iter().find(|e| e.0 == id) else { continue };
                let (pull, pb) = (pull_bits(*pull), port_index(e.b.0));
                ports |= 1 << pb;
                let _ = writeln!(counters, "    {{ TIM{}, 0u, {}, 0u, 0u }},  /* {id} */", e.timer, if e.swapped { -1 } else { 1 });
                if let Some((zp, zn)) = e.index {
                    let zi = port_index(zp);
                    ports |= 1 << zi;
                    let (irq, _) = exti_irq(zn);
                    let _ = writeln!(
                        setup,
                        "    pin_mode({zi}u, {zn}u, 0u, {pull}u, 0u);  /* {id}: index */\n    SYSCFG_EXTICR({}u) = (SYSCFG_EXTICR({}u) & ~(0xFu << {s})) | ({zi}u << {s});\n    EXTI_RTSR |= 1u << {zn};\n    EXTI_PR = 1u << {zn};\n    EXTI_IMR |= 1u << {zn};\n    irq_enable({irq}u, 2u);",
                        zn / 4,
                        zn / 4,
                        s = 4 * (zn % 4)
                    );
                }
                let _ = writeln!(
                    setup,
                    "    pin_mode({pi}u, {n}u, 2u, {pull}u, {af}u);  /* {id}: encoder */\n    pin_mode({pb}u, {}u, 2u, {pull}u, {af}u);\n    encoder_init(TIM{});",
                    e.b.1,
                    e.timer,
                    af = e.af
                );
            }
            _ => {}
        }
    }
    let mut can = String::new();
    if let Some(c) = &plan.can {
        ports |= 1 << port_index(c.rx.0) | 1 << port_index(c.tx.0);
        let _ = writeln!(can, "    pin_mode({}u, {}u, 2u, 1u, 9u);  /* CAN RX */", port_index(c.rx.0), c.rx.1);
        let _ = writeln!(can, "    pin_mode({}u, {}u, 2u, 0u, 9u);  /* CAN TX */\n    can_init();", port_index(c.tx.0), c.tx.1);
    }
    let (mut apb1, mut apb2) = (1u32 << 4, 0u32); // TIM6
    if let Some(p) = &plan.serial {
        ports |= 1 << port_index(p.rx.0) | 1 << port_index(p.tx.0);
        let _ = writeln!(can, "    pin_mode({}u, {}u, 2u, 1u, 7u);  /* serial RX */", port_index(p.rx.0), p.rx.1);
        let _ = writeln!(can, "    pin_mode({}u, {}u, 2u, 0u, 7u);  /* serial TX */\n    serial_init();", port_index(p.tx.0), p.tx.1);
        match p.port {
            1 => apb2 |= 1 << 4,
            n => apb1 |= 1 << (15 + n as u32),
        }
    }
    if let Some(p) = &plan.tuning_serial {
        ports |= 1 << port_index(p.rx.0) | 1 << port_index(p.tx.0);
        let _ = writeln!(can, "    pin_mode({}u, {}u, 2u, 1u, 7u);  /* live tuning RX */", port_index(p.rx.0), p.rx.1);
        let _ = writeln!(can, "    pin_mode({}u, {}u, 2u, 0u, 7u);  /* live tuning TX */\n    tuning_serial_init();", port_index(p.tx.0), p.tx.1);
        match p.port {
            1 => apb2 |= 1 << 4,
            n => apb1 |= 1 << (15 + n as u32),
        }
    }
    if let Some(i) = &plan.i2c {
        for (pin, what) in [(i.scl, "SCL"), (i.sda, "SDA")] {
            ports |= 1 << port_index(pin.0);
            // open drain, with the weak pull-up of the pin
            let _ = writeln!(can, "    GPIO_OTYPER(GPIO({p}u)) |= 1u << {n};\n    pin_mode({p}u, {n}u, 2u, 1u, 4u);  /* I²C {what} */", p = port_index(pin.0), n = pin.1);
        }
        apb1 |= 1 << if i.port == 3 { 23 } else { 21 };
    }
    if let Some(sp) = &plan.spi {
        for (pin, what) in sp.pins.iter().zip(["SCK", "MISO", "MOSI"]) {
            ports |= 1 << port_index(pin.0);
            let _ = writeln!(can, "    pin_mode({}u, {}u, 2u, {}u, {}u);  /* SPI {what} */", port_index(pin.0), pin.1, (what == "MISO") as u8, sp.af);
        }
        for ((cs, _, _), d) in sp.devices.iter().zip(&sp.use_.spi) {
            ports |= 1 << port_index(cs.0);
            let _ = writeln!(can, "    board_write_pin({p}u, {n}u, 1);\n    pin_mode({p}u, {n}u, 1u, 0u, 0u);  /* {}: chip select */", d.id, p = port_index(cs.0), n = cs.1);
        }
        match sp.port {
            1 => apb2 |= 1 << 12,
            n => apb1 |= 1 << (12 + n as u32),
        }
    }
    if plan.i2c.is_some() || plan.spi.is_some() {
        can.push_str("    bus_init();\n");
    }
    for timer in timers.iter().map(|t| t.timer).chain(plan.encoders.iter().map(|e| e.1.timer)) {
        match timer {
            n @ 2..=5 => apb1 |= 1 << (n - 2),
            12 => apb1 |= 1 << 6,
            1 => apb2 |= 1,
            8 => apb2 |= 1 << 1,
            9 => apb2 |= 1 << 16,
            _ => unreachable!("no such timer"),
        }
    }
    if plan.can.is_some() {
        apb1 |= 1 << 25;
    }
    if has_adc {
        apb2 |= 1 << 8;
    }
    if plan.encoders.iter().any(|e| e.1.index.is_some()) {
        apb2 |= 1 << 14;  // SYSCFG: which port each interrupt line listens to
    }
    let base: String = timers.iter().map(|t| format!("    pwm_timer(TIM{}, {}u, {}u);\n", t.timer, t.prescaler, t.period)).collect();
    let start: String = timers.iter().map(|t| format!("    pwm_start(TIM{});\n", t.timer)).collect();
    // the watchdog counts at 125 Hz
    let dog = ((10.0 * model.dt).max(1.0) * 125.0).round() as u32;
    let fill = |s: &str| {
        s.replace("@hse@", if b.hse_bypass { "RCC_HSEBYP | RCC_HSEON" } else { "RCC_HSEON" })
            .replace("@ports@", &format!("0x{ports:X}u"))
            .replace("@apb1@", &format!("0x{apb1:X}u"))
            .replace("@apb2@", &format!("0x{apb2:X}u"))
            .replace("@dog@", &format!("{dog}u"))
            .replace("@vdda@", &c_num(b.vdda))
            .replace("@tick_psc@", &format!("{}u", plan.tick.0))
            .replace("@tick_arr@", &format!("{}u", plan.tick.1))
            .replace("@timers@", &base)
            .replace("@start@", &start)
            .replace("@setup@", &setup)
            .replace("@safe@", &safe)
            .replace("@can@", &can)
            .replace("@counters@", &counters)
            .replace("@adc@", if has_adc { "    adc_init();\n" } else { "" })
    };
    let mut s = String::from("#include \"board.h\"\n");
    if plan.can.is_some() {
        s.push_str("#include \"can.h\"\n");
    }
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
    if !timers.is_empty() {
        s.push_str(BOARD_C_PWM);
    }
    if !plan.encoders.is_empty() {
        s.push_str(BOARD_C_ENCODER);
        s.push_str(&index_c(plan));
    }
    s.push_str(BOARD_C_INIT);
    let mut s = fill(&s);
    // a model without pins of its own (and without CAN, serial or buses) calls no pin_mode:
    // leave it out, or a build with -Werror stops at an unused static function
    if s.matches("pin_mode(").count() == 1 {
        let start = s.find("/* mode: 0 input").expect("pin_mode's comment");
        let end = start + s[start..].find("\n}\n").expect("pin_mode's end") + 3;
        s.replace_range(start..end, "");
    }
    s
}

fn can_c(plan: &Plan) -> String {
    let (mut rx, mut tx) = (Vec::new(), Vec::new());
    for io in plan.ios {
        match &io.kind {
            BlockKind::CanReceive { message, extended, signals, .. } => rx.push((&io.id, *message, *extended, message_bytes(signals))),
            BlockKind::CanTransmit { message, extended, signals, bytes, .. } => {
                tx.push((&io.id, *message, *extended, bytes.unwrap_or_else(|| message_bytes(signals))))
            }
            _ => {}
        }
    }
    let table = |t: &[(&String, u32, bool, u32)]| -> String {
        if t.is_empty() {
            return "    { 0u, 0u }\n".into();
        }
        t.iter()
            .map(|(id, m, ext, n)| {
                // as in the mailbox registers
                let bits = if *ext { m << 3 | 4 } else { m << 21 };
                format!("    {{ 0x{bits:08X}u, {n}u }},  /* {id}: 0x{m:X}{} */\n", if *ext { " (extended)" } else { "" })
            })
            .collect()
    };
    let btr = plan.can.as_ref().map_or(0, |c| c.btr) | if plan.target.can_loopback { 1 << 30 } else { 0 };
    CAN_C
        .replace("@nrx@", &format!("{}u", rx.len()))
        .replace("@ntx@", &format!("{}u", tx.len()))
        .replace("@rx@", &table(&rx))
        .replace("@tx@", &table(&tx))
        .replace("@btr@", &format!("0x{btr:08X}u"))
        .replace("@rate@", &format!("{} bit/s{}", plan.target.can_bitrate, if plan.target.can_loopback { ", connected to itself" } else { "" }))
}

fn serial_c(p: &SerialPlan) -> String {
    let baud = p.baud;
    let clock = if p.port == 1 { 84_000_000 } else { 42_000_000 };
    SERIAL_C
        .replace("@uart@", &format!("USART{}", p.port))
        .replace("@irq@", &format!("{}u", p.irq))
        .replace("@brr@", &format!("{}u", (clock + baud / 2) / baud))
        .replace("@baud@", &baud.to_string())
}

fn bus_c(plan: &Plan) -> String {
    let speed = plan.target.i2c_speed;
    let i2c = match &plan.i2c {
        None => I2C_NONE.to_string(),
        Some(i) => {
            // 42 MHz on APB1; fast mode with a 1:2 clock
            let (ccr, trise) = if speed == 400_000 { ((1u32 << 15) | 35, 13) } else { (210, 43) };
            I2C_C
                .replace("@i2c@", &format!("0x{:08X}u", if i.port == 3 { 0x4000_5C00u32 } else { 0x4000_5400 }))
                .replace("@ccr@", &format!("0x{ccr:X}u"))
                .replace("@trise@", &format!("{trise}u"))
                .replace("@speed@", &speed.to_string())
        }
    };
    let spi = match &plan.spi {
        None => SPI_NONE.to_string(),
        Some(sp) => {
            let base = match sp.port {
                1 => 0x4001_3000u32,
                2 => 0x4000_3800,
                _ => 0x4000_3C00,
            };
            let table: String = sp
                .devices
                .iter()
                .zip(&sp.use_.spi)
                .map(|((cs, mode, br), d)| {
                    // master, chip select by software
                    let cr1 = mode | 1 << 2 | br << 3 | 1 << 8 | 1 << 9;
                    format!("    {{ {}u, {}u, 0x{cr1:04X}u }},  /* {}: mode {mode}, {:.0} kHz */\n", port_index(cs.0), cs.1, d.id, spi_divider(sp.port, d.frequency).1 / 1e3)
                })
                .collect();
            SPI_C.replace("@spi@", &format!("0x{base:08X}u")).replace("@devices@", &table)
        }
    };
    format!("{BUS_C_HEAD}{i2c}{spi}\nvoid bus_init(void)\n{{\n{}{}}}\n", if plan.i2c.is_some() { "    i2c_init();\n" } else { "" }, if plan.spi.is_some() { "    spi_init();\n" } else { "" })
}

fn startup_c(plan: &Plan) -> String {
    let can = plan.can.is_some();
    let serial = plan.serial.as_ref().map(|p| format!("    [16 + {}] = serial_interrupt,\n", p.irq));
    let tuning = plan.tuning_serial.as_ref().map(|p| format!("    [16 + {}] = tuning_serial_interrupt,\n", p.irq)).unwrap_or_default();
    let mut lines: Vec<(u32, &str)> = plan.encoders.iter().filter_map(|e| e.1.index).map(|z| exti_irq(z.1)).collect();
    lines.sort();
    lines.dedup();
    let index_decl: String = lines.iter().map(|(_, h)| format!("void {h}(void);\n")).collect();
    let index_vec: String = lines.iter().map(|(irq, h)| format!("    [16 + {irq}] = {h},\n")).collect();
    STARTUP_C
        .replace("@serial_decl@", &(String::from(if serial.is_some() { "void serial_interrupt(void);\n" } else { "" }) + if tuning.is_empty() { "" } else { "void tuning_serial_interrupt(void);\n" }))
        .replace("@serial_vec@", &(serial.unwrap_or_default() + &tuning))
        .replace("@can_decl@", if can { "void CAN1_TX_IRQHandler(void);\nvoid CAN1_RX0_IRQHandler(void);\n" } else { "" })
        .replace("@can_vec@", &(if can { "    [16 + 19] = CAN1_TX_IRQHandler,\n    [16 + 20] = CAN1_RX0_IRQHandler,\n".to_string() } else { String::new() } + &index_vec))
        .replace("@index_decl@", &index_decl)
}

fn linker_script(b: &Board) -> String {
    format!(
        "/* {chip}: {} KB flash, {} KB RAM. */
ENTRY(Reset_Handler)

MEMORY
{{
    FLASH (rx)  : ORIGIN = 0x08000000, LENGTH = {}K
    RAM   (rwx) : ORIGIN = 0x20000000, LENGTH = {}K
}}

_estack = ORIGIN(RAM) + LENGTH(RAM);
_min_stack = 4K;  /* the linker complains if less is left */

{LINKER_SECTIONS}",
        b.flash_kb,
        b.ram_kb,
        b.flash_kb,
        b.ram_kb,
        chip = b.chip
    )
}

fn cmake(name: &str, plan: &Plan) -> String {
    let mut drivers = String::new();
    if plan.can.is_some() {
        drivers.push_str(" src/can.c");
    }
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
            "# signals are 32-bit floats, which this chip computes in hardware
target_compile_definitions({name}.elf PRIVATE REAL_T=float)
# the model's C is float throughout (float literals, sqrtf, powf); time stays double
set_source_files_properties(src/{name}.c PROPERTIES COMPILE_OPTIONS \"-Wdouble-promotion\")
"
        )
    } else {
        String::new()
    };
    CMAKE.replace("@name@", name).replace("@can@", &drivers).replace("@single@", &single)
}

fn readme(model: &Model, name: &str, plan: &Plan) -> String {
    let mut s = format!(
        "# {} on the {}\n\nGenerated by Numera. The program runs the model every {} s.\n\n| Block | Pin | Function |\n|---|---|---|\n",
        model.name, plan.board.name, model.dt
    );
    for io in plan.ios {
        let both;
        let (pin, what) = match &io.kind {
            BlockKind::DigitalIn { pin, .. } => (pin.as_str(), "digital input".to_string()),
            BlockKind::DigitalOut { pin, .. } => (pin.as_str(), "digital output".into()),
            BlockKind::AnalogIn { pin, .. } => (pin.as_str(), format!("analog input, 0 to {} V", plan.board.vdda)),
            BlockKind::PwmOut { pin, frequency, .. } => (pin.as_str(), format!("PWM, {frequency} Hz (TIM{})", plan.pwm[io.id.as_str()].timer)),
            BlockKind::Encoder { pin, pin_b, counts, index, index_mode, .. } => {
                let timer = plan.encoders.iter().find(|e| e.0 == io.id).map_or(0, |e| e.1.timer);
                both = format!("{pin}, {pin_b}") + &index.as_ref().map(|z| format!(", {z}")).unwrap_or_default();
                let z = super::index_text(index.is_some(), *index_mode);
                (both.as_str(), format!("encoder{z}, {counts} counts per turn (TIM{timer})"))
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
    if let Some(i) = &plan.i2c {
        let _ = writeln!(
            s,
            "\nI²C runs at {} bit/s with SCL on P{}{} and SDA on P{}{} (I2C{}). The pins pull up only weakly: put a 4.7 kΩ\nresistor from each to 3.3 V, unless the device's board has them. A device that does not answer makes its\nblock's `new` output 0 and counts in `bus_errors`; the other blocks go on.",
            plan.target.i2c_speed, i.scl.0, i.scl.1, i.sda.0, i.sda.1, i.port
        );
    }
    if let Some(sp) = &plan.spi {
        let [k, mi, mo] = sp.pins;
        let _ = writeln!(s, "\nSPI (SPI{}) has SCK on P{}{}, MISO on P{}{} and MOSI on P{}{}; each device has its own chip select pin.", sp.port, k.0, k.1, mi.0, mi.1, mo.0, mo.1);
    }
    if let Some(c) = &plan.can {
        let _ = writeln!(
            s,
            "\nCAN runs at {} bit/s with RX on P{}{} and TX on P{}{}. The chip needs a CAN transceiver (for example\nan SN65HVD230 module) between these pins and the bus, and the bus a 120 Ω resistor at both ends.",
            plan.target.can_bitrate, c.rx.0, c.rx.1, c.tx.0, c.tx.1
        );
    }
    for (p, tuning) in [(&plan.serial, plan.tuning_serial.is_none() && plan.target.tuning), (&plan.tuning_serial, true)] {
        let Some(p) = p else { continue };
        let (rx, tx) = (format!("P{}{}", p.rx.0, p.rx.1), format!("P{}{}", p.tx.0, p.tx.1));
        let cable = if plan.board.labels.iter().any(|l| l.0 == rx && l.1.contains("serial")) {
            "These pins reach your computer through the board's USB cable.".to_string()
        } else {
            format!("Connect {rx} to the TX and {tx} to the RX pin of a 3.3 V serial adapter, and both grounds.")
        };
        let which = if plan.tuning_serial.is_some() && tuning { "Live tuning's serial port" } else { "The serial port" };
        let _ = writeln!(s, "\n{which} (USART{}) runs at {} bit/s with RX on {rx} and TX on {tx}. {cable}\n{}", p.port, p.baud, super::serial_readme(tuning));
    }
    s + &README.replace("@name@", name)
}

const BOARD_H: &str = r#"#ifndef BOARD_H
#define BOARD_H

#include "stm32f4.h"

void board_init(void);
void board_start(void);
void board_safe_outputs(void);

/* For the step: acknowledge the timer; has the next step come due already? */
void board_step_begin(void);
int board_step_late(void);

void board_watchdog(void);
void board_sleep(void);

/* port 0 = A, 1 = B, ... */
int board_read_pin(uint32_t port, uint32_t pin);
void board_write_pin(uint32_t port, uint32_t pin, int high);
double board_read_volts(uint32_t channel);
void board_write_duty(uint32_t timer, uint32_t channel, uint32_t period, double duty);
/* Counts of encoder k since the last call. */
int32_t board_read_counts(uint32_t k);
/* The same for an encoder with an index pin; *index: a pulse came, *at counts after the last call. */
int32_t board_read_counts_index(uint32_t k, int32_t *at, int32_t *index);

extern volatile uint32_t steps;     /* steps done */
extern volatile uint32_t overruns;  /* steps that took longer than the sample time */

#endif
"#;

const REGISTERS_H: &str = r#"/* The registers of the STM32F405/407/446 that this program uses (reference manuals RM0090
 * and RM0390). */
#ifndef STM32F4_H
#define STM32F4_H

#include <stdint.h>

#ifndef REG
#define REG(address) (*(volatile uint32_t *)(address))
#endif

#define GPIO(port)      (0x40020000u + 0x400u * (port))
#define GPIO_MODER(g)   REG((g) + 0x00u)
#define GPIO_OTYPER(g)  REG((g) + 0x04u)
#define GPIO_OSPEEDR(g) REG((g) + 0x08u)
#define GPIO_PUPDR(g)   REG((g) + 0x0Cu)
#define GPIO_IDR(g)     REG((g) + 0x10u)
#define GPIO_BSRR(g)    REG((g) + 0x18u)
#define GPIO_AFR(g, n)  REG((g) + 0x20u + 4u * (n))

#define RCC_CR          REG(0x40023800u)
#define RCC_PLLCFGR     REG(0x40023804u)
#define RCC_CFGR        REG(0x40023808u)
#define RCC_AHB1ENR     REG(0x40023830u)
#define RCC_APB1ENR     REG(0x40023840u)
#define RCC_APB2ENR     REG(0x40023844u)
#define SYSCFG_EXTICR(n) REG(0x40013808u + 4u * (n))
#define EXTI_IMR        REG(0x40013C00u)
#define EXTI_RTSR       REG(0x40013C08u)
#define EXTI_PR         REG(0x40013C14u)
#define RCC_HSEON       (1u << 16)
#define RCC_HSERDY      (1u << 17)
#define RCC_HSEBYP      (1u << 18)
#define RCC_PLLON       (1u << 24)
#define RCC_PLLRDY      (1u << 25)

#define FLASH_ACR       REG(0x40023C00u)

#define TIM1            0x40010000u
#define TIM2            0x40000000u
#define TIM3            0x40000400u
#define TIM4            0x40000800u
#define TIM5            0x40000C00u
#define TIM6            0x40001000u
#define TIM8            0x40010400u
#define TIM9            0x40014000u
#define TIM12           0x40001800u
#define TIM_CR1(t)      REG((t) + 0x00u)
#define TIM_SMCR(t)     REG((t) + 0x08u)
#define TIM_DIER(t)     REG((t) + 0x0Cu)
#define TIM_SR(t)       REG((t) + 0x10u)
#define TIM_EGR(t)      REG((t) + 0x14u)
#define TIM_CCMR(t, n)  REG((t) + 0x18u + 4u * (n))
#define TIM_CCER(t)     REG((t) + 0x20u)
#define TIM_CNT(t)      REG((t) + 0x24u)
#define TIM_PSC(t)      REG((t) + 0x28u)
#define TIM_ARR(t)      REG((t) + 0x2Cu)
#define TIM_CCR(t, ch)  REG((t) + 0x30u + 4u * (ch))
#define TIM_BDTR(t)     REG((t) + 0x44u)

#define USART1          0x40011000u
#define USART2          0x40004400u
#define USART3          0x40004800u
#define USART_SR(u)     REG((u) + 0x00u)
#define USART_DR(u)     REG((u) + 0x04u)
#define USART_BRR(u)    REG((u) + 0x08u)
#define USART_CR1(u)    REG((u) + 0x0Cu)

#define ADC1_SR         REG(0x40012000u)
#define ADC1_CR2        REG(0x40012008u)
#define ADC1_SMPR1      REG(0x4001200Cu)
#define ADC1_SMPR2      REG(0x40012010u)
#define ADC1_SQR1       REG(0x4001202Cu)
#define ADC1_SQR3       REG(0x40012034u)
#define ADC1_DR         REG(0x4001204Cu)
#define ADC_CCR         REG(0x40012304u)

#define CAN_MCR         REG(0x40006400u)
#define CAN_MSR         REG(0x40006404u)
#define CAN_TSR         REG(0x40006408u)
#define CAN_RF0R        REG(0x4000640Cu)
#define CAN_IER         REG(0x40006414u)
#define CAN_BTR         REG(0x4000641Cu)
#define CAN_TIR(m)      REG(0x40006580u + 0x10u * (m))
#define CAN_TDTR(m)     REG(0x40006584u + 0x10u * (m))
#define CAN_TDLR(m)     REG(0x40006588u + 0x10u * (m))
#define CAN_TDHR(m)     REG(0x4000658Cu + 0x10u * (m))
#define CAN_RIR         REG(0x400065B0u)
#define CAN_RDTR        REG(0x400065B4u)
#define CAN_RDLR        REG(0x400065B8u)
#define CAN_RDHR        REG(0x400065BCu)
#define CAN_FMR         REG(0x40006600u)
#define CAN_FM1R        REG(0x40006604u)
#define CAN_FS1R        REG(0x4000660Cu)
#define CAN_FFA1R       REG(0x40006614u)
#define CAN_FA1R        REG(0x4000661Cu)
#define CAN_FR(bank, n) REG(0x40006640u + 8u * (bank) + 4u * (n))

#define I2C_CR1(i)      REG((i) + 0x00u)
#define I2C_CR2(i)      REG((i) + 0x04u)
#define I2C_DR(i)       REG((i) + 0x10u)
#define I2C_SR1(i)      REG((i) + 0x14u)
#define I2C_SR2(i)      REG((i) + 0x18u)
#define I2C_CCR(i)      REG((i) + 0x1Cu)
#define I2C_TRISE(i)    REG((i) + 0x20u)

#define SPI_CR1(s)      REG((s) + 0x00u)
#define SPI_SR(s)       REG((s) + 0x08u)
#define SPI_DR(s)       REG((s) + 0x0Cu)

#define IWDG_KR         REG(0x40003000u)
#define IWDG_PR         REG(0x40003004u)
#define IWDG_RLR        REG(0x40003008u)
#define IWDG_SR         REG(0x4000300Cu)
#define DBG_APB1_FZ     REG(0xE0042008u)

#define NVIC_ISER(n)    REG(0xE000E100u + 4u * (n))
#define NVIC_IPR(n)     REG(0xE000E400u + 4u * (n))
#define SCB_CPACR       REG(0xE000ED88u)

#ifdef __arm__
#define WAIT_FOR_INTERRUPT() __asm__ volatile("wfi")
#define BARRIER()            __asm__ volatile("dsb\n\tisb" : : : "memory")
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
#define BARRIER()            ((void)0)
static inline uint32_t irq_lock(void) { return 0u; }
static inline void irq_unlock(uint32_t state) { (void)state; }
#endif

/* Priorities 0 (most urgent) to 15. */
static inline void irq_enable(uint32_t irq, uint32_t priority)
{
    const uint32_t shift = 8u * (irq & 3u) + 4u;
    NVIC_IPR(irq >> 2) = (NVIC_IPR(irq >> 2) & ~(0xFu << shift)) | (priority << shift);
    NVIC_ISER(irq >> 5) = 1u << (irq & 31u);
}

#endif
"#;

const BOARD_C_COMMON: &str = r#"
#define TIMEOUT 1000000u

/* mode: 0 input, 1 output, 2 alternate function af, 3 analog; pull: 0 none, 1 up, 2 down. */
static void pin_mode(uint32_t port, uint32_t pin, uint32_t mode, uint32_t pull, uint32_t af)
{
    const uint32_t g = GPIO(port), s = 2u * pin, a = 4u * (pin & 7u);
    GPIO_AFR(g, pin >> 3) = (GPIO_AFR(g, pin >> 3) & ~(0xFu << a)) | (af << a);
    GPIO_PUPDR(g) = (GPIO_PUPDR(g) & ~(3u << s)) | (pull << s);
    GPIO_OSPEEDR(g) = (GPIO_OSPEEDR(g) & ~(3u << s)) | (1u << s);
    GPIO_MODER(g) = (GPIO_MODER(g) & ~(3u << s)) | (mode << s);
}

int board_read_pin(uint32_t port, uint32_t pin)
{
    return (int)((GPIO_IDR(GPIO(port)) >> pin) & 1u);
}

void board_write_pin(uint32_t port, uint32_t pin, int high)
{
    GPIO_BSRR(GPIO(port)) = high ? 1u << pin : 1u << (pin + 16u);
}

/* 168 MHz from the 8 MHz clock on the board, or from the chip's own oscillator if that one
 * does not start. If the PLL fails, the watchdog restarts the board. */
static void clock_init(void)
{
    uint32_t n, source = 1u << 22, m = 4u;
    RCC_CR |= @hse@;
    for (n = 0; n < TIMEOUT && !(RCC_CR & RCC_HSERDY); ++n) { }
    if (!(RCC_CR & RCC_HSERDY)) {
        source = 0u;
        m = 8u;
    }
    /* 2 MHz * 168 / 2 */
    RCC_PLLCFGR = (2u << 28) | (7u << 24) | source | (168u << 6) | m;
    RCC_CR |= RCC_PLLON;
    while (!(RCC_CR & RCC_PLLRDY)) { }
    FLASH_ACR = 0x705u;  /* caches, prefetch, 5 wait states */
    while ((FLASH_ACR & 0xFu) != 5u) { }
    RCC_CFGR = (4u << 13) | (5u << 10);  /* APB2 84 MHz, APB1 42 MHz */
    RCC_CFGR |= 2u;
    while ((RCC_CFGR & 0xCu) != 8u) { }
}

void board_watchdog(void)
{
    IWDG_KR = 0xAAAAu;
}

static void watchdog_init(void)
{
    uint32_t n;
    DBG_APB1_FZ |= (1u << 12) | (1u << 4);  /* stop with the debugger */
    IWDG_KR = 0xCCCCu;
    IWDG_KR = 0x5555u;
    IWDG_PR = 6u;  /* 32 kHz / 256 */
    IWDG_RLR = @dog@;
    for (n = 0; n < TIMEOUT && IWDG_SR; ++n) { }
    board_watchdog();
}

void board_step_begin(void)
{
    TIM_SR(TIM6) = 0u;
}

int board_step_late(void)
{
    return (int)(TIM_SR(TIM6) & 1u);
}

void board_sleep(void)
{
    WAIT_FOR_INTERRUPT();
}
"#;

const BOARD_C_ADC: &str = r#"
static void adc_init(void)
{
    volatile uint32_t n;
    ADC_CCR = 1u << 16;          /* 21 MHz */
    ADC1_SMPR1 = 0x04924924u;    /* 84 cycles for every channel: 4.6 us per measurement */
    ADC1_SMPR2 = 0x24924924u;
    ADC1_SQR1 = 0u;
    ADC1_CR2 = 1u;
    for (n = 0; n < 1000u; ++n) { }  /* the converter needs 3 us to start */
}

double board_read_volts(uint32_t channel)
{
    uint32_t n;
    ADC1_SQR3 = channel;
    ADC1_SR = 0u;
    ADC1_CR2 = 1u | (1u << 30);
    for (n = 0; n < 10000u && !(ADC1_SR & 2u); ++n) { }
    return (double)(ADC1_DR & 0xFFFu) * (@vdda@ / 4095.0);
}
"#;

const BOARD_C_PWM: &str = r#"
static void pwm_timer(uint32_t t, uint32_t prescaler, uint32_t period)
{
    TIM_PSC(t) = prescaler - 1u;
    TIM_ARR(t) = period - 1u;
}

static void pwm_channel(uint32_t t, uint32_t channel, uint32_t inverted)
{
    const uint32_t c = channel - 1u, s = 8u * (c & 1u);
    TIM_CCMR(t, c >> 1) |= 0x68u << s;  /* PWM mode 1; a new duty cycle starts with a period */
    TIM_CCER(t) |= (1u | (inverted << 1)) << (4u * c);
}

static void pwm_start(uint32_t t)
{
    TIM_EGR(t) = 1u;
    if (t == TIM1 || t == TIM8) TIM_BDTR(t) = 1u << 15;
    TIM_CR1(t) = 0x81u;
}

void board_write_duty(uint32_t timer, uint32_t channel, uint32_t period, double duty)
{
    if (!(duty > 0.0)) duty = 0.0;  /* also when it is not a number */
    if (duty > 1.0) duty = 1.0;
    TIM_CCR(timer, channel) = (uint32_t)(duty * (double)period + 0.5);
}
"#;

const BOARD_C_ENCODER: &str = r#"
static struct {
    uint32_t timer;
    uint16_t last;
    int8_t direction;
    volatile uint16_t edge;   /* the count at the last index pulse */
    volatile uint8_t index;   /* an index pulse came since the last read */
} encoders[] = {
@counters@};

/* The timer counts every edge of both signals. */
static void encoder_init(uint32_t t)
{
    TIM_CCMR(t, 0u) = 0x6161u;  /* channels 1 and 2 are inputs, with a filter against noise */
    TIM_SMCR(t) = 3u;
    TIM_PSC(t) = 0u;
    TIM_ARR(t) = 0xFFFFu;
    TIM_EGR(t) = 1u;
    TIM_CR1(t) = 1u;
}

int32_t board_read_counts(uint32_t k)
{
    const uint16_t now = (uint16_t)TIM_CNT(encoders[k].timer);
    const int16_t moved = (int16_t)(uint16_t)(now - encoders[k].last);  /* also past 65535 */
    encoders[k].last = now;
    return (int32_t)moved * encoders[k].direction;
}
"#;

/// The interrupts of the encoders' index pins: each takes the timer's count at the pulse.
fn index_c(plan: &Plan) -> String {
    let mut handlers: Vec<(&str, String)> = Vec::new();
    for (k, (id, e)) in plan.encoders.iter().enumerate() {
        let Some((_, n)) = e.index else { continue };
        let (_, handler) = exti_irq(n);
        let code = format!(
            "    if (EXTI_PR & (1u << {n})) {{  /* {id} */\n        EXTI_PR = 1u << {n};\n        encoders[{k}].edge = (uint16_t)TIM_CNT(encoders[{k}].timer);\n        encoders[{k}].index = 1u;\n    }}\n"
        );
        match handlers.iter_mut().find(|h| h.0 == handler) {
            Some(h) => h.1.push_str(&code),
            None => handlers.push((handler, code)),
        }
    }
    let mut s = String::new();
    if handlers.is_empty() {
        return s;
    }
    for (handler, code) in &handlers {
        let _ = write!(s, "\n/* An index pulse: the count at that moment. */\nvoid {handler}(void);\nvoid {handler}(void)\n{{\n{code}}}\n");
    }
    s.push_str(BOARD_C_INDEX);
    s
}

const BOARD_C_INDEX: &str = r#"
int32_t board_read_counts_index(uint32_t k, int32_t *at, int32_t *index)
{
    const uint32_t lock = irq_lock();
    const uint16_t now = (uint16_t)TIM_CNT(encoders[k].timer);
    const int16_t moved = (int16_t)(uint16_t)(now - encoders[k].last);
    *index = encoders[k].index;
    *at = (int32_t)(int16_t)(uint16_t)(encoders[k].edge - encoders[k].last) * encoders[k].direction;
    encoders[k].index = 0u;
    encoders[k].last = now;
    irq_unlock(lock);
    return (int32_t)moved * encoders[k].direction;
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
    clock_init();
    RCC_AHB1ENR |= @ports@;
    RCC_APB1ENR |= @apb1@;
    RCC_APB2ENR |= @apb2@;
    (void)RCC_APB2ENR;  /* the clocks need a moment */
    BARRIER();
@timers@    board_safe_outputs();
@setup@@start@@adc@@can@}

/* Starts the steps; everything else is ready. */
void board_start(void)
{
    TIM_PSC(TIM6) = @tick_psc@ - 1u;
    TIM_ARR(TIM6) = @tick_arr@ - 1u;
    TIM_EGR(TIM6) = 1u;
    TIM_SR(TIM6) = 0u;
    TIM_DIER(TIM6) = 1u;
    irq_enable(54u, 8u);
    board_watchdog();
    TIM_CR1(TIM6) = 1u;
}
"#;

pub(super) const CAN_H: &str = r#"#ifndef CAN_H
#define CAN_H

#include <stdint.h>

void can_init(void);
/* Copies the data of receive message k and returns 1 if it arrived since the last call. */
int can_receive(uint32_t k, uint8_t *data);
/* Sends transmit message k; data still waiting from before is replaced. */
void can_send(uint32_t k, const uint8_t *data);

extern volatile uint32_t can_lost;  /* received messages dropped because the chip's queue was full */

#endif
"#;

const CAN_C: &str = r#"#include "can.h"
#include "stm32f4.h"

#define NRX @nrx@
#define NTX @ntx@

/* Identifier as in the mailbox registers, and the number of data bytes. */
typedef struct {
    uint32_t id, bytes;
} message_t;

typedef struct {
    uint32_t low, high;  /* the 8 data bytes */
    uint32_t waiting;
} buffer_t;

static const message_t RX[] = {
@rx@};
static const message_t TX[] = {
@tx@};
static volatile buffer_t received[NRX + 1u], sending[NTX + 1u];
volatile uint32_t can_lost;

/* Bit timing: @rate@. */
void can_init(void)
{
    uint32_t n, bank;
    CAN_MCR = 1u;  /* leave sleep, configure */
    for (n = 0; n < 1000000u && !(CAN_MSR & 1u); ++n) { }
    CAN_BTR = @btr@;
    CAN_MCR = 1u | (1u << 6);  /* come back by itself after bus-off */
    /* each filter bank passes two identifiers; the last one twice if their number is odd */
    CAN_FMR = (CAN_FMR & ~(0x3Fu << 8)) | (14u << 8) | 1u;
    CAN_FA1R = 0u;
    for (bank = 0; bank != (NRX + 1u) / 2u; ++bank) {
        const uint32_t k = 2u * bank;
        CAN_FR(bank, 0u) = RX[k].id;
        CAN_FR(bank, 1u) = k + 1u != NRX ? RX[k + 1u].id : RX[k].id;
        CAN_FM1R |= 1u << bank;
        CAN_FS1R |= 1u << bank;
        CAN_FFA1R &= ~(1u << bank);
        CAN_FA1R |= 1u << bank;
    }
    CAN_FMR &= ~1u;
    CAN_IER = 3u;  /* a mailbox became empty; a message arrived */
    irq_enable(19u, 4u);
    irq_enable(20u, 4u);
    CAN_MCR &= ~1u;  /* joins the bus once it is quiet; no need to wait for that */
}

void CAN1_RX0_IRQHandler(void)
{
    if (CAN_RF0R & (1u << 4)) {
        ++can_lost;
        CAN_RF0R = 1u << 4;
    }
    if (CAN_RF0R & 3u) {
        const uint32_t id = CAN_RIR & ~1u, bytes = CAN_RDTR & 0xFu;
        uint32_t k;
        for (k = 0; k != NRX; ++k) {
            if (RX[k].id == id && bytes >= RX[k].bytes) {
                received[k].low = CAN_RDLR;
                received[k].high = CAN_RDHR;
                received[k].waiting = 1u;
            }
        }
        CAN_RF0R = 1u << 5;
    }
}

int can_receive(uint32_t k, uint8_t *data)
{
    const uint32_t lock = irq_lock();
    const uint32_t waiting = received[k].waiting, low = received[k].low, high = received[k].high;
    uint32_t i;
    received[k].waiting = 0u;
    irq_unlock(lock);
    for (i = 0; i < 4u; ++i) {
        data[i] = (uint8_t)(low >> (8u * i));
        data[i + 4u] = (uint8_t)(high >> (8u * i));
    }
    return waiting != 0u;
}

/* Moves waiting messages to free mailboxes. */
static void can_pump(void)
{
    const uint32_t lock = irq_lock();
    uint32_t k;
    for (k = 0; k != NTX; ++k) {
        const uint32_t empty = (CAN_TSR >> 26) & 7u;
        uint32_t m;
        if (!empty) break;
        if (!sending[k].waiting) continue;
        m = (empty & 1u) ? 0u : (empty & 2u) ? 1u : 2u;
        CAN_TDTR(m) = TX[k].bytes;
        CAN_TDLR(m) = sending[k].low;
        CAN_TDHR(m) = sending[k].high;
        sending[k].waiting = 0u;
        CAN_TIR(m) = TX[k].id | 1u;
    }
    irq_unlock(lock);
}

void can_send(uint32_t k, const uint8_t *data)
{
    const uint32_t low = data[0] | ((uint32_t)data[1] << 8) | ((uint32_t)data[2] << 16) | ((uint32_t)data[3] << 24);
    const uint32_t high = data[4] | ((uint32_t)data[5] << 8) | ((uint32_t)data[6] << 16) | ((uint32_t)data[7] << 24);
    const uint32_t lock = irq_lock();
    sending[k].low = low;
    sending[k].high = high;
    sending[k].waiting = 1u;
    irq_unlock(lock);
    can_pump();
}

void CAN1_TX_IRQHandler(void)
{
    CAN_TSR = 1u | (1u << 8) | (1u << 16);  /* request completed */
    can_pump();
}
"#;

const SERIAL_C: &str = r#"#include "serial.h"
#include "stm32f4.h"

#define SIZE 512u  /* a power of 2 */

/* The counters run on; their difference is the number of characters in the queue. */
static volatile uint8_t received[SIZE], sending[SIZE];
static volatile uint32_t rx_in, rx_out, rx_lost, tx_in, tx_out;
volatile uint32_t serial_lost;

/* @baud@ bit/s, 8 data bits, no parity, 1 stop bit. */
void serial_init(void)
{
    USART_BRR(@uart@) = @brr@;
    USART_CR1(@uart@) = (1u << 13) | (1u << 5) | (1u << 3) | (1u << 2);
    irq_enable(@irq@, 4u);
}

void serial_interrupt(void)
{
    const uint32_t state = USART_SR(@uart@);
    if (state & 0x28u) {
        const uint8_t c = (uint8_t)USART_DR(@uart@);
        /* after a loss nothing more is taken until serial_read has reported it */
        if ((state & 0xFu) || rx_in - rx_out == SIZE) rx_lost = 1u;
        if (!rx_lost) {
            received[rx_in % SIZE] = c;
            ++rx_in;
        }
    }
    if ((state & 0x80u) && tx_out != tx_in) {
        USART_DR(@uart@) = sending[tx_out % SIZE];
        ++tx_out;
    }
    if (tx_out == tx_in) USART_CR1(@uart@) &= ~0x80u;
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
    } else if (n > 0u) {
        unsigned k;
        for (k = 0; k < n; ++k) {
            sending[tx_in % SIZE] = (uint8_t)text[k];
            ++tx_in;
        }
        USART_CR1(@uart@) |= 0x80u;  /* the interrupt sends them */
    }
    irq_unlock(lock);
}
"#;

const STARTUP_C: &str = r#"#include "board.h"

extern uint32_t _estack, _sidata, _sdata, _edata, _sbss, _ebss;
int main(void);
void Reset_Handler(void);
void TIM6_DAC_IRQHandler(void);
@can_decl@@serial_decl@@index_decl@
/* A crash: make the outputs safe; the watchdog then restarts the board. */
static void Fault_Handler(void)
{
    (void)irq_lock();
    board_safe_outputs();
    for (;;) { }
}

typedef void (*handler_t)(void);

__attribute__((section(".isr_vector"), used))
static const handler_t vectors[16 + 97] = {
    [0] = (handler_t)&_estack,
    [1] = Reset_Handler,
    [2] = Fault_Handler,
    [3] = Fault_Handler,
    [4] = Fault_Handler,
    [5] = Fault_Handler,
    [6] = Fault_Handler,
    [11] = Fault_Handler,
    [12] = Fault_Handler,
    [14] = Fault_Handler,
    [15] = Fault_Handler,
@can_vec@@serial_vec@    [16 + 54] = TIM6_DAC_IRQHandler,
};

void Reset_Handler(void)
{
    volatile uint32_t *to = &_sdata;
    const uint32_t *from = &_sidata;
    SCB_CPACR |= 0xFu << 20;  /* floating-point unit */
    BARRIER();
    while (to < &_edata) *to++ = *from++;
    for (to = &_sbss; to < &_ebss; ++to) *to = 0u;
    (void)main();
    Fault_Handler();
}
"#;

const LINKER_SECTIONS: &str = r#"SECTIONS
{
    .isr_vector : { KEEP(*(.isr_vector)) } > FLASH
    .text : { *(.text .text.*) *(.rodata .rodata.*) . = ALIGN(4); } > FLASH
    .ARM.exidx : { *(.ARM.exidx* .gnu.linkonce.armexidx.*) . = ALIGN(4); } > FLASH
    .data : { . = ALIGN(4); _sdata = .; *(.data .data.*) . = ALIGN(4); _edata = .; } > RAM AT > FLASH
    _sidata = LOADADDR(.data);
    .bss (NOLOAD) : { . = ALIGN(4); _sbss = .; *(.bss .bss.* COMMON) . = ALIGN(4); _ebss = .; } > RAM
    end = _ebss;
    /DISCARD/ : { *(.ARM.extab* .gnu.linkonce.armextab.*) }
}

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
add_executable(@name@.elf src/main.c src/board.c src/startup.c src/@name@.c@can@ ${USER_SOURCES})
set(CPU -mcpu=cortex-m4 -mthumb -mfpu=fpv4-sp-d16 -mfloat-abi=hard)
target_compile_options(@name@.elf PRIVATE ${CPU} -std=c99 -O2 -g -Wall -Wextra -ffunction-sections -fdata-sections)
@single@target_link_options(@name@.elf PRIVATE ${CPU} -nostartfiles -specs=nano.specs -specs=nosys.specs
  -T${CMAKE_CURRENT_SOURCE_DIR}/stm32.ld -Wl,--gc-sections -Wl,-Map=@name@.map)
target_link_libraries(@name@.elf PRIVATE m)
set_target_properties(@name@.elf PROPERTIES LINK_DEPENDS ${CMAKE_CURRENT_SOURCE_DIR}/stm32.ld)
add_custom_command(TARGET @name@.elf POST_BUILD
  COMMAND ${CMAKE_OBJCOPY} -O binary $<TARGET_FILE:@name@.elf> @name@.bin
  COMMAND ${CMAKE_OBJCOPY} -O ihex $<TARGET_FILE:@name@.elf> @name@.hex
  COMMAND ${CMAKE_SIZE} $<TARGET_FILE:@name@.elf>)

add_custom_target(flash
  COMMAND openocd -f interface/stlink.cfg -f target/stm32f4x.cfg -c "program @name@.elf verify reset exit"
  DEPENDS @name@.elf)
"#;

const README: &str = r#"
## Build and flash

You need CMake, the Arm compiler (`arm-none-eabi-gcc`) and, for flashing, OpenOCD.

```bash
cmake -B build
cmake --build build
cmake --build build --target flash
```

`build/@name@.bin` and `build/@name@.hex` also work with STM32CubeProgrammer, and on boards that
show up as a USB drive you can copy the `.bin` file onto it.

## What is in here

- `src/@name@.c`, `src/@name@.h`: the model.
- `src/main.c`: connects the model to the pins and runs it from a timer interrupt.
- `src/board.c`, `src/startup.c`, `stm32.ld`: clock, drivers, start-up and memory layout.
- `src/user.c`: **your own code**. Generating again keeps this file and replaces all others.
- `host_test/main.c`: runs the model on your computer and prints its outports.

If steps stop (a crash, or steps that take too long), the watchdog restarts the board; the outputs
have their safe values from the start. `steps` and `overruns` can be watched in a debugger:
`overruns` counts the steps that took longer than the sample time.
"#;

pub(super) const BUS_C_HEAD: &str = r#"#include "bus.h"
#include "board.h"

#define WAIT 20000u  /* polls of a flag, well over a byte at 100 kHz */

volatile uint32_t bus_errors;
"#;

pub(super) const I2C_NONE: &str = r#"
int i2c_transfer(uint8_t address, const uint8_t *out, unsigned n_out, uint8_t *in, unsigned n_in)
{
    (void)address; (void)out; (void)n_out; (void)in; (void)n_in;
    return -1;
}
"#;

pub(super) const SPI_NONE: &str = r#"
int spi_transfer(unsigned k, const uint8_t *out, uint8_t *in, unsigned n)
{
    (void)k; (void)out; (void)in; (void)n;
    return -1;
}
"#;

/* The I²C controller of the F4 (not the newer one of the F7 and later), polled. Steps of a read
 * that the reference manual says must not be interrupted run with interrupts locked. */
const I2C_C: &str = r#"
#define I2C @i2c@
#define SB    (1u << 0)
#define ADDR  (1u << 1)
#define BTF   (1u << 2)
#define RXNE  (1u << 6)
#define TXE   (1u << 7)
#define FAULT (7u << 8)  /* bus error, lost arbitration, no answer */
#define START (1u << 8)
#define STOP  (1u << 9)
#define ACK   (1u << 10)
#define POS   (1u << 11)

static void i2c_init(void)  /* @speed@ bit/s */
{
    I2C_CR1(I2C) = 1u << 15;  /* reset */
    I2C_CR1(I2C) = 0u;
    I2C_CR2(I2C) = 42u;       /* MHz */
    I2C_CCR(I2C) = @ccr@;
    I2C_TRISE(I2C) = @trise@;
    I2C_CR1(I2C) = 1u;
}

/* 0 once one of the flags is set; -1 on a fault or after too long. */
static int i2c_wait(uint32_t flags)
{
    uint32_t n;
    for (n = 0; n < WAIT; ++n) {
        const uint32_t sr = I2C_SR1(I2C);
        if (sr & FAULT) return -1;
        if (sr & flags) return 0;
    }
    return -1;
}

static int i2c_start(uint8_t address_byte)
{
    I2C_CR1(I2C) |= START;
    if (i2c_wait(SB) != 0) return -1;
    I2C_DR(I2C) = address_byte;
    return i2c_wait(ADDR);
}

static int i2c_read(uint8_t address, uint8_t *in, unsigned n)
{
    uint32_t lock;
    unsigned k;
    if (n == 2u) I2C_CR1(I2C) |= ACK | POS;
    else I2C_CR1(I2C) = (I2C_CR1(I2C) & ~POS) | ACK;
    if (i2c_start((uint8_t)(address << 1 | 1u)) != 0) return -1;
    if (n == 1u) {
        I2C_CR1(I2C) &= ~ACK;
        lock = irq_lock();
        (void)I2C_SR2(I2C);
        I2C_CR1(I2C) |= STOP;
        irq_unlock(lock);
        if (i2c_wait(RXNE) != 0) return -1;
        in[0] = (uint8_t)I2C_DR(I2C);
        return 0;
    }
    if (n == 2u) {
        lock = irq_lock();
        (void)I2C_SR2(I2C);
        I2C_CR1(I2C) &= ~ACK;
        irq_unlock(lock);
        if (i2c_wait(BTF) != 0) return -1;
        lock = irq_lock();
        I2C_CR1(I2C) |= STOP;
        in[0] = (uint8_t)I2C_DR(I2C);
        irq_unlock(lock);
        in[1] = (uint8_t)I2C_DR(I2C);
        I2C_CR1(I2C) &= ~POS;
        return 0;
    }
    (void)I2C_SR2(I2C);
    for (k = 0; k + 3u < n; ++k) {
        if (i2c_wait(RXNE) != 0) return -1;
        in[k] = (uint8_t)I2C_DR(I2C);
    }
    /* the last three: byte n-3 in the register, n-2 in the shift register */
    if (i2c_wait(BTF) != 0) return -1;
    I2C_CR1(I2C) &= ~ACK;
    lock = irq_lock();
    in[n - 3u] = (uint8_t)I2C_DR(I2C);
    I2C_CR1(I2C) |= STOP;
    in[n - 2u] = (uint8_t)I2C_DR(I2C);
    irq_unlock(lock);
    if (i2c_wait(RXNE) != 0) return -1;
    in[n - 1u] = (uint8_t)I2C_DR(I2C);
    return 0;
}

int i2c_transfer(uint8_t address, const uint8_t *out, unsigned n_out, uint8_t *in, unsigned n_in)
{
    unsigned k;
    uint32_t n;
    if (I2C_SR2(I2C) & 2u) i2c_init();  /* still busy from an earlier fault */
    if (n_out > 0u || n_in == 0u) {
        if (i2c_start((uint8_t)(address << 1)) != 0) goto fail;
        (void)I2C_SR2(I2C);
        for (k = 0; k < n_out; ++k) {
            if (i2c_wait(TXE) != 0) goto fail;
            I2C_DR(I2C) = out[k];
        }
        if (n_out > 0u && i2c_wait(BTF) != 0) goto fail;
    }
    if (n_in > 0u) {
        if (i2c_read(address, in, n_in) != 0) goto fail;
    } else {
        I2C_CR1(I2C) |= STOP;
    }
    for (n = 0; n < WAIT && (I2C_CR1(I2C) & STOP); ++n) { }
    return 0;
fail:
    I2C_CR1(I2C) |= STOP;
    I2C_SR1(I2C) = 0u;  /* clears the faults */
    ++bus_errors;
    return -1;
}
"#;

const SPI_C: &str = r#"
#define SPI @spi@

/* Chip select pin and settings of each device. */
static const struct { uint8_t port, pin; uint16_t cr1; } devices[] = {
@devices@};

static void spi_init(void)
{
    SPI_CR1(SPI) = devices[0].cr1;
}

int spi_transfer(unsigned k, const uint8_t *out, uint8_t *in, unsigned n)
{
    unsigned i;
    uint32_t w;
    int ok = 0;
    SPI_CR1(SPI) = devices[k].cr1;
    SPI_CR1(SPI) = devices[k].cr1 | (1u << 6);
    board_write_pin(devices[k].port, devices[k].pin, 0);
    (void)SPI_DR(SPI);  /* an old byte */
    for (i = 0; i < n && ok == 0; ++i) {
        for (w = 0; w < WAIT && !(SPI_SR(SPI) & 2u); ++w) { }
        SPI_DR(SPI) = out ? out[i] : 0u;
        for (w = 0; w < WAIT && !(SPI_SR(SPI) & 1u); ++w) { }
        if (w == WAIT) ok = -1;
        else if (in) in[i] = (uint8_t)SPI_DR(SPI);
        else (void)SPI_DR(SPI);
    }
    for (w = 0; w < WAIT && (SPI_SR(SPI) & 0x80u); ++w) { }
    board_write_pin(devices[k].port, devices[k].pin, 1);
    SPI_CR1(SPI) = devices[k].cr1;
    if (ok != 0) ++bus_errors;
    return ok;
}
"#;
