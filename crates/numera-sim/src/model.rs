//! The block-diagram model, stored as `.nsim`.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};

fn is_zero_u8(v: &u8) -> bool {
    *v == 0
}

fn zero_vals() -> Vals {
    Vals::One(0.0)
}

fn one() -> f64 {
    1.0
}
fn hundred() -> f64 {
    100.0
}
fn default_dt() -> f64 {
    0.001
}
fn default_solver() -> Solver {
    Solver::Rk4
}
/// How a [`BlockKind::Led`] shows its input.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum LedStyle {
    #[default]
    Onoff,
    Levels,
}

fn two() -> usize {
    2
}
fn heat_nodes() -> usize {
    11
}

/// What is given at an end of a [`BlockKind::Heat1d`] rod: its temperature, or the heat flux
/// into the rod (W/m²).
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum HeatBc {
    #[default]
    Temperature,
    Flux,
}
fn pwm_frequency() -> f64 {
    20_000.0
}
fn one_input() -> usize {
    1
}
fn half() -> f64 {
    0.5
}
fn default_in() -> Vec<String> {
    vec!["u".into()]
}
fn default_out() -> Vec<String> {
    vec!["y".into()]
}
fn minus_one() -> f64 {
    -1.0
}

/// A parameter that is a number or a vector (one value per element of a vector signal; a
/// single number applies to every element).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(untagged)]
pub enum Vals {
    One(f64),
    Many(Vec<f64>),
}

impl Default for Vals {
    fn default() -> Self {
        Vals::One(0.0)
    }
}

impl From<f64> for Vals {
    fn from(v: f64) -> Self {
        Vals::One(v)
    }
}

impl Vals {
    pub fn as_slice(&self) -> &[f64] {
        match self {
            Vals::One(v) => std::slice::from_ref(v),
            Vals::Many(v) => v,
        }
    }
    pub fn len(&self) -> usize {
        self.as_slice().len()
    }
    pub fn is_empty(&self) -> bool {
        self.as_slice().is_empty()
    }
    /// Element k, with a single value applying to every element.
    pub fn get(&self, k: usize) -> f64 {
        let s = self.as_slice();
        if s.len() == 1 { s[0] } else { s[k] }
    }
}

/// A matrix parameter: a number, a vector or a list of rows. How a plain vector is read
/// (as a row or a column) depends on the parameter.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(untagged)]
pub enum MatParam {
    One(f64),
    Vector(Vec<f64>),
    Rows(Vec<Vec<f64>>),
}

impl Default for MatParam {
    fn default() -> Self {
        MatParam::One(0.0)
    }
}

impl MatParam {
    /// Rows of the matrix; a plain vector is a column if `vector_is_column`, else a row.
    pub fn rows(&self, vector_is_column: bool) -> Vec<Vec<f64>> {
        match self {
            MatParam::One(v) => vec![vec![*v]],
            MatParam::Vector(v) if vector_is_column => v.iter().map(|x| vec![*x]).collect(),
            MatParam::Vector(v) => vec![v.clone()],
            MatParam::Rows(r) => r.clone(),
        }
    }
}

/// Interpolation of a lookup table between its breakpoints.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Interp {
    #[default]
    Linear,
    /// The table value of the nearest breakpoint.
    Nearest,
    /// The table value of the breakpoint at or below the input (a staircase).
    Previous,
}

/// Fixed-point C for a subsystem: signed words of `word` bits, formats from the simulated ranges
/// widened by `margin`; `signals` overrides the word or the fraction bits of single signals (by
/// their name in the subsystem, `inner/block` in a nested one).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct FixedPoint {
    #[serde(default = "sixteen")]
    pub word: u32,
    #[serde(default = "margin", skip_serializing_if = "is_margin")]
    pub margin: f64,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub signals: std::collections::BTreeMap<String, SignalFormat>,
}

/// The format of one signal in fixed point: its word, and its fraction bits if not from its range.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SignalFormat {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub word: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frac: Option<i32>,
}

fn sixteen() -> u32 {
    16
}
fn margin() -> f64 {
    1.25
}
fn is_margin(m: &f64) -> bool {
    *m == 1.25
}

/// What a lookup table outputs outside its breakpoints.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Extrap {
    /// Hold the first or last table value.
    #[default]
    Clip,
    /// Continue the first or last segment (linear interpolation only).
    Linear,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MinMaxFn {
    #[default]
    Min,
    Max,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum RelOp {
    #[serde(rename = "<")]
    Lt,
    #[serde(rename = "<=")]
    Le,
    #[serde(rename = ">")]
    Gt,
    #[serde(rename = ">=")]
    Ge,
    #[serde(rename = "==")]
    Eq,
    #[serde(rename = "!=", alias = "~=")]
    Ne,
}

impl RelOp {
    pub fn eval(self, a: f64, b: f64) -> bool {
        match self {
            RelOp::Lt => a < b,
            RelOp::Le => a <= b,
            RelOp::Gt => a > b,
            RelOp::Ge => a >= b,
            RelOp::Eq => a == b,
            RelOp::Ne => a != b,
        }
    }
    pub fn c_op(self) -> &'static str {
        match self {
            RelOp::Lt => "<",
            RelOp::Le => "<=",
            RelOp::Gt => ">",
            RelOp::Ge => ">=",
            RelOp::Eq => "==",
            RelOp::Ne => "!=",
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum LogicOp {
    And,
    Or,
    Xor,
    Not,
    Nand,
    Nor,
}

impl LogicOp {
    /// Result for the inputs' truth values (nonzero is true).
    pub fn eval(self, ins: impl Iterator<Item = bool>) -> bool {
        let (mut n, mut t) = (0, 0);
        for b in ins {
            n += 1;
            t += b as usize;
        }
        match self {
            LogicOp::And => t == n,
            LogicOp::Or => t > 0,
            LogicOp::Xor => t % 2 == 1,
            LogicOp::Not => t == 0,
            LogicOp::Nand => t != n,
            LogicOp::Nor => t == 0,
        }
    }
}

/// Integration method.
///
/// * `euler`, `rk4`, `ros2` — fixed step `dt`; these are the methods the C code generator
///   supports. ROS2 is linearly implicit and L-stable, for stiff models (physical networks)
///   in real time and on a board.
/// * `dopri45` (alias `ode45`) — adaptive Dormand–Prince 4(5) with error control.
/// * `rosenbrock` (alias `ode23s`) — adaptive, linearly implicit Rosenbrock 2(3) method
///   (Shampine–Reichelt) for stiff systems at loose tolerances.
/// * `rodas4` (alias `rodas`) — adaptive 4th-order Rosenbrock method (Hairer–Wanner) for stiff
///   systems at tight tolerances.
///
/// The adaptive methods locate zero crossings of discontinuous blocks and land exactly on
/// discrete sample hits.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Solver {
    Euler,
    Rk4,
    #[serde(alias = "ode45")]
    Dopri45,
    #[serde(alias = "ode23s")]
    Rosenbrock,
    #[serde(alias = "rodas")]
    Rodas4,
    /// ROS2 (Verwer et al.): a fixed-step, L-stable, 2nd-order Rosenbrock method, for stiff
    /// models (physical networks with switches, small inductances) in real time.
    Ros2,
}

impl Solver {
    pub fn is_fixed_step(self) -> bool {
        matches!(self, Solver::Euler | Solver::Rk4 | Solver::Ros2)
    }
    /// Solvers the generated C code has.
    pub fn has_c(self) -> bool {
        self.is_fixed_step()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Model {
    pub name: String,
    /// Fixed-step solvers: the step size (and the firmware sample time).
    /// Adaptive solvers: the output interval. Also the default sample time of discrete blocks.
    #[serde(default = "default_dt")]
    pub dt: f64,
    pub t_end: f64,
    #[serde(default = "default_solver")]
    pub solver: Solver,
    /// Relative tolerance of the adaptive solvers (default 1e-6).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rtol: Option<f64>,
    /// Absolute tolerance of the adaptive solvers (default 1e-8).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub atol: Option<f64>,
    /// Largest step of the adaptive solvers (default t_end / 50; with zero crossings, also at
    /// most 1/8 of the period of every sine source).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_step: Option<f64>,
    /// Adaptive solvers: record at these times (increasing, from 0 to `t_end`) instead of every
    /// `dt`, events still included; for log-spaced output over many decades.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub output_times: Vec<f64>,
    /// Numera code run before the model's parameters are evaluated (like a preload
    /// callback): it typically defines the workspace variables that parameters refer to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub init: Option<String>,
    /// The board that firmware is generated for (see [`crate::firmware`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<Target>,
    /// Linearization points (analysis points) on signals, used by `linearize` when no
    /// inputs and outputs are given; the editor marks them on the wires.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub linearization: Vec<LinPoint>,
    /// Bus types by name: the elements of a bus, in order (see [`BusTypeElem`]). A block's
    /// `bus_type` names one.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub bus_types: BTreeMap<String, Vec<BusTypeElem>>,
    pub blocks: Vec<Block>,
    /// `["source", "target:port"]`; ports are 1-based and default to 1. A subsystem with
    /// several outputs is a source as `"sub:2"`. A third element is editor data (the wire's
    /// route and label, `{"points": [[x, y], …], "label": "…"}`) and is ignored here.
    #[serde(deserialize_with = "wires")]
    pub connections: Vec<(String, String)>,
    /// Physical links between component ports, `["R1.n", "C1.p"]` (undirected); a third
    /// element is editor data, as on connections.
    #[serde(default, deserialize_with = "wires", skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<(String, String)>,
    /// Physical networks start in a steady state (all their state derivatives zero) instead
    /// of at their start values.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub steady_start: bool,
    /// Signals of physical components and probes (`W`, `iL:1`) by the network output that
    /// carries them after lowering (made before simulation, never in a file).
    #[serde(skip)]
    pub signal_alias: BTreeMap<String, String>,
    /// The dashboard of the model (its controls, dials and their places), as the editor
    /// writes it; the simulator keeps it but does not read it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dashboard: Option<serde_json::Value>,
}

/// Reads connections written as `[source, target]` or `[source, target, {editor data}]`.
fn wires<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<(String, String)>, D::Error> {
    use serde::de::Error;
    let raw = Vec::<Vec<serde_json::Value>>::deserialize(d)?;
    raw.into_iter()
        .map(|w| match w.as_slice() {
            [serde_json::Value::String(s), serde_json::Value::String(t)] | [serde_json::Value::String(s), serde_json::Value::String(t), serde_json::Value::Object(_)] => Ok((s.clone(), t.clone())),
            _ => Err(D::Error::custom(format!("a connection is [\"source\", \"target\"] (with an optional third element of editor data), not {}", serde_json::Value::Array(w)))),
        })
        .collect()
}

/// A linearization point on a signal: `signal` is a block output, `"id"` or `"id:port"`
/// (blocks inside subsystems as `"sub__id"`).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct LinPoint {
    pub signal: String,
    #[serde(rename = "type")]
    pub kind: LinKind,
}

/// What a linearization point does.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum LinKind {
    /// An input added to the signal.
    Input,
    /// An output: the signal is measured.
    Output,
    /// An input that replaces the signal (the loop is opened here).
    OpenInput,
    /// An output, with the loop opened after it: what reads the signal sees nothing.
    OpenOutput,
    /// The loop transfer at this point: the loop is opened, the input enters after the
    /// opening and the output is measured before it, with the sign for negative feedback
    /// (so `margin` applies directly).
    Loop,
}

/// Number format of the model's signals on the target.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Precision {
    /// Same results as the simulator; emulated in software on a Cortex-M4.
    #[default]
    Double,
    /// Fast on a Cortex-M4F.
    Single,
}

fn default_bitrate() -> u32 {
    500_000
}

fn default_baud() -> u32 {
    115_200
}

fn default_i2c_speed() -> u32 {
    400_000
}

fn spi_frequency() -> f64 {
    1e6
}

fn default_counts() -> f64 {
    2048.0
}

/// Firmware settings of a model.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Target {
    /// Board name, see [`crate::firmware::boards`].
    pub board: String,
    #[serde(default)]
    pub precision: Precision,
    /// CAN bit rate in bit/s.
    #[serde(default = "default_bitrate")]
    pub can_bitrate: u32,
    /// CAN pins as `"RX/TX"` (default: the board's first pair).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub can_pins: Option<String>,
    /// Connect the CAN controller to itself: for tests without a bus.
    #[serde(default)]
    pub can_loopback: bool,
    /// CAN FD: messages of up to 64 bytes, sent with the data phase at `can_data_bitrate`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub can_fd: bool,
    /// Bit rate of the data phase of CAN FD frames in bit/s (default 2000000).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub can_data_bitrate: Option<u32>,
    /// Speed of the serial port in bit/s.
    #[serde(default = "default_baud")]
    pub serial_baud: u32,
    /// Serial pins as `"RX/TX"` (default: the board's first pair).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub serial_pins: Option<String>,
    /// Let Numera change parameters and show signals over the serial port while the program runs.
    #[serde(default)]
    pub tuning: bool,
    /// The pins of live tuning's own serial port, `"RX/TX"`, when serial blocks use the other one
    /// (default: the board's first pair, usually the one on its USB cable). Without serial
    /// blocks live tuning uses this port, or else `serial_pins`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tuning_pins: Option<String>,
    /// Speed of live tuning's serial port in bit/s (default: `serial_baud`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tuning_baud: Option<u32>,
    /// Clock of the I²C bus in bit/s: 100000 or 400000.
    #[serde(default = "default_i2c_speed")]
    pub i2c_speed: u32,
    /// I²C pins as `"SCL/SDA"` (default: the board's first pair).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub i2c_pins: Option<String>,
    /// SPI pins as `"SCK/MISO/MOSI"` (default: the board's first set).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spi_pins: Option<String>,
}

