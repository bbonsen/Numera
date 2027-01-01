//! Uncertain systems: `ureal` parameters and `ultidyn` dynamics, kept as a linear
//! fractional transformation (LFT). The model is a delay-free state-space system P whose
//! first inputs w and first outputs z are closed through the normalized uncertainty
//! w = Δ z, Δ = diag(Δ₁, Δ₂, …), one block per occurrence of an atom:
//!
//! - `ureal` k: δ ∈ [-1, 1] scaled so that k = nominal + s·δ; for an asymmetric range
//!   [lo, hi] the scale is s = max(hi - nominal, nominal - lo), so the real range is a
//!   sub-interval [δlo, δhi] of [-1, 1] (robustness analysis over [-1, 1] is then conservative).
//! - `ultidyn` (rows × cols, bound b): any stable Δ with ‖Δ‖∞ ≤ 1, scaled by b inside P.
//!
//! δ = 0, Δ = 0 is the nominal system, so the nominal model is the u → y block of P.
//! An atom that appears several times (k·k, or k in several entries) is one repeated block.

use super::la::{self, mm};
use super::lti::{self, Lti, Model, SsData};
use crate::error::{Error, Result};
use crate::matrix::Matrix;

#[derive(Clone, Debug, PartialEq)]
pub enum AtomKind {
    Real { nominal: f64, lo: f64, hi: f64 },
    Dyn { rows: usize, cols: usize, bound: f64 },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Atom {
    pub name: String,
    pub kind: AtomKind,
}

impl Atom {
    /// (rows of Δ = channels into w, cols of Δ = channels from z)
    pub fn size(&self) -> (usize, usize) {
        match self.kind {
            AtomKind::Real { .. } => (1, 1),
            AtomKind::Dyn { rows, cols, .. } => (rows, cols),
        }
    }
    pub fn is_real(&self) -> bool {
        matches!(self.kind, AtomKind::Real { .. })
    }
    /// Scale s of a real atom: value = nominal + s·δ.
    pub fn scale(&self) -> f64 {
        match self.kind {
            AtomKind::Real { nominal, lo, hi } => (hi - nominal).max(nominal - lo),
            AtomKind::Dyn { bound, .. } => bound,
        }
    }
    /// Normalized range of a real atom, inside [-1, 1].
    pub fn delta_range(&self) -> (f64, f64) {
        match self.kind {
            AtomKind::Real { nominal, lo, hi } => {
                let s = self.scale();
                ((lo - nominal) / s, (hi - nominal) / s)
            }
            AtomKind::Dyn { .. } => (-1.0, 1.0),
        }
    }
    /// Actual value of a real atom for a normalized δ.
    pub fn value(&self, delta: f64) -> f64 {
        match self.kind {
            AtomKind::Real { nominal, .. } => nominal + self.scale() * delta,
            AtomKind::Dyn { .. } => delta,
        }
    }
    pub fn describe(&self, count: usize) -> String {
        let times = if count == 1 { "1 occurrence".to_string() } else { format!("{count} occurrences") };
        match self.kind {
            AtomKind::Real { nominal, lo, hi } => {
                format!("{}: real, nominal = {}, range [{}, {}], {times}", self.name, lti::fmt_c(nominal), lti::fmt_c(lo), lti::fmt_c(hi))
            }
            AtomKind::Dyn { rows, cols, bound } => format!("{}: {rows}×{cols} LTI dynamics, gain ≤ {}, {times}", self.name, lti::fmt_c(bound)),
        }
    }
}

/// The LFT data of an uncertain system (see the module comment).
#[derive(Clone, Debug, PartialEq)]
pub struct Unc {
    pub a: Matrix,
    pub b: Matrix,
    pub c: Matrix,
    pub d: Matrix,
    /// atom index of each occurrence, in channel order
    pub occ: Vec<usize>,
    pub atoms: Vec<Atom>,
    /// An uncertain frd model (`frd(usys, w)`): the response of P (inputs [w; u], outputs
    /// [z; y]) at the data's frequencies, in place of the state-space core (then a, b and c
    /// are empty and d only gives the sizes). See `ufrd.rs`.
    pub data: Option<Box<super::frd::Frd>>,
}

impl Unc {
    /// (number of w channels, number of z channels)
    pub fn nwz(&self) -> (usize, usize) {
        self.occ.iter().fold((0, 0), |(w, z), &k| {
            let (r, c) = self.atoms[k].size();
            (w + r, z + c)
        })
    }
    /// (outputs, inputs) of the system seen from outside.
    pub fn io(&self) -> (usize, usize) {
        let (nw, nz) = self.nwz();
        (self.d.rows - nz, self.d.cols - nw)
    }
    pub fn nominal(&self, ts: f64) -> Result<Lti> {
        let (nw, nz) = self.nwz();
        let (n, (p, m)) = (self.a.rows, self.io());
        if self.data.is_some() {
            return super::frd::index(&self.plant(ts)?, &(nz..nz + p).collect::<Vec<_>>(), &(nw..nw + m).collect::<Vec<_>>());
        }
        Lti::ss(self.a.clone(), la::part(&self.b, 0, n, nw, nw + m), la::part(&self.c, nz, nz + p, 0, n), la::part(&self.d, nz, nz + p, nw, nw + m), ts)
    }
    pub fn occurrences(&self, atom: usize) -> usize {
        self.occ.iter().filter(|&&k| k == atom).count()
    }
    /// M(s): the map w → z the uncertainty sees, with the system's own inputs and outputs left open.
    pub fn m11(&self, ts: f64) -> Result<Lti> {
        let (nw, nz) = self.nwz();
        if self.data.is_some() {
            return super::frd::index(&self.plant(ts)?, &(0..nz).collect::<Vec<_>>(), &(0..nw).collect::<Vec<_>>());
        }
        let n = self.a.rows;
        Lti::ss(self.a.clone(), la::part(&self.b, 0, n, 0, nw), la::part(&self.c, 0, nz, 0, n), la::part(&self.d, 0, nz, 0, nw), ts)
    }
    /// P as a plain state-space system, inputs [w; u], outputs [z; y].
    pub fn plant(&self, ts: f64) -> Result<Lti> {
        if let Some(f) = &self.data {
            return super::frd::new(f.w.clone(), f.re.clone(), f.im.clone(), ts);
        }
        Lti::ss(self.a.clone(), self.b.clone(), self.c.clone(), self.d.clone(), ts)
    }
    pub fn display(&self, name: &str, ts: f64) -> String {
        let (p, m) = self.io();
        let plural = |k: usize, w: &str| format!("{k} {w}{}", if k == 1 { "" } else { "s" });
        let time = if ts > 0.0 { format!("discrete, Ts = {}", lti::fmt_c(ts)) } else { "continuous".into() };
        let lead = if name.is_empty() { String::new() } else { format!("{name} = ") };
        let what = if let Some(f) = &self.data {
            format!("uncertain frequency-response data: {} {},", f.w.len(), if f.w.len() == 1 { "frequency" } else { "frequencies" })
        } else if self.a.rows == 0 { "uncertain matrix:".to_string() } else { format!("uncertain state-space model: {},", plural(self.a.rows, "state")) };
        let mut s = format!("{lead}{what} {}, {} ({time})\n  Uncertain blocks:\n", plural(m, "input"), plural(p, "output"));
        for (k, at) in self.atoms.iter().enumerate() {
            s.push_str(&format!("    {}\n", at.describe(self.occurrences(k))));
        }
        let nm = if name.is_empty() { "sys" } else { name };
        s.push_str(&format!("  ({nm}.NominalValue is the nominal model; usample({nm}) draws instances)\n"));
        s
    }
}

pub fn is_unc(g: &Lti) -> bool {
    g.is_unc()
}

/// An uncertain system as an LFT (a proper rational form is converted).
pub fn as_lft(g: &Lti) -> Result<Lti> {
    match &g.model {
        Model::URat { num, den } => rat_to_lft(num, den, g.ts),
        _ => Ok(g.clone()),
    }
}

// ------------------------------------------------------------ rational form

type Rat = (Vec<Lti>, Vec<Lti>);

fn coef_is_zero(c: &Lti) -> bool {
    !c.is_unc() && c.ss_data().map(|d| d.3.data.first().copied().unwrap_or(0.0) == 0.0).unwrap_or(false)
}

/// A SISO operand as a rational function with (possibly uncertain) static coefficients.
fn rat_of(g: &Lti) -> Option<Rat> {
    if !g.is_siso() || g.has_delay() {
        return None;
    }
    match &g.model {
        Model::URat { num, den } => Some((num.clone(), den.clone())),
        Model::Unc(_) if g.is_static() => Some((vec![retime(g.clone(), 0.0)], vec![Lti::gain(1.0, 0.0)])),
        Model::Unc(_) => None,
        _ => {
            let (n, d) = g.tf_data().ok()?;
            Some((n.iter().map(|&x| Lti::gain(x, 0.0)).collect(), d.iter().map(|&x| Lti::gain(x, 0.0)).collect()))
        }
    }
}

fn padd(a: &[Lti], b: &[Lti], sign: f64) -> Result<Vec<Lti>> {
    let n = a.len().max(b.len());
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let x = (i + a.len()).checked_sub(n).map(|k| &a[k]);
        let y = (i + b.len()).checked_sub(n).map(|k| &b[k]);
        out.push(match (x, y) {
            (Some(x), Some(y)) if coef_is_zero(y) => x.clone(),
            (Some(x), Some(y)) if coef_is_zero(x) => series(y, &Lti::gain(sign, 0.0))?,
            (Some(x), Some(y)) => parallel(x, y, sign)?,
            (Some(x), None) => x.clone(),
            (None, Some(y)) => series(y, &Lti::gain(sign, 0.0))?,
            (None, None) => unreachable!(),
        });
    }
    Ok(ptrim(out))
}

