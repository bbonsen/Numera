//! Firmware projects: a model with hardware blocks and a `target` board becomes a folder that
//! compiles as it is and runs the model on the board.
//!
//! Hardware blocks are *lowered* before a model is compiled: inputs become inports and outputs
//! become outports, so the simulator and the step function need to know nothing about them.
//! [`generate_project`] then adds the start-up code, the drivers and the main loop that connect
//! the ports to the pins.

pub mod codec;
pub mod desktop;
mod esp32;
pub mod fixed;
pub mod hil;
pub mod replay;
mod rp2040;
mod rpi;
mod stm32;
pub mod tuning;

use crate::codegen::{c_name, c_num, GeneratedCode};
use crate::model::{flatten, split_port, Block, BlockKind, ByteOrder, CanSignal, Extrap, IndexMode, Interp, LogicOp, Model, SerialSignal, Target, Vals, PATH_SEP};
use std::collections::{HashMap, HashSet};
use std::fmt::Write;

/// A board that firmware can be made for, as shown to the user.
pub struct BoardInfo {
    pub id: &'static str,
    pub name: &'static str,
    pub chip: &'static str,
    /// Name, what it can do (`digital`, `analog`, `pwm`, `encoder`) and label of every pin.
    pub pins: Vec<(String, Vec<&'static str>, &'static str)>,
    /// Choices for the CAN pins, as `RX/TX`.
    pub can_pins: &'static [&'static str],
    /// Choices for the serial pins, as `RX/TX`.
    pub serial_pins: &'static [&'static str],
    /// Choices for the I²C pins, as `SCL/SDA` (none: fixed).
    pub i2c_pins: &'static [&'static str],
    /// Choices for the SPI pins, as `SCK/MISO/MOSI` (none: fixed).
    pub spi_pins: &'static [&'static str],
    /// Is there something to gain from 32-bit floats?
    pub single: bool,
}

/// The fault codes of the generated C (`<MODEL>_FAULT_*`) for the user, with the model time.
pub fn fault_text(code: u8, t: f64) -> String {
    let why = match code {
        1 => "a state or an output became NaN or infinite",
        2 => "the implicit solver's matrix is singular",
        3 => "a physical network's equations could not be solved",
        _ => "unknown fault",
    };
    format!("the model on the board stopped at t = {t} s ({why}, fault {code}); its outputs are in their safe state until it restarts")
}

pub fn boards() -> Vec<BoardInfo> {
    let stm = stm32::BOARDS
        .iter()
        .map(|b| BoardInfo {
        id: b.id,
        name: b.name,
        chip: b.chip,
        pins: b.pins(),
        can_pins: b.can_pins,
        serial_pins: b.serial_pins,
        i2c_pins: b.i2c_pins,
        spi_pins: b.spi_pins,
        single: true,
    });
    stm.chain([rp2040::info(), esp32::info(), rpi::info(), desktop::info()]).collect()
}

