//! `iddata`: sampled input/output data for system identification (`arx`, `tfest`).
//!
//! An `iddata` object holds N samples of ny outputs (N×ny) and nu inputs (N×nu), taken
//! every Ts, with channel names. `data(k)` selects samples, `data(k, outs, ins)` also
//! channels. Its properties can be read but not set: build a new object instead.

use crate::containers::{cell_val, CellArray};
use crate::error::{Error, Result};
use crate::handles::{object_ref, object_val, Object};
use crate::interp::Interpreter;
use crate::matrix::Matrix;
use crate::value::{fmt_num, Value};
use std::rc::Rc;

#[derive(Debug)]
pub(crate) struct IdInner {
    /// N×ny
    pub y: Matrix,
    /// N×nu (N×0 for a time series)
    pub u: Matrix,
    pub ts: f64,
    pub out_names: Vec<String>,
    pub in_names: Vec<String>,
}

#[derive(Clone, Debug)]
pub(crate) struct IdData(pub Rc<IdInner>);

impl IdData {
    /// The columns of a matrix as vectors.
    pub fn channels(m: &Matrix) -> Vec<Vec<f64>> {
        (0..m.cols).map(|c| m.data[c * m.rows..(c + 1) * m.rows].to_vec()).collect()
    }
}

/// The iddata object in `v`, if it holds one.
pub(crate) fn iddata_of(v: &Value) -> Option<IdData> {
    object_ref::<IdData>(v)
}

fn names_val(v: &[String]) -> Value {
    cell_val(CellArray::new(v.len(), 1, v.iter().map(|s| Value::Char(s.clone())).collect()))
}

fn names_from(v: &Value, n: usize, what: &str) -> Result<Vec<String>> {
    let list: Vec<String> = match v {
        Value::Cell(c) => c.data.iter().map(|e| e.text().map(str::to_string)).collect::<Option<_>>().ok_or_else(|| Error::msg(format!("iddata: {what} must be text")))?,
        _ => vec![v.text().ok_or_else(|| Error::msg(format!("iddata: {what} must be text or a cell array of text")))?.to_string()],
    };
    if list.len() != n {
        return Err(Error::msg(format!("iddata: {what} needs {n} names, got {}", list.len())));
    }
    Ok(list)
}

/// A vector as one channel (a column); a matrix keeps its columns as channels.
fn as_channels(m: Matrix) -> Matrix {
    if m.rows == 1 && m.cols > 1 {
        m.transpose()
    } else {
        m
    }
}

/// The selection `sel` (1-based, ":" for all) of `n` items.
fn select(v: &Value, n: usize, what: &str) -> Result<Vec<usize>> {
    if v.text() == Some(":") {
        return Ok((0..n).collect());
    }
    if let Value::Bool(_) = v {
        let m = v.to_matrix()?;
        if m.numel() != n {
            return Err(Error::msg(format!("iddata: a logical {what} selection needs {n} values")));
        }
        return Ok((0..n).filter(|&i| m.data[i] != 0.0).collect());
    }
    let m = v.to_matrix()?;
    m.data
        .iter()
        .map(|&k| if k >= 1.0 && k.fract() == 0.0 && (k as usize) <= n { Ok(k as usize - 1) } else { Err(Error::msg(format!("iddata: {what} index {} is out of range 1 to {n}", fmt_num(k)))) })
        .collect()
}

fn pick(m: &Matrix, rows: &[usize], cols: &[usize]) -> Matrix {
    let mut out = Matrix::zeros(rows.len(), cols.len());
    for (j, &c) in cols.iter().enumerate() {
        for (i, &r) in rows.iter().enumerate() {
            out.set(i, j, m.get(r, c));
        }
    }
    out
}

