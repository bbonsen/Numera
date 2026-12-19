//! # numera-sim
//!
//! Block-diagram models ([`Model`]) with subsystems, a simulator ([`simulate`]) with
//! fixed-step, adaptive and stiff solvers, zero-crossing events and multirate discrete
//! blocks, and a C99 code generator ([`generate_c`]) for model-based firmware design.

pub mod codegen;
pub mod engine;
pub mod model;
pub mod ode;

pub use codegen::{generate_c, GeneratedCode};
pub use engine::{simulate, Compiled, SimResult, SimStats};
pub use model::{flatten, Block, BlockKind, Model, Reset, Solver};

use numera_core::{Error, Interpreter, Matrix, Value};

/// A line plot of every recorded signal against time.
pub fn result_figure(title: &str, r: &SimResult) -> numera_core::plot::Figure {
    use numera_core::plot::{Figure, PlotKind, Series};
    Figure {
        title: Some(title.to_string()),
        xlabel: Some("time [s]".into()),
        grid: true,
        series: r.signals.iter().map(|(k, v)| Series { x: r.t.clone(), y: v.clone(), label: Some(k.clone()), kind: PlotKind::Line }).collect(),
        ..Default::default()
    }
}

/// Parse a model from JSON text.
pub fn parse_model(json: &str) -> Result<Model, String> {
    serde_json::from_str(json).map_err(|e| format!("invalid model: {e}"))
}

/// Load a model from a file path, or parse it directly if the text looks like JSON.
pub fn load_model(path_or_json: &str) -> Result<Model, String> {
    let text = if path_or_json.trim_start().starts_with('{') {
        path_or_json.to_string()
    } else {
        std::fs::read_to_string(path_or_json).map_err(|e| format!("cannot read `{path_or_json}`: {e}"))?
    };
    parse_model(&text)
}

/// Add `simulate` to the language:
/// `[t, y, names] = simulate("model.nmodel.json")`.
pub fn register(it: &mut Interpreter) {
    it.register(
        "simulate",
        "[t, y] = simulate(\"model.nmodel.json\") — run a block-diagram model.\n  y has one column per scope/outport, sorted by block id.",
        |_, a, nargout| {
            let src = a.first().ok_or_else(|| Error::msg("missing model file"))?.as_str()?;
            let model = load_model(src).map_err(Error::msg)?;
            let r = simulate(&model).map_err(Error::msg)?;
            let n = r.t.len();
            let mut y = Matrix::zeros(n, r.signals.len());
            for (c, v) in r.signals.values().enumerate() {
                for (row, x) in v.iter().enumerate() {
                    y.set(row, c, *x);
                }
            }
            let mut out = vec![Value::Num(Matrix::col_vec(r.t)), Value::Num(y)];
            if nargout >= 3 {
                out.push(Value::Str(r.signals.keys().cloned().collect::<Vec<_>>().join(",")));
            }
            Ok(out)
        },
    );
}
