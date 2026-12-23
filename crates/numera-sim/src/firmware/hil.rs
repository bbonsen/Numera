//! Hardware in the loop: one model becomes a test bench.
//!
//! A subsystem of the model is the *device under test*: it becomes the firmware of the board
//! (with the board's own pins, if it has hardware blocks). The rest of the model, the plant and
//! the test signals, becomes a program for the desktop computer ([`super::desktop`]) that runs
//! it in real time. The two exchange the subsystem's inputs and outputs over the serial port
//! (the board's USB serial port, as the serial blocks use it), once a step in each direction:
//!
//! ```text
//!   bench (desktop)                          board
//!   plant ──► to_<dut> ── line of inputs ──► from_bench ──► <dut>
//!   plant ◄── from_<dut> ◄─ line of outputs ── to_bench ◄──── <dut>
//! ```
//!
//! Each side keeps its own clock and takes the newest line, so the loop has about one step of
//! delay each way. [`Rig::expected`] is the whole model with those two delays as unit delays:
//! simulate it to see what the bench should log.

use super::SERIAL_SIGNALS;
use crate::codegen::{generate, GeneratedCode};
use crate::model::{split_port, Block, BlockKind, Model, SerialSignal, Vals};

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
}

/// Split `model` at its subsystem `dut`.
pub fn split(model: &Model, dut: &str) -> Result<Rig, String> {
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
    if let Some(b) = find_deep(blocks, &serial) {
        return Err(format!("`{dut}` uses the serial port ({}), which the link needs; use CAN or another bus inside it", b.id));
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
    if let Some(b) = model.blocks.iter().find(|b| serial(b)) {
        return Err(format!("{} uses the bench's serial port, which the link needs", b.id));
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
    let signals = |names: &[String], values: &[f64]| -> Vec<SerialSignal> {
        names.iter().enumerate().map(|(k, n)| SerialSignal { name: n.clone(), value: values.get(k).copied().unwrap_or(0.0) }).collect()
    };
    let receive = |names: &[String], values: &[f64]| BlockKind::SerialReceive { signals: signals(names, values), status: false, timeout: 1.0, sim_input: false };
    let transmit = |names: &[String]| BlockKind::SerialTransmit { signals: signals(names, &[]), period: None };
    let wire = |a: String, b: String| (a, b);

    // the board: the subsystem as it is, between the two ends of the link
    let mut board_target = target.clone();
    if board_target.tuning {
        board_target.tuning = false;
        notes.push("live tuning is off on the board: its serial port carries the link".into());
    }
    let mut board = Model { name: format!("{}_{dut}", model.name), blocks: Vec::new(), connections: Vec::new(), target: Some(board_target), ..model.clone() };
    board.blocks.push(Block::new("from_bench", receive(&inputs, &initial)));
    board.blocks.push(Block { pos: None, ..sub.clone() });
    board.blocks.push(Block::new("to_bench", transmit(&outputs)));
    for k in 1..=inputs.len() {
        board.connections.push(wire(format!("from_bench:{k}"), format!("{dut}:{k}")));
    }
    for k in 1..=outputs.len() {
        board.connections.push(wire(format!("{dut}:{k}"), format!("to_bench:{k}")));
    }

    // the bench: the rest, with the link where the subsystem was
    let (tx, rx) = (format!("to_{dut}"), format!("from_{dut}"));
    for id in [&tx, &rx] {
        if model.blocks.iter().any(|b| &b.id == id) {
            return Err(format!("the model has a block `{id}` already, and the bench needs that name for the link"));
        }
    }
    let mut bench_target = target.clone();
    bench_target.board = "desktop".into();
    bench_target.precision = Default::default();
    let mut bench = Model { name: format!("{}_bench", model.name), connections: Vec::new(), ..model.clone() };
    bench.target = Some(bench_target);
    bench.blocks = model.blocks.iter().filter(|b| b.id != dut).cloned().collect();
    bench.blocks.push(Block::new(&tx, transmit(&inputs)));
    bench.blocks.push(Block::new(&rx, receive(&outputs, &[])));
    let mut expected = Model { name: format!("{}_expected", model.name), connections: Vec::new(), ..model.clone() };
    for k in 1..=inputs.len() {
        let id = format!("{dut}_link_in{k}");
        expected.blocks.push(Block::new(&id, BlockKind::UnitDelay { x0: Vals::One(initial[k - 1]), ts: None }));
        expected.connections.push(wire(id, format!("{dut}:{k}")));
    }
    for k in 1..=outputs.len() {
        let id = format!("{dut}_link_out{k}");
        expected.blocks.push(Block::new(&id, BlockKind::UnitDelay { x0: Vals::One(0.0), ts: None }));
        expected.connections.push(wire(format!("{dut}:{k}"), id));
    }
    for (src, dst) in &model.connections {
        let (s, sp) = split_port(src)?;
        let (d, dp) = split_port(dst)?;
        match (s == dut, d == dut) {
            (false, true) => {
                bench.connections.push(wire(src.clone(), format!("{tx}:{dp}")));
                expected.connections.push(wire(src.clone(), format!("{dut}_link_in{dp}")));
            }
            (true, false) => {
                bench.connections.push(wire(format!("{rx}:{sp}"), dst.clone()));
                expected.connections.push(wire(format!("{dut}_link_out{sp}"), dst.clone()));
            }
            _ => {
                bench.connections.push((src.clone(), dst.clone()));
                expected.connections.push((src.clone(), dst.clone()));
            }
        }
    }
    Ok(Rig { board, bench, expected, inputs, outputs, notes })
}

fn find_deep<'a>(blocks: &'a [Block], f: &dyn Fn(&Block) -> bool) -> Option<&'a Block> {
    blocks.iter().find_map(|b| match &b.kind {
        _ if f(b) => Some(b),
        BlockKind::Subsystem { blocks, .. } => find_deep(blocks, f),
        _ => None,
    })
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
    let dut = rig.board.blocks[1].id.as_str();
    let flash = match t.board.as_str() {
        "desktop" => format!("make -C board && board/{} --serial DEVICE", crate::codegen::c_name(&rig.board)),
        "raspberry_pi_4" => "copy `board/` to the Pi and build it there (see board/README.md)".into(),
        "esp32_devkitc" => "idf.py -C board build && idf.py -C board -p PORT flash".into(),
        "raspberry_pi_pico" => "cmake -S board -B board/build && cmake --build board/build, then copy the .uf2 file to the Pico".into(),
        _ => "cmake -S board -B board/build && cmake --build board/build --target flash".into(),
    };
    let mut s = format!(
        "# Test bench for `{dut}` of {}\n\nGenerated by Numera (`numera hil`). The subsystem `{dut}` runs on the board ({}); the rest of the model runs\nin real time on this computer and talks to the board over its serial port at {} bit/s, one line each way every {} s.\n\n",
        rig.expected.name.trim_end_matches("_expected"),
        t.board,
        t.serial_baud,
        rig.board.dt
    );
    s += &format!("- To the board, in this order: {}.\n- From the board, in this order: {}.\n", rig.inputs.join(", "), rig.outputs.join(", "));
    for n in &rig.notes {
        s += &format!("- Note: {n}.\n");
    }
    s += &format!(
        "\n## Steps\n\n1. Build and flash the board: `{flash}`.\n2. Build the bench: `make -C bench` (or CMake, see bench/README.md).\n3. Run it against the board's serial port, and log what happens:\n\n   ```bash\n   bench/{bench} --serial /dev/cu.usbmodem… --duration 10 --log run.csv\n   ```\n\n   (`/dev/ttyACM0` on Linux, `COM3` on Windows.)\n4. Compare with what the model expects: `numera sim expected.nsim --csv expected.csv`. The expected model\n   has a unit delay on each signal of the link, as the two clocks are not in step; the board's numbers\n   travel with 7 digits.\n\nThe three models are here to read and to change: `board.nsim` is the device under test between the two ends of\nthe link, `bench.nsim` the rest, `expected.nsim` the whole model with the link's delays.\n"
    );
    s
}