/// The checked settings of a project, by kind of board.
enum Plan<'a> {
    Stm32(stm32::Plan<'a>),
    Rp2040(rp2040::Plan<'a>),
    Esp32(esp32::Plan<'a>),
    Rpi(rpi::Plan<'a>),
    Desktop(desktop::Plan<'a>),
}

impl Plan<'_> {
    /// Live tuning has a serial port of its own (`tuning_serial.c`), next to the blocks' one.
    fn two_serial_ports(&self) -> bool {
        match self {
            Plan::Stm32(p) => p.tuning_serial.is_some(),
            Plan::Rp2040(p) => p.tuning_serial.is_some(),
            Plan::Esp32(p) => p.tuning_serial.is_some(),
            Plan::Rpi(p) => p.serial_use.two(),
            Plan::Desktop(_) => false,
        }
    }
}

fn plan<'a>(model: &'a Model, ios: &'a [Io]) -> Result<Plan<'a>, String> {
    let target = model.target.as_ref().ok_or("the model has no target board")?;
    let id = &target.board;
    let has_can = ios.iter().any(|io| matches!(io.kind, BlockKind::CanReceive { .. } | BlockKind::CanTransmit { .. }));
    if target.can_fd && has_can && id != rpi::ID && id != desktop::ID {
        let name = boards().into_iter().find(|b| b.id == id.as_str()).map_or(id.as_str(), |b| b.name);
        return Err(format!("the {name} has no CAN FD controller; CAN FD works on the Raspberry Pi (with a CAN FD add-on board such as one with an MCP2518FD) and on the computer"));
    }
    if target.can_fd && has_can {
        let data = target.can_data_bitrate.unwrap_or(DATA_BITRATE);
        if !(target.can_bitrate..=8_000_000).contains(&data) {
            return Err(format!("a CAN FD data bit rate of {data} bit/s is not possible; it is {} to 8000000 bit/s", target.can_bitrate));
        }
    }
    if let Some(b) = stm32::board(id) {
        Ok(Plan::Stm32(stm32::Plan::new(model, b, ios)?))
    } else if id == rp2040::ID {
        Ok(Plan::Rp2040(rp2040::Plan::new(model, ios)?))
    } else if id == esp32::ID {
        Ok(Plan::Esp32(esp32::Plan::new(model, ios)?))
    } else if id == rpi::ID {
        Ok(Plan::Rpi(rpi::Plan::new(model, ios)?))
    } else if id == desktop::ID {
        Ok(Plan::Desktop(desktop::Plan::new(model, ios)?))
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
const ENCODER_PORTS: [&str; 4] = ["angle", "speed", "homed", "at_index"];

/// What an encoder's index pin does, for the README's list of pins.
fn index_text(index: bool, mode: IndexMode) -> &'static str {
    match (index, mode) {
        (false, _) => "",
        (true, IndexMode::Reset) => " with index (0 at every pulse)",
        (true, IndexMode::First) => " with index (0 at the first pulse)",
        (true, IndexMode::Latch) => " with index (latched)",
    }
}

/// An encoder with an index pulse in simulation, sampled every step: the count of the board
/// from the simulated angle `theta`, and the pulse where the count passes a whole turn (`n`
/// counts), going either way. `mode`: 0 resets on every pulse, 1 on the first, 2 latches.
const ENCODER_INDEX_CODE: &str = "c = round(theta / q);
if floor(c / n) ~= floor(cp / n)
  if c > cp
    m = n * floor(c / n);
  else
    m = n * (floor(c / n) + 1);
  end
  if mode == 0 || (mode == 1 && found == 0)
    zero = m;
  end
  at = m;
  found = 1;
end
homed = found;
angle = (c - zero) * q;
speed = (c - cp) * q / dt;
cp = c;
at_index = at * q;";

/// Numbers in a line on the serial port, at most.
const SERIAL_SIGNALS: usize = 16;
const SERIAL_BAUDS: [u32; 8] = [9600, 19200, 38400, 57600, 115_200, 230_400, 460_800, 921_600];

/// Values (samples times signals) that a board keeps for a capture of live tuning: 16 KiB
/// on the STM32F4 (128 KiB of RAM), 32 KiB on the Pico and the ESP32, 256 KiB on Linux.
fn capture_values(plan: &Plan) -> usize {
    match plan {
        Plan::Stm32(_) => 4096,
        Plan::Rp2040(_) | Plan::Esp32(_) => 8192,
        Plan::Rpi(_) | Plan::Desktop(_) => 65536,
    }
}

/// Bit rate of the data phase of CAN FD frames unless the target sets one.
const DATA_BITRATE: u32 = 2_000_000;

/// The lengths a CAN FD frame can have.
const FD_LENGTHS: [u32; 15] = [1, 2, 3, 4, 5, 6, 7, 8, 12, 16, 20, 24, 32, 48, 64];

/// The shortest CAN (FD) frame that holds `bytes`.
fn frame_length(bytes: u32) -> u32 {
    FD_LENGTHS.into_iter().find(|&n| n >= bytes).unwrap_or(64)
}

/// The voltage at which a board's converter reads its largest number.
fn analog_full_scale(board: &str) -> f64 {
    if board == esp32::ID {
        return esp32::FULL_SCALE;
    }
    stm32::board(board).map_or(rp2040::VREF, |b| b.vdda)
}

/// Replace the hardware blocks of a flattened model by what stands for them in simulation.
pub fn lower_for_simulation(model: &Model) -> Result<Model, String> {
    Ok(lower(model, false)?.0)
}

/// Replace the hardware blocks of a flattened model by inports and outports. For firmware, the
/// scopes and everything that reaches no output are left out, such as a model of the plant that
/// only feeds the hardware inputs' simulation ports. The last result is what every scope
/// shows: its id and the output port that feeds it.
#[allow(clippy::type_complexity)]
fn lower(model: &Model, firmware: bool) -> Result<(Model, Vec<Io>, Vec<(String, String)>), String> {
    let fd = model.target.as_ref().is_some_and(|t| t.can_fd);
    let is_hw = |k: &BlockKind| {
        matches!(
            k,
            BlockKind::DigitalIn { .. }
                | BlockKind::DigitalOut { .. }
                | BlockKind::AnalogIn { .. }
                | BlockKind::PwmOut { .. }
                | BlockKind::CanReceive { .. }
                | BlockKind::CanTransmit { .. }
                | BlockKind::Encoder { .. }
                | BlockKind::SerialReceive { .. }
                | BlockKind::SerialTransmit { .. }
                | BlockKind::I2cRead { .. }
                | BlockKind::I2cWrite { .. }
                | BlockKind::SpiRead { .. }
                | BlockKind::SpiWrite { .. }
        )
    };
    if !firmware && !model.blocks.iter().any(|b| is_hw(&b.kind)) {
        return Ok((model.clone(), Vec::new(), Vec::new()));
    }
    let mut blocks = Vec::new();
    let mut connections = Vec::new();
    let mut scopes = Vec::new();
    let mut ios: Vec<Io> = Vec::new();
    // hardware block id -> its index in `ios` and whether it is an input of the model
    let mut hw: HashMap<&str, (usize, bool)> = HashMap::new();
    for b in &model.blocks {
        if !is_hw(&b.kind) {
            let sink = matches!(
                b.kind,
                BlockKind::Scope | BlockKind::XyScope | BlockKind::Terminator | BlockKind::ToWorkspace { .. } | BlockKind::ToFile { .. } | BlockKind::Display { .. } | BlockKind::Led { .. }
            );
            if !(firmware && sink) {
                blocks.push(b.clone());
            }
            continue;
        }
        let mut ports = Vec::new();
        let mut add = |name: String, kind: BlockKind| {
            blocks.push(Block { cond: b.cond.clone(), ..Block::new(&name, kind) });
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
            BlockKind::AnalogIn { value, scale, offset, sim_input, adc, .. } => {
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
                if *adc && *sim_input && !firmware {
                    // the converter: 0 to the analog supply, in steps of 1/4095 of it (as the
                    // board's code turns counts into volts)
                    let full = model.target.as_ref().map_or(3.3, |t| analog_full_scale(&t.board));
                    let (pin, steps) = (format!("{}{PATH_SEP}pin", b.id), format!("{}{PATH_SEP}adc", b.id));
                    blocks.push(Block { cond: b.cond.clone(), ..Block::new(&pin, BlockKind::Saturation { lower: 0.0, upper: full }) });
                    blocks.push(Block { cond: b.cond.clone(), ..Block::new(&steps, BlockKind::Quantizer { interval: full / 4095.0 }) });
                    connections.push((pin, steps.clone()));
                    connections.push((steps, b.id.clone()));
                }
                true
            }
            BlockKind::PwmOut { .. } if !firmware => {
                // in simulation the duty cycle is clipped to 0..1, as the board does it
                let duty = format!("{}{PATH_SEP}duty", b.id);
                add(duty.clone(), BlockKind::Saturation { lower: 0.0, upper: 1.0 });
                blocks.push(Block { cond: b.cond.clone(), ..Block::new(&b.id, BlockKind::Outport) });
                connections.push((duty, b.id.clone()));
                false
            }
            BlockKind::CanReceive { signals, status, sim_input, .. }
            | BlockKind::I2cRead { signals, status, sim_input, .. }
            | BlockKind::SpiRead { signals, status, sim_input, .. } => {
                check_signals(&b.id, &b.kind, fd)?;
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
            BlockKind::Encoder { counts, sim_input, index, index_mode, .. } => {
                if !(*counts >= 1.0 && counts.fract() == 0.0 && *counts <= 1e9) {
                    return Err(format!("{}: `counts` must be a whole number above 0", b.id));
                }
                let n_ports = b.kind.n_outputs();
                let [angle, speed, ..] = ENCODER_PORTS.map(|p| format!("{}{PATH_SEP}{p}", b.id));
                if index.is_some() && *sim_input && !firmware {
                    // the board's counting and its index pulse where the angle passes a whole turn
                    let script = format!("{}{PATH_SEP}index", b.id);
                    let mut params = std::collections::BTreeMap::new();
                    params.insert("q".to_string(), Vals::One(std::f64::consts::TAU / counts));
                    params.insert("n".to_string(), Vals::One(*counts));
                    params.insert("dt".to_string(), Vals::One(model.dt));
                    params.insert("mode".to_string(), Vals::One(*index_mode as u8 as f64));
                    let state = ["cp", "zero", "found", "at"].map(|v| (v.to_string(), Vals::One(0.0))).into_iter().collect();
                    blocks.push(Block {
                        cond: b.cond.clone(),
                        ..Block::new(
                            &script,
                            BlockKind::Script {
                                inputs: vec!["theta".into()],
                                outputs: ENCODER_PORTS[..n_ports].iter().map(|p| p.to_string()).collect(),
                                code: ENCODER_INDEX_CODE.into(),
                                params,
                                state,
                                output_widths: Vec::new(),
                                ts: Some(model.dt),
                            },
                        )
                    });
                    for k in 1..=n_ports {
                        ports.push(Some(format!("{script}:{k}")));
                    }
                    let sampled = format!("{}{PATH_SEP}sampled", b.id);
                    blocks.push(Block::new(&sampled, BlockKind::Zoh { ts: None }));
                    connections.push((sampled, script));
                } else if *sim_input && !firmware {
                    // sampled and in whole counts, as on the board
                    add(angle.clone(), BlockKind::Quantizer { interval: std::f64::consts::TAU / counts });
                    add(speed.clone(), BlockKind::DiscreteTf { num: vec![1.0 / model.dt, -1.0 / model.dt], den: vec![1.0, 0.0], ts: None });
                    let sampled = format!("{}{PATH_SEP}sampled", b.id);
                    blocks.push(Block::new(&sampled, BlockKind::Zoh { ts: None }));
                    connections.push((sampled, angle.clone()));
                    connections.push((angle, speed));
                } else {
                    add(angle, inport(0.0));
                    add(speed, inport(0.0));
                    for p in &ENCODER_PORTS[2..n_ports] {
                        add(format!("{}{PATH_SEP}{p}", b.id), inport(0.0));
                    }
                }
                true
            }
            BlockKind::SerialReceive { signals, status, sim_input, .. } => {
                check_serial_signals(&b.id, signals, *status)?;
                for s in signals {
                    add(format!("{}{PATH_SEP}{}", b.id, s.name), if *sim_input && !firmware { gain() } else { inport(s.value) });
                }
                if *status {
                    add(format!("{}{PATH_SEP}{}", b.id, STATUS_PORTS[0]), inport(if firmware { 0.0 } else { 1.0 }));
                    add(format!("{}{PATH_SEP}{}", b.id, STATUS_PORTS[1]), inport(if firmware { 1.0 } else { 0.0 }));
                }
                true
            }
            BlockKind::SerialTransmit { signals, .. } => {
                check_serial_signals(&b.id, signals, false)?;
                for s in signals {
                    add(format!("{}{PATH_SEP}{}", b.id, s.name), BlockKind::Outport);
                }
                false
            }
            BlockKind::CanTransmit { signals, .. } | BlockKind::I2cWrite { signals, .. } | BlockKind::SpiWrite { signals, .. } => {
                check_signals(&b.id, &b.kind, fd)?;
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
                if matches!(ios[i].kind, BlockKind::Encoder { .. }) {
                    format!("{d}{PATH_SEP}sampled")
                } else if matches!(ios[i].kind, BlockKind::AnalogIn { adc: true, .. }) {
                    format!("{d}{PATH_SEP}pin")
                } else {
                    port_name(&ios[i], dp, "input")?
                }
            }
            Some(&(i, false)) => port_name(&ios[i], dp, "input")?,
            None => dst.clone(),
        };
        if model.blocks.iter().any(|b| b.id == d && matches!(b.kind, BlockKind::Scope)) {
            scopes.push((d.to_string(), from.clone()));
        }
        connections.push((from, to));
    }
    if firmware {
        // keep what reaches an output
        let mut feeds: HashMap<&str, Vec<&str>> = HashMap::new();
        for (s, d) in &connections {
            feeds.entry(split_port(d)?.0).or_default().push(split_port(s)?.0);
        }
        // a block of a conditional subsystem needs the condition that runs it
        for b in &blocks {
            if let Some(c) = &b.cond {
                feeds.entry(b.id.as_str()).or_default().push(c.as_str());
            }
        }
        // linked physical components stay or go together
        let comp = |r: &str| r.split_once('.').map_or(r.to_string(), |(id, _)| id.to_string());
        let linked: Vec<(String, String)> = model.links.iter().map(|(a, b)| (comp(a), comp(b))).collect();
        for (a, b) in &linked {
            feeds.entry(a.as_str()).or_default().push(b.as_str());
            feeds.entry(b.as_str()).or_default().push(a.as_str());
        }
        // a probe reads its component
        for b in &blocks {
            if let BlockKind::Probe { signal } = &b.kind {
                feeds.entry(b.id.as_str()).or_default().push(signal.split_once('.').map_or(signal.as_str(), |(c, _)| c));
            }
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
        let links = model.links.iter().filter(|(a, _)| keep.contains(&comp(a))).cloned().collect();
        return Ok((Model { blocks, connections, links, ..model.clone() }, ios, scopes));
    }
    Ok((Model { blocks, connections, ..model.clone() }, ios, scopes))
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

fn valid_signal_name(n: &str) -> bool {
    n.starts_with(|c: char| c.is_ascii_alphabetic()) && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && !n.contains(PATH_SEP)
}

fn check_serial_signals(id: &str, signals: &[SerialSignal], status: bool) -> Result<(), String> {
    if signals.is_empty() || signals.len() > SERIAL_SIGNALS {
        return Err(format!("{id}: a line on the serial port has 1 to {SERIAL_SIGNALS} numbers"));
    }
    let mut names = HashSet::new();
    for s in signals {
        if !valid_signal_name(&s.name) {
            return Err(format!("{id}: `{}` is not a valid signal name", s.name));
        }
        if !names.insert(s.name.as_str()) || (status && STATUS_PORTS.contains(&s.name.as_str())) {
            return Err(format!("{id}: signal name `{}` is used twice", s.name));
        }
    }
    Ok(())
}

/// Most bytes in one transfer on the I²C or SPI bus.
const BUS_BYTES: u32 = 32;

/// Bytes that a transfer of a bus block moves (without the register).
fn frame_bytes(kind: &BlockKind) -> u32 {
    match kind {
        BlockKind::I2cRead { bytes, signals, .. } | BlockKind::I2cWrite { bytes, signals, .. } => bytes.unwrap_or_else(|| message_bytes(signals)),
        BlockKind::SpiRead { bytes, signals, command, .. } | BlockKind::SpiWrite { bytes, signals, command, .. } => {
            bytes.unwrap_or_else(|| message_bytes(signals).max(command.len() as u32))
        }
        _ => 8,
    }
}

fn check_can_id(id: &str, message: u32, extended: bool) -> Result<(), String> {
    let max = if extended { 0x1FFF_FFFF } else { 0x7FF };
    if message > max {
        return Err(format!("{id}: message id 0x{message:X} is above 0x{max:X}{}", if extended { "" } else { "; set `extended` for 29-bit ids" }));
    }
    Ok(())
}

/// Check the settings of an I²C or SPI block that do not depend on the board.
fn check_bus_block(id: &str, kind: &BlockKind) -> Result<(), String> {
    let byte_list = |what: &str, list: &[u32]| -> Result<(), String> {
        if list.len() > BUS_BYTES as usize || list.iter().any(|&b| b > 255) {
            return Err(format!("{id}: {what} holds up to {BUS_BYTES} bytes, each 0 to 255 (0x00 to 0xFF)"));
        }
        Ok(())
    };
    let setup = match kind {
        BlockKind::I2cRead { address, register, setup, .. } | BlockKind::I2cWrite { address, register, setup, .. } => {
            if !(0x08..=0x77).contains(address) {
                return Err(format!("{id}: an I²C address is 0x08 to 0x77 (7 bits), not 0x{address:X}"));
            }
            if register.is_some_and(|r| r > 255) {
                return Err(format!("{id}: the register is 0 to 255 (0x00 to 0xFF)"));
            }
            setup
        }
        BlockKind::SpiRead { mode, frequency, command, setup, .. } | BlockKind::SpiWrite { mode, frequency, command, setup, .. } => {
            if *mode > 3 {
                return Err(format!("{id}: the SPI mode is 0, 1, 2 or 3"));
            }
            if !(*frequency >= 1e3 && *frequency <= 50e6) {
                return Err(format!("{id}: the SPI clock must be 1 kHz to 50 MHz"));
            }
            byte_list("the command", command)?;
            if command.len() as u32 > frame_bytes(kind) {
                return Err(format!("{id}: the command is longer than the {} byte(s) of a transfer", frame_bytes(kind)));
            }
            setup
        }
        _ => return Ok(()),
    };
    for s in setup {
        if s.is_empty() {
            return Err(format!("{id}: a setup transfer needs at least one byte"));
        }
        byte_list("a setup transfer", s)?;
    }
    Ok(())
}

fn check_signals(id: &str, kind: &BlockKind, fd: bool) -> Result<(), String> {
    let most = if fd { 64 } else { 8 };
    let (signals, bytes, status, what) = match kind {
        BlockKind::CanReceive { message, extended, signals, status, .. } => {
            check_can_id(id, *message, *extended)?;
            (signals, most, *status, "a CAN message")
        }
        BlockKind::CanTransmit { message, extended, signals, bytes, .. } => {
            check_can_id(id, *message, *extended)?;
            let n = bytes.unwrap_or(most);
            if fd && !FD_LENGTHS.contains(&n) {
                return Err(format!("{id}: a CAN FD message has 1 to 8, 12, 16, 20, 24, 32, 48 or 64 bytes"));
            }
            if !(1..=most).contains(&n) {
                return Err(format!("{id}: a CAN message has 1 to 8 bytes; CAN FD (`can_fd` in the target) takes up to 64"));
            }
            (signals, n, false, "a CAN message")
        }
        BlockKind::I2cRead { signals, status, .. } | BlockKind::SpiRead { signals, status, .. } => {
            check_bus_block(id, kind)?;
            (signals, frame_bytes(kind), *status, "a transfer")
        }
        BlockKind::I2cWrite { signals, .. } | BlockKind::SpiWrite { signals, .. } => {
            check_bus_block(id, kind)?;
            (signals, frame_bytes(kind), false, "a transfer")
        }
        _ => return Ok(()),
    };
    if signals.is_empty() {
        return Err(format!("{id}: {what} needs at least one signal"));
    }
    if bytes == 0 || bytes > if what == "a transfer" { BUS_BYTES } else { most } {
        return Err(format!("{id}: {what} has 1 to {} bytes", if what == "a transfer" { BUS_BYTES } else { most }));
    }
    let mut names = HashSet::new();
    let mut used: HashMap<u32, &str> = HashMap::new();
    for s in signals {
        let n = &s.name;
        if !valid_signal_name(n) {
            return Err(format!("{id}: `{n}` is not a valid signal name"));
        }
        if !names.insert(n.as_str()) || (status && STATUS_PORTS.contains(&n.as_str())) {
            return Err(format!("{id}: signal name `{n}` is used twice"));
        }
        if !(1..=64).contains(&s.length) || s.start >= 8 * bytes {
            return Err(format!("{id}: signal `{n}` must start at bit 0 to {} and have 1 to 64 bits", 8 * bytes - 1));
        }
        if !(s.scale != 0.0 && s.scale.is_finite() && s.offset.is_finite()) {
            return Err(format!("{id}: signal `{n}` needs a scale that is not 0"));
        }
        for bit in signal_bits(s) {
            if bit >= 8 * bytes {
                return Err(format!("{id}: signal `{n}` does not fit in {bytes} byte(s)"));
            }
            if matches!(kind, BlockKind::CanTransmit { .. } | BlockKind::I2cWrite { .. } | BlockKind::SpiWrite { .. }) {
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
    let (m, ios, _) = lower(&flatten(model)?, true)?;
    plan(&m, &ios)?;
    let name = boards().iter().find(|b| b.id == t.board).map_or("", |b| b.name);
    Ok(Some(format!("{name}: {} hardware block{}", ios.len(), if ios.len() == 1 { "" } else { "s" })))
}

/// Generate the complete firmware project of a model with a `target`.
pub fn generate_project(model: &Model) -> Result<GeneratedCode, String> {
    let (m, ios, _) = lower(&flatten(model)?, true)?;
    if m.blocks.is_empty() {
        return Err("the firmware would do nothing: add a hardware output or an outport".into());
    }
    let plan = plan(&m, &ios)?;
    // subsystems that run in integers, planned on the model as it is
    let mut fx = fixed::FixedCodegen::new(model)?;
    // the ports of fixed-point subsystems with a bus convert the structs directly, as on the desktop
    fx.use_bus_ports();
    let (code, version) = crate::codegen::generate_versioned_with(&m, &fx)?;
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
    if m.target.as_ref().is_some_and(|t| t.tuning) {
        let mut c = tuning::tuning_c(&compiled.model, &name, version, capture_values(&plan));
        if matches!(plan, Plan::Desktop(_)) {
            // the same protocol over UDP
            c = c.replace("#include \"serial.h\"", "#include \"link.h\"").replace("serial_read()", "link_read()").replace("serial_write(", "link_write(");
        } else if plan.two_serial_ports() {
            // serial blocks use the other port
            c = c.replace("#include \"serial.h\"", "#include \"tuning_serial.h\"").replace("serial_read()", "tuning_serial_read()").replace("serial_write(", "tuning_serial_write(");
        }
        files.push(("src/tuning.h".into(), tuning::TUNING_H.into()));
        files.push(("src/tuning.c".into(), c));
    }
    match &plan {
        Plan::Stm32(p) => stm32::project(&m, &name, p, &mut files),
        Plan::Rp2040(p) => rp2040::project(&m, &name, p, &mut files),
        Plan::Esp32(p) => esp32::project(&m, &name, p, &mut files),
        Plan::Rpi(p) => rpi::project(&m, &name, p, &mut files),
        Plan::Desktop(p) => desktop::project(&m, &name, p, &mut files)?,
    }
    // an ESP-IDF project keeps its program in the `main` component
    let own = if matches!(plan, Plan::Esp32(_)) { "main/user.c" } else { "src/user.c" };
    Ok(GeneratedCode { files, keep: vec![own.into()] })
}

/// Portable C that packs and unpacks CAN signals.
const CAN_SIGNALS_C: &str = r#"
/* A signal in a message: value = raw * scale + offset. */
typedef struct {
    uint16_t start;  /* up to bit 511 of a CAN FD frame */
    uint8_t length, big, is_signed;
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

/// Check the blocks on the serial port, or live tuning. Returns whether the port is used.
/// What needs a serial port: serial blocks, live tuning, or both (each then has its own).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct SerialUse {
    pub blocks: bool,
    pub tuning: bool,
}

impl SerialUse {
    pub fn any(self) -> bool {
        self.blocks || self.tuning
    }
    /// Live tuning has a port of its own, next to the blocks' one.
    pub fn two(self) -> bool {
        self.blocks && self.tuning
    }
}

/// The speed of live tuning's serial port.
pub fn tuning_baud(target: &Target) -> u32 {
    target.tuning_baud.unwrap_or(target.serial_baud)
}

fn check_serial(model: &Model, ios: &[Io], errors: &mut Vec<String>) -> SerialUse {
    let baud = model.target.as_ref().map_or(0, |t| t.serial_baud);
    let (mut receive, mut transmit): (Option<&str>, Option<&str>) = (None, None);
    for io in ios {
        let id = io.id.as_str();
        match &io.kind {
            BlockKind::SerialReceive { timeout, .. } => {
                if let Some(other) = receive.replace(id) {
                    errors.push(format!("{other} and {id} both receive from the serial port; use one block with all numbers"));
                }
                if !(*timeout > 0.0 && *timeout / model.dt <= 4e9) {
                    errors.push(format!("{id}: the time-out must be above 0 s"));
                }
            }
            BlockKind::SerialTransmit { signals, period, .. } => {
                if let Some(other) = transmit.replace(id) {
                    errors.push(format!("{other} and {id} both send on the serial port; use one block with all numbers"));
                }
                let period = period.unwrap_or(model.dt);
                if let Err(e) = steps_of(period, model.dt) {
                    errors.push(format!("{id}: the period {e}"));
                }
                // a number takes about 8 characters of 10 bits
                let bits = 80.0 * signals.len() as f64;
                if bits / period > baud as f64 {
                    errors.push(format!("{id}: too much for {baud} bit/s; use a period of at least {:.1} ms", 1e3 * bits / baud as f64));
                }
            }
            _ => {}
        }
    }
    let tuning = model.target.as_ref().is_some_and(|t| t.tuning);
    let blocks = receive.is_some() || transmit.is_some();
    let possible = SERIAL_BAUDS.map(|b| b.to_string()).join(", ");
    if blocks && !SERIAL_BAUDS.contains(&baud) {
        errors.push(format!("a serial speed of {baud} bit/s is not possible; use {possible}"));
    }
    // live tuning's speed, unless it is the blocks' one (checked above)
    if let Some(t) = model.target.as_ref().filter(|t| tuning && !(blocks && t.tuning_baud.is_none())) {
        let tb = tuning_baud(t);
        if !SERIAL_BAUDS.contains(&tb) {
            let what = if t.tuning_baud.is_some() { "live tuning speed" } else { "serial speed" };
            errors.push(format!("a {what} of {tb} bit/s is not possible; use {possible}"));
        }
    }
    SerialUse { blocks, tuning }
}

/// The pins of the serial ports, `RX/TX`, from the target's settings and the board's pairs
/// (`pairs`, the first is the default): the first port (the blocks', or live tuning's when there
/// are no serial blocks) and live tuning's own port when both need one. Pairs that the board
/// does not offer, or two ports on the same pins, are errors.
pub(super) fn serial_pairs<'a>(target: &'a Target, pairs: &[&'a str], board: &str, use_: SerialUse, errors: &mut Vec<String>) -> (Option<&'a str>, Option<&'a str>) {
    if !use_.any() || pairs.is_empty() {
        return (None, None);
    }
    let check = |pair: &'a str, what: &str, errors: &mut Vec<String>| -> Option<&'a str> {
        if pairs.contains(&pair) {
            Some(pair)
        } else {
            errors.push(format!("{what} pins {pair} are not possible on the {board}; use {}", pairs.join(" or ")));
            None
        }
    };
    let serial = target.serial_pins.as_deref();
    let tuning = target.tuning_pins.as_deref();
    if !use_.two() {
        let pair = if use_.blocks { serial } else { tuning.or(serial) };
        return (check(pair.unwrap_or(pairs[0]), if use_.blocks { "serial" } else { "live tuning's serial" }, errors), None);
    }
    let blocks = check(serial.unwrap_or(pairs[0]), "serial", errors);
    let tune = check(tuning.unwrap_or(pairs[0]), "live tuning's serial", errors);
    if let (Some(b), Some(t)) = (blocks, tune) {
        if b == t {
            let others: Vec<&str> = pairs.iter().copied().filter(|p| *p != b).collect();
            errors.push(format!(
                "the serial blocks and live tuning need a serial port each, but both would use {b}: choose other serial pins for the blocks{} in the board settings, or other pins for live tuning",
                if others.is_empty() { String::new() } else { format!(" ({})", others.join(" or ")) }
            ));
            return (blocks, None);
        }
    }
    (blocks, tune)
}

/// The driver of a serial port as that of live tuning's own port: the same code with its names
/// (`serial_…`, `serial.h`) changed to `tuning_serial_…`.
pub(super) fn tuning_port(code: &str) -> String {
    code.replace("SERIAL_H", "TUNING_SERIAL_H").replace("serial_", "tuning_serial_").replace("\"serial.h\"", "\"tuning_serial.h\"")
}

/// An SPI device: its block, chip select pin, mode and clock.
pub struct SpiDevice<'a> {
    pub id: &'a str,
    pub cs: &'a str,
    pub mode: u32,
    pub frequency: f64,
}

/// What the blocks need of the I²C and SPI buses.
pub struct BusUse<'a> {
    pub i2c: bool,
    /// In the order of the blocks: the C code numbers the devices so.
    pub spi: Vec<SpiDevice<'a>>,
}

/// Check the I²C and SPI blocks: periods, speed, and whether the transfers fit in a step.
/// `spi_clock` gives the clock that the board really makes for a device.
fn check_bus<'a>(model: &Model, ios: &'a [Io], spi_clock: &dyn Fn(f64) -> f64, errors: &mut Vec<String>) -> BusUse<'a> {
    let target = model.target.as_ref();
    let speed = target.map_or(400_000, |t| t.i2c_speed);
    let mut use_ = BusUse { i2c: false, spi: Vec::new() };
    // seconds of bus time in the busiest step
    let mut busy = 0.0;
    for io in ios {
        let id = io.id.as_str();
        let bytes = frame_bytes(&io.kind) as f64;
        match &io.kind {
            BlockKind::I2cRead { register, timeout, .. } => {
                use_.i2c = true;
                // address, register, address again, data: 9 clocks a byte, and start and stop
                busy += (9.0 * (bytes + if register.is_some() { 3.0 } else { 1.0 }) + 3.0) / speed as f64;
                if !(*timeout > 0.0 && *timeout / model.dt <= 4e9) {
                    errors.push(format!("{id}: the time-out must be above 0 s"));
                }
            }
            BlockKind::I2cWrite { register, period, .. } => {
                use_.i2c = true;
                busy += (9.0 * (bytes + if register.is_some() { 2.0 } else { 1.0 }) + 2.0) / speed as f64;
                if let Err(e) = steps_of(period.unwrap_or(model.dt), model.dt) {
                    errors.push(format!("{id}: the period {e}"));
                }
            }
            BlockKind::SpiRead { cs, mode, frequency, timeout, .. } => {
                use_.spi.push(SpiDevice { id, cs, mode: *mode, frequency: *frequency });
                busy += 8.0 * bytes / spi_clock(*frequency) + 2e-6;
                if !(*timeout > 0.0 && *timeout / model.dt <= 4e9) {
                    errors.push(format!("{id}: the time-out must be above 0 s"));
                }
            }
            BlockKind::SpiWrite { cs, mode, frequency, period, .. } => {
                use_.spi.push(SpiDevice { id, cs, mode: *mode, frequency: *frequency });
                busy += 8.0 * bytes / spi_clock(*frequency) + 2e-6;
                if let Err(e) = steps_of(period.unwrap_or(model.dt), model.dt) {
                    errors.push(format!("{id}: the period {e}"));
                }
            }
            _ => {}
        }
    }
    if use_.i2c && ![100_000, 400_000].contains(&speed) {
        errors.push(format!("an I²C speed of {speed} bit/s is not possible; use 100000 or 400000"));
    }
    let mut seen: HashMap<&str, &str> = HashMap::new();
    for d in &use_.spi {
        if let Some(other) = seen.insert(d.cs, d.id) {
            errors.push(format!("{other} and {} use the same chip select {}; give each device its own pin", d.id, d.cs));
        }
    }
    if busy > 0.5 * model.dt {
        errors.push(format!(
            "the I²C and SPI transfers take about {:.2} ms of each step of {} ms; allow at least twice that: a larger dt, fewer bytes, a faster bus or a longer period",
            busy * 1e3,
            model.dt * 1e3
        ));
    }
    use_
}

fn bytes_c(list: &[u32]) -> String {
    list.iter().map(|b| format!("0x{b:02X}u")).collect::<Vec<_>>().join(", ")
}

/// C that stores what a receive block got when `condition` holds, and keeps its status outputs.
#[allow(clippy::too_many_arguments)]
fn receive_code(tables: &mut String, reads: &mut String, model: &Model, name: &str, io: &Io, condition: &str, values: &[String], status: bool, timeout: f64) {
    let id = &io.id;
    let n = values.len();
    let _ = writeln!(reads, "    if ({condition}) {{  /* {id} */");
    for (p, v) in io.ports.iter().zip(values) {
        if let Some(p) = p {
            let _ = writeln!(reads, "        {name}_U.{p} = (real_t){v};");
        }
    }
    let (new, late) = if status { (io.ports[n].as_deref(), io.ports[n + 1].as_deref()) } else { (None, None) };
    if let Some(p) = new {
        let _ = writeln!(reads, "        {name}_U.{p} = 1.0;");
    }
    if let Some(p) = late {
        let _ = writeln!(reads, "        {name}_U.{p} = 0.0;\n        {id}_age = 0;");
    }
    if new.or(late).is_none() {
        let _ = writeln!(reads, "    }}");
        return;
    }
    let _ = writeln!(reads, "    }} else {{");
    if let Some(p) = new {
        let _ = writeln!(reads, "        {name}_U.{p} = 0.0;");
    }
    if let Some(p) = late {
        let limit = (timeout / model.dt).round().max(1.0) as u32;
        let _ = writeln!(tables, "static uint32_t {id}_age;  /* steps since the last message */");
        let _ = writeln!(reads, "        if ({id}_age < {limit}u) ++{id}_age;\n        if ({id}_age >= {limit}u) {name}_U.{p} = 1.0;");
    }
    let _ = writeln!(reads, "    }}");
}

/// C that runs `send` every `period`.
fn send_code(tables: &mut String, writes: &mut String, model: &Model, id: &str, period: Option<f64>, send: &str) {
    let n = steps_of(period.unwrap_or(model.dt), model.dt).unwrap_or(1);
    if n > 1 {
        let _ = writeln!(tables, "static uint32_t {id}_wait;  /* steps until the next message */");
        let _ = writeln!(writes, "    if ({id}_wait == 0u) {{  /* {id} */\n{send}        {id}_wait = {n}u;\n    }}\n    --{id}_wait;");
    } else {
        let _ = writeln!(writes, "    {{  /* {id} */\n{send}    }}");
    }
}

/// The C of an I²C or SPI block. SPI devices are numbered in the order of the blocks.
#[allow(clippy::too_many_arguments)]
fn bus_code(model: &Model, name: &str, io: &Io, n_spi: &mut u32, tables: &mut String, reads: &mut String, writes: &mut String, init: &mut String) {
    let id = &io.id;
    let n = frame_bytes(&io.kind) as usize;
    let (signals, setup) = match &io.kind {
        BlockKind::I2cRead { signals, setup, .. }
        | BlockKind::I2cWrite { signals, setup, .. }
        | BlockKind::SpiRead { signals, setup, .. }
        | BlockKind::SpiWrite { signals, setup, .. } => (signals, setup),
        _ => return,
    };
    let _ = writeln!(tables, "static const can_signal_t {id}_signals[] = {{  /* {id} */");
    for s in signals {
        let _ = writeln!(tables, "    {},  /* {} */", signal_c(s), s.name);
    }
    let _ = writeln!(tables, "}};");
    // how one transfer of `bytes` goes, given a buffer `out` (n_out bytes) and `in`
    let transfer = |out: &str, n_out: usize, into: &str, n_in: usize| -> String {
        match &io.kind {
            BlockKind::I2cRead { address, .. } | BlockKind::I2cWrite { address, .. } => format!("i2c_transfer(0x{address:02X}u, {out}, {n_out}u, {into}, {n_in}u)"),
            _ => format!("spi_transfer({}u, {out}, {into}, {n_out}u)", *n_spi),
        }
    };
    for (k, s) in setup.iter().enumerate() {
        let _ = writeln!(init, "    {{\n        static const uint8_t setup[{}] = {{ {} }};  /* {id}, {} */", s.len(), bytes_c(s), k + 1);
        let _ = writeln!(init, "        (void){};\n    }}", transfer("setup", s.len(), "0", 0));
    }
    match &io.kind {
        BlockKind::I2cRead { register, status, timeout, .. } => {
            let _ = writeln!(tables, "static uint8_t {id}_data[{n}];");
            let condition = match register {
                Some(r) => {
                    let _ = writeln!(tables, "static const uint8_t {id}_register[1] = {{ 0x{r:02X}u }};");
                    format!("{} == 0", transfer(&format!("{id}_register"), 1, &format!("{id}_data"), n))
                }
                None => format!("{} == 0", transfer("0", 0, &format!("{id}_data"), n)),
            };
            let values: Vec<String> = (0..signals.len()).map(|k| format!("can_unpack({id}_data, &{id}_signals[{k}])")).collect();
            receive_code(tables, reads, model, name, io, &condition, &values, *status, *timeout);
        }
        BlockKind::SpiRead { command, status, timeout, .. } => {
            let mut padded = command.clone();
            padded.resize(n, 0);
            let _ = writeln!(tables, "static uint8_t {id}_data[{n}];\nstatic const uint8_t {id}_command[{n}] = {{ {} }};", bytes_c(&padded));
            let condition = format!("{} == 0", transfer(&format!("{id}_command"), n, &format!("{id}_data"), n));
            let values: Vec<String> = (0..signals.len()).map(|k| format!("can_unpack({id}_data, &{id}_signals[{k}])")).collect();
            receive_code(tables, reads, model, name, io, &condition, &values, *status, *timeout);
        }
        BlockKind::I2cWrite { register, period, .. } => {
            let first: Vec<u32> = register.iter().copied().collect();
            let skip = first.len();
            let mut send = format!("        uint8_t data[{}] = {{ {} }};\n", n + skip, if first.is_empty() { "0".into() } else { bytes_c(&first) });
            for (k, _) in signals.iter().enumerate() {
                if let Some(p) = &io.ports[k] {
                    let at = if skip > 0 { format!("data + {skip}") } else { "data".into() };
                    let _ = writeln!(send, "        can_pack({at}, &{id}_signals[{k}], (double){name}_Y.{p});");
                }
            }
            let _ = writeln!(send, "        (void){};", transfer("data", n + skip, "0", 0));
            send_code(tables, writes, model, id, *period, &send);
        }
        BlockKind::SpiWrite { command, period, .. } => {
            let mut padded = command.clone();
            padded.resize(n, 0);
            let mut send = format!("        uint8_t data[{n}] = {{ {} }};\n", bytes_c(&padded));
            for (k, _) in signals.iter().enumerate() {
                if let Some(p) = &io.ports[k] {
                    let _ = writeln!(send, "        can_pack(data, &{id}_signals[{k}], (double){name}_Y.{p});");
                }
            }
            let _ = writeln!(send, "        (void){};", transfer("data", n, "0", 0));
            send_code(tables, writes, model, id, *period, &send);
        }
        _ => {}
    }
    if matches!(io.kind, BlockKind::SpiRead { .. } | BlockKind::SpiWrite { .. }) {
        *n_spi += 1;
    }
}

/// How a board's C reaches the pin of a block, given the block's id (and a C expression).
struct Access<'a> {
    read_pin: &'a dyn Fn(&str) -> String,
    write_pin: &'a dyn Fn(&str, &str) -> String,
    read_volts: &'a dyn Fn(&str) -> String,
    write_duty: &'a dyn Fn(&str, &str) -> String,
    /// Encoder counts since the last call.
    read_counts: &'a dyn Fn(&str) -> String,
    /// For an encoder with an index pin, given C variables `at` and `index`: counts since the
    /// last call, and whether an index pulse came since then (`index`) after `at` of them.
    read_counts_index: &'a dyn Fn(&str) -> String,
}

/// C that connects the model's input and output structs to the hardware.
struct IoCode {
    /// Helpers and tables for CAN, encoders and the serial port.
    tables: String,
    reads: String,
    writes: String,
    n_receive: usize,
    /// Statements that set up the devices on the buses once, after the board.
    init: String,
}

fn io_code(model: &Model, name: &str, ios: &[Io], access: &Access) -> IoCode {
    let (mut can_tables, mut reads, mut writes) = (String::new(), String::new(), String::new());
    let (mut n_rx, mut n_tx) = (0, 0);
    let mut other = String::new();
    let mut init = String::new();
    let mut n_spi = 0u32;
    let (mut bus_rx, mut bus_tx) = (0, 0);
    for io in ios {
        let id = &io.id;
        let port = |k: usize| io.ports.get(k).and_then(|p| p.as_deref());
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
                let values: Vec<String> = (0..signals.len()).map(|k| format!("can_unpack(data, &{id}_signals[{k}])")).collect();
                receive_code(&mut can_tables, &mut reads, model, name, io, &format!("can_receive({n_rx}u, data)"), &values, *status, *timeout);
                n_rx += 1;
            }
            BlockKind::CanTransmit { signals, period, .. } => {
                let _ = writeln!(can_tables, "static const can_signal_t {id}_signals[] = {{  /* message {id} */");
                for s in signals {
                    let _ = writeln!(can_tables, "    {},  /* {} */", signal_c(s), s.name);
                }
                let _ = writeln!(can_tables, "}};");
                let mut send = String::from("        uint8_t data[64] = { 0 };\n");
                for (k, _) in signals.iter().enumerate() {
                    if let Some(p) = port(k) {
                        let _ = writeln!(send, "        can_pack(data, &{id}_signals[{k}], (double){name}_Y.{p});");
                    }
                }
                let _ = writeln!(send, "        can_send({n_tx}u, data);");
                send_code(&mut can_tables, &mut writes, model, id, *period, &send);
                n_tx += 1;
            }
            BlockKind::Encoder { pin, pin_b, counts, invert, index, index_mode, .. } => {
                let rad = std::f64::consts::TAU / counts;
                let sign = if *invert { "-" } else { "" };
                let Some(z) = index else {
                    let _ = writeln!(reads, "    {{  /* {id}: {pin}, {pin_b} */\n        const int32_t moved = {sign}{};", (access.read_counts)(id));
                    if let Some(p) = port(0) {
                        let _ = writeln!(other, "static int64_t {id}_count;  /* since the start */");
                        let _ = writeln!(reads, "        {id}_count += moved;\n        {name}_U.{p} = (real_t)((double){id}_count * {});", c_num(rad));
                    }
                    if let Some(p) = port(1) {
                        let _ = writeln!(reads, "        {name}_U.{p} = (real_t)((double)moved * {});", c_num(rad / model.dt));
                    }
                    let _ = writeln!(reads, "    }}");
                    continue;
                };
                // the count at the index pulse: where the angle starts again, or the latched one
                let zero = *index_mode != IndexMode::Latch && port(0).is_some();
                let homed = port(2).is_some() || *index_mode == IndexMode::First;
                let at = port(3).is_some();
                let _ = writeln!(other, "static int64_t {id}_count;  /* since the start */");
                if zero {
                    let _ = writeln!(other, "static int64_t {id}_zero;  /* the count at the index pulse */");
                }
                if homed {
                    let _ = writeln!(other, "static int {id}_homed;  /* an index pulse came */");
                }
                if at {
                    let _ = writeln!(other, "static int64_t {id}_at;  /* the count at the last index pulse */");
                }
                let _ = writeln!(
                    reads,
                    "    {{  /* {id}: {pin}, {pin_b}, index {z} */\n        int32_t at = 0, index = 0;\n        const int32_t moved = {sign}{};\n        if (index) {{\n            const int64_t edge = {id}_count + {sign}at;\n            (void)edge;",
                    (access.read_counts_index)(id)
                );
                if zero {
                    match index_mode {
                        IndexMode::First => {
                            let _ = writeln!(reads, "            if (!{id}_homed) {id}_zero = edge;");
                        }
                        _ => {
                            let _ = writeln!(reads, "            {id}_zero = edge;");
                        }
                    }
                }
                if at {
                    let _ = writeln!(reads, "            {id}_at = edge;");
                }
                if homed {
                    let _ = writeln!(reads, "            {id}_homed = 1;");
                }
                let _ = writeln!(reads, "        }}\n        {id}_count += moved;");
                if let Some(p) = port(0) {
                    let from = if zero { format!("{id}_count - {id}_zero") } else { format!("{id}_count") };
                    let _ = writeln!(reads, "        {name}_U.{p} = (real_t)((double)({from}) * {});", c_num(rad));
                }
                if let Some(p) = port(1) {
                    let _ = writeln!(reads, "        {name}_U.{p} = (real_t)((double)moved * {});", c_num(rad / model.dt));
                }
                if let Some(p) = port(2) {
                    let _ = writeln!(reads, "        {name}_U.{p} = (real_t){id}_homed;");
                }
                if let Some(p) = port(3) {
                    let _ = writeln!(reads, "        {name}_U.{p} = (real_t)((double){id}_at * {});", c_num(rad));
                }
                let _ = writeln!(reads, "    }}");
            }
            BlockKind::I2cRead { .. } | BlockKind::SpiRead { .. } | BlockKind::I2cWrite { .. } | BlockKind::SpiWrite { .. } => {
                bus_code(model, name, io, &mut n_spi, &mut can_tables, &mut reads, &mut writes, &mut init);
                if matches!(io.kind, BlockKind::I2cRead { .. } | BlockKind::SpiRead { .. }) {
                    bus_rx += 1;
                } else {
                    bus_tx += 1;
                }
            }
            BlockKind::SerialReceive { signals, status, timeout, .. } => {
                let n = signals.len();
                let _ = writeln!(other, "{SERIAL_RECEIVE_C}\nstatic double {id}_numbers[{n}];");
                let values: Vec<String> = (0..n).map(|k| format!("{id}_numbers[{k}]")).collect();
                receive_code(&mut other, &mut reads, model, name, io, &format!("serial_receive({id}_numbers, {n}u)"), &values, *status, *timeout);
            }
            BlockKind::SerialTransmit { signals, period, .. } => {
                other.push_str(SERIAL_TRANSMIT_C);
                let n = signals.len();
                let mut send = format!("        char line[{}];\n        unsigned n = 0;\n", 15 * n);
                for (k, p) in io.ports.iter().flatten().enumerate() {
                    let end = if k + 1 < n { "','" } else { "'\\n'" };
                    let _ = writeln!(send, "        n += put_number(line + n, (double){name}_Y.{p});\n        line[n++] = {end};");
                }
                send.push_str("        serial_write(line, n);\n");
                send_code(&mut other, &mut writes, model, id, *period, &send);
            }
            _ => {}
        }
    }
    let mut tables = String::new();
    if n_rx + n_tx + bus_rx + bus_tx > 0 {
        tables = CAN_SIGNALS_C.to_string();
        // the helpers come as a pair
        for (n, head) in [(n_rx + bus_rx, "static double can_unpack("), (n_tx + bus_tx, "static void can_pack(")] {
            if n == 0 {
                tables = tables.replace(head, &format!("__attribute__((unused)) {head}"));
            }
        }
        let _ = writeln!(tables, "\n{can_tables}");
    }
    tables.push_str(&other);
    if !init.is_empty() {
        let _ = writeln!(tables, "\n/* Sets up the devices on the buses, once. */\nvoid devices_init(void)\n{{\n{init}}}");
    }
    IoCode { tables, reads, writes, n_receive: n_rx, init }
}

/// The `main.c` of a bare-metal board: a step of the model in the timer interrupt `handler`, and
/// a main loop that feeds the watchdog while the steps go on.
fn mcu_main_c(model: &Model, name: &str, io: &IoCode, handler: &str, headers: &[&str], tuning: bool) -> String {
    let up = name.to_uppercase();
    let IoCode { tables, reads, writes, n_receive, init } = io;
    let mut s = String::new();
    let _ = writeln!(s, "#include \"{name}.h\"\n#include \"board.h\"\n#include \"user.h\"");
    for h in headers {
        let _ = writeln!(s, "#include \"{h}\"");
    }
    if !tables.is_empty() {
        let _ = writeln!(s, "#include <math.h>\n{tables}");
    }
    let (tune, show) = if tuning { ("    tuning_receive();\n", "    tuning_send();\n") } else { ("", "") };
    let data = if *n_receive > 0 { "    uint8_t data[64];\n" } else { "" };
    let _ = writeln!(s, "\nvolatile uint32_t steps;     /* steps done */\nvolatile uint32_t overruns;  /* steps that took longer than {up}_DT */\n");
    let _ = writeln!(s, "static void read_inputs(void)\n{{\n{data}{reads}}}\n");
    let _ = writeln!(s, "static void write_outputs(void)\n{{\n{writes}}}\n");
    let _ = write!(
        s,
        "/* One step of the model, every {up}_DT = {dt} s. */
void {handler}(void)
{{
    board_step_begin();
{tune}    if (!{name}_fault) {{
        read_inputs();
        user_before_step();
        {name}_step();
        user_after_step();
        /* the fault state: safe outputs, no more steps */
        if ({name}_fault) board_safe_outputs();
        else write_outputs();
    }}
{show}    ++steps;  /* (also in the fault state, which keeps the watchdog fed) */
    if (board_step_late()) ++overruns;
}}

int main(void)
{{
    uint32_t seen = 0;
    board_init();  /* the outputs have their safe values from here */
{devices}    {name}_init();
    user_init();
    board_start();
    for (;;) {{
        /* no more steps, no more watchdog: the board restarts */
        if (steps != seen) {{
            seen = steps;
            board_watchdog();
        }}
        user_idle();
        board_sleep();
    }}
}}
",
        dt = c_num(model.dt),
        devices = if init.is_empty() { "" } else { "    devices_init();\n" }
    );
    s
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


/// The board's `serial.c` offers these.
const SERIAL_H: &str = r#"#ifndef SERIAL_H
#define SERIAL_H

#include <stdint.h>

@init@
/* The next character that arrived, -1 if there is none, or -2 if some were lost here. */
int serial_read(void);
/* Sends the text, or nothing at all if it does not fit in the queue. */
void serial_write(const char *text, unsigned n);

extern volatile uint32_t serial_lost;  /* texts that were not sent */

#endif
"#;

const SERIAL_TRANSMIT_C: &str = r#"
/* Writes x with at most 7 digits, without the size and the memory use of printf. Returns the
 * number of characters, 14 or less. */
static unsigned put_number(char *to, double x)
{
    char digits[7];
    unsigned at = 0, used = 7, k;
    int e;
    uint32_t m;
    if (!(x == x)) {
        to[0] = 'n', to[1] = 'a', to[2] = 'n';
        return 3;
    }
    if (x < 1e-300 && x > -1e-300) {
        to[0] = '0';
        return 1;
    }
    if (x < 0.0) {
        to[at++] = '-';
        x = -x;
    }
    if (x > 1e300) {
        to[at++] = 'i', to[at++] = 'n', to[at++] = 'f';
        return at;
    }
    e = (int)floor(log10(x));
    m = (uint32_t)floor(x / pow(10.0, e - 6) + 0.5);
    if (m < 1000000u) m = (uint32_t)floor(x / pow(10.0, --e - 6) + 0.5);  /* log10 was rounded up */
    if (m >= 10000000u) {
        m /= 10u;
        ++e;
    }
    for (k = 7; k > 0; m /= 10u) digits[--k] = (char)('0' + m % 10u);
    while (used > 1 && digits[used - 1] == '0') --used;
    if (e < -5 || e > 6) {
        to[at++] = digits[0];
        if (used > 1) to[at++] = '.';
        for (k = 1; k < used; ++k) to[at++] = digits[k];
        to[at++] = 'e';
        if (e < 0) {
            to[at++] = '-';
            e = -e;
        }
        if (e >= 100) to[at++] = (char)('0' + e / 100);
        if (e >= 10) to[at++] = (char)('0' + e / 10 % 10);
        to[at++] = (char)('0' + e % 10);
        return at;
    }
    if (e < 0) {
        to[at++] = '0', to[at++] = '.';
        for (; e < -1; ++e) to[at++] = '0';
        for (k = 0; k < used; ++k) to[at++] = digits[k];
        return at;
    }
    for (k = 0; k < used || (int)k <= e; ++k) {
        if ((int)k == e + 1) to[at++] = '.';
        to[at++] = k < used ? digits[k] : '0';
    }
    return at;
}
"#;

const SERIAL_RECEIVE_C: &str = r#"
/* Reads exactly n numbers, separated by commas, semicolons or spaces. Returns 0 if the text is
 * anything else. */
static int parse_numbers(const char *s, double *x, unsigned n)
{
    unsigned k;
    for (k = 0; k < n; ++k) {
        double value = 0.0;
        int negative, digits = 0, shift = 0;
        while (*s == ' ' || *s == '\t') ++s;
        if (k > 0 && (*s == ',' || *s == ';')) ++s;
        while (*s == ' ' || *s == '\t') ++s;
        negative = *s == '-';
        if (*s == '-' || *s == '+') ++s;
        for (; *s >= '0' && *s <= '9'; ++s, ++digits) value = 10.0 * value + (*s - '0');
        if (*s == '.') {
            for (++s; *s >= '0' && *s <= '9'; ++s, ++digits, --shift) value = 10.0 * value + (*s - '0');
        }
        if (digits == 0) return 0;
        if (*s == 'e' || *s == 'E') {
            int power = 0, down;
            ++s;
            down = *s == '-';
            if (*s == '-' || *s == '+') ++s;
            if (*s < '0' || *s > '9') return 0;
            for (; *s >= '0' && *s <= '9'; ++s) if (power < 1000) power = 10 * power + (*s - '0');
            shift += down ? -power : power;
        }
        value = shift < 0 ? value / pow(10.0, -shift) : value * pow(10.0, shift);
        if (!(value <= 1e300)) return 0;  /* too large, or not a number */
        x[k] = negative ? -value : value;
    }
    while (*s == ' ' || *s == '\t') ++s;
    return *s == '\0';
}

/* Takes the characters that arrived. Returns 1 and the numbers of the newest complete line, if
 * there was a valid one. The text before the first line end is skipped: it can be the rest of a
 * line that began before the program did. */
#ifndef SERIAL_ONE_LINE
#define SERIAL_ONE_LINE 0  /* the newest line; a desktop program in lock-step takes one at a time */
#endif
static int serial_receive(double *x, unsigned n)
{
    static char line[256];
    static unsigned used;
    static int skip = 1;
    double numbers[16];
    unsigned k;
    int c, got = 0;
    while ((c = serial_read()) != -1) {
        if (c == -2) {
            skip = 1;
        } else if (c == '\n' || c == '\r') {
            line[used] = '\0';
            if (!skip && used > 0 && parse_numbers(line, numbers, n)) {
                for (k = 0; k < n; ++k) x[k] = numbers[k];
                got = 1;
            }
            used = 0;
            skip = 0;
            if (got && SERIAL_ONE_LINE) break;  /* the others for the next steps */
        } else if (used < sizeof line - 1) {
            line[used++] = (char)c;
        } else {
            skip = 1;
        }
    }
    return got;
}
"#;

/// A line on the serial port, for the README.
fn line_of(signals: &[SerialSignal]) -> String {
    format!("`{}`", signals.iter().map(|s| s.name.as_str()).collect::<Vec<_>>().join(","))
}

const SERIAL_README: &str = "
A line holds the numbers in the order of the table, as text: `1.5,20`. Any serial terminal or plotter
can read them. What arrives before the first line end is skipped, so begin with an empty line.";

/// How to use the serial port, for the README.
/// What the README says about a serial port: for live tuning, or for the serial blocks.
fn serial_readme(tuning: bool) -> &'static str {
    if tuning { tuning::README } else { SERIAL_README }
}

/// The board's `bus.c` offers these.
const BUS_H: &str = r#"#ifndef BUS_H
#define BUS_H

#include <stdint.h>

@init@
/* Writes n_out bytes to the device at the 7-bit address, then reads n_in bytes, with a repeated
 * start between the two. Returns 0, or -1 if the device did not answer or the bus failed. */
int i2c_transfer(uint8_t address, const uint8_t *out, unsigned n_out, uint8_t *in, unsigned n_in);
/* Sends n bytes to SPI device k while its chip select is low, and keeps what comes back in `in`
 * (which may be 0). Returns 0, or -1 if the bus failed. */
int spi_transfer(unsigned k, const uint8_t *out, uint8_t *in, unsigned n);

extern volatile uint32_t bus_errors;  /* transfers that failed */
void devices_init(void);              /* in main.c: the setup transfers of the blocks */

#endif
"#;