impl Object for IdData {
    fn class(&self) -> &'static str {
        "iddata"
    }
    fn display(&self, name: &str) -> String {
        let d = &self.0;
        let mut s = format!("{name} =\n\nTime domain data set with {} samples.\nSample time: {} seconds\n\n", d.y.rows, fmt_num(d.ts));
        s += "Outputs\n";
        for n in &d.out_names {
            s += &format!("   {n}\n");
        }
        if !d.in_names.is_empty() {
            s += "Inputs\n";
            for n in &d.in_names {
                s += &format!("   {n}\n");
            }
        }
        s
    }
    fn describe(&self) -> String {
        format!("iddata, {} samples, {} outputs, {} inputs", self.0.y.rows, self.0.y.cols, self.0.u.cols)
    }
    fn property(&self, name: &str) -> Option<Value> {
        let d = &self.0;
        Some(match name.to_lowercase().as_str() {
            "outputdata" | "y" => Value::Num(d.y.clone()),
            "inputdata" | "u" => Value::Num(d.u.clone()),
            "ts" => Value::scalar(d.ts),
            "tstart" => Value::scalar(0.0),
            "outputname" => names_val(&d.out_names),
            "inputname" => names_val(&d.in_names),
            "samplinginstants" => Value::Num(Matrix::col_vec((0..d.y.rows).map(|k| k as f64 * d.ts).collect())),
            "domain" => Value::Char("Time".to_string()),
            _ => return None,
        })
    }
    fn index(&self, _it: &mut Interpreter, args: Vec<Value>) -> Option<Result<Value>> {
        Some((|| {
            let d = &self.0;
            if args.is_empty() || args.len() > 3 {
                return Err(Error::msg("iddata indexing is data(samples), data(samples, outputs) or data(samples, outputs, inputs)"));
            }
            let rows = select(&args[0], d.y.rows, "sample")?;
            let outs = match args.get(1) {
                Some(v) => select(v, d.y.cols, "output")?,
                None => (0..d.y.cols).collect(),
            };
            let ins = match args.get(2) {
                Some(v) => select(v, d.u.cols, "input")?,
                None => (0..d.u.cols).collect(),
            };
            Ok(object_val(IdData(Rc::new(IdInner {
                y: pick(&d.y, &rows, &outs),
                u: pick(&d.u, &rows, &ins),
                ts: d.ts,
                out_names: outs.iter().map(|&i| d.out_names[i].clone()).collect(),
                in_names: ins.iter().map(|&i| d.in_names[i].clone()).collect(),
            }))))
        })())
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// iddata(y, u, Ts, "OutputName", names, "InputName", names)
pub(crate) fn iddata_builtin(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let y = as_channels(a.first().ok_or_else(|| Error::msg("iddata(y, u, Ts) needs the output data"))?.to_matrix()?);
    let u = match a.get(1) {
        Some(v) if v.text().is_none() => as_channels(v.to_matrix()?),
        _ => Matrix::zeros(y.rows, 0),
    };
    let u = if u.is_empty() { Matrix::zeros(y.rows, 0) } else { u };
    if u.rows != y.rows {
        return Err(Error::msg(format!("iddata: y has {} samples and u {}: they need the same number of rows", y.rows, u.rows)));
    }
    let mut ts = 1.0;
    let mut i = 2;
    if let Some(v) = a.get(2) {
        if v.text().is_none() {
            ts = v.as_scalar()?;
            i = 3;
        }
    }
    if !(ts > 0.0 && ts.is_finite()) {
        return Err(Error::msg("iddata: the sample time Ts must be a positive number"));
    }
    let mut out_names: Vec<String> = (1..=y.cols).map(|k| format!("y{k}")).collect();
    let mut in_names: Vec<String> = (1..=u.cols).map(|k| format!("u{k}")).collect();
    while i < a.len() {
        let opt = a[i].text().ok_or_else(|| Error::msg(format!("iddata: argument {} should be an option name", i + 1)))?.to_lowercase();
        let v = a.get(i + 1).ok_or_else(|| Error::msg(format!("iddata: option \"{opt}\" needs a value")))?;
        match opt.as_str() {
            "outputname" => out_names = names_from(v, y.cols, "OutputName")?,
            "inputname" => in_names = names_from(v, u.cols, "InputName")?,
            "ts" => {
                ts = v.as_scalar()?;
                if !(ts > 0.0 && ts.is_finite()) {
                    return Err(Error::msg("iddata: the sample time Ts must be a positive number"));
                }
            }
            other => return Err(Error::msg(format!("iddata: unknown option \"{other}\"")).hint("options: \"OutputName\", \"InputName\", \"Ts\"")),
        }
        i += 2;
    }
    Ok(vec![object_val(IdData(Rc::new(IdInner { y, u, ts, out_names, in_names })))])
}

// ---------------------------------------------------------------- arx and tfest on data

/// The data of arx(...)/tfest(...): an iddata object, or y, u, Ts (columns are channels).
/// Returns the outputs, the inputs, Ts and the index of the next argument.
/// Outputs and inputs (one vector per channel), Ts, and where the next argument starts.
type Channels = (Vec<Vec<f64>>, Vec<Vec<f64>>, f64, usize);

fn ident_data(a: &[Value], fname: &str) -> Result<Channels> {
    if let Some(d) = a.first().and_then(iddata_of) {
        return Ok((IdData::channels(&d.0.y), IdData::channels(&d.0.u), d.0.ts, 1));
    }
    let get = |i: usize, what: &str| -> Result<Matrix> {
        Ok(as_channels(a.get(i).ok_or_else(|| Error::msg(format!("{fname}(y, u, Ts, ...) needs {what}")).hint(format!("or {fname}(data, ...) with data = iddata(y, u, Ts)")))?.to_matrix()?))
    };
    let (y, u) = (get(0, "the output data y")?, get(1, "the input data u")?);
    if y.rows != u.rows {
        return Err(Error::msg(format!("y has {} samples and u {}: they need the same number of rows", y.rows, u.rows)));
    }
    let ts = a.get(2).ok_or_else(|| Error::msg(format!("{fname}(y, u, Ts, ...) needs the sample time Ts")))?.as_scalar()?;
    Ok((IdData::channels(&y), IdData::channels(&u), ts, 3))
}

/// A whole-number order matrix with `rows`×`cols` entries (a scalar fills it).
fn order_matrix(v: &Value, rows: usize, cols: usize, what: &str, diagonal: bool) -> Result<Vec<Vec<usize>>> {
    let m = v.to_matrix()?;
    if m.data.iter().any(|&x| !(0.0..=50.0).contains(&x) || x.fract() != 0.0) {
        return Err(Error::msg(format!("the orders {what} must be whole numbers from 0 to 50")));
    }
    if m.numel() == 1 {
        let k = m.data[0] as usize;
        return Ok((0..rows).map(|i| (0..cols).map(|j| if diagonal && i != j { 0 } else { k }).collect()).collect());
    }
    if m.rows != rows || m.cols != cols {
        return Err(Error::msg(format!("{what} must be {rows}×{cols} (or one number), got {}×{}", m.rows, m.cols)));
    }
    Ok((0..rows).map(|i| (0..cols).map(|j| m.get(i, j) as usize).collect()).collect())
}

/// [G, fit] = arx(data, orders) or arx(y, u, Ts, orders), MIMO.
pub(crate) fn arx_builtin(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let (y, u, ts, i) = ident_data(&a, "arx")?;
    let (ny, nu) = (y.len(), u.len());
    if nu == 0 {
        return Err(Error::msg("arx needs input data (a model with an input term)"));
    }
    let (na, nb, nk) = if a.get(i).is_some_and(|v| v.text().is_some()) {
        // "na", na, "nb", nb, "nk", nk
        let (mut na, mut nb, mut nk) = (None, None, None);
        let mut k = i;
        while k < a.len() {
            let name = a[k].text().ok_or_else(|| Error::msg("arx: expected \"na\", \"nb\" or \"nk\""))?.to_lowercase();
            let v = a.get(k + 1).ok_or_else(|| Error::msg(format!("arx: \"{name}\" needs a value")))?;
            match name.as_str() {
                "na" => na = Some(order_matrix(v, ny, ny, "na", true)?),
                "nb" => nb = Some(order_matrix(v, ny, nu, "nb", false)?),
                "nk" => nk = Some(order_matrix(v, ny, nu, "nk", false)?),
                other => return Err(Error::msg(format!("arx: unknown option \"{other}\"")).hint("\"na\", \"nb\" and \"nk\"")),
            }
            k += 2;
        }
        (na.unwrap_or_else(|| vec![vec![0; ny]; ny]), nb.ok_or_else(|| Error::msg("arx: give \"nb\""))?, nk.unwrap_or_else(|| vec![vec![1; nu]; ny]))
    } else {
        let o = a.get(i).ok_or_else(|| Error::msg("arx needs the orders [na nb nk]").hint("e.g. arx(data, [2 2 1])"))?.to_matrix()?;
        let whole = |x: f64| (0.0..=50.0).contains(&x) && x.fract() == 0.0;
        if !o.data.iter().all(|&x| whole(x)) {
            return Err(Error::msg("the orders must be whole numbers from 0 to 50").hint("e.g. arx(y, u, 0.1, [2 2 1])"));
        }
        let at = |r: usize, c: usize| o.get(r, c) as usize;
        if o.numel() == 3 {
            // one of each, for every output and input (A diagonal)
            let (p, q, d) = (o.data[0] as usize, o.data[1] as usize, o.data[2] as usize);
            ((0..ny).map(|r| (0..ny).map(|c| if r == c { p } else { 0 }).collect()).collect(), vec![vec![q; nu]; ny], vec![vec![d; nu]; ny])
        } else if o.rows == ny && o.cols == ny + 2 * nu {
            // [na nb nk] with na ny×ny, nb and nk ny×nu (MISO: [na nb1 … nbm nk1 … nkm])
            (
                (0..ny).map(|r| (0..ny).map(|c| at(r, c)).collect()).collect(),
                (0..ny).map(|r| (0..nu).map(|c| at(r, ny + c)).collect()).collect(),
                (0..ny).map(|r| (0..nu).map(|c| at(r, ny + nu + c)).collect()).collect(),
            )
        } else {
            return Err(Error::msg(format!("the orders must be [na nb nk] (three numbers) or a {ny}×{} matrix [na nb nk] (na {ny}×{ny}, nb and nk {ny}×{nu})", ny + 2 * nu)));
        }
    };
    let (g, fit) = super::ident::arx_mimo(&y, &u, ts, &na, &nb, &nk)?;
    Ok(vec![Value::Sys(Rc::new(g)), fit_value(fit)])
}

fn fit_value(fit: Vec<f64>) -> Value {
    if fit.len() == 1 { Value::scalar(fit[0]) } else { Value::Num(Matrix::col_vec(fit)) }
}

/// The delay matrix of tfest (scalar, 1×nu or ny×nu; NaN means "estimate") as one delay per input.
/// The delays of tfest, one row per output (seconds; NaN to estimate): one number, one per
/// input (the same for every output), or an ny×nu matrix of input-output pair delays.
fn delay_arg(v: &Value, ny: usize, nu: usize, what: &str) -> Result<Vec<Vec<f64>>> {
    let m = v.to_matrix()?;
    if m.data.iter().any(|&d| !(d.is_nan() || (d >= 0.0 && d.is_finite()))) {
        return Err(Error::msg(format!("tfest: {what} must be zero or positive (in seconds), or NaN to estimate it")));
    }
    if m.numel() == 1 {
        return Ok(vec![vec![m.data[0]; nu]; ny]);
    }
    if m.rows * m.cols == nu && (m.rows == 1 || m.cols == 1) && (what == "InputDelay" || ny == 1) {
        return Ok(vec![m.data.to_vec(); ny]);
    }
    if m.rows == ny && m.cols == nu && what == "IODelay" {
        return Ok((0..ny).map(|i| (0..nu).map(|j| m.get(i, j)).collect()).collect());
    }
    if what == "InputDelay" {
        return Err(Error::msg(format!("tfest: InputDelay must be one number or one per input ({nu})")).hint("delays of single input-output pairs: \"IODelay\", an ny×nu matrix"));
    }
    Err(Error::msg(format!("tfest: {what} must be one number, one per input, or {ny}×{nu}")))
}

/// The sum of squared simulation errors of a fit, from its fit percentage.
fn sse_of(y: &[f64], fit: f64) -> f64 {
    let mean = y.iter().sum::<f64>() / y.len() as f64;
    let s: f64 = y.iter().map(|v| (v - mean) * (v - mean)).sum();
    let e = 1.0 - fit / 100.0;
    e * e * s
}

type TfFits = (Vec<Vec<super::lti::Lti>>, Vec<f64>, f64);

/// Every output fitted with the delays `tau`: the models, the fits and the total squared error.
fn tfest_all(y: &[Vec<f64>], u: &[Vec<f64>], ts: f64, np: &[Vec<usize>], nz: &[Vec<usize>], tau: &[f64]) -> Result<TfFits> {
    let mut gs = Vec::new();
    let mut fits = Vec::new();
    let mut sse = 0.0;
    for r in 0..y.len() {
        let (g, fit) = super::ident::tfest_miso(&y[r], u, ts, &np[r], &nz[r], tau)?;
        sse += sse_of(&y[r], fit);
        gs.push(g);
        fits.push(fit);
    }
    Ok((gs, fits, sse))
}

/// The delays marked NaN, estimated one input at a time: whole samples by ARX models
/// (each candidate nk), then the fraction by the continuous fit's error on a grid around it
/// and golden-section search.
fn estimate_delays(y: &[Vec<f64>], u: &[Vec<f64>], ts: f64, np: &[Vec<usize>], nz: &[Vec<usize>], tau: &mut [f64]) -> Result<()> {
    let (ny, nu) = (y.len(), u.len());
    let n = y[0].len();
    let unknown: Vec<usize> = (0..nu).filter(|&j| tau[j].is_nan()).collect();
    for &j in &unknown {
        tau[j] = 0.0;
    }
    let p = np.iter().flatten().copied().max().unwrap_or(1).max(1);
    let dmax = (n / 10).clamp(1, 40);
    for &j in &unknown {
        // whole samples: ARX with nk = d for input j (others at their delays)
        let mut best: Option<(f64, usize)> = None;
        for d in 0..=dmax {
            let nk: Vec<Vec<usize>> = (0..ny).map(|_| (0..nu).map(|c| if c == j { d } else { 1 + (tau[c] / ts + 1e-9).floor() as usize }).collect()).collect();
            let na: Vec<Vec<usize>> = (0..ny).map(|r| (0..ny).map(|c| if r == c { p } else { 0 }).collect()).collect();
            let nb = vec![vec![p + 1; nu]; ny];
            let Ok((_, fits)) = super::ident::arx_mimo(y, u, ts, &na, &nb, &nk) else { continue };
            let sse: f64 = (0..ny).map(|r| sse_of(&y[r], fits[r])).sum();
            if sse.is_finite() && best.is_none_or(|b| sse < b.0 * (1.0 - 1e-9)) {
                best = Some((sse, d));
            }
        }
        let d = best.map_or(1, |b| b.1) as f64;
        // fraction: a grid of half samples over [d − 3, d + 1] samples, moved while its best
        // point is at an end, then golden-section search around the best point
        let eval = |t: f64| -> f64 {
            let mut tt = tau.to_vec();
            tt[j] = t;
            tfest_all(y, u, ts, np, nz, &tt).map_or(f64::INFINITY, |r| r.2)
        };
        let h = 0.5 * ts;
        let mut grid: Vec<f64> = (0..=8).map(|k| ((d - 3.0) * ts).max(0.0) + h * k as f64).collect();
        let mut vals: Vec<f64> = grid.iter().map(|&t| eval(t)).collect();
        let tmax = (n as f64 / 4.0) * ts;
        loop {
            let kb = (0..grid.len()).min_by(|&a, &b| vals[a].total_cmp(&vals[b])).unwrap_or(0);
            if kb == 0 && grid[0] > 0.0 {
                let t = (grid[0] - h).max(0.0);
                grid.insert(0, t);
                vals.insert(0, eval(t));
            } else if kb == grid.len() - 1 && grid[kb] + h <= tmax {
                let t = grid[kb] + h;
                grid.push(t);
                vals.push(eval(t));
            } else {
                break;
            }
        }
        let kbest = (0..grid.len()).min_by(|&a, &b| vals[a].total_cmp(&vals[b])).unwrap_or(0);
        let (mut a, mut b) = (grid[kbest.saturating_sub(1)], grid[(kbest + 1).min(grid.len() - 1)]);
        let g = (5f64.sqrt() - 1.0) / 2.0;
        let (mut c, mut dd) = (b - g * (b - a), a + g * (b - a));
        let (mut fc, mut fd) = (eval(c), eval(dd));
        while b - a > 1e-3 * ts {
            if fc < fd {
                b = dd;
                dd = c;
                fd = fc;
                c = b - g * (b - a);
                fc = eval(c);
            } else {
                a = c;
                c = dd;
                fc = fd;
                dd = a + g * (b - a);
                fd = eval(dd);
            }
        }
        let t = 0.5 * (a + b);
        let ft = eval(t);
        tau[j] = if vals[kbest] < ft { grid[kbest] } else { t };
        // a delay within a thousandth of a sample of zero is zero
        if tau[j] < 1e-3 * ts {
            tau[j] = 0.0;
        }
    }
    Ok(())
}

/// [G, fit] = tfest(data, np, nz, iodelay) or tfest(y, u, Ts, np, nz, iodelay), MIMO: each output
/// fitted on its own, with all the inputs together. Delays (seconds, NaN to estimate) are per input.
pub(crate) fn tfest_data(a: &[Value]) -> Result<Vec<Value>> {
    let (y, u, ts, i) = ident_data(a, "tfest")?;
    let (ny, nu) = (y.len(), u.len());
    if nu == 0 {
        return Err(Error::msg("tfest needs input data"));
    }
    let np = order_matrix(a.get(i).ok_or_else(|| Error::msg("tfest needs the number of poles"))?, ny, nu, "np", false)?;
    let mut k = i + 1;
    let nz = match a.get(k) {
        Some(v) if v.text().is_none() => {
            k += 1;
            order_matrix(v, ny, nu, "nz", false)?
        }
        _ => np.iter().map(|r| r.iter().map(|p| p.saturating_sub(1)).collect()).collect(),
    };
    let mut tau = vec![vec![0.0; nu]; ny];
    // pair delays come out as IODelay, delays per input as InputDelay
    let mut pairs = false;
    if let Some(v) = a.get(k) {
        if v.text().is_none() {
            tau = delay_arg(v, ny, nu, "IODelay")?;
            pairs = true;
            k += 1;
        }
    }
    while k < a.len() {
        let name = a[k].text().ok_or_else(|| Error::msg(format!("tfest: argument {} should be an option name", k + 1)))?.to_lowercase();
        let v = a.get(k + 1).ok_or_else(|| Error::msg(format!("tfest: option \"{name}\" needs a value")))?;
        match name.as_str() {
            "inputdelay" => {
                tau = delay_arg(v, ny, nu, "InputDelay")?;
                pairs = false;
            }
            "iodelay" => {
                tau = delay_arg(v, ny, nu, "IODelay")?;
                pairs = true;
            }
            other => return Err(Error::msg(format!("tfest: unknown option \"{other}\"")).hint("options: \"InputDelay\", \"IODelay\" (seconds; NaN to estimate)")),
        }
        k += 2;
    }
    // each output is fitted on its own, with its own delays
    let (mut gs, mut fits) = (Vec::new(), Vec::new());
    for r in 0..ny {
        let yr = &y[r..=r];
        let (npr, nzr) = (&np[r..=r], &nz[r..=r]);
        if tau[r].iter().any(|d| d.is_nan()) {
            if !pairs && r > 0 {
                // one delay per input: estimated once, from all the outputs together
                tau[r] = tau[0].clone();
            } else if !pairs {
                estimate_delays(&y, &u, ts, &np, &nz, &mut tau[0])?;
            } else {
                estimate_delays(yr, &u, ts, npr, nzr, &mut tau[r])?;
            }
        }
        let (mut g1, mut f1, _) = tfest_all(yr, &u, ts, npr, nzr, &tau[r])?;
        gs.push(g1.remove(0));
        fits.push(f1.remove(0));
    }
    let (mut nums, mut dens) = (vec![Vec::new(); ny * nu], vec![Vec::new(); ny * nu]);
    for (r, row) in gs.iter().enumerate() {
        for (c, g) in row.iter().enumerate() {
            let (n, d) = g.without_delays().tf_data()?;
            nums[c * ny + r] = n;
            dens[c * ny + r] = d;
        }
    }
    let mut g = super::lti::Lti::tf_matrix(ny, nu, nums, dens, 0.0)?;
    if tau.iter().flatten().any(|&d| d > 0.0) {
        g = if pairs && ny > 1 {
            g.with_io_delay((0..nu).flat_map(|j| tau.iter().map(move |row| row[j])).collect())?
        } else {
            g.with_delays(tau[0].clone(), vec![])?
        };
    }
    Ok(vec![Value::Sys(Rc::new(g)), fit_value(fits)])
}

// ---------------------------------------------------------------- oe and armax

/// The orders of `oe`, `armax` or `bj` for each output: one number each ([nb nf nk],
/// [na nb nc nk] or [na nc] for a time series, [nb nc nd nf nk]), the per-output matrix, or
/// name-value pairs.
fn poly_orders(a: &[Value], i: usize, ny: usize, nu: usize, fname: &str) -> Result<Vec<super::polyest::Orders>> {
    let names: &[&str] = match fname {
        "oe" => &["nb", "nf", "nk"],
        "bj" => &["nb", "nc", "nd", "nf", "nk"],
        _ if nu == 0 => &["na", "nc"],
        _ => &["na", "nb", "nc", "nk"],
    };
    let example = match fname {
        "oe" => "oe(data, [nb nf nk]), e.g. oe(data, [2 2 1])",
        "bj" => "bj(data, [nb nc nd nf nk]), e.g. bj(data, [2 1 1 2 1])",
        _ if nu == 0 => "armax(data, [na nc]) for a time series, e.g. armax(data, [2 1])",
        _ => "armax(data, [na nb nc nk]), e.g. armax(data, [2 2 1 1])",
    };
    let mut na = vec![0; ny];
    let mut nc = vec![0; ny];
    let mut nd = vec![0; ny];
    let mut nb = vec![vec![1; nu]; ny];
    let mut nf = vec![vec![0; nu]; ny];
    let mut nk = vec![vec![1; nu]; ny];
    let diag_of = |m: Vec<Vec<usize>>, what: &str| -> Result<Vec<usize>> {
        if m.iter().enumerate().any(|(r, row)| row.iter().enumerate().any(|(c, &v)| r != c && v != 0)) {
            return Err(Error::msg(format!("{fname}: {what} must be diagonal (each output has its own A)")));
        }
        Ok((0..ny).map(|r| m[r][r]).collect())
    };
    let col = |v: &Value, what: &str| -> Result<Vec<usize>> { Ok(order_matrix(v, ny, 1, what, false)?.into_iter().map(|r| r[0]).collect()) };
    if a.get(i).is_some_and(|v| v.text().is_some()) {
        let mut seen_nb = nu == 0;
        let mut k = i;
        while k < a.len() {
            let name = a[k].text().ok_or_else(|| Error::msg(format!("{fname}: expected an order name ({})", names.join(", "))))?.to_lowercase();
            let v = a.get(k + 1).ok_or_else(|| Error::msg(format!("{fname}: \"{name}\" needs a value")))?;
            if !names.contains(&name.as_str()) {
                return Err(Error::msg(format!("{fname}: unknown option \"{name}\"")).hint(format!("orders: {}", names.join(", "))));
            }
            match name.as_str() {
                "na" => na = diag_of(order_matrix(v, ny, ny, "na", true)?, "na")?,
                "nc" => nc = col(v, "nc")?,
                "nd" => nd = col(v, "nd")?,
                "nf" => nf = order_matrix(v, ny, nu, "nf", false)?,
                "nb" => {
                    nb = order_matrix(v, ny, nu, "nb", false)?;
                    seen_nb = true;
                }
                _ => nk = order_matrix(v, ny, nu, "nk", false)?,
            }
            k += 2;
        }
        if !seen_nb {
            return Err(Error::msg(format!("{fname}: give \"nb\"")));
        }
    } else {
        let o = a.get(i).ok_or_else(|| Error::msg(format!("{fname} needs the model orders")).hint(example))?.to_matrix()?;
        if o.data.iter().any(|&x| !(0.0..=50.0).contains(&x) || x.fract() != 0.0) {
            return Err(Error::msg("the orders must be whole numbers from 0 to 50").hint(example));
        }
        let at = |r: usize, c: usize| o.get(r, c) as usize;
        let v: Vec<usize> = o.data.iter().map(|&x| x as usize).collect();
        // columns of the per-output matrix: (name, width)
        let layout: Vec<(&str, usize)> = match fname {
            "oe" => vec![("nb", nu), ("nf", nu), ("nk", nu)],
            "bj" => vec![("nb", nu), ("nc", 1), ("nd", 1), ("nf", nu), ("nk", nu)],
            _ if nu == 0 => vec![("na", ny), ("nc", 1)],
            _ => vec![("na", ny), ("nb", nu), ("nc", 1), ("nk", nu)],
        };
        let width: usize = layout.iter().map(|l| l.1).sum();
        let scalars = o.numel() == names.len() && !(o.rows == ny && o.cols == width && ny > 1);
        if !scalars && !(o.rows == ny && o.cols == width) {
            return Err(Error::msg(format!("the orders must be {} numbers or a {ny}×{width} matrix [{}]", names.len(), names.join(" "))).hint(example));
        }
        let mut na_m = vec![vec![0; ny]; ny];
        let mut c0 = 0;
        for (name, w) in layout {
            for r in 0..ny {
                let vals: Vec<usize> = if scalars {
                    let s = v[names.iter().position(|n| *n == name).unwrap_or(0)];
                    if name == "na" { (0..w).map(|c| if c == r { s } else { 0 }).collect() } else { vec![s; w] }
                } else {
                    (0..w).map(|c| at(r, c0 + c)).collect()
                };
                match name {
                    "na" => na_m[r] = vals,
                    "nb" => nb[r] = vals,
                    "nc" => nc[r] = vals[0],
                    "nd" => nd[r] = vals[0],
                    "nf" => nf[r] = vals,
                    _ => nk[r] = vals,
                }
            }
            c0 += w;
        }
        if names.contains(&"na") {
            na = diag_of(na_m, "na")?;
        }
    }
    Ok((0..ny).map(|r| super::polyest::Orders { na: na[r], nb: nb[r].clone(), nc: nc[r], nd: nd[r], nf: nf[r].clone(), nk: nk[r].clone() }).collect())
}

/// The data of a time-series estimator: an iddata object, or a vector or matrix (Ts = 1).
/// Outputs, inputs (none for a time series) and sample time.
type Series = (Vec<Vec<f64>>, Vec<Vec<f64>>, f64);

fn series_data(a: &[Value], fname: &str) -> Result<Series> {
    match a.first() {
        Some(v) if iddata_of(v).is_some() => {
            let d = iddata_of(v).unwrap_or_else(|| unreachable!());
            Ok((IdData::channels(&d.0.y), IdData::channels(&d.0.u), d.0.ts))
        }
        Some(v) => Ok((IdData::channels(&as_channels(v.to_matrix()?)), Vec::new(), 1.0)),
        None => Err(Error::msg(format!("{fname} needs data"))),
    }
}

/// [sys, fit] = oe(data, [nb nf nk]), armax(data, [na nb nc nk]) (or [na nc] for a time series)
/// and bj(data, [nb nc nd nf nk]).
pub(crate) fn polyest_builtin(a: &[Value], fname: &str) -> Result<Vec<Value>> {
    let (y, u, ts, i) = match a.first() {
        Some(v) if iddata_of(v).is_none() && fname == "armax" && a.len() == 2 => {
            let (y, u, ts) = series_data(a, fname)?;
            (y, u, ts, 1)
        }
        _ => ident_data(a, fname)?,
    };
    if !(ts > 0.0 && ts.is_finite()) {
        return Err(Error::msg("the sample time Ts must be a positive number"));
    }
    if u.is_empty() && fname != "armax" {
        return Err(Error::msg(format!("{fname} needs input data")).hint("for a time series use ar(data, n) or armax(data, [na nc])"));
    }
    let orders = poly_orders(a, i, y.len(), u.len(), fname)?;
    let mut fits = Vec::new();
    for (r, o) in orders.into_iter().enumerate() {
        let p = match fname {
            "oe" => super::polyest::oe_miso(&y[r], &u, &o.nb, &o.nf, &o.nk)?,
            "bj" => super::polyest::bj_miso(&y[r], &u, &o.nb, o.nc, o.nd, &o.nf, &o.nk)?,
            _ => super::polyest::armax_miso(&y[r], &u, o.na, &o.nb, o.nc, &o.nk)?,
        };
        fits.push((o, p));
    }
    let (g, fit) = super::polyest::assemble(&fits, &y, &u, ts)?;
    Ok(vec![Value::Sys(Rc::new(g)), fit_value(fit)])
}

/// [sys, fit] = ar(data, n, method): an AR model A(q) y = e of each output of a time series.
pub(crate) fn ar_builtin(a: &[Value]) -> Result<Vec<Value>> {
    crate::arity::at_most("ar", 3, a.len())?;
    let (y, u, ts) = series_data(a, "ar")?;
    if !u.is_empty() {
        return Err(Error::msg("ar estimates a model of a time series: the data must have no inputs").hint("use data(:, :, []) to drop the inputs, or arx for a model with inputs"));
    }
    let n = a.get(1).ok_or_else(|| Error::msg("ar(data, n) needs the order n"))?.as_scalar()?;
    if !(1.0..=100.0).contains(&n) || n.fract() != 0.0 {
        return Err(Error::msg("the AR order must be a whole number from 1 to 100"));
    }
    let method = match a.get(2) {
        Some(v) => v.text().ok_or_else(|| Error::msg("ar: the method must be text (\"fb\", \"ls\", \"yw\" or \"burg\")"))?.to_lowercase(),
        None => "fb".to_string(),
    };
    let mut fits = Vec::new();
    for yr in &y {
        let a = super::polyest::ar_fit(yr, n as usize, &method)?;
        let o = super::polyest::Orders { na: a.len(), nb: vec![], nc: 0, nd: 0, nf: vec![], nk: vec![] };
        fits.push((o, super::polyest::Polys { a, b: vec![], c: vec![], d: vec![], f: vec![] }));
    }
    let (g, fit) = super::polyest::assemble(&fits, &y, &u, ts)?;
    Ok(vec![Value::Sys(Rc::new(g)), fit_value(fit)])
}
