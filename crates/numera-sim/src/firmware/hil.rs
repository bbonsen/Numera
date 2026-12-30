//! Hardware in the loop: one model becomes a test bench.
//!
//! A subsystem of the model is the *device under test*: it becomes the firmware of the board
//! (with the board's own pins, if it has hardware blocks). The rest of the model, the plant and
//! the test signals, becomes a program for the desktop computer ([`super::desktop`]) that runs
//! it in real time. The two exchange the subsystem's inputs and outputs once a step in each
//! direction, over the serial port (the board's USB serial port, as the serial blocks use it) or
//! over CAN ([`Link`]):
//!
//! ```text
//!   bench (desktop)                          board
//!   plant ──► to_<dut> ──── its inputs ────► from_bench ──► <dut>
//!   plant ◄── from_<dut> ◄─ its outputs ──── to_bench ◄──── <dut>
//! ```
//!
//! **Free-running** (the default), each side keeps its own clock and takes the newest message,
//! so the loop has about one step of delay each way. **In lock-step** ([`HilOptions::lockstep`])
//! the board's timer is the only clock: the bench (`--lockstep`) takes a step whenever the
//! board's outputs of a step have arrived and answers at once, so the board's next step has the
//! bench's numbers. Then the delay is exactly one step, on the subsystem's inputs.
//! [`Rig::expected`] is the whole model with those delays as unit delays: simulate it to see
//! what the bench should log.

use super::SERIAL_SIGNALS;
use crate::codegen::{generate, GeneratedCode};
use crate::model::{split_port, Block, BlockKind, CanSignal, Model, SerialSignal, Vals};

/// How the bench and the board talk.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Link {
    /// Lines of numbers on the serial port (7 digits).
    #[default]
    Serial,
    /// CAN messages: two signals of 32 bits (signed, Intel order) in each, numbered up from
    /// `to_board` for the subsystem's inputs and from `from_board` for its outputs. A signal's
    /// value is its count times its scale: [`DEFAULT_SCALE`] unless `scales` names it.
    Can { to_board: u32, from_board: u32, scales: Vec<(String, f64)> },
}

/// The scale of a CAN signal of the link unless one is given: steps of 0.0001 up to ±214748.
pub const DEFAULT_SCALE: f64 = 1e-4;
/// The first CAN message of the link to the board.
pub const CAN_TO_BOARD: u32 = 0x600;
/// The first CAN message of the link from the board.
pub const CAN_FROM_BOARD: u32 = 0x680;