fn pmul(a: &[Lti], b: &[Lti]) -> Result<Vec<Lti>> {
    let mut out: Vec<Option<Lti>> = vec![None; a.len() + b.len() - 1];
    for (i, x) in a.iter().enumerate() {
        if coef_is_zero(x) {
            continue;
        }
        for (j, y) in b.iter().enumerate() {
            if coef_is_zero(y) {
                continue;
            }
            let p = series(x, y)?;
            out[i + j] = Some(match out[i + j].take() {
                Some(acc) => parallel(&acc, &p, 1.0)?,
                None => p,
            });
        }
    }
    Ok(ptrim(out.into_iter().map(|c| c.unwrap_or_else(|| Lti::gain(0.0, 0.0))).collect()))
}

fn ptrim(mut v: Vec<Lti>) -> Vec<Lti> {
    while v.len() > 1 && coef_is_zero(&v[0]) {
        v.remove(0);
    }
    v
}

fn rat_result(num: Vec<Lti>, den: Vec<Lti>, ts: f64) -> Result<Lti> {
    if num.len() <= den.len() && !coef_is_zero(&den[0]) {
        return rat_to_lft(&num, &den, ts);
    }
    Ok(Lti { model: Model::URat { num, den }, ts, in_delay: Vec::new(), out_delay: Vec::new(), noise: None, io_delay: Vec::new() })
}

fn rat_to_lft(num: &[Lti], den: &[Lti], ts: f64) -> Result<Lti> {
    if num.len() > den.len() {
        return Err(Error::msg("this uncertain transfer function is improper (more zeros than poles), so it has no state-space form")
            .hint("divide by enough poles, e.g. 1/(s + k) or (s + k)/(s + 10)"));
    }
    let row = |v: &[Lti]| -> Result<Lti> { concat(&[v.iter().map(|c| retime(c.clone(), 0.0)).collect()]) };
    tf(&row(num)?, &row(den)?, ts)
}

/// Try an operation in rational form (SISO operands only).
fn rat_op(g1: &Lti, g2: &Lti, ts: f64, f: impl Fn(Rat, Rat) -> Result<Rat>) -> Option<Result<Lti>> {
    let (a, b) = (rat_of(g1)?, rat_of(g2)?);
    Some(f(a, b).and_then(|(n, d)| rat_result(n, d, ts)))
}

fn needs_rat(g1: &Lti, g2: &Lti) -> bool {
    let improper = |g: &Lti| matches!(g.model, Model::URat { .. }) || (!g.is_unc() && g.is_siso() && g.ss_data().is_err());
    improper(g1) || improper(g2)
}