/// What an encoder's index pulse does. In simulation the pulse comes where the simulated angle
/// passes a whole turn (0, ±2π, ...).
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum IndexMode {
    /// The angle starts again at 0 on every index pulse.
    #[default]
    Reset,
    /// The angle starts again at 0 on the first index pulse only (homing).
    First,
    /// The angle goes on; the angle at the last index pulse is the `at_index` output.
    Latch,
}

fn is_default<T: Default + PartialEq>(v: &T) -> bool {
    *v == T::default()
}

/// Resistor of a digital input pin.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Pull {
    #[default]
    None,
    Up,
    Down,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ByteOrder {
    /// Intel; `start` is the least significant bit.
    #[default]
    Little,
    /// Motorola; `start` is the most significant bit, numbered as in DBC files.
    Big,
}

/// A signal in a CAN message: value = raw · `scale` + `offset`.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct CanSignal {
    pub name: String,
    pub start: u32,
    pub length: u32,
    #[serde(default)]
    pub order: ByteOrder,
    #[serde(default)]
    pub signed: bool,
    #[serde(default = "one")]
    pub scale: f64,
    #[serde(default)]
    pub offset: f64,
    /// Value before the first message, and in simulation.
    #[serde(default)]
    pub value: f64,
}

/// A number in a line of text on the serial port.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct SerialSignal {
    pub name: String,
    /// Value before the first line, and in simulation (for received numbers).
    #[serde(default)]
    pub value: f64,
}

/// One element of a bus type: a signal of `width` elements of data type `type`, or a nested
/// bus of type `bus`.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct BusTypeElem {
    pub name: String,
    #[serde(default = "one_usize", skip_serializing_if = "is_one_usize")]
    pub width: usize,
    /// A nested bus: the name of its type (then `width` and `type` do not apply).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bus: Option<String>,
    #[serde(rename = "type", default, skip_serializing_if = "DataType::is_double")]
    pub dtype: DataType,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

fn one_usize() -> usize {
    1
}
fn is_one_usize(n: &usize) -> bool {
    *n == 1
}

/// The data type of a bus element. Signals are numbers (`double`) everywhere; where a bus of a
/// type is made, each element is converted to its type: `single` rounds to the nearest
/// single-precision number, `boolean` is 1 for any value other than 0, the integer types
/// round toward zero and saturate at their range (NaN becomes 0). Nonvirtual buses carry the
/// types into the generated C structs.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DataType {
    #[default]
    Double,
    Single,
    Boolean,
    Int8,
    Uint8,
    Int16,
    Uint16,
    Int32,
    Uint32,
}

impl DataType {
    pub fn is_double(&self) -> bool {
        *self == DataType::Double
    }
    /// The range of an integer type.
    pub fn int_range(self) -> Option<(f64, f64)> {
        Some(match self {
            DataType::Int8 => (i8::MIN as f64, i8::MAX as f64),
            DataType::Uint8 => (0.0, u8::MAX as f64),
            DataType::Int16 => (i16::MIN as f64, i16::MAX as f64),
            DataType::Uint16 => (0.0, u16::MAX as f64),
            DataType::Int32 => (i32::MIN as f64, i32::MAX as f64),
            DataType::Uint32 => (0.0, u32::MAX as f64),
            _ => return None,
        })
    }
    /// A value converted to this type (as a number).
    pub fn cast(self, v: f64) -> f64 {
        match self {
            DataType::Double => v,
            DataType::Single => v as f32 as f64,
            DataType::Boolean => (v != 0.0) as u8 as f64,
            _ => {
                let (lo, hi) = self.int_range().unwrap();
                // + 0.0: no negative zero
                if v.is_nan() { 0.0 } else { v.trunc().clamp(lo, hi) + 0.0 }
            }
        }
    }
    /// The C type of a struct field.
    pub fn c_type(self) -> &'static str {
        match self {
            DataType::Double => "real_t",
            DataType::Single => "float",
            DataType::Boolean => "unsigned char",
            DataType::Int8 => "int8_t",
            DataType::Uint8 => "uint8_t",
            DataType::Int16 => "int16_t",
            DataType::Uint16 => "uint16_t",
            DataType::Int32 => "int32_t",
            DataType::Uint32 => "uint32_t",
        }
    }
    /// A C expression of `e` converted to this type (still a number), as [`DataType::cast`].
    pub fn c_cast(self, e: &str) -> String {
        match self {
            DataType::Double => e.to_string(),
            DataType::Single => format!("(real_t)(float)({e})"),
            DataType::Boolean => format!("(({e}) != 0.0{} ? 1.0 : 0.0)", crate::codegen::fl()),
            _ => {
                let (lo, hi) = self.int_range().unwrap();
                format!("nm_to_int({}, {lo:.1}, {hi:.1})", if crate::codegen::in_float() { format!("(double)({e})") } else { e.to_string() })
            }
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Block {
    pub id: String,
    /// Position in the graphical editor (ignored by the simulator).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pos: Option<[f64; 2]>,
    /// Width and height in the graphical editor, if not automatic (ignored by the simulator).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<[f64; 2]>,
    /// `"circle"` draws a sum, gain or product block round in the editor (ignored by the simulator).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shape: Option<String>,
    /// `"top"` puts a round block's second input on its top instead of its bottom (editor only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub second_in: Option<String>,
    /// Quarter turns of the ports in the editor, in degrees: 90, 180 or 270 (editor only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotation: Option<i32>,
    #[serde(flatten)]
    pub kind: BlockKind,
    /// The bus type (a name in the model's `bus_types`) of the bus this block makes or passes
    /// on: a bus creator makes a bus of that type, a top-level inport receives one, and the
    /// inports and outports of a subsystem (and top-level outports) check that their bus is
    /// of that type.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bus_type: Option<String>,
    /// Set by [`flatten`] on the blocks of a conditional subsystem: the id of the hidden
    /// [`BlockKind::Condition`] block that decides when they execute (never in a file).
    #[serde(skip)]
    pub cond: Option<String>,
    /// The offset of a discrete block's sample hits: it runs at `ts_offset + k·ts`, k = 0, 1, …
    /// (0 ≤ `ts_offset` < ts; before its first hit its outputs are their initial values).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ts_offset: Option<f64>,
    /// The unit of the block's output (`"V"`, `"m/s"`, `"°C"`), or one per output port
    /// (`["V", "A"]`, `""` for none): checked along the connections (see [`crate::units`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<UnitSpec>,
}

/// The `unit` of a block: one for its (first) output, or one per output port.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(untagged)]
pub enum UnitSpec {
    One(String),
    Each(Vec<String>),
}

impl UnitSpec {
    /// The unit text of output `port` (1-based), if it has one.
    pub fn of(&self, port: usize) -> Option<&str> {
        let u = match self {
            UnitSpec::One(u) => (port == 1).then_some(u.as_str()),
            UnitSpec::Each(v) => v.get(port.wrapping_sub(1)).map(String::as_str),
        };
        u.map(str::trim).filter(|u| !u.is_empty())
    }
}

impl Block {
    pub fn new(id: &str, kind: BlockKind) -> Block {
        Block { id: id.to_string(), pos: None, size: None, shape: None, second_in: None, rotation: None, kind, bus_type: None, cond: None, ts_offset: None, unit: None }
    }
}

/// What makes a subsystem conditional, and which control ports it gets (after its data
/// inputs, in this order).
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Control {
    /// Executes while its enable input is > 0 (one control port).
    Enabled,
    /// Executes once at each trigger event of its trigger input (one control port).
    Triggered,
    /// Executes at a trigger event while the enable input is > 0 (enable, then trigger).
    EnabledTriggered,
    /// An if-action or switch-case-action subsystem: executes while its action input (an
    /// output of an `if` or `switch_case` block) is 1.
    Action,
}

impl Control {
    pub fn has_enable(self) -> bool {
        matches!(self, Control::Enabled | Control::EnabledTriggered | Control::Action)
    }
    pub fn has_trigger(self) -> bool {
        matches!(self, Control::Triggered | Control::EnabledTriggered)
    }
    /// Number of control ports.
    pub fn n_ports(self) -> usize {
        self.has_enable() as usize + self.has_trigger() as usize
    }
}

/// The events of a trigger input: zero crossings in a direction, or (function call) every
/// change of its value, such as the count of a chart's output event.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TriggerKind {
    #[default]
    Rising,
    Falling,
    Either,
    FunctionCall,
}

impl TriggerKind {
    pub fn edge(self) -> Option<Reset> {
        match self {
            TriggerKind::Rising => Some(Reset::Rising),
            TriggerKind::Falling => Some(Reset::Falling),
            TriggerKind::Either => Some(Reset::Either),
            TriggerKind::FunctionCall => None,
        }
    }
}

fn yes() -> bool {
    true
}
fn is_true(b: &bool) -> bool {
    *b
}
fn is_false(b: &bool) -> bool {
    !*b
}

/// An event of a chart.
///
/// * `input` (default): an input port. The event is present at a chart execution when the
///   port's signal crossed zero in the `trigger` direction since the previous execution; with
///   the trigger `count` the port counts events (an output event of another chart) and each
///   increase is one event.
/// * `local`: sent by the chart's own actions with `send(name)` and broadcast to all its
///   active states.
/// * `output`: sent with `send(name)`; an output port that counts the events sent, to wire
///   to a `count` input event of another chart.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ChartEvent {
    pub name: String,
    #[serde(default = "rising_trigger", skip_serializing_if = "is_rising_trigger")]
    pub trigger: ChartTrigger,
    #[serde(default, skip_serializing_if = "is_input_scope")]
    pub scope: EventScope,
}