impl Link {
    /// A CAN link with the default messages and scales.
    pub fn can() -> Link {
        Link::Can { to_board: CAN_TO_BOARD, from_board: CAN_FROM_BOARD, scales: Vec::new() }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct HilOptions {
    pub link: Link,
    /// The bench follows the board's steps instead of its own clock.
    pub lockstep: bool,
}

/// The three models of a test bench.
#[derive(Clone, Debug)]
pub struct Rig {
    /// The device under test, for the model's board.
    pub board: Model,
    /// Everything else, for the desktop computer.
    pub bench: Model,
    /// The whole model with the link's delays, for comparison.
    pub expected: Model,
    /// The subsystem's inputs and outputs (the names of its inports and outports).
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
    /// What was changed to make it work (shown to the user).
    pub notes: Vec<String>,
    pub options: HilOptions,
}

/// Split `model` at its subsystem `dut`, free-running over the serial port.
pub fn split(model: &Model, dut: &str) -> Result<Rig, String> {
    split_with(model, dut, &HilOptions::default())
}

/// Signals in a CAN message of the link.
const PER_MESSAGE: usize = 2;

type Ends = (Vec<Block>, Vec<(String, usize)>);

/// One end of the link: its blocks, and for each signal the block and the port it is on.
fn link_end(link: &Link, id: &str, names: &[String], values: &[f64], receive: bool, first: u32) -> Result<Ends, String> {
    let value = |k: usize| values.get(k).copied().unwrap_or(0.0);
    match link {
        Link::Serial => {
            let signals = names.iter().enumerate().map(|(k, n)| SerialSignal { name: n.clone(), value: value(k) }).collect();
            let kind = if receive {
                BlockKind::SerialReceive { signals, status: false, timeout: 1.0, sim_input: false }
            } else {
                BlockKind::SerialTransmit { signals, period: None, safe: None }
            };
            Ok((vec![Block::new(id, kind)], (1..=names.len()).map(|p| (id.to_string(), p)).collect()))
        }
        Link::Can { scales, .. } => {
            let chunks: Vec<&[String]> = names.chunks(PER_MESSAGE).collect();
            let (mut blocks, mut ports) = (Vec::new(), Vec::new());
            for (j, chunk) in chunks.iter().enumerate() {
                let bid = if chunks.len() == 1 { id.to_string() } else { format!("{id}_{}", j + 1) };
                let message = first + j as u32;
                if message > 0x7FF {
                    return Err(format!("CAN message 0x{message:X} of the link is past 0x7FF; start the link's messages lower"));
                }
                let mut signals = Vec::new();
                for (m, name) in chunk.iter().enumerate() {
                    let scale = scales.iter().find(|(n, _)| n == name).map_or(DEFAULT_SCALE, |s| s.1);
                    let value = value(j * PER_MESSAGE + m);
                    signals.push(CanSignal { name: name.clone(), start: 32 * m as u32, length: 32, order: Default::default(), signed: true, scale, offset: 0.0, value });
                    ports.push((bid.clone(), m + 1));
                }
                let kind = if receive {
                    BlockKind::CanReceive { message, extended: false, signals, status: false, timeout: 1.0, sim_input: false }
                } else {
                    BlockKind::CanTransmit { message, extended: false, signals, period: None, bytes: None, safe: None }
                };
                blocks.push(Block::new(&bid, kind));
            }
            Ok((blocks, ports))
        }
    }
}

/// Split `model` at its subsystem `dut`.
pub fn split_with(model: &Model, dut: &str, options: &HilOptions) -> Result<Rig, String> {
    let target = model.target.as_ref().ok_or("the model needs a `target` board for the device under test")?;
    let Some(sub) = model.blocks.iter().find(|b| b.id == dut) else {
        return Err(format!("the model has no block `{dut}` at its top level"));
    };
    let BlockKind::Subsystem { blocks, control, trigger, .. } = &sub.kind else {
        return Err(format!("`{dut}` is a {}, not a subsystem", sub.kind.type_name()));
    };
    if control.is_some() || trigger.is_some() {
        return Err(format!("`{dut}` is a conditional subsystem; put it in a plain subsystem and make that the device under test"));
    }
    let inputs: Vec<String> = blocks.iter().filter(|b| matches!(b.kind, BlockKind::Inport { .. })).map(|b| b.id.clone()).collect();
    let outputs: Vec<String> = blocks.iter().filter(|b| matches!(b.kind, BlockKind::Outport)).map(|b| b.id.clone()).collect();
    for (what, list) in [("inports", &inputs), ("outports", &outputs)] {
        if list.is_empty() || list.len() > SERIAL_SIGNALS {
            return Err(format!("`{dut}` has {} {what}; the link carries 1 to {SERIAL_SIGNALS} each way", list.len()));
        }
    }
    let serial = |b: &Block| matches!(b.kind, BlockKind::SerialReceive { .. } | BlockKind::SerialTransmit { .. });
    let can = |b: &Block| matches!(b.kind, BlockKind::CanReceive { .. } | BlockKind::CanTransmit { .. });
    match &options.link {
        Link::Serial => {
            if let Some(b) = find_deep(blocks, &serial) {
                return Err(format!("`{dut}` uses the serial port ({}), which the link needs; use a CAN link instead", b.id));
            }
            if let Some(b) = model.blocks.iter().find(|b| serial(b)) {
                return Err(format!("{} uses the bench's serial port, which the link needs; use a CAN link instead", b.id));
            }
        }
        Link::Can { to_board, from_board, scales } => {
            for (name, scale) in scales {
                if !inputs.contains(name) && !outputs.contains(name) {
                    return Err(format!("a scale for `{name}`, which is no inport or outport of `{dut}`"));
                }
                if !(scale.is_finite() && *scale > 0.0) {
                    return Err(format!("the scale of `{name}` must be above 0"));
                }
            }
            let mut ours: Vec<u32> = (0..inputs.len().div_ceil(PER_MESSAGE) as u32).map(|j| to_board + j).collect();
            ours.extend((0..outputs.len().div_ceil(PER_MESSAGE) as u32).map(|j| from_board + j));
            let mut once = ours.clone();
            once.sort_unstable();
            once.dedup();
            if once.len() < ours.len() {
                return Err("the link's messages to the board and from it overlap; start them further apart".into());
            }
            let mut taken = Vec::new();
            collect_deep(&model.blocks, &can, &mut taken);
            for b in taken {
                if let BlockKind::CanReceive { message, extended: false, .. } | BlockKind::CanTransmit { message, extended: false, .. } = &b.kind {
                    if ours.contains(message) {
                        return Err(format!("{} uses CAN message 0x{message:X}, which the link needs; start the link's messages elsewhere", b.id));
                    }
                }
            }
        }
    }
    let pins = |b: &Block| {
        matches!(
            b.kind,
            BlockKind::DigitalIn { .. }
                | BlockKind::DigitalOut { .. }
                | BlockKind::AnalogIn { .. }
                | BlockKind::PwmOut { .. }
                | BlockKind::Encoder { .. }
                | BlockKind::I2cRead { .. }
                | BlockKind::I2cWrite { .. }
                | BlockKind::SpiRead { .. }
                | BlockKind::SpiWrite { .. }
        )
    };
    if let Some(b) = model.blocks.iter().filter(|b| b.id != dut).find_map(|b| find_deep(std::slice::from_ref(b), &pins)) {
        return Err(format!(
            "{} ({}) is outside `{dut}`, but the bench is a computer without pins: move it into `{dut}`, or simulate what it measures or drives",
            b.id,
            b.kind.type_name()
        ));
    }
    for (src, dst) in &model.connections {
        let (s, _) = split_port(src)?;
        let (d, _) = split_port(dst)?;
        if s == dut && d == dut {
            return Err(format!("`{dut}` feeds itself ({src} → {dst}); the loop must go through the bench"));
        }
    }
    let mut notes = Vec::new();
    let initial: Vec<f64> = blocks
        .iter()
        .filter_map(|b| match &b.kind {
            BlockKind::Inport { value: Vals::One(v) } => Some(*v),
            BlockKind::Inport { .. } => Some(0.0),
            _ => None,
        })
        .collect();
    let link = &options.link;
    let (to_board, from_board) = match link {
        Link::Serial => (0, 0),
        Link::Can { to_board, from_board, .. } => (*to_board, *from_board),
    };

    // the board: the subsystem as it is, between the two ends of the link
    let mut board_target = target.clone();
    if board_target.tuning && *link == Link::Serial {
        board_target.tuning = false;
        notes.push("live tuning is off on the board: its serial port carries the link".into());
    }
    let (b_in, b_in_ports) = link_end(link, "from_bench", &inputs, &initial, true, to_board)?;
    let (b_out, b_out_ports) = link_end(link, "to_bench", &outputs, &[], false, from_board)?;
    let mut board = Model { name: format!("{}_{dut}", model.name), blocks: Vec::new(), connections: Vec::new(), target: Some(board_target), ..model.clone() };
    board.blocks.extend(b_in);
    board.blocks.push(Block { pos: None, ..sub.clone() });
    board.blocks.extend(b_out);
    for (k, (b, p)) in b_in_ports.iter().enumerate() {
        board.connections.push((format!("{b}:{p}"), format!("{dut}:{}", k + 1)));
    }
    for (k, (b, p)) in b_out_ports.iter().enumerate() {
        board.connections.push((format!("{dut}:{}", k + 1), format!("{b}:{p}")));
    }

    // the bench: the rest, with the link where the subsystem was
    let (tx, tx_ports) = link_end(link, &format!("to_{dut}"), &inputs, &[], false, to_board)?;
    let (rx, rx_ports) = link_end(link, &format!("from_{dut}"), &outputs, &[], true, from_board)?;
    for b in tx.iter().chain(&rx) {
        if model.blocks.iter().any(|x| x.id == b.id) {
            return Err(format!("the model has a block `{}` already, and the bench needs that name for the link", b.id));
        }
    }
    let mut bench_target = target.clone();
    bench_target.board = "desktop".into();
    bench_target.precision = Default::default();
    let mut bench = Model { name: format!("{}_bench", model.name), connections: Vec::new(), ..model.clone() };
    bench.target = Some(bench_target);
    bench.blocks = model.blocks.iter().filter(|b| b.id != dut).cloned().collect();
    bench.blocks.extend(tx);
    bench.blocks.extend(rx);

    // the whole model with the link's delays: on the inputs, and on the outputs too unless the
    // bench waits for them
    let mut expected = Model { name: format!("{}_expected", model.name), connections: Vec::new(), ..model.clone() };
    let into = |k: usize| format!("{dut}_link_in{k}");
    let out_of = |k: usize| if options.lockstep { format!("{dut}:{k}") } else { format!("{dut}_link_out{k}") };
    for k in 1..=inputs.len() {
        expected.blocks.push(Block::new(&into(k), BlockKind::UnitDelay { x0: Vals::One(initial[k - 1]), ts: None }));
        expected.connections.push((into(k), format!("{dut}:{k}")));
    }
    if !options.lockstep {
        for k in 1..=outputs.len() {
            expected.blocks.push(Block::new(&out_of(k), BlockKind::UnitDelay { x0: Vals::One(0.0), ts: None }));
            expected.connections.push((format!("{dut}:{k}"), out_of(k)));
        }
    }
    let port_of = |ports: &[(String, usize)], k: usize| -> Result<String, String> {
        let (b, p) = ports.get(k.wrapping_sub(1)).ok_or_else(|| format!("`{dut}` has no port {k}"))?;
        Ok(format!("{b}:{p}"))
    };
    for (src, dst) in &model.connections {
        let (s, sp) = split_port(src)?;
        let (d, dp) = split_port(dst)?;
        match (s == dut, d == dut) {
            (false, true) => {
                bench.connections.push((src.clone(), port_of(&tx_ports, dp)?));
                expected.connections.push((src.clone(), into(dp)));
            }
            (true, false) => {
                bench.connections.push((port_of(&rx_ports, sp)?, dst.clone()));
                expected.connections.push((out_of(sp), dst.clone()));
            }
            _ => {
                bench.connections.push((src.clone(), dst.clone()));
                expected.connections.push((src.clone(), dst.clone()));
            }
        }
    }
    Ok(Rig { board, bench, expected, inputs, outputs, notes, options: options.clone() })
}

fn find_deep<'a>(blocks: &'a [Block], f: &dyn Fn(&Block) -> bool) -> Option<&'a Block> {
    blocks.iter().find_map(|b| match &b.kind {
        _ if f(b) => Some(b),
        BlockKind::Subsystem { blocks, .. } => find_deep(blocks, f),
        _ => None,
    })
}