fn unc_lti(u: Unc, ts: f64) -> Lti {
    Lti { model: Model::Unc(Box::new(merge_occurrences(u))), ts, in_delay: Vec::new(), out_delay: Vec::new(), noise: None, io_delay: Vec::new() }
}

/// Two occurrences of one atom whose z channels are identical signals (equal rows of [C D])
/// receive identical w = Δz, so they can be one occurrence feeding both places. This undoes the
/// copies made when a system is used twice (as in [Wp, -Wp*G; 1, -G]): fewer, unrepeated blocks
/// make μ cheaper and less conservative, and μ-synthesis scalings exact.
fn merge_occurrences(mut u: Unc) -> Unc {
    let mut merged = false;
    loop {
        let offs = |u: &Unc| {
            let (mut w, mut z) = (vec![], vec![]);
            let (mut wi, mut zi) = (0, 0);
            for &k in &u.occ {
                let (r, c) = u.atoms[k].size();
                w.push(wi);
                z.push(zi);
                wi += r;
                zi += c;
            }
            (w, z)
        };
        let (wo, zo) = offs(&u);
        let n = u.a.rows;
        let row = |u: &Unc, i: usize| -> Vec<f64> { (0..n).map(|j| u.c.get(i, j)).chain((0..u.d.cols).map(|j| u.d.get(i, j))).collect() };
        let same = |a: &[f64], b: &[f64]| {
            let scale = a.iter().chain(b).fold(0.0f64, |m, v| m.max(v.abs())).max(1e-300);
            a.iter().zip(b).all(|(x, y)| (x - y).abs() <= 1e-10 * scale)
        };
        let mut pair = None;
        'search: for i in 0..u.occ.len() {
            for j in i + 1..u.occ.len() {
                if u.occ[i] != u.occ[j] {
                    continue;
                }
                let (_, c) = u.atoms[u.occ[i]].size();
                if (0..c).all(|q| same(&row(&u, zo[i] + q), &row(&u, zo[j] + q))) {
                    pair = Some((i, j));
                    break 'search;
                }
            }
        }
        let Some((i, j)) = pair else { break };
        let (r, c) = u.atoms[u.occ[i]].size();
        // w_j's columns join w_i's
        for q in 0..r {
            let (ci, cj) = (wo[i] + q, wo[j] + q);
            for row_i in 0..u.b.rows {
                u.b.set(row_i, ci, u.b.get(row_i, ci) + u.b.get(row_i, cj));
            }
            for row_i in 0..u.d.rows {
                u.d.set(row_i, ci, u.d.get(row_i, ci) + u.d.get(row_i, cj));
            }
        }
        let keep_cols: Vec<usize> = (0..u.d.cols).filter(|&k| k < wo[j] || k >= wo[j] + r).collect();
        let keep_rows: Vec<usize> = (0..u.d.rows).filter(|&k| k < zo[j] || k >= zo[j] + c).collect();
        let pick = |m: &Matrix, rows: &[usize], cols: &[usize]| {
            let mut out = Matrix::zeros(rows.len(), cols.len());
            for (a, &ri) in rows.iter().enumerate() {
                for (b, &cj) in cols.iter().enumerate() {
                    out.set(a, b, m.get(ri, cj));
                }
            }
            out
        };
        let all_n: Vec<usize> = (0..n).collect();
        u.b = pick(&u.b, &all_n, &keep_cols);
        u.c = pick(&u.c, &keep_rows, &all_n);
        u.d = pick(&u.d, &keep_rows, &keep_cols);
        u.occ.remove(j);
        merged = true;
    }
    if merged {
        if let Ok((a, b, c)) = la::minreal_ss(&u.a, &u.b, &u.c, lti::MINREAL_TOL) {
            u.a = a;
            u.b = b;
            u.c = c;
        }
    }
    u
}

// ------------------------------------------------------------ atoms

pub fn ureal(name: &str, nominal: f64, lo: f64, hi: f64) -> Result<Lti> {
    if !nominal.is_finite() || !lo.is_finite() || !hi.is_finite() || lo > nominal || nominal > hi || lo >= hi {
        return Err(Error::msg(format!("the range [{}, {}] must contain the nominal value {} and have some width", lti::fmt_c(lo), lti::fmt_c(hi), lti::fmt_c(nominal)))
            .hint("e.g. ureal(\"k\", 2, \"Percentage\", 20) or ureal(\"k\", 2, \"Range\", [1.5 3])"));
    }
    let at = Atom { name: name.to_string(), kind: AtomKind::Real { nominal, lo, hi } };
    let s = at.scale();
    // z = u, y = s w + nominal u
    let d = Matrix::from_rows(&[vec![0.0, 1.0], vec![s, nominal]]);
    Ok(unc_lti(Unc { a: Matrix::zeros(0, 0), b: Matrix::zeros(0, 2), c: Matrix::zeros(2, 0), d, occ: vec![0], atoms: vec![at], data: None }, 0.0))
}

pub fn ultidyn(name: &str, rows: usize, cols: usize, bound: f64, ts: f64) -> Result<Lti> {
    if rows == 0 || cols == 0 {
        return Err(Error::msg("ultidyn needs at least one input and one output"));
    }
    if !bound.is_finite() || bound <= 0.0 {
        return Err(Error::msg("the gain bound must be positive").hint("e.g. ultidyn(\"D\", [1 1], \"Bound\", 0.3)"));
    }
    let at = Atom { name: name.to_string(), kind: AtomKind::Dyn { rows, cols, bound } };
    // inputs [w (rows); u (cols)], outputs [z (cols); y (rows)]: z = u, y = bound w
    let mut d = Matrix::zeros(cols + rows, rows + cols);
    for i in 0..cols {
        d.set(i, rows + i, 1.0);
    }
    for i in 0..rows {
        d.set(cols + i, i, bound);
    }
    Ok(unc_lti(Unc { a: Matrix::zeros(0, 0), b: Matrix::zeros(0, rows + cols), c: Matrix::zeros(rows + cols, 0), d, occ: vec![0], atoms: vec![at], data: None }, ts))
}

// ------------------------------------------------------------ interconnection

/// One operand of an interconnection: its LFT data (no uncertainty for a plain system).
struct Part {
    a: Matrix,
    b: Matrix,
    c: Matrix,
    d: Matrix,
    nw: usize,
    nz: usize,
    occ: Vec<usize>,
    atoms: Vec<Atom>,
}