/// How an input event is detected.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ChartTrigger {
    Rising,
    Falling,
    Either,
    /// The input counts events: each increase by one is one event.
    Count,
}

impl ChartTrigger {
    /// The zero-crossing direction of an edge trigger.
    pub fn edge(self) -> Option<Reset> {
        match self {
            ChartTrigger::Rising => Some(Reset::Rising),
            ChartTrigger::Falling => Some(Reset::Falling),
            ChartTrigger::Either => Some(Reset::Either),
            ChartTrigger::Count => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum EventScope {
    #[default]
    Input,
    Local,
    Output,
}

fn rising_trigger() -> ChartTrigger {
    ChartTrigger::Rising
}
fn is_rising_trigger(t: &ChartTrigger) -> bool {
    *t == ChartTrigger::Rising
}
fn is_input_scope(s: &EventScope) -> bool {
    *s == EventScope::Input
}

/// History junction of a state with substates: entering the state again resumes the
/// substate that was active when it was left (`shallow`), or the whole active configuration
/// below it (`deep`), instead of the default substates.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum History {
    Shallow,
    Deep,
}

/// A state of a chart, with its actions (Numera code).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
pub struct ChartState {
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub entry: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub during: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub exit: String,
    /// The state this one is a substate of (none: a top-level state).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// The substates are parallel (AND) states, all active together, executed in the order
    /// they are listed; otherwise exactly one substate is active.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub parallel: bool,
    /// The substate entered by default (default: the first one listed).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub initial: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub history: Option<History>,
    /// Position in the chart editor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pos: Option<[f64; 2]>,
    /// Size in the chart editor (states with substates).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<[f64; 2]>,
    /// A flow chart run after the state's `during` action each time it runs (or after its
    /// `entry` or `exit` action: [`ChartFlow::when`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flow: Option<ChartFlow>,
}

/// When a state's flow runs: after its `entry`, `during` (the default) or `exit` action.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum FlowWhen {
    Entry,
    #[default]
    During,
    Exit,
}

impl FlowWhen {
    fn is_during(&self) -> bool {
        *self == FlowWhen::During
    }
}

/// A flow chart inside a state: junctions and the segments between them. It starts at the
/// `start` junction (default: the first one); at each junction the first segment whose
/// `guard` holds is taken and its `action` runs; it ends at a junction where no segment is
/// taken. Unlike a graphical function its actions change the chart's outputs and variables
/// and send events, as the state's own actions do.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
pub struct ChartFlow {
    #[serde(default)]
    pub junctions: Vec<ChartJunction>,
    #[serde(default)]
    pub transitions: Vec<Transition>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<String>,
    /// After which action of the state it runs (default: `during`).
    #[serde(default, skip_serializing_if = "FlowWhen::is_during")]
    pub when: FlowWhen,
}

/// A transition of a chart. It is taken when its source state is active, its `event` (if
/// any) is present (for the `count`-th time, if given), its source state has been active for
/// `after` seconds (if given), and its `guard` (if any) is true; `every` makes it fire
/// periodically while the state stays active.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
pub struct Transition {
    pub from: String,
    pub to: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guard: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<f64>,
    /// Enabled only while its state has been active for less than this many seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub every: Option<f64>,
    /// With an `event`: taken only from the `count`-th time the event comes while its state
    /// is active (counted from when the state was entered), `after(n, E)`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<String>,
}

/// A connective (condition) junction of a chart: a point where transitions meet and branch.
/// A transition from a state may lead to a junction; the segments leaving the junction are
/// tried in the order they are listed (each with its own `guard` and `action`), and the
/// whole path from the state to the next state is taken only when every segment on it is
/// enabled (see [`crate::chart`]).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
pub struct ChartJunction {
    pub name: String,
    /// Position in the chart editor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pos: Option<[f64; 2]>,
}

/// A graphical function of a chart: a flow graph of junctions and transitions that computes
/// `outputs` from `inputs` (scalars, or vectors with a width in `sizes`), and reads the
/// chart's inputs, outputs, variables and parameters and the time `t`. It starts at the `start` junction (default: the first
/// one); at each junction the first segment whose `guard` holds is taken and its `action`
/// runs; the function returns at a junction where no segment is taken. Actions and guards of
/// the chart call it as `y = name(a, b)` (or `[y, z] = name(a, b)`).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
pub struct ChartFunction {
    pub name: String,
    #[serde(default)]
    pub inputs: Vec<String>,
    #[serde(default)]
    pub outputs: Vec<String>,
    /// Widths of the vector inputs and outputs, by name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub sizes: BTreeMap<String, usize>,
    #[serde(default)]
    pub junctions: Vec<ChartJunction>,
    #[serde(default)]
    pub transitions: Vec<Transition>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<String>,
    /// Position and size of its box in the chart editor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pos: Option<[f64; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<[f64; 2]>,
}

/// Distribution of a `random_number` block.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Distribution {
    /// Gaussian with `mean` and `variance`.
    #[default]
    Normal,
    /// Uniform between `min` and `max`.
    Uniform,
}