fn collect_deep<'a>(blocks: &'a [Block], f: &dyn Fn(&Block) -> bool, out: &mut Vec<&'a Block>) {
    for b in blocks {
        if f(b) {
            out.push(b);
        }
        if let BlockKind::Subsystem { blocks, .. } = &b.kind {
            collect_deep(blocks, f, out);
        }
    }
}

/// The files of a test bench: `board/` and `bench/` (two projects), the three models, and a
/// README with the steps.
pub fn generate_rig(rig: &Rig) -> Result<GeneratedCode, String> {
    let hint = |e: String| if e.contains("too much for") { format!("{e}\n(or raise the target's `serial_baud`, which both ends use)") } else { e };
    let board = generate(&rig.board).map_err(|e| hint(format!("the board's part: {e}")))?;
    let bench = generate(&rig.bench).map_err(|e| hint(format!("the bench: {e}")))?;
    let mut files = Vec::new();
    let mut keep = Vec::new();
    for (dir, code) in [("board", &board), ("bench", &bench)] {
        for (name, body) in &code.files {
            let path = format!("{dir}/{name}");
            if code.keep.contains(name) {
                keep.push(path.clone());
            }
            files.push((path, body.clone()));
        }
    }
    for (name, m) in [("board.nsim", &rig.board), ("bench.nsim", &rig.bench), ("expected.nsim", &rig.expected)] {
        files.push((name.to_string(), serde_json::to_string_pretty(m).map_err(|e| e.to_string())? + "\n"));
    }
    files.push(("README.md".into(), readme(rig)));
    Ok(GeneratedCode { files, keep })
}