impl Part {
    fn io(&self) -> (usize, usize) {
        (self.d.rows - self.nz, self.d.cols - self.nw)
    }
}

fn part(g: &Lti) -> Result<Part> {
    if let Model::URat { num, den } = &g.model {
        return part(&rat_to_lft(num, den, g.ts)?);
    }
    if g.has_delay() {
        return Err(Error::msg("uncertain systems with time delays are not supported").hint("approximate the delay with pade(sys, N) first"));
    }
    if let Model::Unc(u) = &g.model {
        no_data(u)?;
        let (nw, nz) = u.nwz();
        return Ok(Part { a: u.a.clone(), b: u.b.clone(), c: u.c.clone(), d: u.d.clone(), nw, nz, occ: u.occ.clone(), atoms: u.atoms.clone() });
    }
    let (a, b, c, d) = g.ss_data()?;
    Ok(Part { a, b, c, d, nw: 0, nz: 0, occ: Vec::new(), atoms: Vec::new() })
}

/// Operations on the state-space core do not apply to an uncertain frd model.
pub(crate) fn no_data(u: &Unc) -> Result<()> {
    if u.data.is_some() {
        return Err(Error::msg("this does not work on an uncertain frd model")
            .hint("build the uncertain system first, then take frd(usys, w); usample, the nominal value and robstab, wcgain and robgain work on it"));
    }
    Ok(())
}

fn common_ts(gs: &[&Lti]) -> Result<f64> {
    let mut ts = None;
    for g in gs {
        if g.is_static() {
            continue;
        }
        match ts {
            None => ts = Some(g.ts),
            Some(t) if t != g.ts => return Err(Error::msg("cannot combine systems with different sample times").hint("convert first with c2d(sys, Ts) or d2c(sys)")),
            _ => {}
        }
    }
    Ok(ts.unwrap_or_else(|| gs.iter().map(|g| g.ts).fold(0.0, f64::max)))
}

fn put_eye(m: &mut Matrix, r0: usize, c0: usize, k: usize, v: f64) {
    for i in 0..k {
        m.set(r0 + i, c0 + i, v);
    }
}

fn place(dst: &mut Matrix, src: &Matrix, r0: usize, c0: usize) {
    for c in 0..src.cols {
        for r in 0..src.rows {
            dst.set(r0 + r, c0 + c, src.get(r, c));
        }
    }
}

/// Interconnect parts: their own inputs are driven by u_int = Mu·u_ext + Nu·y_int, the
/// outputs are y_ext = Sy·y_int (u_int, y_int: the parts' inputs and outputs stacked).
/// The uncertainty channels pass straight through, in part order.
fn assemble(parts: Vec<Part>, mu: &Matrix, nu: &Matrix, sy: &Matrix, ts: f64) -> Result<Lti> {
    // merge atoms by name
    let mut atoms: Vec<Atom> = Vec::new();
    let mut occ = Vec::new();
    for p in &parts {
        for &k in &p.occ {
            let at = &p.atoms[k];
            let idx = match atoms.iter().position(|x| x.name == at.name) {
                Some(i) if atoms[i] != *at => {
                    return Err(Error::msg(format!("two different uncertain elements are both called \"{}\"", at.name)).hint("give each uncertain element its own name"))
                }
                Some(i) => i,
                None => {
                    atoms.push(at.clone());
                    atoms.len() - 1
                }
            };
            occ.push(idx);
        }
    }
    let n: usize = parts.iter().map(|p| p.a.rows).sum();
    let nin: usize = parts.iter().map(|p| p.d.cols).sum();
    let nout: usize = parts.iter().map(|p| p.d.rows).sum();
    let (mut a, mut b, mut c, mut d) = (Matrix::zeros(n, n), Matrix::zeros(n, nin), Matrix::zeros(nout, n), Matrix::zeros(nout, nin));
    let (mut k, mut j, mut i) = (0, 0, 0);
    for p in &parts {
        place(&mut a, &p.a, k, k);
        place(&mut b, &p.b, k, j);
        place(&mut c, &p.c, i, k);
        place(&mut d, &p.d, i, j);
        k += p.a.rows;
        j += p.d.cols;
        i += p.d.rows;
    }
    let nw: usize = parts.iter().map(|p| p.nw).sum();
    let nz: usize = parts.iter().map(|p| p.nz).sum();
    let (nue, nye) = (mu.cols, sy.rows);
    // external inputs [w_all; u_ext], outputs [z_all; y_ext]
    let mut m = Matrix::zeros(nin, nw + nue);
    let mut nn = Matrix::zeros(nin, nout);
    let mut s = Matrix::zeros(nz + nye, nout);
    let (mut ci, mut co, mut wi, mut zi, mut ui, mut yi) = (0, 0, 0, 0, 0, 0);
    let (pin, pout): (Vec<usize>, Vec<usize>) = (parts.iter().map(|p| p.io().1).collect(), parts.iter().map(|p| p.io().0).collect());
    let (uoff, yoff): (Vec<usize>, Vec<usize>) = (
        pin.iter().scan(0, |acc, &x| { let o = *acc; *acc += x; Some(o) }).collect(),
        pout.iter().scan(0, |acc, &x| { let o = *acc; *acc += x; Some(o) }).collect(),
    );
    let mut yrow = vec![0; pout.iter().sum()]; // position of each y_int entry among all outputs
    for (pi, p) in parts.iter().enumerate() {
        put_eye(&mut m, ci, wi, p.nw, 1.0);
        put_eye(&mut s, zi, co, p.nz, 1.0);
        for q in 0..pout[pi] {
            yrow[yoff[pi] + q] = co + p.nz + q;
        }
        let _ = (ui, yi);
        ci += p.nw;
        wi += p.nw;
        zi += p.nz;
        co += p.nz;
        // the part's own inputs
        for q in 0..pin[pi] {
            let row = ci + q;
            for e in 0..nue {
                m.set(row, nw + e, mu.get(uoff[pi] + q, e));
            }
        }
        ci += pin[pi];
        co += pout[pi];
        ui += pin[pi];
        yi += pout[pi];
    }
    // N and S in terms of y_int positions
    let mut ci = 0;
    for (pi, p) in parts.iter().enumerate() {
        ci += p.nw;
        for q in 0..pin[pi] {
            for (yy, &pos) in yrow.iter().enumerate() {
                nn.set(ci + q, pos, nu.get(uoff[pi] + q, yy));
            }
        }
        ci += pin[pi];
    }
    for r in 0..nye {
        for (yy, &pos) in yrow.iter().enumerate() {
            s.set(nz + r, pos, sy.get(r, yy));
        }
    }
    let (a, b, c, d) = super::delay::close(&a, &b, &c, &d, &m, &nn, &s)?;
    let (a, b, c) = la::minreal_ss(&a, &b, &c, lti::MINREAL_TOL)?;
    if occ.is_empty() {
        return Lti::ss(a, b, c, d, ts);
    }
    Ok(unc_lti(Unc { a, b, c, d, occ, atoms, data: None }, ts))
}