/// Which zero crossings of an integrator's reset input reset its state.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Reset {
    Rising,
    Falling,
    Either,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum BlockKind {
    // sources
    /// A number or a vector.
    Constant { value: Vals },
    Step { #[serde(default)] time: f64, #[serde(default)] before: f64, #[serde(default = "one")] after: f64 },
    Sine { #[serde(default = "one")] amplitude: f64, #[serde(default = "one")] frequency: f64, #[serde(default)] phase: f64, #[serde(default)] bias: f64 },
    Ramp { #[serde(default = "one")] slope: f64, #[serde(default)] start: f64 },
    /// Rectangular pulses: `amplitude` for `duty`·`period` at the start of every period after
    /// `delay`, else 0.
    Pulse {
        #[serde(default = "one")]
        amplitude: f64,
        #[serde(default = "one")]
        period: f64,
        /// Fraction of the period that the pulse is high (0..1).
        #[serde(default = "half")]
        duty: f64,
        #[serde(default)]
        delay: f64,
    },
    /// External input. In simulation it holds `value` (a number or a vector, which also sets
    /// the width); in firmware it is `model_U.<id>`. Inside a subsystem it is the subsystem's
    /// next input port.
    Inport { #[serde(default)] value: Vals },
    /// A new random number every `ts` (default: the model's `dt`), held in between. The
    /// sequence depends only on `seed`, so a run can be repeated exactly.
    RandomNumber {
        #[serde(default)]
        distribution: Distribution,
        #[serde(default)]
        mean: f64,
        #[serde(default = "one")]
        variance: f64,
        #[serde(default = "minus_one")]
        min: f64,
        #[serde(default = "one")]
        max: f64,
        #[serde(default)]
        seed: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ts: Option<f64>,
    },
    /// A signal drawn as points (`time`, `values`), joined by straight lines (`interp`
    /// "linear") or held (`interp` "previous"); a time written twice makes a jump. `values`
    /// is a vector for one signal or one row per signal (a vector output).
    SignalBuilder {
        time: Vec<f64>,
        values: MatParam,
        #[serde(default)]
        interp: Interp,
        #[serde(default)]
        extrap: Extrap,
    },
    // math; element-wise on vector signals, a scalar input applying to every element
    /// Element-wise gain: a number or one gain per element.
    Gain { k: Vals },
    Sum { signs: String },
    Product,
    Abs,
    Sign,
    /// With one input, the smallest (largest) element; with several, element-wise.
    MinMax {
        #[serde(default)]
        function: MinMaxFn,
        #[serde(default = "one_input")]
        inputs: usize,
    },
    /// 1 if `input1 <op> input2`, else 0.
    Relational { op: RelOp },
    /// Inputs are true when nonzero; the output is 1 or 0. `not` has one input.
    Logic {
        op: LogicOp,
        #[serde(default = "two")]
        inputs: usize,
    },
    /// Concatenates its inputs into one vector.
    Mux {
        #[serde(default = "two")]
        inputs: usize,
    },
    /// Splits a vector into `outputs` equal parts (ports `demux:1`, `demux:2`, …).
    Demux {
        #[serde(default = "two")]
        outputs: usize,
    },
    // lookup tables
    /// y = table(u), interpolated between strictly increasing breakpoints.
    Lookup1d {
        breakpoints: Vec<f64>,
        table: Vec<f64>,
        #[serde(default)]
        interp: Interp,
        #[serde(default)]
        extrap: Extrap,
    },
    /// y = table(u1, u2): rows follow `row_breakpoints` (input 1), columns `col_breakpoints`
    /// (input 2).
    Lookup2d {
        row_breakpoints: Vec<f64>,
        col_breakpoints: Vec<f64>,
        table: Vec<Vec<f64>>,
        #[serde(default)]
        interp: Interp,
        #[serde(default)]
        extrap: Extrap,
    },
    // discontinuities (zero-crossing aware with the adaptive solvers)
    Saturation { lower: f64, upper: f64 },
    /// Output input 1 if input 2 >= threshold, else input 3.
    Switch { #[serde(default)] threshold: f64 },
    /// Input 1 picks one of the `inputs` data inputs that follow it: the nearest whole
    /// number, held to 1 … `inputs`.
    MultiportSwitch { #[serde(default = "two")] inputs: usize },
    /// Hysteresis: switches on when the input reaches `on_point`, off when it falls to `off_point`.
    Relay {
        #[serde(default)]
        on_point: f64,
        #[serde(default)]
        off_point: f64,
        #[serde(default = "one")]
        on_value: f64,
        #[serde(default)]
        off_value: f64,
    },
    /// 0 between `start` and `end`; outside, the input minus the nearer limit.
    DeadZone { start: f64, end: f64 },
    /// Rounds the input to a multiple of `interval`.
    Quantizer { interval: f64 },
    /// Play (mechanical backlash) of total `width`: the output follows the input only once
    /// the input has moved by more than `width`/2 from it. The output position is updated at
    /// every major time step.
    Backlash {
        width: f64,
        #[serde(default)]
        x0: Vals,
    },
    // data
    /// Plays back data: each row is `[t, u1, u2, …]` (times strictly increasing); the output
    /// is the vector `[u1, u2, …]` interpolated at the simulation time. In a model file
    /// `data` is usually the name of a workspace variable (a matrix or a table).
    FromWorkspace {
        data: Vec<Vec<f64>>,
        #[serde(default)]
        interp: Interp,
        #[serde(default)]
        extrap: Extrap,
    },
    /// Like `from_workspace`, with the rows read from a CSV file (first column the time; a
    /// header line is allowed). A relative path is relative to the model file.
    FromFile {
        file: String,
        #[serde(default)]
        interp: Interp,
        #[serde(default)]
        extrap: Extrap,
        /// Filled in when the model is prepared (not written to model files).
        #[serde(default, skip_serializing)]
        data: Vec<Vec<f64>>,
    },
    // user code
    /// A block written in Numera: `code` computes the `outputs` from the `inputs` (variables
    /// of those names), the `params` and the simulation time `t`. Without `ts` it is
    /// evaluated whenever the block's output is needed and must be a pure function; with a
    /// sample time `ts` it runs once per sample and its `state` variables keep their values
    /// from one sample to the next.
    Script {
        #[serde(default = "default_in")]
        inputs: Vec<String>,
        #[serde(default = "default_out")]
        outputs: Vec<String>,
        code: String,
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        params: BTreeMap<String, Vals>,
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        state: BTreeMap<String, Vals>,
        /// Width of each output (default 1).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        output_widths: Vec<usize>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ts: Option<f64>,
    },
    /// A truth table (see [`crate::truth_table`]): `conditions` of the inputs, `decisions`
    /// (one column of T / F / - per decision, with the actions it runs) and `actions` that
    /// set the outputs. Executed at its sample time `ts` (default `dt`) as a chart.
    TruthTable {
        #[serde(default)]
        inputs: Vec<String>,
        #[serde(default)]
        outputs: Vec<String>,
        conditions: Vec<String>,
        #[serde(default)]
        actions: Vec<String>,
        decisions: Vec<crate::truth_table::Decision>,
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        params: BTreeMap<String, f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ts: Option<f64>,
    },
    /// A state transition table (see [`crate::state_table`]): a state per row with its
    /// `entry`, `during` and `exit` actions, and the `transitions` that leave it (a condition,
    /// `after` or `every`, an event, an action and the next state), tried in order. It starts
    /// in the first state; executed at its sample time `ts` (default `dt`) as a chart. Its
    /// `events` are a chart's: input events are ports after the data inputs, output events
    /// ports after the outputs, local ones sent with `send(name)`.
    StateTable {
        #[serde(default)]
        inputs: Vec<String>,
        #[serde(default)]
        outputs: Vec<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        events: Vec<ChartEvent>,
        states: Vec<ChartState>,
        #[serde(default)]
        transitions: Vec<Transition>,
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        params: BTreeMap<String, f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ts: Option<f64>,
    },
    /// An FMU (FMI 2.0 or 3.0, see [`crate::fmu`]): its Real inputs and outputs are the
    /// block's ports. Co-Simulation steps the FMU at the sample time `ts` (default: its
    /// DefaultExperiment step size, else the model's `dt`); its outputs are those of its last
    /// step. Model Exchange gives its states to the model's solver. A relative path is
    /// relative to the model file.
    Fmu {
        file: String,
        /// `"cs"` (Co-Simulation), `"me"` (Model Exchange) or `"se"` (FMI 3 Scheduled
        /// Execution); default: the first of them the FMU has.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        interface: Option<String>,
        /// Values for the FMU's parameters (or other variables it lets be set), by name.
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        params: BTreeMap<String, f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ts: Option<f64>,
    },
    /// An event-based state machine (see [`crate::chart`]).
    Chart {
        /// Data inputs, by variable name (scalar unless `sizes` gives a width).
        #[serde(default)]
        inputs: Vec<String>,
        /// Outputs, by variable name (scalar unless `sizes` gives a width); they keep their
        /// value until an action sets them.
        #[serde(default)]
        outputs: Vec<String>,
        /// Widths of vector inputs and outputs, by name (the others are scalar).
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        sizes: BTreeMap<String, usize>,
        /// Input events: each adds an input port after the data inputs.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        events: Vec<ChartEvent>,
        /// Local variables with their initial values (a vector makes a vector variable).
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        variables: BTreeMap<String, Vals>,
        /// Constants (numbers or vectors).
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        params: BTreeMap<String, Vals>,
        states: Vec<ChartState>,
        /// Transitions between states and junctions.
        #[serde(default)]
        transitions: Vec<Transition>,
        /// Connective junctions (see [`ChartJunction`]).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        junctions: Vec<ChartJunction>,
        /// Graphical functions (see [`ChartFunction`]).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        functions: Vec<ChartFunction>,
        /// The state entered first (default: the first state).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        initial: Option<String>,
        /// Adds an output with the active state's number (1-based, in `states` order; with
        /// substates the innermost active one, taking the first of parallel states).
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        state_output: bool,
        /// The top-level states are parallel (AND) states.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        parallel: bool,
        /// Locate the triggers of the transitions exactly: the chart also executes at the
        /// instant an input event's signal crosses zero, a guard on the inputs becomes true or
        /// an `after` / `every` time is reached (the solver's zero-crossing detection).
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        exact: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ts: Option<f64>,
    },
    // continuous dynamics
    /// With `reset`, the integrator has three inputs: the derivative, a reset trigger and the
    /// value the state is set to when the trigger crosses zero in the given direction.
    ///
    /// `lower` and `upper` limit the state: at a limit it stops while the input pushes it
    /// further out (the editor's "limited integrator" is this block with limits).
    #[serde(alias = "limited_integrator")]
    Integrator {
        #[serde(default)]
        x0: Vals,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reset: Option<Reset>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lower: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        upper: Option<f64>,
    },
    /// du/dt, estimated from the input at the last time point: (u(t) − u(t₀)) / (t − t₀);
    /// 0 at the start. Linearized as s/(c·s + 1) when `c` is given.
    Derivative {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        c: Option<f64>,
    },
    TransferFn { num: Vec<f64>, den: Vec<f64> },
    /// x' = A x + B u, y = C x + D u. MIMO: B is n×m, C is p×n and D is p×m for an input
    /// vector of width m and an output of width p; a plain vector is a column for B and a
    /// row for C (single input, single output).
    StateSpace {
        #[serde(default)]
        a: Vec<Vec<f64>>,
        b: MatParam,
        c: MatParam,
        #[serde(default)]
        d: MatParam,
        #[serde(default)]
        x0: Vec<f64>,
    },
    /// 1-D heat conduction ρ·cp·∂T/∂t = ∂/∂x(k·∂T/∂x) + q on 0 ≤ x ≤ `length` ([`crate::heat`]):
    /// inputs the left and right boundary values (a temperature, or a heat flux into the rod,
    /// as `left` and `right` say) and, with `source`, q in W/m³; output the temperatures at the
    /// `nodes` (uniformly spaced) or at the `points`. `t0`: the initial temperature (one, or
    /// one per node).
    Heat1d {
        #[serde(default = "one")]
        length: f64,
        #[serde(default = "heat_nodes")]
        nodes: usize,
        #[serde(default = "one")]
        k: f64,
        #[serde(default = "one")]
        rho: f64,
        #[serde(default = "one")]
        cp: f64,
        #[serde(default)]
        left: HeatBc,
        #[serde(default)]
        right: HeatBc,
        #[serde(default)]
        t0: Vals,
        #[serde(default, skip_serializing_if = "is_false")]
        source: bool,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        points: Vec<f64>,
    },
    /// A pure time delay: y(t) = u(t - delay), `initial` before that.
    TransportDelay {
        delay: f64,
        #[serde(default)]
        initial: Vals,
    },
    /// A delay set by the second input: y(t) = u(t − d(t)), with d held between 0 (one step
    /// for fixed-step solvers) and `max_delay`; `initial` before the input has been seen.
    VariableDelay {
        #[serde(default = "one")]
        max_delay: f64,
        #[serde(default)]
        initial: Vals,
    },
    Pid { #[serde(default)] kp: f64, #[serde(default)] ki: f64, #[serde(default)] kd: f64, /// derivative filter coefficient
        #[serde(default = "hundred")] n: f64 },
    // discrete dynamics; `ts` is the sample time and defaults to the model's `dt`
    /// y[k] = x[k], x[k+1] = u[k].
    UnitDelay { #[serde(default)] x0: Vals, #[serde(default, skip_serializing_if = "Option::is_none")] ts: Option<f64> },
    /// Forward Euler: y[k] = x[k], x[k+1] = x[k] + k·ts·u[k].
    DiscreteIntegrator {
        #[serde(default = "one")]
        k: f64,
        #[serde(default)]
        x0: Vals,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ts: Option<f64>,
    },
    /// Limits the rate of change to `rising` (> 0) and `falling` (< 0) per second, sampled
    /// every `ts`: y[k] = y[k-1] + clamp(u[k] - y[k-1], falling·ts, rising·ts). Without `x0`
    /// the first sample passes the input through.
    RateLimiter {
        #[serde(default = "one")]
        rising: f64,
        #[serde(default = "minus_one")]
        falling: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        x0: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ts: Option<f64>,
    },
    /// Zero-order hold: samples its input every `ts` and holds it.
    Zoh { #[serde(default, skip_serializing_if = "Option::is_none")] ts: Option<f64> },
    /// num(z)/den(z), coefficients highest power of z first.
    DiscreteTf { num: Vec<f64>, den: Vec<f64>, #[serde(default, skip_serializing_if = "Option::is_none")] ts: Option<f64> },
    // hierarchy
    /// A nested diagram. Its `inport` blocks are its inputs and its `outport` blocks its
    /// outputs, numbered in the order they appear. Flattened when the model is compiled.
    ///
    /// With `control` it is a conditional subsystem (see [`Control`]): its control ports come
    /// after its data inputs. While it does not execute, its blocks keep their outputs and
    /// states (with `reset_states`, the states start again from their initial values each
    /// time it is enabled), and its outputs hold their last value, or with `reset_outputs`
    /// go to `initial_outputs` (one value per outport; also the value before it first runs).
    Subsystem {
        blocks: Vec<Block>,
        #[serde(default, deserialize_with = "wires")]
        connections: Vec<(String, String)>,
        /// Physical links inside the subsystem, as on a model. A [`BlockKind::ConnectionPort`]
        /// among its blocks is a physical port of the subsystem.
        #[serde(default, deserialize_with = "wires", skip_serializing_if = "Vec::is_empty")]
        links: Vec<(String, String)>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        control: Option<Control>,
        /// The events of the trigger input (triggered subsystems).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        trigger: Option<TriggerKind>,
        #[serde(default, skip_serializing_if = "is_false")]
        reset_states: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        reset_outputs: bool,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        initial_outputs: Vec<f64>,
        /// Run in integers in the generated C (`crate::firmware::fixed`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fixed_point: Option<FixedPoint>,
    },
    /// Internal (made by [`flatten`] for a conditional subsystem, never in a file): its
    /// inputs are the subsystem's control signals, its output is 1 while the subsystem
    /// executes. `outports` are the subsystem's outputs (flattened ids) with their initial
    /// values.
    #[serde(skip)]
    Condition {
        control: Control,
        trigger: TriggerKind,
        reset_states: bool,
        reset_outputs: bool,
        outports: Vec<(String, f64)>,
    },
    /// Picks one of its action outputs: the first `conditions` entry that is true (an
    /// expression of the inputs `u1`, `u2`, … such as `u1 > 0 && u2 <= 3`), else the `else`
    /// output. The chosen output is 1, the others 0; wire them to action subsystems.
    If {
        #[serde(default = "one_input")]
        inputs: usize,
        conditions: Vec<String>,
        #[serde(rename = "else", default = "yes", skip_serializing_if = "is_true")]
        has_else: bool,
    },
    /// Picks the action output of the first case whose value (or one of whose values)
    /// equals the input, truncated to a whole number; else the `default` output.
    SwitchCase {
        cases: Vec<Vals>,
        #[serde(default = "yes", skip_serializing_if = "is_true")]
        default: bool,
    },
    /// Passes on the input whose conditional subsystem executed last (the last such input
    /// when several did); holds its output while none did, `y0` at first.
    Merge {
        #[serde(default = "two")]
        inputs: usize,
        #[serde(default)]
        y0: Vals,
    },
    // buses
    /// Combines its inputs into a bus: one signal with named elements (`names`, by default
    /// the ids of the source blocks). An input that is a bus becomes a nested bus.
    BusCreator {
        #[serde(default = "two")]
        inputs: usize,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        names: Vec<String>,
        /// A nonvirtual bus (needs a `bus_type`): its elements have their data types, and a
        /// top-level inport or outport that carries it is a C struct of that type.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        nonvirtual: bool,
    },
    /// Outputs the elements `select` of a bus, one per port; nested elements as `a.b`.
    BusSelector { select: Vec<String> },
    // hardware I/O (see [`crate::firmware`]). In simulation an input gives its `value`, or with
    // `sim_input` the signal at its input port, typically from a model of the plant; that part
    // of the diagram is left out of the firmware.
    /// Reads a pin: 1 or 0.
    DigitalIn {
        pin: String,
        #[serde(default)]
        pull: Pull,
        /// 1 when the pin is low.
        #[serde(default)]
        invert: bool,
        #[serde(default)]
        value: f64,
        #[serde(default)]
        sim_input: bool,
    },
    /// Sets a pin high when its input is nonzero.
    DigitalOut {
        pin: String,
        #[serde(default)]
        invert: bool,
        /// Value at start-up and after a fault.
        #[serde(default)]
        safe: f64,
    },
    /// Measures a pin's voltage: y = volts · `scale` + `offset`. `value` stands for y, and the
    /// simulation port takes the voltage.
    AnalogIn {
        pin: String,
        #[serde(default = "one")]
        scale: f64,
        #[serde(default)]
        offset: f64,
        #[serde(default)]
        value: f64,
        #[serde(default)]
        sim_input: bool,
        /// In simulation, measure as the board's converter does: the voltage clipped to 0 to
        /// the board's analog supply (3.3 V on most) and rounded to its 12-bit steps.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        adc: bool,
    },
    /// Pulse-width modulation; the input is the duty cycle, 0 to 1.
    PwmOut {
        pin: String,
        #[serde(default = "pwm_frequency")]
        frequency: f64,
        #[serde(default)]
        invert: bool,
        /// Duty cycle at start-up and after a fault.
        #[serde(default)]
        safe: f64,
    },
    /// One output per signal of a CAN message. With `status` two more: `new` (1 in the step
    /// after a message arrived) and `timed_out` (1 without a message for `timeout` seconds).
    CanReceive {
        message: u32,
        #[serde(default)]
        extended: bool,
        signals: Vec<CanSignal>,
        #[serde(default)]
        status: bool,
        #[serde(default = "one")]
        timeout: f64,
        #[serde(default)]
        sim_input: bool,
    },
    /// Sends a CAN message with one input per signal every `period` seconds (default: `dt`).
    CanTransmit {
        message: u32,
        #[serde(default)]
        extended: bool,
        signals: Vec<CanSignal>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        period: Option<f64>,
        /// Data length; by default as many bytes as the signals need.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bytes: Option<u32>,
        /// One value per signal, sent once when a real-time run with live CAN ends, stops or
        /// fails; none sends nothing then.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        safe: Option<Vec<f64>>,
    },
    /// Quadrature encoder on two pins. Outputs: the angle in rad, 0 at start-up, and the speed
    /// in rad/s over the last step. The simulation port takes the angle. With an `index` pin
    /// also `homed` (1 once an index pulse came) and, when the index latches, `at_index` (the
    /// angle at the last index pulse); see [`IndexMode`].
    Encoder {
        pin: String,
        pin_b: String,
        /// The pin of the index pulse (Z), once per turn; none for an encoder without one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        index: Option<String>,
        #[serde(default, skip_serializing_if = "is_default")]
        index_mode: IndexMode,
        /// Counts per turn: four times the number of lines.
        #[serde(default = "default_counts")]
        counts: f64,
        #[serde(default)]
        pull: Pull,
        /// Count the other way.
        #[serde(default)]
        invert: bool,
        #[serde(default)]
        sim_input: bool,
    },
    /// Receives lines of numbers as text, such as `1.5,20`: one output per number, and the same
    /// `status` outputs as `can_receive`.
    SerialReceive {
        signals: Vec<SerialSignal>,
        #[serde(default)]
        status: bool,
        #[serde(default = "one")]
        timeout: f64,
        #[serde(default)]
        sim_input: bool,
    },
    /// Sends its inputs as a line of text every `period` seconds (default: `dt`).
    SerialTransmit {
        signals: Vec<SerialSignal>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        period: Option<f64>,
        /// One value per number, sent once as a line when a real-time run with a live serial
        /// connection ends, stops or fails; none sends nothing then.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        safe: Option<Vec<f64>>,
    },
    /// Reads `bytes` bytes from a device on the I²C bus every step, after writing `register`
    /// if there is one, and gives one output per signal; the signals are placed in the bytes as
    /// in a CAN message (bit 0 is the first byte's lowest bit). `setup` is written to the device
    /// once at start-up, one transfer per list. Status outputs as `can_receive`: `new` when the
    /// read worked in this step, `timed_out` when none worked for `timeout` seconds.
    I2cRead {
        address: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        register: Option<u32>,
        /// By default as many as the signals need.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bytes: Option<u32>,
        signals: Vec<CanSignal>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        setup: Vec<Vec<u32>>,
        #[serde(default)]
        status: bool,
        #[serde(default = "one")]
        timeout: f64,
        #[serde(default)]
        sim_input: bool,
    },
    /// Writes its inputs as signals in `bytes` bytes to a device on the I²C bus every `period`,
    /// after `register` if there is one.
    I2cWrite {
        address: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        register: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bytes: Option<u32>,
        signals: Vec<CanSignal>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        setup: Vec<Vec<u32>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        period: Option<f64>,
    },
    /// Exchanges `bytes` bytes with a device on the SPI bus every step while `cs` is low:
    /// sends `command` (zeros after it) and gives the signals in what comes back.
    SpiRead {
        cs: String,
        /// Clock polarity and phase, 0 to 3.
        #[serde(default)]
        mode: u32,
        #[serde(default = "spi_frequency")]
        frequency: f64,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        command: Vec<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bytes: Option<u32>,
        signals: Vec<CanSignal>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        setup: Vec<Vec<u32>>,
        #[serde(default)]
        status: bool,
        #[serde(default = "one")]
        timeout: f64,
        #[serde(default)]
        sim_input: bool,
    },
    /// Sends its inputs as signals over the SPI bus every `period`, packed into `command`
    /// (the bits that the signals do not cover keep its value).
    SpiWrite {
        cs: String,
        #[serde(default)]
        mode: u32,
        #[serde(default = "spi_frequency")]
        frequency: f64,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        command: Vec<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bytes: Option<u32>,
        signals: Vec<CanSignal>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        setup: Vec<Vec<u32>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        period: Option<f64>,
    },
    // sinks
    Scope,
    /// Plots its second input against its first.
    XyScope,
    /// Ends a signal that is not used, so it needs no other sink.
    Terminator,
    /// After a simulation, puts its input into the workspace as the matrix [t, u1, u2, …]
    /// (a `from_workspace` block plays it back); `name` defaults to the block id.
    ToWorkspace {
        #[serde(default, skip_serializing_if = "String::is_empty")]
        name: String,
    },
    /// After a simulation, writes its input to a CSV file: a header line `t,id` (or
    /// `t,id[1],…`), then one line per time point. A relative path is relative to the model
    /// file; the default is `<id>.csv`.
    ToFile {
        #[serde(default, skip_serializing_if = "String::is_empty")]
        file: String,
    },
    /// Shows the input's value in the editor (simulation only, not in generated code).
    Display {
        /// Significant digits shown.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        digits: Option<u32>,
    },
    /// A lamp in the editor (simulation only): on at or above `threshold` (`style` "onoff",
    /// `colors` = [off, on]), or one colour per whole value (`style` "levels").
    Led {
        #[serde(default)]
        style: LedStyle,
        #[serde(default = "half")]
        threshold: f64,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        colors: Vec<String>,
    },
    /// External output. In firmware it is `model_Y.<id>`.
    Outport,

    // live data and dashboard controls (see [`crate::live`]): in a simulation and in
    // generated code a control is a tunable constant, live_in its initial value or its
    // simulated input; in a real-time run with live connections their values come from a
    // [`crate::live::LiveIo`] between two steps
    /// A knob on the dashboard: `value` between `min` and `max`, in steps of `step` (0: any).
    Knob {
        #[serde(default)]
        value: f64,
        #[serde(default)]
        min: f64,
        #[serde(default = "one")]
        max: f64,
        #[serde(default)]
        step: f64,
    },
    /// A slider on the dashboard; as [`BlockKind::Knob`].
    Slider {
        #[serde(default)]
        value: f64,
        #[serde(default)]
        min: f64,
        #[serde(default = "one")]
        max: f64,
        #[serde(default)]
        step: f64,
    },
    /// A switch on the dashboard that stays where it is put: `on` or `off` (`value`: on).
    Toggle {
        #[serde(default)]
        value: bool,
        #[serde(default = "one")]
        on: f64,
        #[serde(default)]
        off: f64,
    },
    /// A button on the dashboard: `on` while it is held down, `off` otherwise.
    PushButton {
        #[serde(default = "one")]
        on: f64,
        #[serde(default)]
        off: f64,
    },
    /// A value from a live connection of the computer (MQTT, HTTP, …), named by `connection`;
    /// its address and passwords are stored on the computer, never in the model. `topic` is
    /// the MQTT topic or the HTTP path, `field` a (dotted) field of a JSON message. `value` is
    /// the value until the first message, and its length the output's width. With `status`
    /// two more outputs as on `can_receive`: `new` (1 in the step that took a message) and
    /// `timed_out` (1 without a message for `timeout` seconds; none: never).
    LiveIn {
        connection: String,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        topic: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        field: Option<String>,
        #[serde(default = "zero_vals")]
        value: Vals,
        #[serde(default)]
        status: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        timeout: Option<f64>,
        /// How often a polled source (HTTP) is asked, in seconds; by default the connection's.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        period: Option<f64>,
        /// MQTT quality of service, 0 or 1.
        #[serde(default, skip_serializing_if = "is_zero_u8")]
        qos: u8,
        #[serde(default)]
        sim_input: bool,
    },
    /// Sends its input to a live connection: every `period` seconds, or (by default) whenever
    /// it changes. `connection`, `topic` and `field` as on [`BlockKind::LiveIn`].
    LiveOut {
        connection: String,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        topic: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        field: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        period: Option<f64>,
        /// MQTT quality of service (0 or 1) and retained messages.
        #[serde(default, skip_serializing_if = "is_zero_u8")]
        qos: u8,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        retain: bool,
        /// HTTP: `POST` (the default) or `PUT`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        method: Option<String>,
        /// Sent once when the run stops (none: nothing is sent), one value per element.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        safe: Option<Vals>,
    },

    // physical modelling (see [`crate::physical`])
    /// A physical component; written in a file with the component as its type
    /// (`"type": "Resistor", "R": 100`), which the model loader rewrites to this form.
    Physical {
        component: String,
        #[serde(default)]
        params: BTreeMap<String, f64>,
    },
    /// A variable of a physical component as a signal: `"signal": "L1.i"` (a current, a
    /// voltage, a position, a node voltage `R1.p.v`). Made an output of the network.
    Probe { signal: String },
    /// A physical port of a subsystem, one of its blocks. Inside the subsystem, links join it
    /// as `P1.p`; outside, the subsystem's port is `sub.P1` (the subsystem's id and the port's).
    /// [`flatten`] joins what is linked on both sides, so one network spans the levels.
    ConnectionPort,
    /// A set of linked physical components, compiled (made before simulation, never in a file).
    #[serde(skip)]
    PhysicalNetwork(std::sync::Arc<crate::physical::Network>),
    /// The outputs of network `of` that follow its inputs at once (made before simulation).
    #[serde(skip)]
    PhysicalTap { net: std::sync::Arc<crate::physical::Network>, of: String },
}

impl BlockKind {
    pub fn type_name(&self) -> &'static str {
        match self {
            BlockKind::Constant { .. } => "constant",
            BlockKind::Step { .. } => "step",
            BlockKind::Sine { .. } => "sine",
            BlockKind::Ramp { .. } => "ramp",
            BlockKind::Pulse { .. } => "pulse",
            BlockKind::MinMax { .. } => "min_max",
            BlockKind::Relational { .. } => "relational",
            BlockKind::Logic { .. } => "logic",
            BlockKind::Mux { .. } => "mux",
            BlockKind::Demux { .. } => "demux",
            BlockKind::Lookup1d { .. } => "lookup1d",
            BlockKind::Lookup2d { .. } => "lookup2d",
            BlockKind::DeadZone { .. } => "dead_zone",
            BlockKind::Quantizer { .. } => "quantizer",
            BlockKind::Backlash { .. } => "backlash",
            BlockKind::RateLimiter { .. } => "rate_limiter",
            BlockKind::Inport { .. } => "inport",
            BlockKind::RandomNumber { .. } => "random_number",
            BlockKind::SignalBuilder { .. } => "signal_builder",
            BlockKind::Derivative { .. } => "derivative",
            BlockKind::VariableDelay { .. } => "variable_delay",
            BlockKind::XyScope => "xy_scope",
            BlockKind::Terminator => "terminator",
            BlockKind::ToWorkspace { .. } => "to_workspace",
            BlockKind::ToFile { .. } => "to_file",
            BlockKind::Gain { .. } => "gain",
            BlockKind::Sum { .. } => "sum",
            BlockKind::Product => "product",
            BlockKind::Abs => "abs",
            BlockKind::Sign => "sign",
            BlockKind::Saturation { .. } => "saturation",
            BlockKind::Switch { .. } => "switch",
            BlockKind::MultiportSwitch { .. } => "multiport_switch",
            BlockKind::Relay { .. } => "relay",
            BlockKind::Integrator { .. } => "integrator",
            BlockKind::TransferFn { .. } => "transfer_fn",
            BlockKind::StateSpace { .. } => "state_space",
            BlockKind::Heat1d { .. } => "heat1d",
            BlockKind::Pid { .. } => "pid",
            BlockKind::TransportDelay { .. } => "transport_delay",
            BlockKind::UnitDelay { .. } => "unit_delay",
            BlockKind::DiscreteIntegrator { .. } => "discrete_integrator",
            BlockKind::Zoh { .. } => "zoh",
            BlockKind::DiscreteTf { .. } => "discrete_tf",
            BlockKind::Subsystem { .. } => "subsystem",
            BlockKind::Physical { .. } => "physical",
            BlockKind::Probe { .. } => "probe",
            BlockKind::ConnectionPort => "connection_port",
            BlockKind::PhysicalNetwork(_) => "physical_network",
            BlockKind::PhysicalTap { .. } => "physical_tap",
            BlockKind::Condition { .. } => "condition",
            BlockKind::If { .. } => "if",
            BlockKind::SwitchCase { .. } => "switch_case",
            BlockKind::Merge { .. } => "merge",
            BlockKind::BusCreator { .. } => "bus_creator",
            BlockKind::BusSelector { .. } => "bus_selector",
            BlockKind::FromWorkspace { .. } => "from_workspace",
            BlockKind::FromFile { .. } => "from_file",
            BlockKind::Script { .. } => "script",
            BlockKind::Chart { .. } => "chart",
            BlockKind::TruthTable { .. } => "truth_table",
            BlockKind::StateTable { .. } => "state_table",
            BlockKind::Fmu { .. } => "fmu",
            BlockKind::DigitalIn { .. } => "digital_in",
            BlockKind::DigitalOut { .. } => "digital_out",
            BlockKind::AnalogIn { .. } => "analog_in",
            BlockKind::PwmOut { .. } => "pwm_out",
            BlockKind::CanReceive { .. } => "can_receive",
            BlockKind::CanTransmit { .. } => "can_transmit",
            BlockKind::Encoder { .. } => "encoder",
            BlockKind::SerialReceive { .. } => "serial_receive",
            BlockKind::SerialTransmit { .. } => "serial_transmit",
            BlockKind::I2cRead { .. } => "i2c_read",
            BlockKind::I2cWrite { .. } => "i2c_write",
            BlockKind::SpiRead { .. } => "spi_read",
            BlockKind::SpiWrite { .. } => "spi_write",
            BlockKind::Scope => "scope",
            BlockKind::Display { .. } => "display",
            BlockKind::Led { .. } => "led",
            BlockKind::Outport => "outport",
            BlockKind::Knob { .. } => "knob",
            BlockKind::Slider { .. } => "slider",
            BlockKind::Toggle { .. } => "toggle",
            BlockKind::PushButton { .. } => "push_button",
            BlockKind::LiveIn { .. } => "live_in",
            BlockKind::LiveOut { .. } => "live_out",
        }
    }

    /// Number of input ports.
    pub fn n_inputs(&self) -> usize {
        match self {
            BlockKind::Constant { .. }
            | BlockKind::Step { .. }
            | BlockKind::Sine { .. }
            | BlockKind::Ramp { .. }
            | BlockKind::Pulse { .. }
            | BlockKind::FromWorkspace { .. }
            | BlockKind::FromFile { .. }
            | BlockKind::RandomNumber { .. }
            | BlockKind::SignalBuilder { .. }
            | BlockKind::Knob { .. }
            | BlockKind::Slider { .. }
            | BlockKind::Toggle { .. }
            | BlockKind::PushButton { .. }
            | BlockKind::Inport { .. } => 0,
            BlockKind::LiveIn { sim_input, .. } => *sim_input as usize,
            BlockKind::DigitalIn { sim_input, .. } | BlockKind::AnalogIn { sim_input, .. } | BlockKind::Encoder { sim_input, .. } => *sim_input as usize,
            BlockKind::CanReceive { sim_input, signals, .. } => if *sim_input { signals.len() } else { 0 },
            BlockKind::CanTransmit { signals, .. } => signals.len(),
            BlockKind::SerialReceive { sim_input, signals, .. } => if *sim_input { signals.len() } else { 0 },
            BlockKind::SerialTransmit { signals, .. } => signals.len(),
            BlockKind::I2cRead { sim_input, signals, .. } | BlockKind::SpiRead { sim_input, signals, .. } => if *sim_input { signals.len() } else { 0 },
            BlockKind::I2cWrite { signals, .. } | BlockKind::SpiWrite { signals, .. } => signals.len(),
            BlockKind::Script { inputs, .. } => inputs.len(),
            BlockKind::Fmu { file, .. } => crate::fmu::get(std::path::Path::new(file)).map_or(0, |f| f.inputs.len()),
            BlockKind::Physical { component, .. } => crate::physical::io_counts(component).0,
            BlockKind::Probe { .. } | BlockKind::ConnectionPort => 0,
            BlockKind::PhysicalNetwork(n) | BlockKind::PhysicalTap { net: n, .. } => n.n_inputs(),
            BlockKind::Chart { inputs, events, .. } | BlockKind::StateTable { inputs, events, .. } => {
                inputs.len() + events.iter().filter(|e| e.scope == EventScope::Input).count()
            }
            BlockKind::TruthTable { inputs, .. } => inputs.len(),
            BlockKind::MinMax { inputs, .. } | BlockKind::Mux { inputs } => *inputs,
            BlockKind::Logic { op: LogicOp::Not, .. } => 1,
            BlockKind::Logic { inputs, .. } => *inputs,
            BlockKind::Relational { .. } | BlockKind::Lookup2d { .. } | BlockKind::VariableDelay { .. } | BlockKind::XyScope => 2,
            BlockKind::Sum { signs } => signs.chars().filter(|c| matches!(c, '+' | '-')).count(),
            BlockKind::Product => 2,
            BlockKind::Heat1d { source, .. } => 2 + *source as usize,
            BlockKind::Switch { .. } => 3,
            BlockKind::MultiportSwitch { inputs } => inputs + 1,
            BlockKind::Integrator { reset: Some(_), .. } => 3,
            BlockKind::Subsystem { blocks, control, .. } => {
                blocks.iter().filter(|b| matches!(b.kind, BlockKind::Inport { .. })).count() + control.map_or(0, Control::n_ports)
            }
            BlockKind::Condition { control, .. } => control.n_ports(),
            BlockKind::If { inputs, .. } | BlockKind::Merge { inputs, .. } | BlockKind::BusCreator { inputs, .. } => *inputs,
            _ => 1,
        }
    }

    /// Number of output ports.
    pub fn n_outputs(&self) -> usize {
        match self {
            BlockKind::Scope | BlockKind::XyScope | BlockKind::Terminator | BlockKind::ToWorkspace { .. } | BlockKind::ToFile { .. } => 0,
            BlockKind::Display { .. } | BlockKind::Led { .. } | BlockKind::Outport | BlockKind::DigitalOut { .. } | BlockKind::PwmOut { .. } | BlockKind::CanTransmit { .. } | BlockKind::SerialTransmit { .. } | BlockKind::I2cWrite { .. } | BlockKind::SpiWrite { .. } => 0,
            BlockKind::CanReceive { signals, status, .. } => signals.len() + if *status { 2 } else { 0 },
            BlockKind::SerialReceive { signals, status, .. } => signals.len() + if *status { 2 } else { 0 },
            BlockKind::I2cRead { signals, status, .. } | BlockKind::SpiRead { signals, status, .. } => signals.len() + if *status { 2 } else { 0 },
            BlockKind::Encoder { index, index_mode, .. } => 2 + index.is_some() as usize * (1 + (*index_mode == IndexMode::Latch) as usize),
            BlockKind::LiveIn { status, .. } => 1 + 2 * *status as usize,
            BlockKind::LiveOut { .. } => 0,
            BlockKind::Demux { outputs } => *outputs,
            BlockKind::Script { outputs, .. } => outputs.len(),
            BlockKind::Fmu { file, .. } => crate::fmu::get(std::path::Path::new(file)).map_or(0, |f| f.outputs.len()),
            BlockKind::Chart { outputs, events, state_output, .. } => {
                outputs.len() + events.iter().filter(|e| e.scope == EventScope::Output).count() + *state_output as usize
            }
            BlockKind::StateTable { outputs, events, .. } => outputs.len() + events.iter().filter(|e| e.scope == EventScope::Output).count(),
            BlockKind::TruthTable { outputs, .. } => outputs.len(),
            BlockKind::Subsystem { blocks, .. } => blocks.iter().filter(|b| matches!(b.kind, BlockKind::Outport)).count(),
            BlockKind::Physical { component, .. } => crate::physical::io_counts(component).1,
            BlockKind::Probe { .. } => 1,
            BlockKind::ConnectionPort => 0,
            BlockKind::PhysicalNetwork(n) => n.n_outputs(),
            BlockKind::PhysicalTap { net, .. } => net.tap_outputs().len(),
            BlockKind::If { conditions, has_else, .. } => conditions.len() + *has_else as usize,
            BlockKind::SwitchCase { cases, default } => cases.len() + *default as usize,
            BlockKind::BusSelector { select } => select.len(),
            _ => 1,
        }
    }

    /// Sample time of a discrete block (None for continuous / memoryless blocks).
    pub fn sample_time(&self, default_dt: f64) -> Option<f64> {
        match self {
            BlockKind::UnitDelay { ts, .. }
            | BlockKind::DiscreteIntegrator { ts, .. }
            | BlockKind::Zoh { ts }
            | BlockKind::RateLimiter { ts, .. }
            | BlockKind::DiscreteTf { ts, .. }
            | BlockKind::Chart { ts, .. }
            | BlockKind::TruthTable { ts, .. }
            | BlockKind::StateTable { ts, .. }
            | BlockKind::RandomNumber { ts, .. } => Some(ts.unwrap_or(default_dt)),
            BlockKind::Script { ts: Some(ts), .. } => Some(*ts),
            BlockKind::Fmu { file, interface, ts, .. } => {
                let f = crate::fmu::get(std::path::Path::new(file)).ok()?;
                (!f.model_exchange(interface.as_deref()).ok()?).then(|| ts.or(f.desc.step_size).unwrap_or(default_dt))
            }
            _ => None,
        }
    }
}

/// State-space realisation used for `transfer_fn`, `state_space` and `discrete_tf` blocks:
/// A is n×n, B n×m, C p×n, D p×m.
#[derive(Clone, Debug, PartialEq)]
pub struct Ss {
    pub a: Vec<Vec<f64>>,
    pub b: Vec<Vec<f64>>,
    pub c: Vec<Vec<f64>>,
    pub d: Vec<Vec<f64>>,
    pub x0: Vec<f64>,
}

impl Ss {
    pub fn n(&self) -> usize {
        self.a.len()
    }
    /// Number of inputs m.
    pub fn m(&self) -> usize {
        self.d.first().map_or(0, |r| r.len())
    }
    /// Number of outputs p.
    pub fn p(&self) -> usize {
        self.d.len()
    }
    pub fn has_feedthrough(&self) -> bool {
        self.d.iter().flatten().any(|v| *v != 0.0)
    }

    /// Build and check the realisation of a `state_space` block.
    pub fn from_params(a: &[Vec<f64>], b: &MatParam, c: &MatParam, d: &MatParam, x0: &[f64]) -> Result<Ss, String> {
        let n = a.len();
        if a.iter().any(|r| r.len() != n) {
            return Err(format!("A must be square ({n}×{n})"));
        }
        let mut b = b.rows(true);
        let mut c = match c {
            // a column (n = 1) from an expression comes as a flat list
            MatParam::Vector(v) if n == 1 && v.len() > 1 => v.iter().map(|&x| vec![x]).collect(),
            c => c.rows(false),
        };
        if n == 0 {
            // a pure gain D: B and C are empty
            b.clear();
            c.retain(|r| !r.is_empty());
            if !c.is_empty() {
                return Err("C must be empty when A is empty".into());
            }
        }
        if b.len() != n {
            return Err(format!("B must have {n} rows (one per state)"));
        }
        let m = match (b.first(), d) {
            (Some(r), _) => r.len(),
            (None, MatParam::One(_)) => 1,
            (None, d) => d.rows(false).first().map_or(1, |r| r.len()),
        };
        if b.iter().any(|r| r.len() != m) {
            return Err("all rows of B must have the same length".into());
        }
        if c.iter().any(|r| r.len() != n) {
            return Err(format!("C must have {n} columns (one per state)"));
        }
        let p = if n == 0 { d.rows(false).len() } else { c.len() };
        if n == 0 {
            c = vec![Vec::new(); p];
        }
        let d = match d {
            MatParam::One(v) if *v == 0.0 => vec![vec![0.0; m]; p],
            MatParam::One(v) if p == 1 && m == 1 => vec![vec![*v]],
            MatParam::One(_) => return Err(format!("D must be {p}×{m}")),
            // a column (one input) from an expression comes as a flat list
            MatParam::Vector(v) if m == 1 && p > 1 && v.len() == p => v.iter().map(|&x| vec![x]).collect(),
            d => d.rows(false),
        };
        if d.len() != p || d.iter().any(|r| r.len() != m) {
            return Err(format!("D must be {p}×{m}"));
        }
        if p == 0 || m == 0 {
            return Err("the system needs at least one input and one output".into());
        }
        let x0 = if x0.is_empty() { vec![0.0; n] } else { x0.to_vec() };
        if x0.len() != n {
            return Err(format!("x0 must have {n} elements"));
        }
        Ok(Ss { a: a.to_vec(), b, c, d, x0 })
    }
}

/// Controllable canonical form of num/den (coefficients highest power first). Works the
/// same for s (continuous) and z (discrete) transfer functions.
pub fn tf_to_ss(num: &[f64], den: &[f64]) -> Result<Ss, String> {
    let den: Vec<f64> = den.iter().copied().skip_while(|&v| v == 0.0).collect();
    if den.is_empty() {
        return Err("transfer_fn: denominator is zero".into());
    }
    let num: Vec<f64> = num.iter().copied().skip_while(|&v| v == 0.0).collect();
    let n = den.len() - 1;
    if num.len() > den.len() {
        return Err("transfer_fn: numerator degree exceeds denominator degree (improper)".into());
    }
    let a0 = den[0];
    let a: Vec<f64> = den.iter().map(|v| v / a0).collect(); // a[0] = 1
    let mut b = vec![0.0; n + 1 - num.len()];
    b.extend(num.iter().map(|v| v / a0));
    let b0 = b[0];
    let mut am = vec![vec![0.0; n]; n];
    for i in 0..n.saturating_sub(1) {
        am[i][i + 1] = 1.0;
    }
    if n > 0 {
        for j in 0..n {
            am[n - 1][j] = -a[n - j];
        }
    }
    let mut bv = vec![vec![0.0]; n];
    if n > 0 {
        bv[n - 1][0] = 1.0;
    }
    let c: Vec<f64> = (0..n).map(|j| b[n - j] - a[n - j] * b0).collect();
    Ok(Ss { a: am, b: bv, c: vec![c], d: vec![vec![b0]], x0: vec![0.0; n] })
}

/// Separator between a subsystem id and an inner block id in a flattened model.
pub const PATH_SEP: &str = "__";

pub(crate) fn split_port(s: &str) -> Result<(&str, usize), String> {
    match s.split_once(':') {
        Some((d, p)) => Ok((d, p.parse::<usize>().map_err(|_| format!("bad port in `{s}`"))?)),
        None => Ok((s, 1)),
    }
}

/// Id suffix of the hidden [`BlockKind::Condition`] block of a conditional subsystem.
pub const COND_ID: &str = "nm_cond";

/// Replace every subsystem by its contents, recursively. Inner blocks get ids
/// `<subsystem>__<block>`; a subsystem's inports and outports become pass-throughs (a mux with
/// one input), so that signals keep their names. The result has single-output blocks only.
///
/// A conditional subsystem also gets a [`BlockKind::Condition`] block `<subsystem>__nm_cond`
/// fed by its control inputs, and each of its blocks (nested conditions included) names it
/// in [`Block::cond`].
pub fn flatten(model: &Model) -> Result<Model, String> {
    if !model.blocks.iter().any(|b| matches!(b.kind, BlockKind::Subsystem { .. })) {
        return Ok(model.clone());
    }
    let mut blocks = Vec::new();
    let mut connections = Vec::new();
    // subsystem id -> flattened ids of its input / output pass-throughs (and control inputs)
    let mut ins: HashMap<&str, Vec<String>> = HashMap::new();
    let mut outs: HashMap<&str, Vec<String>> = HashMap::new();
    // the subsystems' links, and the flattened ids of their connection ports
    let mut links = Vec::new();
    let mut nodes: HashSet<String> = HashSet::new();
    for b in &model.blocks {
        let BlockKind::Subsystem { blocks: sb, connections: sc, links: sl, control, trigger, reset_states, reset_outputs, initial_outputs, .. } = &b.kind else {
            blocks.push(b.clone());
            continue;
        };
        let inner = flatten(&Model { name: b.id.clone(), blocks: sb.clone(), connections: sc.clone(), links: sl.clone(), ..model.clone() })
            .map_err(|e| format!("in subsystem `{}`: {e}", b.id))?;
        let pre = |id: &str| format!("{}{PATH_SEP}{id}", b.id);
        let cond_id = control.map(|_| pre(COND_ID));
        let (mut i_ids, mut o_ids) = (Vec::new(), Vec::new());
        for (x, y) in &inner.links {
            links.push((pre(x), pre(y)));
        }
        for ib in inner.blocks {
            let id = pre(&ib.id);
            let kind = match ib.kind {
                BlockKind::ConnectionPort => {
                    nodes.insert(id);
                    continue;
                }
                BlockKind::Probe { signal } => BlockKind::Probe { signal: pre(&signal) },
                BlockKind::Inport { .. } => {
                    i_ids.push(id.clone());
                    BlockKind::Mux { inputs: 1 }
                }
                BlockKind::Outport => {
                    o_ids.push(id.clone());
                    BlockKind::Mux { inputs: 1 }
                }
                k => k,
            };
            let cond = match ib.cond {
                Some(c) => Some(pre(&c)),
                None => cond_id.clone().or_else(|| b.cond.clone()),
            };
            // a unit on the subsystem is the unit of its outports
            let unit = match (&ib.unit, &kind, &b.unit) {
                (None, BlockKind::Mux { .. }, Some(su)) if o_ids.last() == Some(&id) => su.of(o_ids.len()).map(|u| UnitSpec::One(u.to_string())),
                _ => ib.unit,
            };
            blocks.push(Block { id, pos: None, size: None, shape: None, second_in: None, rotation: None, kind, bus_type: ib.bus_type, cond, ts_offset: ib.ts_offset, unit });
        }
        if let (Some(control), Some(cid)) = (control, &cond_id) {
            if let Some(t) = trigger.filter(|_| !control.has_trigger()) {
                return Err(format!("{}: `trigger` ({t:?}) is only for triggered subsystems", b.id).to_lowercase());
            }
            if !initial_outputs.is_empty() && initial_outputs.len() != 1 && initial_outputs.len() != o_ids.len() {
                return Err(format!("{}: initial_outputs needs one value per outport ({}) or one for all", b.id, o_ids.len()));
            }
            let y0 = |k: usize| initial_outputs.get(if initial_outputs.len() == 1 { 0 } else { k }).copied().unwrap_or(0.0);
            let kind = BlockKind::Condition {
                control: *control,
                trigger: trigger.unwrap_or_default(),
                reset_states: *reset_states,
                reset_outputs: *reset_outputs,
                outports: o_ids.iter().enumerate().map(|(k, id)| (id.clone(), y0(k))).collect(),
            };
            blocks.push(Block { cond: b.cond.clone(), ..Block::new(cid, kind) });
            for k in 1..=control.n_ports() {
                i_ids.push(format!("{cid}:{k}"));
            }
        }
        for (s, d) in inner.connections {
            connections.push((pre(&s), pre(&d)));
        }
        ins.insert(&b.id, i_ids);
        outs.insert(&b.id, o_ids);
    }
    for (src, dst) in &model.connections {
        let (s, sp) = split_port(src)?;
        let s = match outs.get(s) {
            Some(o) => o.get(sp.wrapping_sub(1)).cloned().ok_or_else(|| format!("subsystem `{s}` has {} output(s); port {sp} does not exist", o.len()))?,
            None => src.to_string(),
        };
        let (d, dp) = split_port(dst)?;
        let d = match ins.get(d) {
            Some(i) => i.get(dp.wrapping_sub(1)).cloned().ok_or_else(|| format!("subsystem `{d}` has {} input(s); port {dp} does not exist", i.len()))?,
            None => dst.to_string(),
        };
        connections.push((s, d));
    }
    // this level's links: `sub.P1` is the connection port P1 of subsystem `sub`
    for (x, y) in &model.links {
        let end = |e: &str| -> Result<String, String> {
            match e.split_once('.') {
                Some((id, port)) if ins.contains_key(id) => {
                    let node = format!("{id}{PATH_SEP}{port}");
                    if nodes.contains(&node) {
                        Ok(node)
                    } else {
                        Err(format!("the link {x} — {y}: subsystem `{id}` has no connection port `{port}`"))
                    }
                }
                _ => Ok(e.to_string()),
            }
        };
        let l = (end(x)?, end(y)?);
        links.push(l);
    }
    Ok(Model { blocks, connections, links: join_ports(links, &nodes), ..model.clone() })
}

/// Take the connection ports `nodes` (flattened ids) out of `links`: what is linked to a port,
/// inside (`sub__P1.p`) or outside (`sub__P1`), is linked directly.
fn join_ports(links: Vec<(String, String)>, nodes: &HashSet<String>) -> Vec<(String, String)> {
    if nodes.is_empty() {
        return links;
    }
    let node_of = |e: &str| -> Option<String> {
        let id = e.split_once('.').map_or(e, |(id, _)| id);
        nodes.contains(id).then(|| id.to_string())
    };
    let mut out = Vec::new();
    // ends joined through ports, in order: union-find over the ends' names
    let mut names: Vec<String> = Vec::new();
    let mut at: HashMap<String, usize> = HashMap::new();
    let mut parent: Vec<usize> = Vec::new();
    fn find(p: &mut [usize], mut a: usize) -> usize {
        while p[a] != a {
            p[a] = p[p[a]];
            a = p[a];
        }
        a
    }
    for (x, y) in links {
        let (nx, ny) = (node_of(&x), node_of(&y));
        if nx.is_none() && ny.is_none() {
            out.push((x, y));
            continue;
        }
        let mut idx = |name: String| {
            *at.entry(name.clone()).or_insert_with(|| {
                names.push(name);
                parent.push(parent.len());
                parent.len() - 1
            })
        };
        let (a, b) = (idx(nx.unwrap_or(x)), idx(ny.unwrap_or(y)));
        let (ra, rb) = (find(&mut parent, a), find(&mut parent, b));
        if ra != rb {
            parent[rb] = ra;
        }
    }
    let mut first: HashMap<usize, usize> = HashMap::new();
    for k in 0..names.len() {
        if nodes.contains(&names[k]) {
            continue;
        }
        let r = find(&mut parent, k);
        match first.get(&r) {
            Some(&f) => out.push((names[f].clone(), names[k].clone())),
            None => {
                first.insert(r, k);
            }
        }
    }
    out
}