fn readme(rig: &Rig) -> String {
    let t = rig.board.target.as_ref().expect("the board has a target");
    let bench = crate::codegen::c_name(&rig.bench);
    let dut = rig.board.blocks.iter().find(|b| matches!(b.kind, BlockKind::Subsystem { .. })).map_or("", |b| b.id.as_str());
    let can = matches!(rig.options.link, Link::Can { .. });
    let port = if can { "--can can0" } else { "--serial DEVICE" };
    let flash = match t.board.as_str() {
        "desktop" => format!("make -C board && board/{} {port}", crate::codegen::c_name(&rig.board)),
        "raspberry_pi_4" => "copy `board/` to the Pi and build it there (see board/README.md)".into(),
        "esp32_devkitc" => "idf.py -C board build && idf.py -C board -p PORT flash".into(),
        "raspberry_pi_pico" => "cmake -S board -B board/build && cmake --build board/build, then copy the .uf2 file to the Pico".into(),
        _ => "cmake -S board -B board/build && cmake --build board/build --target flash".into(),
    };
    let how = match &rig.options.link {
        Link::Serial => format!("over its serial port at {} bit/s, one line each way every {} s", t.serial_baud, rig.board.dt),
        Link::Can { .. } => format!("over CAN at {} bit/s, its messages every {} s", t.can_bitrate, rig.board.dt),
    };
    let mut s = format!(
        "# Test bench for `{dut}` of {}\n\nGenerated by Numera (`numera hil`). The subsystem `{dut}` runs on the board ({}); the rest of the model runs\non this computer and talks to the board {how}.\n\n",
        rig.expected.name.trim_end_matches("_expected"),
        t.board,
    );
    let list = |names: &[String], first: u32| -> String {
        match &rig.options.link {
            Link::Serial => names.join(", "),
            Link::Can { scales, .. } => names
                .iter()
                .enumerate()
                .map(|(k, n)| {
                    let scale = scales.iter().find(|(m, _)| m == n).map_or(DEFAULT_SCALE, |s| s.1);
                    let bit = 32 * (k % PER_MESSAGE);
                    format!("{n} (message 0x{:X}, bits {bit}–{}, steps of {scale})", first + (k / PER_MESSAGE) as u32, bit + 31)
                })
                .collect::<Vec<_>>()
                .join(", "),
        }
    };
    let (to_board, from_board) = match &rig.options.link {
        Link::Serial => (0, 0),
        Link::Can { to_board, from_board, .. } => (*to_board, *from_board),
    };
    s += &format!("- To the board, in this order: {}.\n- From the board, in this order: {}.\n", list(&rig.inputs, to_board), list(&rig.outputs, from_board));
    if can {
        s += "- A CAN signal is a signed 32-bit count (Intel order) times its scale, so it reaches 2147483647 steps either way;\n  beyond that it stops at the end. Choose the scales with `numera hil … --scale NAME=STEP`.\n";
    }
    for n in &rig.notes {
        s += &format!("- Note: {n}.\n");
    }
    let lock = if rig.options.lockstep { " --lockstep" } else { "" };
    let run = if can { "--can can0" } else { "--serial /dev/cu.usbmodem…" };
    let compare = if rig.options.lockstep {
        "In lock-step the bench takes a step when the board's outputs of a step have arrived and answers at once, so\n   the board's clock paces both. The expected model has a unit delay on each of the board's inputs and none on its\n   outputs, so the log follows it up to the resolution of the link"
    } else {
        "The expected model has a unit delay on each signal of the link, as the two clocks are not in step, so the log\n   follows it within about a step"
    };
    let resolution = if can { " (the scales of the signals)" } else { " (numbers travel with 7 digits)" };
    let other = if can { "\n   (`--can-udp PORT HOST:PORT` for CAN frames in UDP datagrams instead)" } else { "\n   (`/dev/ttyACM0` on Linux, `COM3` on Windows)" };
    s += &format!(
        "\n## Steps\n\n1. Build and flash the board: `{flash}`.\n2. Build the bench: `make -C bench` (or CMake, see bench/README.md).\n3. Run it against the board, and log what happens:\n\n   ```bash\n   bench/{bench}{lock} {run} --duration 10 --log run.csv\n   ```\n{other}\n4. Compare with what the model expects: `numera sim expected.nsim --csv expected.csv`. {compare}{resolution}.\n\nThe three models are here to read and to change: `board.nsim` is the device under test between the two ends of\nthe link, `bench.nsim` the rest, `expected.nsim` the whole model with the link's delays.\n"
    );
    if rig.options.lockstep {
        s += "\nIn lock-step the bench's answer must reach the board before the board's next step; when it comes later\nthe board uses the one before, and the log leaves the expected one from there on. The bench stops when no message\ncomes for 1 s (10 s for the first), with exit code 4.\n";
    }
    s
}