fn eye(k: usize) -> Matrix {
    Matrix::eye(k, k)
}

fn hcat(ms: &[&Matrix]) -> Matrix {
    la::blocks(&[ms])
}

/// g2 ∘ g1
pub fn series(g1: &Lti, g2: &Lti) -> Result<Lti> {
    let ts = common_ts(&[g1, g2])?;
    if needs_rat(g1, g2) {
        if let Some(r) = rat_op(g1, g2, ts, |(n1, d1), (n2, d2)| Ok((pmul(&n1, &n2)?, pmul(&d1, &d2)?))) {
            return r;
        }
    }
    let (p1, p2) = (part(g1)?, part(g2)?);
    let ((y1, u1), (y2, u2)) = (p1.io(), p2.io());
    if y1 != u2 {
        return Err(Error::msg(format!("series: the first system has {y1} outputs but the second has {u2} inputs")));
    }
    let mu = la::blocks(&[&[&eye(u1)], &[&Matrix::zeros(u2, u1)]]);
    let mut nu = Matrix::zeros(u1 + u2, y1 + y2);
    put_eye(&mut nu, u1, 0, u2, 1.0);
    let sy = hcat(&[&Matrix::zeros(y2, y1), &eye(y2)]);
    assemble(vec![p1, p2], &mu, &nu, &sy, ts)
}

/// g1 + sign·g2
pub fn parallel(g1: &Lti, g2: &Lti, sign: f64) -> Result<Lti> {
    let ts = common_ts(&[g1, g2])?;
    if needs_rat(g1, g2) {
        if let Some(r) = rat_op(g1, g2, ts, |(n1, d1), (n2, d2)| Ok((padd(&pmul(&n1, &d2)?, &pmul(&n2, &d1)?, sign)?, pmul(&d1, &d2)?))) {
            return r;
        }
    }
    let (p1, p2) = (part(g1)?, part(g2)?);
    if p1.io() != p2.io() {
        return Err(Error::msg("parallel: the systems have different sizes"));
    }
    let (y, u) = p1.io();
    let mu = la::blocks(&[&[&eye(u)], &[&eye(u)]]);
    let nu = Matrix::zeros(2 * u, 2 * y);
    let sy = hcat(&[&eye(y), &la::scale(&eye(y), sign)]);
    assemble(vec![p1, p2], &mu, &nu, &sy, ts)
}

/// Closed loop of g with h in the feedback path, u = r + sign·h(y).
pub fn feedback(g: &Lti, h: &Lti, sign: f64) -> Result<Lti> {
    let ts = common_ts(&[g, h])?;
    if needs_rat(g, h) {
        // ng dh / (dg dh - sign ng nh)
        if let Some(r) = rat_op(g, h, ts, |(ng, dg), (nh, dh)| Ok((pmul(&ng, &dh)?, padd(&pmul(&dg, &dh)?, &pmul(&ng, &nh)?, -sign)?))) {
            return r;
        }
    }
    let (p1, p2) = (part(g)?, part(h)?);
    let ((y1, u1), (y2, u2)) = (p1.io(), p2.io());
    if u2 != y1 || y2 != u1 {
        return Err(Error::msg("feedback: the sizes do not match (H must map the outputs of G back to its inputs)"));
    }
    let mu = la::blocks(&[&[&eye(u1)], &[&Matrix::zeros(u2, u1)]]);
    let mut nu = Matrix::zeros(u1 + u2, y1 + y2);
    put_eye(&mut nu, 0, y1, u1, sign);
    put_eye(&mut nu, u1, 0, u2, 1.0);
    let sy = hcat(&[&eye(y1), &Matrix::zeros(y1, y2)]);
    assemble(vec![p1, p2], &mu, &nu, &sy, ts)
}

/// Block-diagonal combination.
pub fn append(gs: &[Lti]) -> Result<Lti> {
    let refs: Vec<&Lti> = gs.iter().collect();
    let ts = common_ts(&refs)?;
    let parts: Vec<Part> = gs.iter().map(part).collect::<Result<_>>()?;
    let u: usize = parts.iter().map(|p| p.io().1).sum();
    let y: usize = parts.iter().map(|p| p.io().0).sum();
    assemble(parts, &eye(u), &Matrix::zeros(u, y), &eye(y), ts)
}

/// Block matrix `[G11 G12; G21 G22]`.
pub fn concat(blocks: &[Vec<Lti>]) -> Result<Lti> {
    let refs: Vec<&Lti> = blocks.iter().flatten().collect();
    let ts = common_ts(&refs)?;
    let heights: Vec<usize> = blocks.iter().map(|r| r[0].io().0).collect();
    let widths: Vec<usize> = blocks[0].iter().map(|g| g.io().1).collect();
    for (bi, row) in blocks.iter().enumerate() {
        if row.len() != widths.len() || row.iter().enumerate().any(|(bj, g)| g.io() != (heights[bi], widths[bj])) {
            return Err(Error::msg("system sizes do not line up in this block matrix"));
        }
    }
    let (ue, ye): (usize, usize) = (widths.iter().sum(), heights.iter().sum());
    let parts: Vec<Part> = blocks.iter().flatten().map(part).collect::<Result<_>>()?;
    let uint: usize = parts.iter().map(|p| p.io().1).sum();
    let yint: usize = parts.iter().map(|p| p.io().0).sum();
    let (mut mu, nu, mut sy) = (Matrix::zeros(uint, ue), Matrix::zeros(uint, yint), Matrix::zeros(ye, yint));
    let (mut ui, mut yi, mut r0) = (0, 0, 0);
    for (bi, row) in blocks.iter().enumerate() {
        let mut c0 = 0;
        for (bj, _) in row.iter().enumerate() {
            put_eye(&mut mu, ui, c0, widths[bj], 1.0);
            put_eye(&mut sy, r0, yi, heights[bi], 1.0);
            ui += widths[bj];
            yi += heights[bi];
            c0 += widths[bj];
        }
        r0 += heights[bi];
    }
    assemble(parts, &mu, &nu, &sy, ts)
}

