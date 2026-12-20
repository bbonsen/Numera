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
pub use engine::{simulate, simulate_observed, Compiled, SimResult, SimStats, STOPPED};
pub use model::{flatten, Block, BlockKind, Model, Reset, Solver};

use numera_core::{Error, Interpreter, Matrix, Value};

/// A line plot of every recorded signal against time.
pub fn result_figure(title: &str, r: &SimResult) -> numera_core::plot::Figure {
    let names: Vec<&str> = r.groups.iter().flat_map(|(_, v)| v.iter().map(String::as_str)).collect();
    signals_figure(title, r, &names, None, 1)
}

/// A line plot of the named signals; `xlim` fixes the time axis and every `stride`-th point
/// is drawn (cheaper previews of long results).
pub fn signals_figure(title: &str, r: &SimResult, names: &[&str], xlim: Option<(f64, f64)>, stride: usize) -> numera_core::plot::Figure {
    use numera_core::plot::{Figure, PlotKind, Series};
    let stride = stride.max(1);
    let pick = |v: &[f64]| -> Vec<f64> {
        let mut out: Vec<f64> = v.iter().step_by(stride).copied().collect();
        // keep the last point so the trace reaches the current time
        if stride > 1 && !(v.len() - 1).is_multiple_of(stride) {
            out.extend(v.last());
        }
        out
    };
    Figure {
        title: Some(title.to_string()),
        xlabel: Some("time [s]".into()),
        grid: true,
        xlim,
        series: names
            .iter()
            .filter_map(|n| r.signals.get(*n).map(|v| (n, v)))
            .map(|(n, v)| Series { x: pick(&r.t), y: pick(v), label: Some(n.to_string()), kind: PlotKind::Line })
            .collect(),
        ..Default::default()
    }
}

/// The editor's plots of a result: one figure per scope (all elements of a vector signal
/// together) and one for all outports.
pub fn scope_figures(c: &Compiled, r: &SimResult, xlim: Option<(f64, f64)>, max_points: usize) -> Vec<numera_core::plot::Figure> {
    let stride = if max_points == 0 { 1 } else { r.t.len().div_ceil(max_points).max(1) };
    let mut figs = Vec::new();
    let mut outs: Vec<&str> = Vec::new();
    for (id, names) in &r.groups {
        let is_outport = c.model.blocks.iter().any(|b| &b.id == id && matches!(b.kind, BlockKind::Outport));
        if is_outport {
            outs.extend(names.iter().map(String::as_str));
        } else {
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            figs.push(signals_figure(id, r, &names, xlim, stride));
        }
    }
    if !outs.is_empty() {
        figs.push(signals_figure("outports", r, &outs, xlim, stride));
    }
    figs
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