/// Outputs `rows`, inputs `cols` (0-based).
pub fn index(g: &Lti, rows: &[usize], cols: &[usize]) -> Result<Lti> {
    let p = part(g)?;
    let (y, u) = p.io();
    let ts = g.ts;
    let mut mu = Matrix::zeros(u, cols.len());
    for (j, &c) in cols.iter().enumerate() {
        mu.set(c, j, 1.0);
    }
    let mut sy = Matrix::zeros(rows.len(), y);
    for (i, &r) in rows.iter().enumerate() {
        sy.set(i, r, 1.0);
    }
    assemble(vec![p], &mu, &Matrix::zeros(u, y), &sy, ts)
}

/// The inverse system (D of the u → y block must be invertible).
pub fn inverse(g: &Lti) -> Result<Lti> {
    if let Model::URat { num, den } = &g.model {
        return rat_result(den.clone(), num.clone(), g.ts);
    }
    let Model::Unc(u) = &g.model else { return lti::inverse(g) };
    no_data(u)?;
    let (nw, nz) = u.nwz();
    let (p, m) = u.io();
    if p != m {
        return Err(Error::msg("only square systems (as many inputs as outputs) can be inverted"));
    }
    let n = u.a.rows;
    let (bw, bu) = (la::part(&u.b, 0, n, 0, nw), la::part(&u.b, 0, n, nw, nw + m));
    let (cz, cy) = (la::part(&u.c, 0, nz, 0, n), la::part(&u.c, nz, nz + p, 0, n));
    let (dzw, dzu) = (la::part(&u.d, 0, nz, 0, nw), la::part(&u.d, 0, nz, nw, nw + m));
    let (dyw, dyu) = (la::part(&u.d, nz, nz + p, 0, nw), la::part(&u.d, nz, nz + p, nw, nw + m));
    let di = la::inv(&dyu).map_err(|_| {
        Error::msg("this uncertain system has no proper inverse (its nominal direct feedthrough is singular)")
            .hint("write the uncertain transfer function with tf(num, den), e.g. tf(k, [1 k]) for k/(s + k)")
    })?;
    // u = Di (y - Cy x - Dyw w)
    let a = la::sub(&u.a, &mm(&bu, &mm(&di, &cy)?)?);
    let b = hcat(&[&la::sub(&bw, &mm(&bu, &mm(&di, &dyw)?)?), &mm(&bu, &di)?]);
    let c = la::blocks(&[&[&la::sub(&cz, &mm(&dzu, &mm(&di, &cy)?)?)], &[&la::scale(&mm(&di, &cy)?, -1.0)]]);
    let d = la::blocks(&[
        &[&la::sub(&dzw, &mm(&dzu, &mm(&di, &dyw)?)?), &mm(&dzu, &di)?],
        &[&la::scale(&mm(&di, &dyw)?, -1.0), &di],
    ]);
    Ok(unc_lti(Unc { a, b, c, d, occ: u.occ.clone(), atoms: u.atoms.clone(), data: None }, g.ts))
}

/// Apply a map to P that keeps its channels (c2d, d2c, minreal).
pub fn map_plant(g: &Lti, f: impl Fn(&Lti) -> Result<Lti>) -> Result<Lti> {
    let g = &as_lft(g)?;
    let Model::Unc(u) = &g.model else { return f(g) };
    no_data(u)?;
    let p = f(&u.plant(g.ts)?)?;
    let (a, b, c, d) = p.ss_data()?;
    Ok(unc_lti(Unc { a, b, c, d, occ: u.occ.clone(), atoms: u.atoms.clone(), data: None }, p.ts))
}

/// Static entries of an uncertain matrix: entry (i, j) as a 1×1 system.
fn entry(g: &Lti, i: usize, j: usize) -> Result<Lti> {
    if is_unc(g) { index(g, &[i], &[j]) } else { Ok(Lti::gain(g.ss_data()?.3.get(i, j), g.ts)) }
}

/// tf(num, den) with uncertain coefficients (each a static 1×n system, highest power first):
/// realized as y = d0⁻¹ (n0 u + Σ ζ^i (n_i u - d_i y)) with ζ = 1/s (or 1/z).
pub fn tf(num: &Lti, den: &Lti, ts: f64) -> Result<Lti> {
    for (g, what) in [(num, "numerator"), (den, "denominator")] {
        if !g.is_static() || g.io().0 != 1 {
            return Err(Error::msg(format!("the {what} must be a row of (uncertain) coefficients")));
        }
    }
    let (nn, nd) = (num.io().1, den.io().1);
    if nn > nd {
        return Err(Error::msg("the transfer function is improper (numerator of higher degree than the denominator)"));
    }
    let order = nd - 1;
    let ncoef: Vec<Lti> = (0..nd).map(|k| if k + nn < nd { Ok(Lti::gain(0.0, 0.0)) } else { entry(num, 0, k + nn - nd) }).collect::<Result<_>>()?;
    let dcoef: Vec<Lti> = (0..nd).map(|k| entry(den, 0, k)).collect::<Result<_>>()?;
    // one integrator chain driven by [u; y] (observer form):
    // x_i = ζ ([n_i, -d_i] [u; y] + x_{i+1}),  q = n0 u + x_1,  y = d0⁻¹ q
    let zeta = Lti::tf(&[1.0], &[1.0, 0.0], ts)?;
    let row = |nc: &Lti, dc: &Lti| -> Result<Lti> { concat(&[vec![nc.clone(), series(dc, &Lti::gain(-1.0, 0.0))?]]) };
    let mut x: Option<Lti> = None;
    for i in (1..=order).rev() {
        let r = row(&ncoef[i], &dcoef[i])?;
        let inner = match x {
            Some(prev) => parallel(&r, &prev, 1.0)?,
            None => r,
        };
        x = Some(series(&inner, &zeta)?);
    }
    let lead = concat(&[vec![ncoef[0].clone(), Lti::gain(0.0, 0.0)]])?;
    let q = match x {
        Some(x1) => parallel(&lead, &x1, 1.0)?,
        None => lead,
    };
    let q = series(&q, &inverse(&dcoef[0])?)?;
    let sel = Lti::gain_matrix(&Matrix::from_rows(&[vec![0.0], vec![1.0]]), 0.0);
    let g = index(&feedback(&q, &sel, 1.0)?, &[0], &[0])?;
    Ok(retime(g, ts))
}

/// ss(A, B, C, D) with uncertain matrices: x = ζ (A x + B u), y = C x + D u.
pub fn ss(a: &Lti, b: &Lti, c: &Lti, d: &Lti, ts: f64) -> Result<Lti> {
    let n = a.io().0;
    if a.io() != (n, n) || b.io().0 != n || c.io().1 != n || d.io() != (c.io().0, b.io().1) {
        return Err(Error::msg("the sizes of A, B, C and D do not match"));
    }
    let integ = Lti::ss(Matrix::zeros(n, n), eye(n), eye(n), Matrix::zeros(n, n), 0.0)?;
    let integ = if ts > 0.0 { Lti::ss(eye(n), eye(n), eye(n), Matrix::zeros(n, n), ts)? } else { integ };
    let x = feedback(&integ, a, 1.0)?; // (sI - A)⁻¹
    let g = parallel(&series(&series(b, &x)?, c)?, d, 1.0)?;
    Ok(retime(g, ts))
}

fn retime(mut g: Lti, ts: f64) -> Lti {
    g.ts = ts;
    g
}

// ------------------------------------------------------------ instances

/// A small xorshift generator on the interpreter's random state (so `rng(seed)` repeats draws).
pub struct Rand<'a>(pub &'a mut u64);

impl Rand<'_> {
    pub fn unit(&mut self) -> f64 {
        let mut x = *self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        *self.0 = x;
        (x.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11) as f64 / (1u64 << 53) as f64
    }
    pub fn uniform(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.unit()
    }
    pub fn normal(&mut self) -> f64 {
        let (u1, u2) = (self.unit().max(1e-300), self.unit());
        (-2.0 * u1.ln()).sqrt() * (2.0 * std::f64::consts::PI * u2).cos()
    }
}

/// A value for each atom: a normalized δ for real atoms, a system with ‖Δ‖∞ ≤ 1 for dynamics.
#[derive(Clone, Debug)]
#[allow(clippy::large_enum_variant)]
pub enum Val {
    Real(f64),
    Dyn(Lti),
}

/// A random stable Δ with ‖Δ‖∞ ≤ 1: a contraction matrix times a first-order all-pass.
pub fn random_dyn(rows: usize, cols: usize, ts: f64, rnd: &mut Rand) -> Result<Lti> {
    random_dyn_sized(rows, cols, ts, rnd, false)
}

/// As [`random_dyn`]; `unit` gives exactly ‖Δ‖∞ = 1 (a search direction).
pub fn random_dyn_sized(rows: usize, cols: usize, ts: f64, rnd: &mut Rand, unit: bool) -> Result<Lti> {
    let mut q = Matrix::zeros(rows, cols);
    for v in q.data.iter_mut() {
        *v = rnd.normal();
    }
    let top = q.singular_values()?.first().copied().unwrap_or(1.0).max(1e-12);
    let size = if unit { 1.0 } else { rnd.uniform(0.3, 1.0) };
    let q = la::scale(&q, size / top);
    let ap = if ts > 0.0 {
        let b = rnd.uniform(-0.9, 0.9);
        Lti::tf(&[-b, 1.0], &[1.0, -b], ts)?
    } else {
        let w = 10f64.powf(rnd.uniform(-1.0, 2.0));
        Lti::tf(&[-1.0, w], &[1.0, w], 0.0)?
    };
    let ap = if rnd.unit() < 0.5 { ap } else { Lti::gain(1.0, ts) };
    lti::series(&ap, &Lti::gain_matrix(&q, ts))?.to_kind(lti::Kind::Ss)
}

pub fn random_vals(u: &Unc, ts: f64, rnd: &mut Rand) -> Result<Vec<Val>> {
    random_vals_sized(u, ts, rnd, false)
}

/// Random values; `unit` makes every dynamic block a unit-norm direction.
pub fn random_vals_sized(u: &Unc, ts: f64, rnd: &mut Rand, unit: bool) -> Result<Vec<Val>> {
    u.atoms
        .iter()
        .map(|at| match at.kind {
            AtomKind::Real { .. } => {
                let (lo, hi) = at.delta_range();
                Ok(Val::Real(rnd.uniform(lo, hi)))
            }
            AtomKind::Dyn { rows, cols, .. } => Ok(Val::Dyn(random_dyn_sized(rows, cols, ts, rnd, unit)?)),
        })
        .collect()
}

/// Close the uncertainty channels with the given values, each scaled by `t`.
pub fn instance(u: &Unc, ts: f64, vals: &[Val], t: f64) -> Result<Lti> {
    if u.data.is_some() {
        return super::ufrd::instance(u, ts, vals, t);
    }
    let mut blocks = Vec::new();
    for &k in &u.occ {
        blocks.push(match &vals[k] {
            Val::Real(d) => Lti::gain(d * t, ts),
            Val::Dyn(g) => lti::series(g, &Lti::gain_matrix(&la::scale(&eye(g.io().0), t), ts))?,
        });
    }
    let delta = lti::append(&blocks)?;
    let delta = if delta.is_static() { Lti::gain_matrix(&delta.ss_data()?.3, ts) } else { delta };
    let p = Part { a: u.a.clone(), b: u.b.clone(), c: u.c.clone(), d: u.d.clone(), nw: 0, nz: 0, occ: vec![], atoms: vec![] };
    let dp = part(&delta)?;
    let (nw, nz) = u.nwz();
    let (py, pu) = u.io();
    // parts: P (inputs [w; u], outputs [z; y]) and Δ (inputs z, outputs w)
    let uint = nw + pu + nz;
    let yint = nz + py + nw;
    let mut mu = Matrix::zeros(uint, pu);
    put_eye(&mut mu, nw, 0, pu, 1.0);
    let mut nu = Matrix::zeros(uint, yint);
    put_eye(&mut nu, 0, nz + py, nw, 1.0); // w ← Δ out
    put_eye(&mut nu, nw + pu, 0, nz, 1.0); // Δ in ← z
    let mut sy = Matrix::zeros(py, yint);
    put_eye(&mut sy, 0, nz, py, 1.0);
    assemble(vec![p, dp], &mu, &nu, &sy, ts)
}

/// Values of the atoms as name → value pairs (real atoms in their own units).
pub fn named_values(u: &Unc, vals: &[Val], t: f64) -> Vec<(String, crate::value::Value)> {
    u.atoms
        .iter()
        .zip(vals)
        .map(|(at, v)| {
            let val = match v {
                Val::Real(d) => crate::value::Value::scalar(at.value(d * t)),
                Val::Dyn(g) => {
                    let g = lti::series(g, &Lti::gain_matrix(&la::scale(&eye(g.io().0), t * at.scale()), g.ts)).unwrap_or_else(|_| g.clone());
                    crate::value::Value::Sys(std::rc::Rc::new(g))
                }
            };
            (at.name.clone(), val)
        })
        .collect()
}

/// Replace atoms by values given by name (real atoms in their own units, dynamics as systems).
pub fn substitute(g: &Lti, subs: &[(String, SubVal)]) -> Result<Lti> {
    let g = &as_lft(g)?;
    let Model::Unc(u) = &g.model else { return Ok(g.clone()) };
    for (name, _) in subs {
        if !u.atoms.iter().any(|a| a.name == *name) {
            return Err(Error::msg(format!("the system has no uncertain element \"{name}\"")));
        }
    }
    if u.data.is_some() {
        // an uncertain frd model: every element replaced gives one frd instance
        let mut vals = Vec::new();
        for at in &u.atoms {
            vals.push(match subs.iter().find(|(n, _)| *n == at.name) {
                Some((_, SubVal::Real(v))) if at.is_real() => Val::Real((v - at.value(0.0)) / at.scale()),
                Some((_, SubVal::Sys(s))) if !at.is_real() && s.io() == at.size() => Val::Dyn(lti::series(s, &Lti::gain_matrix(&la::scale(&eye(s.io().0), 1.0 / at.scale()), g.ts))?),
                Some(_) => return Err(Error::msg(format!("\"{}\" needs a {}", at.name, if at.is_real() { "number" } else { "system of its size" }))),
                None => return Err(Error::msg(format!("give a value for \"{}\" too", at.name)).hint("usubs on an uncertain frd model replaces all its uncertain elements at once")),
            });
        }
        return super::ufrd::instance(u, g.ts, &vals, 1.0);
    }
    // keep the atoms that are not replaced: close only the replaced channels
    let mut blocks = Vec::new();
    let mut keep_occ = Vec::new();
    let mut keep_atoms: Vec<Atom> = Vec::new();
    for &k in &u.occ {
        let at = &u.atoms[k];
        let (r, c) = at.size();
        match subs.iter().find(|(n, _)| *n == at.name) {
            Some((_, SubVal::Real(v))) => {
                if !at.is_real() {
                    return Err(Error::msg(format!("\"{}\" is uncertain dynamics: give a system", at.name)));
                }
                blocks.push(Lti::gain((v - at.value(0.0)) / at.scale(), g.ts));
            }
            Some((_, SubVal::Sys(s))) => {
                if at.is_real() {
                    return Err(Error::msg(format!("\"{}\" is a real parameter: give a number", at.name)));
                }
                if s.io() != (r, c) {
                    return Err(Error::msg(format!("\"{}\" is {r}×{c}", at.name)));
                }
                blocks.push(lti::series(s, &Lti::gain_matrix(&la::scale(&eye(r), 1.0 / at.scale()), g.ts))?);
            }
            None => {
                // keep: an identity pass-through that stays uncertain
                let idx = match keep_atoms.iter().position(|a| a.name == at.name) {
                    Some(i) => i,
                    None => {
                        keep_atoms.push(at.clone());
                        keep_atoms.len() - 1
                    }
                };
                keep_occ.push(idx);
                blocks.push(unc_lti(
                    Unc {
                        a: Matrix::zeros(0, 0),
                        b: Matrix::zeros(0, r + c),
                        c: Matrix::zeros(c + r, 0),
                        d: {
                            let mut d = Matrix::zeros(c + r, r + c);
                            put_eye(&mut d, 0, r, c, 1.0);
                            put_eye(&mut d, c, 0, r, 1.0);
                            d
                        },
                        occ: vec![0],
                        atoms: vec![at.clone()],
                        data: None,
                    },
                    g.ts,
                ));
            }
        }
    }
    let delta = append(&blocks)?;
    let plain = Part { a: u.a.clone(), b: u.b.clone(), c: u.c.clone(), d: u.d.clone(), nw: 0, nz: 0, occ: vec![], atoms: vec![] };
    let dp = part(&delta)?;
    let (nw, nz) = u.nwz();
    let (py, pu) = u.io();
    let uint = nw + pu + nz;
    let yint = nz + py + nw;
    let mut mu = Matrix::zeros(uint, pu);
    put_eye(&mut mu, nw, 0, pu, 1.0);
    let mut nu = Matrix::zeros(uint, yint);
    put_eye(&mut nu, 0, nz + py, nw, 1.0);
    put_eye(&mut nu, nw + pu, 0, nz, 1.0);
    let mut sy = Matrix::zeros(py, yint);
    put_eye(&mut sy, 0, nz, py, 1.0);
    let _ = (keep_occ, keep_atoms);
    assemble(vec![plain, dp], &mu, &nu, &sy, g.ts)
}

#[allow(clippy::large_enum_variant)]
pub enum SubVal {
    Real(f64),
    Sys(Lti),
}

/// The plain data of a nominal model (for callers that only need matrices).
pub fn nominal_data(u: &Unc, ts: f64) -> Result<SsData> {
    u.nominal(ts)?.ss_data()
}
