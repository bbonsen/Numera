//! Linear time-invariant system values: transfer function (SISO or matrix),
//! zero-pole-gain, state space and PID controllers, continuous or discrete,
//! with input/output time delays, plus conversions and interconnections.

use super::la::{self, mm};
use super::poly;
use crate::error::{Error, Result};
use crate::matrix::Matrix;
use crate::value::{fmt_num, format_matrix};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Tf,
    Zpk,
    Ss,
    Pid,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PidForm {
    /// Kp + Ki/s + Kd s/(Tf s + 1)
    Parallel,
    /// Kp (1 + 1/(Ti s) + Td s/((Td/N) s + 1))
    Standard,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Model {
    /// SISO transfer function, coefficients highest power first; `den` is monic.
    Tf { num: Vec<f64>, den: Vec<f64> },
    /// Matrix of SISO transfer functions, stored column-major (entry (i, j) at j*rows + i).
    TfMat { rows: usize, cols: usize, num: Vec<Vec<f64>>, den: Vec<Vec<f64>> },
    /// SISO zeros, poles (as (re, im)) and gain.
    Zpk { z: Vec<(f64, f64)>, p: Vec<(f64, f64)>, k: f64 },
    /// x' = A x + B u, y = C x + D u (MIMO allowed).
    Ss { a: Matrix, b: Matrix, c: Matrix, d: Matrix },
    /// PID controller, always stored with parallel gains; `form` picks the display.
    /// Discrete controllers use forward-Euler integrator and derivative.
    Pid { kp: f64, ki: f64, kd: f64, tf: f64, form: PidForm },
    /// State space with internal delays (continuous): the core `[A, [B1 B2]; [C1; C2], [D11 D12; D21 D22]]`
    /// closed through w_i(t) = z_i(t - tau_i). See `delay.rs`.
    Lft { a: Matrix, b: Matrix, c: Matrix, d: Matrix, tau: Vec<f64> },
    /// Uncertain system: an LFT of a state-space core with `ureal`/`ultidyn` blocks. See `uncertain.rs`.
    Unc(Box<super::uncertain::Unc>),
    /// SISO rational function with uncertain coefficients (static 1×1 systems, highest power
    /// first). Used for improper intermediate results such as s + k; it turns into `Unc` once proper.
    URat { num: Vec<Lti>, den: Vec<Lti> },
    /// Frequency-response data (`frd`): a measured or computed response at listed frequencies.
    Frd(Box<super::frd::Frd>),
}

/// An LTI system. `ts` is 0 for continuous time, the sample time otherwise.
/// Delays are in seconds (multiples of `ts` for discrete systems); empty means none.
#[derive(Clone, Debug, PartialEq)]
pub struct Lti {
    pub model: Model,
    pub ts: f64,
    pub in_delay: Vec<f64>,
    pub out_delay: Vec<f64>,
    /// The noise model H of an identified model (y = G u + H e, H discrete, ny×ny, H(∞) = I),
    /// kept by `arx` and `armax` for `predict` and `resid`. Other operations drop it.
    pub noise: Option<std::rc::Rc<Lti>>,
    /// Delays of the single input-output pairs (seconds, column-major ny×nu like `TfMat`), on top
    /// of the input and output delays; empty means none. Only continuous systems with at least two
    /// inputs and two outputs keep them, when they do not reduce to input and output delays.
    pub io_delay: Vec<f64>,
}

pub type ZpkData = (Vec<(f64, f64)>, Vec<(f64, f64)>, f64);
pub type SsData = (Matrix, Matrix, Matrix, Matrix);

/// Default relative tolerance for minimal realizations.
pub const MINREAL_TOL: f64 = 1.5e-8;

fn siso_only(what: &str, (p, m): (usize, usize)) -> Error {
    Error::msg(format!("{what} needs a single-input single-output system; this one has {m} inputs and {p} outputs"))
        .hint("pick one channel with G(i, j)")
}


pub fn is_frd(g: &Lti) -> bool {
    matches!(g.model, Model::Frd(_))
}

fn frd_error(what: &str) -> Error {
    Error::msg(format!("{what} is not available for frequency-response data (an frd model has only its response at listed frequencies)"))
        .hint("fit a transfer function first: G = tfest(H, np)")
}

fn internal_error(what: &str) -> Error {
    Error::msg(format!("{what} is not available for a system with internal time delays (a delay inside a loop)"))
        .hint("approximate the delays with pade(sys, N) to get a rational model")
}

fn new(model: Model, ts: f64) -> Lti {
    Lti { model, ts, in_delay: Vec::new(), out_delay: Vec::new(), noise: None, io_delay: Vec::new() }
}

impl Lti {
    pub fn tf(num: &[f64], den: &[f64], ts: f64) -> Result<Lti> {
        let (num, den) = norm_tf(num, den)?;
        Ok(new(Model::Tf { num, den }, ts))
    }

    /// A transfer-function matrix; a 1×1 matrix becomes a plain SISO model.
    pub fn tf_matrix(rows: usize, cols: usize, num: Vec<Vec<f64>>, den: Vec<Vec<f64>>, ts: f64) -> Result<Lti> {
        if rows == 1 && cols == 1 {
            return Lti::tf(&num[0], &den[0], ts);
        }
        let mut n2 = Vec::with_capacity(num.len());
        let mut d2 = Vec::with_capacity(den.len());
        for (n, d) in num.iter().zip(&den) {
            let (n, d) = norm_tf(n, d)?;
            n2.push(n);
            d2.push(d);
        }
        Ok(new(Model::TfMat { rows, cols, num: n2, den: d2 }, ts))
    }

    pub fn gain(k: f64, ts: f64) -> Lti {
        new(Model::Tf { num: vec![k], den: vec![1.0] }, ts)
    }

    /// A static gain matrix (a transfer-function matrix of constants).
    pub fn gain_matrix(k: &Matrix, ts: f64) -> Lti {
        if k.is_scalar() {
            return Lti::gain(k.data[0], ts);
        }
        new(Model::TfMat { rows: k.rows, cols: k.cols, num: k.data.iter().map(|v| vec![*v]).collect(), den: vec![vec![1.0]; k.numel()] }, ts)
    }

    pub fn zpk(z: Vec<(f64, f64)>, p: Vec<(f64, f64)>, k: f64, ts: f64) -> Result<Lti> {
        if !poly::conjugate_pairs(&z) || !poly::conjugate_pairs(&p) {
            return Err(Error::msg("complex zeros and poles must come in conjugate pairs")
                .hint("give both members, e.g. [-1+2i, -1-2i]"));
        }
        let (mut z, mut p) = (poly::clean(z), poly::clean(p));
        let order = |a: &(f64, f64), b: &(f64, f64)| b.0.total_cmp(&a.0).then(b.1.total_cmp(&a.1));
        z.sort_by(order);
        p.sort_by(order);
        Ok(new(Model::Zpk { z, p, k }, ts))
    }

    pub fn ss(a: Matrix, b: Matrix, c: Matrix, d: Matrix, ts: f64) -> Result<Lti> {
        let n = a.rows;
        if a.cols != n {
            return Err(Error::msg(format!("A must be square, got {}×{}", a.rows, a.cols)));
        }
        // allow empty B/C for zero states, and scalar D broadcast for SISO-shaped data
        let m = if n == 0 { d.cols } else { b.cols };
        let p = if n == 0 { d.rows } else { c.rows };
        let b = if n == 0 { Matrix::zeros(0, m) } else { b };
        let c = if n == 0 { Matrix::zeros(p, 0) } else { c };
        if b.rows != n {
            return Err(Error::msg(format!("B must have {n} rows (one per state), got {}×{}", b.rows, b.cols)));
        }
        if c.cols != n {
            return Err(Error::msg(format!("C must have {n} columns (one per state), got {}×{}", c.rows, c.cols)));
        }
        let d = if d.is_empty() || (d.is_scalar() && d.data[0] == 0.0 && (p, m) != (1, 1)) { Matrix::zeros(p, m) } else { d };
        if d.rows != p || d.cols != m {
            return Err(Error::msg(format!("D must be {p}×{m} (outputs × inputs), got {}×{}", d.rows, d.cols)));
        }
        if [&a, &b, &c, &d].iter().any(|x| x.data.iter().any(|v| !v.is_finite())) {
            return Err(Error::msg("state-space matrices must be finite"));
        }
        Ok(new(Model::Ss { a, b, c, d }, ts))
    }

    pub fn pid(kp: f64, ki: f64, kd: f64, tf: f64, form: PidForm, ts: f64) -> Result<Lti> {
        if [kp, ki, kd, tf].iter().any(|v| !v.is_finite()) {
            return Err(Error::msg("PID gains must be finite"));
        }
        if tf < 0.0 {
            return Err(Error::msg("the derivative filter time constant Tf must be zero or positive"));
        }
        Ok(new(Model::Pid { kp, ki, kd, tf, form }, ts))
    }

    /// A system with internal delays; see `Model::Lft`.
    pub fn lft(a: Matrix, b: Matrix, c: Matrix, d: Matrix, tau: Vec<f64>, ts: f64) -> Lti {
        new(Model::Lft { a, b, c, d, tau }, ts)
    }
    pub fn internal_delays(&self) -> Vec<f64> {
        match &self.model {
            Model::Lft { tau, .. } => tau.clone(),
            _ => Vec::new(),
        }
    }
    pub fn is_lft(&self) -> bool {
        matches!(self.model, Model::Lft { .. })
    }

    // ------------------------------------------------------------ properties

    pub fn kind(&self) -> Kind {
        match self.model {
            Model::Tf { .. } | Model::TfMat { .. } => Kind::Tf,
            Model::Zpk { .. } => Kind::Zpk,
            Model::Ss { .. } | Model::Lft { .. } | Model::Unc(_) | Model::URat { .. } | Model::Frd(_) => Kind::Ss,
            Model::Pid { .. } => Kind::Pid,
        }
    }
    pub fn type_name(&self) -> &'static str {
        if let Model::Unc(_) | Model::URat { .. } = self.model {
            return "uss";
        }
        if let Model::Frd(_) = self.model {
            return "frd";
        }
        match self.kind() {
            Kind::Tf => "tf",
            Kind::Zpk => "zpk",
            Kind::Ss => "ss",
            Kind::Pid => match self.model {
                Model::Pid { form: PidForm::Standard, .. } => "pidstd",
                _ => "pid",
            },
        }
    }
    pub fn is_discrete(&self) -> bool {
        self.ts > 0.0
    }
    pub fn var(&self) -> &'static str {
        if self.is_discrete() { "z" } else { "s" }
    }
    /// (outputs, inputs)
    pub fn io(&self) -> (usize, usize) {
        match &self.model {
            Model::Ss { d, .. } => (d.rows, d.cols),
            Model::Lft { d, tau, .. } => (d.rows - tau.len(), d.cols - tau.len()),
            Model::TfMat { rows, cols, .. } => (*rows, *cols),
            Model::Unc(u) => u.io(),
            Model::Frd(f) => f.io(),
            _ => (1, 1),
        }
    }
    pub fn is_siso(&self) -> bool {
        self.io() == (1, 1)
    }
    /// A pure gain (no dynamics) can be combined with systems of any sample time.
    pub fn is_static(&self) -> bool {
        match &self.model {
            Model::Tf { num, den } => num.len() == 1 && den.len() == 1,
            Model::TfMat { num, den, .. } => num.iter().chain(den).all(|p| p.len() == 1),
            Model::Zpk { z, p, .. } => z.is_empty() && p.is_empty(),
            Model::Ss { a, .. } => a.rows == 0,
            Model::Pid { ki, kd, .. } => *ki == 0.0 && *kd == 0.0,
            Model::Lft { .. } | Model::Frd(_) => false,
            Model::Unc(u) => u.a.rows == 0 && u.data.is_none(),
            Model::URat { num, den } => num.len() <= 1 && den.len() == 1,
        }
    }
    /// The nominal model of an uncertain system; the system itself otherwise.
    pub fn nominal(&self) -> Result<Lti> {
        match &self.model {
            Model::Unc(u) => u.nominal(self.ts),
            Model::URat { num, den } => {
                let nom = |v: &[Lti]| -> Result<Vec<f64>> { v.iter().map(|c| Ok(c.nominal()?.ss_data()?.3.data[0])).collect() };
                Lti::tf(&nom(num)?, &nom(den)?, self.ts)
            }
            _ => Ok(self.clone()),
        }
    }
    pub fn is_unc(&self) -> bool {
        matches!(self.model, Model::Unc(_) | Model::URat { .. })
    }

    pub fn require_siso(&self, what: &str) -> Result<()> {
        if self.is_siso() { Ok(()) } else { Err(siso_only(what, self.io())) }
    }

    // ------------------------------------------------------------ delays

    pub fn in_delays(&self) -> Vec<f64> {
        if self.in_delay.is_empty() { vec![0.0; self.io().1] } else { self.in_delay.clone() }
    }
    pub fn out_delays(&self) -> Vec<f64> {
        if self.out_delay.is_empty() { vec![0.0; self.io().0] } else { self.out_delay.clone() }
    }
    pub fn has_delay(&self) -> bool {
        self.is_lft() || self.in_delay.iter().chain(&self.out_delay).chain(&self.io_delay).any(|d| *d != 0.0)
    }
    /// Whether the system has delays of single input-output pairs (an IODelay matrix).
    pub fn has_io_delay(&self) -> bool {
        !self.io_delay.is_empty()
    }
    /// Internal delays, or delays of single input-output pairs: the system goes through the
    /// LFT machinery of `delay.rs` (exact responses) instead of input/output delay shortcuts.
    pub fn lft_like(&self) -> bool {
        self.is_lft() || self.has_io_delay()
    }
    /// The IODelay matrix, column-major ny×nu (zeros when there is none).
    pub fn io_delays(&self) -> Vec<f64> {
        let (p, m) = self.io();
        if self.io_delay.is_empty() { vec![0.0; p * m] } else { self.io_delay.clone() }
    }
    /// The whole delay of each input-output pair (input + output + pair delay), column-major.
    pub fn total_delays(&self) -> Vec<f64> {
        let (p, m) = self.io();
        let (ind, outd, io) = (self.in_delays(), self.out_delays(), self.io_delays());
        (0..m).flat_map(|j| (0..p).map(move |i| (i, j))).map(|(i, j)| outd[i] + ind[j] + io[j * p + i]).collect()
    }
    /// The longest delay from any input to any output (for picking time spans and frequency grids).
    pub fn max_io_delay(&self) -> f64 {
        self.total_delays().into_iter().fold(0.0, f64::max)
    }
    /// Set the IODelay matrix (column-major ny×nu, or one value for every pair), keeping the
    /// input and output delays, as given. A discrete system takes the delays into its transfer
    /// functions (z^-k, exact).
    pub fn with_io_delay(self, io: Vec<f64>) -> Result<Lti> {
        self.set_io_delay(io, false)
    }
    /// [`Lti::with_io_delay`] for delays that come out of an operation (concatenation, indexing):
    /// whole delays that reduce to input and output delays become those.
    pub(crate) fn with_pair_delays(self, io: Vec<f64>) -> Result<Lti> {
        self.set_io_delay(io, true)
    }
    fn set_io_delay(self, io: Vec<f64>, split: bool) -> Result<Lti> {
        let (p, m) = self.io();
        let io = if io.len() == 1 { vec![io[0]; p * m] } else { io };
        if io.len() != p * m {
            return Err(Error::msg(format!("IODelay must be one value or a {p}×{m} matrix (one delay per input-output pair)")));
        }
        if io.iter().any(|d| *d < 0.0 || !d.is_finite()) {
            return Err(Error::msg("time delays must be zero or positive"));
        }
        if io.iter().all(|d| *d == 0.0) {
            return Ok(Lti { io_delay: Vec::new(), ..self });
        }
        if (p, m) == (1, 1) {
            let d = self.siso_delay() + io[0];
            return self.without_delays().with_delays(vec![d], vec![]);
        }
        if self.is_lft() || self.is_unc() || is_frd(&self) {
            return Err(Error::msg("IODelay matrices are supported for transfer-function, zero-pole-gain and state-space models").hint("set InputDelay and OutputDelay instead"));
        }
        let core = self.without_delays();
        let mut total = self.io_delays();
        total.iter_mut().zip(io.iter()).for_each(|(t, d)| *t = *d);
        let total: Vec<f64> = {
            let me = Lti { io_delay: total, ..self.clone() };
            me.total_delays()
        };
        if self.is_discrete() {
            return absorb_discrete(&core, &total);
        }
        if !split {
            return Ok(Lti { io_delay: io, ..self });
        }
        // pairs whose transfer function is zero do not count when splitting into input and output delays
        let live: Vec<bool> = (0..m).flat_map(|j| (0..p).map(move |i| (i, j))).map(|(i, j)| core.tf_entry(i, j).map(|(n, _)| !poly::is_zero(&n)).unwrap_or(true)).collect();
        let mut ind = vec![0.0; m];
        for (j, d) in ind.iter_mut().enumerate() {
            *d = (0..p).filter(|&i| live[j * p + i]).map(|i| total[j * p + i]).fold(f64::INFINITY, f64::min);
            if !d.is_finite() {
                *d = 0.0;
            }
        }
        let mut outd = vec![0.0; p];
        for (i, d) in outd.iter_mut().enumerate() {
            *d = (0..m).filter(|&j| live[j * p + i]).map(|j| total[j * p + i] - ind[j]).fold(f64::INFINITY, f64::min);
            if !d.is_finite() {
                *d = 0.0;
            }
        }
        let tol = 1e-12 * total.iter().fold(1.0, |a: f64, b| a.max(*b));
        let rest: Vec<f64> = (0..m).flat_map(|j| (0..p).map(move |i| (i, j))).map(|(i, j)| if live[j * p + i] { total[j * p + i] - ind[j] - outd[i] } else { 0.0 }).collect();
        if rest.iter().all(|r| r.abs() <= tol) {
            return core.with_delays(ind, outd);
        }
        let (keep_in, keep_out) = (self.in_delays(), self.out_delays());
        let out = core.with_delays(keep_in, keep_out)?;
        Ok(Lti { io_delay: io, ..out })
    }
    /// Total delay of a SISO system.
    pub fn siso_delay(&self) -> f64 {
        self.in_delays().iter().sum::<f64>() + self.out_delays().iter().sum::<f64>()
    }
    pub fn without_delays(&self) -> Lti {
        Lti { in_delay: Vec::new(), out_delay: Vec::new(), io_delay: Vec::new(), ..self.clone() }
    }
    /// Set the delays (seconds). SISO systems keep their whole delay on the input.
    pub fn with_delays(mut self, input: Vec<f64>, output: Vec<f64>) -> Result<Lti> {
        let (p, m) = self.io();
        if let Model::Frd(f) = &self.model {
            // a delay is a phase factor on the data
            let d_in = |j: usize| if input.len() == 1 { input[0] } else { input.get(j).copied().unwrap_or(0.0) };
            let d_out = |i: usize| if output.len() == 1 { output[0] } else { output.get(i).copied().unwrap_or(0.0) };
            let mut f = (**f).clone();
            for k in 0..f.w.len() {
                for i in 0..p {
                    for j in 0..m {
                        let ph = -f.w[k] * (d_in(j) + d_out(i));
                        let v = f.at(k, i, j) * poly::C::new(ph.cos(), ph.sin());
                        f.re[k].set(i, j, v.re);
                        f.im[k].set(i, j, v.im);
                    }
                }
            }
            self.model = Model::Frd(Box::new(f));
            return Ok(self);
        }
        if self.is_unc() {
            if input.iter().chain(&output).any(|d| *d != 0.0) {
                return Err(Error::msg("uncertain systems with time delays are not supported").hint("approximate the delay with pade first"));
            }
            return Ok(self);
        }
        if self.is_lft() {
            if input.iter().chain(&output).any(|d| *d != 0.0) {
                let din = Lti::gain_matrix(&la::eye(m), 0.0).with_delays(if input.is_empty() { vec![0.0; m] } else { input }, vec![])?;
                let dout = Lti::gain_matrix(&la::eye(p), 0.0).with_delays(vec![], if output.is_empty() { vec![0.0; p] } else { output })?;
                return series(&series(&din, &self)?, &dout);
            }
            return Ok(self);
        }
        let input = if input.is_empty() { vec![0.0; m] } else { input };
        let output = if output.is_empty() { vec![0.0; p] } else { output };
        if input.len() != m {
            return Err(Error::msg(format!("give one input delay per input ({m}), got {}", input.len())));
        }
        if output.len() != p {
            return Err(Error::msg(format!("give one output delay per output ({p}), got {}", output.len())));
        }
        if input.iter().chain(&output).any(|d| *d < 0.0 || !d.is_finite()) {
            return Err(Error::msg("time delays must be zero or positive"));
        }
        if self.is_discrete() {
            for d in input.iter().chain(&output) {
                let k = d / self.ts;
                if (k - k.round()).abs() > 1e-9 * k.max(1.0) {
                    return Err(Error::msg(format!("the delay {} is not a whole number of samples (Ts = {})", fmt_c(*d), fmt_c(self.ts)))
                        .hint("discrete-time delays must be multiples of the sample time"));
                }
            }
        }
        let (input, output) = if (p, m) == (1, 1) { (vec![input[0] + output[0]], vec![0.0]) } else { (input, output) };
        self.in_delay = if input.iter().all(|d| *d == 0.0) { Vec::new() } else { input };
        self.out_delay = if output.iter().all(|d| *d == 0.0) { Vec::new() } else { output };
        Ok(self)
    }
    fn copy_delays(self, from: &Lti) -> Lti {
        Lti { in_delay: from.in_delay.clone(), out_delay: from.out_delay.clone(), io_delay: from.io_delay.clone(), ..self }
    }

    // ------------------------------------------------------------ data

    /// (num, den) with `den` monic (SISO).
    pub fn tf_data(&self) -> Result<(Vec<f64>, Vec<f64>)> {
        match &self.model {
            Model::Tf { num, den } => Ok((num.clone(), den.clone())),
            Model::TfMat { .. } => Err(siso_only("tfdata", self.io())),
            Model::Zpk { z, p, k } => Ok((poly::scale(&poly::from_roots(z), *k), poly::from_roots(p))),
            Model::Pid { kp, ki, kd, tf, .. } => pid_tf(*kp, *ki, *kd, *tf, self.ts),
            Model::Lft { .. } => Err(internal_error("a transfer function")),
            Model::Frd(_) => Err(frd_error("a transfer function")),
            Model::Unc(_) | Model::URat { .. } => self.nominal()?.tf_data(),
            Model::Ss { a, b, c, d } => {
                self.require_siso("a transfer function")?;
                ss_siso_tf(a, b, c, d)
            }
        }
    }

    /// Entry (i, j) of the transfer-function matrix.
    pub fn tf_entry(&self, i: usize, j: usize) -> Result<(Vec<f64>, Vec<f64>)> {
        match &self.model {
            Model::TfMat { rows, num, den, .. } => Ok((num[j * rows + i].clone(), den[j * rows + i].clone())),
            Model::Ss { a, b, c, d } => ss_siso_tf(a, &la::part(b, 0, b.rows, j, j + 1), &la::part(c, i, i + 1, 0, c.cols), &Matrix::scalar(d.get(i, j))),
            _ => self.tf_data(),
        }
    }

    pub fn zpk_data(&self) -> Result<ZpkData> {
        match &self.model {
            Model::Zpk { z, p, k } => Ok((z.clone(), p.clone(), *k)),
            Model::Ss { a, b, c, d } => {
                self.require_siso("a zero-pole-gain model")?;
                ss_siso_zpk(a, b, c, d)
            }
            _ => {
                self.require_siso("a zero-pole-gain model")?;
                let (num, den) = self.tf_data()?;
                let num = poly::trim(&num);
                if poly::is_zero(&num) {
                    return Ok((Vec::new(), poly::roots(&den)?, 0.0));
                }
                Ok((poly::roots(&num)?, poly::roots(&den)?, num[0] / den[0]))
            }
        }
    }

    pub fn ss_data(&self) -> Result<SsData> {
        match &self.model {
            Model::Ss { a, b, c, d } => Ok((a.clone(), b.clone(), c.clone(), d.clone())),
            Model::Lft { .. } => Err(internal_error("a delay-free state-space model")),
            Model::Frd(_) => Err(frd_error("a state-space model")),
            Model::Unc(_) | Model::URat { .. } => self.nominal()?.ss_data(),
            Model::TfMat { rows, cols, num, den } => {
                // realize every entry, then remove the redundant states
                let mut parts = Vec::new();
                for j in 0..*cols {
                    for i in 0..*rows {
                        parts.push((i, j, siso_ss(&num[j * rows + i], &den[j * rows + i])?));
                    }
                }
                let n: usize = parts.iter().map(|p| p.2 .0.rows).sum();
                let (mut a, mut b, mut c, mut d) = (Matrix::zeros(n, n), Matrix::zeros(n, *cols), Matrix::zeros(*rows, n), Matrix::zeros(*rows, *cols));
                let mut k = 0;
                for (i, j, (pa, pb, pc, pd)) in &parts {
                    let ni = pa.rows;
                    for r in 0..ni {
                        for q in 0..ni {
                            a.set(k + r, k + q, pa.get(r, q));
                        }
                        b.set(k + r, *j, pb.get(r, 0));
                        c.set(*i, k + r, pc.get(0, r));
                    }
                    d.set(*i, *j, pd.data[0]);
                    k += ni;
                }
                let (a, b, c) = la::minreal_ss(&a, &b, &c, MINREAL_TOL)?;
                Ok((a, b, c, d))
            }
            _ => {
                let (num, den) = self.tf_data()?;
                siso_ss(&num, &den)
            }
        }
    }

    pub fn to_kind(&self, kind: Kind) -> Result<Lti> {
        if kind == self.kind() {
            return Ok(self.clone());
        }
        let out = match kind {
            Kind::Tf if self.is_siso() => {
                let (n, d) = self.tf_data()?;
                Lti::tf(&n, &d, self.ts)?
            }
            Kind::Tf => {
                let (a, b, c, d) = self.ss_data()?;
                let (p, m) = (c.rows, b.cols);
                let (mut nums, mut dens) = (Vec::new(), Vec::new());
                for j in 0..m {
                    for i in 0..p {
                        let (n, de) = ss_siso_tf(&a, &la::part(&b, 0, b.rows, j, j + 1), &la::part(&c, i, i + 1, 0, c.cols), &Matrix::scalar(d.get(i, j)))?;
                        nums.push(n);
                        dens.push(de);
                    }
                }
                Lti::tf_matrix(p, m, nums, dens, self.ts)?
            }
            Kind::Zpk => {
                if !self.is_siso() {
                    return Err(Error::msg("zpk models are single-input single-output").hint("use tf or ss for systems with several inputs or outputs"));
                }
                let (z, p, k) = self.zpk_data()?;
                Lti::zpk(z, p, k, self.ts)?
            }
            Kind::Ss => {
                let (a, b, c, d) = self.ss_data()?;
                Lti::ss(a, b, c, d, self.ts)?
            }
            Kind::Pid => {
                return Err(Error::msg("this system cannot be converted to a PID controller").hint("make one with pid(Kp, Ki, Kd) or pidtune(G, \"PID\")"))
            }
        };
        Ok(out.copy_delays(self))
    }

    pub fn poles(&self) -> Result<Vec<(f64, f64)>> {
        match &self.model {
            Model::Tf { den, .. } => poly::roots(den),
            Model::Zpk { p, .. } => Ok(p.clone()),
            Model::Ss { a, .. } => la::eigs(a),
            Model::TfMat { .. } => la::eigs(&self.ss_data()?.0),
            Model::Pid { .. } => poly::roots(&self.tf_data()?.1),
            Model::Lft { .. } => Err(internal_error("pole")),
            Model::Frd(_) => Err(frd_error("pole")),
            Model::Unc(_) | Model::URat { .. } => self.nominal()?.poles(),
        }
    }

    /// Zeros of a SISO system; transmission zeros of a MIMO one.
    pub fn zeros(&self) -> Result<Vec<(f64, f64)>> {
        match &self.model {
            Model::Zpk { z, .. } => Ok(z.clone()),
            Model::Lft { .. } => Err(internal_error("zero")),
            Model::Frd(_) => Err(frd_error("zero")),
            Model::Unc(_) | Model::URat { .. } => self.nominal()?.zeros(),
            _ if !self.is_siso() => {
                let (a, b, c, d) = self.ss_data()?;
                la::tzero(&a, &b, &c, &d)
            }
            _ => {
                let (num, _) = self.tf_data()?;
                if poly::is_zero(&num) { Ok(Vec::new()) } else { poly::roots(&num) }
            }
        }
    }

    /// Frequency response of a SISO system at the complex point `s` (or `z`), delay included.
    pub fn eval(&self, s: poly::C) -> Result<poly::C> {
        if self.is_unc() {
            return self.nominal()?.eval(s);
        }
        if self.is_lft() {
            return Ok(super::delay::freq(&super::delay::parts(self)?, s)[0][0]);
        }
        let g = match &self.model {
            Model::Zpk { z, p, k } => {
                let f = |v: &[(f64, f64)]| v.iter().fold(poly::C::new(1.0, 0.0), |acc, &r| acc * (s - r.into()));
                poly::C::new(*k, 0.0) * f(z) / f(p)
            }
            _ => {
                let (num, den) = self.tf_data()?;
                poly::polyval(&num, s) / poly::polyval(&den, s)
            }
        };
        let d = self.siso_delay();
        if d == 0.0 {
            return Ok(g);
        }
        let e = if self.is_discrete() { s.ln() } else { s };
        let k = if self.is_discrete() { d / self.ts } else { d };
        Ok(g * poly::C::new(-k * e.re, -k * e.im).exp())
    }

    pub fn dcgain(&self) -> Result<Matrix> {
        if let Model::Frd(f) = &self.model {
            return if f.w[0] == 0.0 && f.im[0].data.iter().all(|v| v.abs() < 1e-12) { Ok(f.re[0].clone()) } else { Err(frd_error("the DC gain (no data at frequency 0)")) };
        }
        if self.is_unc() {
            return self.nominal()?.dcgain();
        }
        if self.is_lft() {
            return super::delay::zero_delay(self)?.dcgain();
        }
        if self.has_io_delay() {
            return self.without_delays().dcgain();
        }
        if let (Model::Ss { a, b, c, d }, true) = (&self.model, self.is_siso()) {
            // straight from the realization: G(0) = D - C A⁻¹ B (G(1) when discrete)
            let (a, b, c) = la::minreal_ss(a, b, c, MINREAL_TOL)?;
            let pt = if self.is_discrete() { poly::C::new(1.0, 0.0) } else { poly::C::new(0.0, 0.0) };
            let g = ss_eval(&a, &b, &c, d.data[0], pt);
            if g.re.is_finite() {
                return Ok(Matrix::scalar(g.re));
            }
        }
        if !self.is_siso() {
            let (a, b, c, d) = self.ss_data()?;
            // G(0) = D - C A^-1 B, or G(1) = D + C (I - A)^-1 B
            let m = if self.is_discrete() { la::sub(&la::eye(a.rows), &a) } else { la::scale(&a, -1.0) };
            return match la::solve(&m, &b) {
                Ok(x) => Ok(la::add(&d, &mm(&c, &x)?)),
                Err(_) => Ok(Matrix::filled(d.rows, d.cols, f64::INFINITY)),
            };
        }
        let pt = if self.is_discrete() { poly::C::new(1.0, 0.0) } else { poly::C::new(0.0, 0.0) };
        let (n, d) = match &self.model {
            // the product of the factors: no polynomial whose constant term is 1e-24 next to 1
            Model::Zpk { z, p, k } => {
                let f = |v: &[(f64, f64)]| v.iter().fold(poly::C::new(1.0, 0.0), |acc, &r| acc * (pt - r.into())).re;
                (k * f(z), f(p))
            }
            _ => {
                let (num, den) = self.tf_data()?;
                (poly::polyval(&num, pt).re, poly::polyval(&den, pt).re)
            }
        };
        // only an exact zero is a pole at s = 0 (z = 1): a slow pole is not one
        Ok(Matrix::scalar(if d == 0.0 { if n == 0.0 { f64::NAN } else { f64::INFINITY * n.signum() } } else { n / d }))
    }

    // ------------------------------------------------------------ display

    fn delay_prefix(&self) -> String {
        let d = self.siso_delay();
        if d == 0.0 {
            String::new()
        } else if self.is_discrete() {
            format!("{}^(-{}) * ", self.var(), fmt_c((d / self.ts).round()))
        } else {
            format!("exp(-{} s) * ", fmt_c(d))
        }
    }

    fn delay_lines(&self) -> String {
        let mut s = String::new();
        let list = |v: &[f64]| v.iter().map(|x| fmt_c(*x)).collect::<Vec<_>>().join(" ");
        if !self.in_delay.is_empty() {
            s.push_str(&format!("  Input delays: [{}] s\n", list(&self.in_delay)));
        }
        if !self.out_delay.is_empty() {
            s.push_str(&format!("  Output delays: [{}] s\n", list(&self.out_delay)));
        }
        if self.has_io_delay() && !matches!(self.model, Model::TfMat { .. }) {
            let p = self.io().0;
            let rows: Vec<String> = (0..p).map(|i| self.io_delay.iter().skip(i).step_by(p).map(|x| fmt_c(*x)).collect::<Vec<_>>().join(" ")).collect();
            s.push_str(&format!("  I/O delays: [{}] s\n", rows.join("; ")));
        }
        s
    }

    pub fn display(&self, name: &str) -> String {
        if let (Some(h), 0) = (&self.noise, self.io().1) {
            // a time-series model: no inputs, only the noise model
            let lead = if name.is_empty() { String::new() } else { format!("{name} = ") };
            let hd = h.display("H");
            let body: Vec<&str> = hd.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with("Sample time")).collect();
            return format!("{lead}time-series model y = H e\n  {}\n  Sample time: {} s\n", body.join("\n  "), fmt_c(self.ts));
        }
        let s = self.display_model(name);
        match &self.noise {
            Some(h) => {
                let hd = h.display("H");
                let hs: Vec<&str> = hd.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with("Sample time")).collect();
                let s = s.trim_end_matches('\n');
                let (body, tail) = match s.rfind("\n  Sample time") {
                    Some(at) => (&s[..at], &s[at..]),
                    None => (s, ""),
                };
                format!("{body}\n  Noise model (y = G u + H e):\n    {}{tail}\n", hs.join("\n    "))
            }
            None => s,
        }
    }

    fn display_model(&self, name: &str) -> String {
        let v = self.var();
        let head = if name.is_empty() { String::new() } else { format!("{name}({v}) = ") };
        let tail = if self.is_discrete() { format!("\n  Sample time: {} s\n", fmt_c(self.ts)) } else { "\n".to_string() };
        let siso_delay = if self.is_siso() { self.delay_prefix() } else { String::new() };
        match &self.model {
            Model::Unc(u) => u.display(name, self.ts),
            Model::Frd(f) => super::frd::display(f, self.ts, if name.is_empty() { "ans" } else { name }),
            Model::URat { .. } => format!(
                "{}uncertain improper transfer function (nominal {})\n  (usable inside expressions such as 1/(s + k); divide or multiply to make it proper)\n",
                if name.is_empty() { String::new() } else { format!("{name} = ") },
                self.nominal().map(|n| n.display("").trim().to_string()).unwrap_or_default()
            ),
            Model::Tf { num, den } => format!("{head}{siso_delay}{}{tail}", tf_str(num, den, v)),
            Model::TfMat { rows, cols, num, den } => {
                let time = if self.is_discrete() { format!("discrete, Ts = {}", fmt_c(self.ts)) } else { "continuous".into() };
                let nm = if name.is_empty() { "G" } else { name };
                let lead = if name.is_empty() { String::new() } else { format!("{name} = ") };
                let mut s = format!("{lead}{rows}×{cols} transfer function matrix ({time})\n");
                for i in 0..*rows {
                    for j in 0..*cols {
                        let d = self.io_delay.get(j * rows + i).copied().unwrap_or(0.0);
                        let pre = if d > 0.0 { format!("exp(-{} s) * ", fmt_c(d)) } else { String::new() };
                        s.push_str(&format!("  {nm}({},{}) = {pre}{}\n", i + 1, j + 1, tf_str(&num[j * rows + i], &den[j * rows + i], v)));
                    }
                }
                s.push_str(&self.delay_lines());
                s
            }
            Model::Zpk { z, p, k } => {
                let (zf, zc) = factors(z, v);
                let (pf, pc) = factors(p, v);
                let num = if *k == 0.0 {
                    "0".to_string()
                } else if zc == 0 {
                    fmt_c(*k)
                } else if *k == 1.0 {
                    zf
                } else if *k == -1.0 {
                    format!("-{zf}")
                } else {
                    format!("{} {zf}", fmt_c(*k))
                };
                let body = match pc {
                    0 => num,
                    1 => format!("{num} / {pf}"),
                    _ => format!("{num} / ({pf})"),
                };
                format!("{head}{siso_delay}{body}{tail}")
            }
            Model::Pid { kp, ki, kd, tf, form } => {
                let disc = self.is_discrete();
                let integ = if disc { "Ts/(z - 1)" } else { "1/s" };
                let mut terms = Vec::new();
                let mut vals = Vec::new();
                let s = match form {
                    PidForm::Parallel => {
                        if *kp != 0.0 || (*ki == 0.0 && *kd == 0.0) {
                            terms.push("Kp".to_string());
                            vals.push(format!("Kp = {}", fmt_c(*kp)));
                        }
                        if *ki != 0.0 {
                            terms.push(format!("Ki {integ}"));
                            vals.push(format!("Ki = {}", fmt_c(*ki)));
                        }
                        if *kd != 0.0 {
                            terms.push(match (*tf == 0.0, disc) {
                                (true, false) => "Kd s".into(),
                                (true, true) => "Kd (z - 1)/Ts".into(),
                                (false, false) => "Kd s/(Tf s + 1)".into(),
                                (false, true) => "Kd/(Tf + Ts/(z - 1))".into(),
                            });
                            vals.push(format!("Kd = {}", fmt_c(*kd)));
                            if *tf != 0.0 {
                                vals.push(format!("Tf = {}", fmt_c(*tf)));
                            }
                        }
                        terms.join(" + ")
                    }
                    PidForm::Standard => {
                        let mut inner = vec!["1".to_string()];
                        vals.push(format!("Kp = {}", fmt_c(*kp)));
                        if *ki != 0.0 {
                            inner.push(if disc { "Ts/(Ti (z - 1))".into() } else { "1/(Ti s)".into() });
                            vals.push(format!("Ti = {}", fmt_c(kp / ki)));
                        }
                        if *kd != 0.0 {
                            let td = kd / kp;
                            inner.push(if *tf == 0.0 { "Td s".into() } else { "Td s/((Td/N) s + 1)".into() });
                            vals.push(format!("Td = {}", fmt_c(td)));
                            if *tf != 0.0 {
                                vals.push(format!("N = {}", fmt_c(td / tf)));
                            }
                        }
                        format!("Kp ({})", inner.join(" + "))
                    }
                };
                let what = if *form == PidForm::Standard { "standard-form PID controller" } else { "parallel-form PID controller" };
                let time = if disc { format!(", discrete, Ts = {}", fmt_c(self.ts)) } else { String::new() };
                format!("{head}{siso_delay}{s}\n  with {}\n  ({what}{time})\n", vals.join(", "))
            }
            Model::Lft { a, tau, .. } => {
                let (p, m) = self.io();
                let plural = |k: usize, w: &str| format!("{k} {w}{}", if k == 1 { "" } else { "s" });
                let lead = if name.is_empty() { String::new() } else { format!("{name} = ") };
                let list = tau.iter().map(|x| fmt_c(*x)).collect::<Vec<_>>().join(" ");
                format!(
                    "{lead}state-space model with internal delays: {}, {}, {} (continuous)\n  Internal delays: [{list}] s\n  (exact in step, lsim, bode, nyquist, margin; pade({}) gives a rational model)\n",
                    plural(a.rows, "state"),
                    plural(m, "input"),
                    plural(p, "output"),
                    if name.is_empty() { "sys" } else { name }
                )
            }
            Model::Ss { a, b, c, d } => {
                let (p, m) = self.io();
                let plural = |k: usize, w: &str| format!("{k} {w}{}", if k == 1 { "" } else { "s" });
                let time = if self.is_discrete() { format!("discrete, Ts = {}", fmt_c(self.ts)) } else { "continuous".into() };
                let lead = if name.is_empty() { String::new() } else { format!("{name} = ") };
                let mut s = format!("{lead}state-space model: {}, {}, {} ({time})\n", plural(a.rows, "state"), plural(m, "input"), plural(p, "output"));
                for (lbl, mat) in [("A", a), ("B", b), ("C", c), ("D", d)] {
                    if mat.is_empty() {
                        s.push_str(&format!("\n  {lbl} = []({}×{})\n", mat.rows, mat.cols));
                    } else {
                        s.push_str(&format!("\n  {lbl} =\n{}", format_matrix(mat)));
                    }
                }
                let dl = self.delay_lines();
                if !dl.is_empty() {
                    s.push('\n');
                    s.push_str(&dl);
                }
                s
            }
        }
    }
}

fn norm_tf(num: &[f64], den: &[f64]) -> Result<(Vec<f64>, Vec<f64>)> {
    let den = poly::trim(den);
    if poly::is_zero(&den) {
        return Err(Error::msg("the denominator is zero").hint("e.g. tf([1], [1 2 1]) for 1 / (s^2 + 2 s + 1)"));
    }
    if num.iter().chain(&den).any(|v| !v.is_finite()) {
        return Err(Error::msg("transfer function coefficients must be finite"));
    }
    let lead = den[0];
    Ok((poly::scale(&poly::trim(num), 1.0 / lead), poly::scale(&den, 1.0 / lead)))
}

/// Transfer function of a SISO realization, after removing redundant states.
fn ss_siso_tf(a: &Matrix, b: &Matrix, c: &Matrix, d: &Matrix) -> Result<(Vec<f64>, Vec<f64>)> {
    let (z, p, k) = ss_siso_zpk(a, b, c, d)?;
    let num = if k == 0.0 { vec![0.0] } else { poly::scale(&poly::from_roots(&z), k) };
    Ok((num, poly::from_roots(&p)))
}

/// G(s) = D + C (sI - A)⁻¹ B at one complex point (infinite at a pole).
pub(crate) fn ss_eval(a: &Matrix, b: &Matrix, c: &Matrix, d: f64, s: poly::C) -> poly::C {
    let n = a.rows;
    if n == 0 {
        return poly::C::new(d, 0.0);
    }
    // (s I - A) x = b in real form: [[σ - A, -ω], [ω, σ - A]] [xr; xi] = [b; 0]
    let sig = la::sub(&la::scale(&la::eye(n), s.re), a);
    let om = la::scale(&la::eye(n), s.im);
    let big = la::blocks(&[&[&sig, &la::scale(&om, -1.0)], &[&om, &sig]]);
    let rhs = la::blocks(&[&[b], &[&Matrix::zeros(n, 1)]]);
    let Ok(x) = la::solve(&big, &rhs) else { return poly::C::new(f64::INFINITY, 0.0) };
    let (mut re, mut im) = (d, 0.0);
    for i in 0..n {
        re += c.data[i] * x.data[i];
        im += c.data[i] * x.data[n + i];
    }
    poly::C::new(re, im)
}

/// Zeros, poles and gain of a SISO realization, computed without forming polynomials:
/// the redundant states are removed and the rest balanced; the poles are the
/// eigenvalues of A, the zeros those of the system pencil (with A, B, C and D scaled
/// to unit size, which does not move them), and the gain comes from G evaluated
/// directly at a point away from both. Nothing depends on the time scale or units.
pub(crate) fn ss_siso_zpk(a: &Matrix, b: &Matrix, c: &Matrix, d: &Matrix) -> Result<ZpkData> {
    let d0 = d.data[0];
    let (a, b, c) = la::minreal_ss(a, b, c, MINREAL_TOL)?;
    let n = a.rows;
    if n == 0 {
        return Ok((Vec::new(), Vec::new(), d0));
    }
    let (a, b, c) = la::balance_abc(&a, &b, &c);
    let p = la::eigs(&a)?;
    let alpha = la::fro(&a).max(p.iter().fold(0.0f64, |m, r| m.max(r.0.hypot(r.1))));
    let alpha = if alpha > 0.0 { alpha } else { 1.0 };
    let (nb, nc) = (la::fro(&b), la::fro(&c));
    // [A - sI, B; C, D] with the first block row divided by alpha, then B's column and
    // C's row scaled to unit size, has the zeros s/alpha
    let z: Vec<(f64, f64)> = la::tzero(&la::scale(&a, 1.0 / alpha), &la::scale(&b, 1.0 / nb), &la::scale(&c, 1.0 / nc), &Matrix::scalar(d0 * alpha / (nb * nc)))?
        .into_iter()
        .map(|(re, im)| (re * alpha, im * alpha))
        .collect();
    // the gain: G(s0) Π(s0 - p) / Π(s0 - z), at points off the real axis and beyond
    // the poles and zeros; the most trustworthy (largest |G|) wins
    let rho = p.iter().chain(&z).fold(0.0f64, |m, r| m.max(r.0.hypot(r.1)));
    let rho = if rho > 0.0 { rho } else { alpha };
    let mut best: Option<(f64, f64)> = None;
    for (fr, fi) in [(0.6, 1.7), (-0.3, 2.9), (1.9, 0.8)] {
        let s0 = poly::C::new(fr * rho, fi * rho);
        let g = ss_eval(&a, &b, &c, d0, s0);
        if !(g.re.is_finite() && g.im.is_finite()) {
            continue;
        }
        let mut k = g;
        for r in &p {
            k = k * (s0 - poly::C::from(*r));
        }
        for r in &z {
            k = k / (s0 - poly::C::from(*r));
        }
        if k.re.is_finite() && best.is_none_or(|(m, _)| g.abs() > m) {
            best = Some((g.abs(), k.re));
        }
    }
    let k = best.map_or(0.0, |(_, k)| k);
    if k == 0.0 {
        return Ok((Vec::new(), Vec::new(), 0.0));
    }
    Ok((z, p, k))
}

/// Controllable canonical realization of a SISO transfer function (den monic).
fn siso_ss(num: &[f64], den: &[f64]) -> Result<SsData> {
    let num = poly::trim(num);
    let n = den.len() - 1;
    if num.len() > den.len() && !poly::is_zero(&num) {
        return Err(Error::msg("this transfer function is improper (more zeros than poles), so it has no state-space form")
            .hint("add poles, e.g. multiply by a fast filter 1/(0.01 s + 1), or give a PID a derivative filter Tf"));
    }
    let mut b = vec![0.0; n + 1 - num.len().min(n + 1)];
    b.extend(&num);
    let d0 = b[0];
    let mut a = Matrix::zeros(n, n);
    for i in 0..n.saturating_sub(1) {
        a.set(i, i + 1, 1.0);
    }
    for j in 0..n {
        a.set(n - 1, j, -den[n - j]);
    }
    let mut bm = Matrix::zeros(n, 1);
    if n > 0 {
        bm.set(n - 1, 0, 1.0);
    }
    let c = Matrix::row_vec((0..n).map(|j| b[n - j] - den[n - j] * d0).collect());
    Ok((a, bm, c, Matrix::scalar(d0)))
}

/// Transfer function of a PID controller (forward Euler when discrete).
fn pid_tf(kp: f64, ki: f64, kd: f64, tf: f64, ts: f64) -> Result<(Vec<f64>, Vec<f64>)> {
    let mut terms: Vec<(Vec<f64>, Vec<f64>)> = vec![(vec![kp], vec![1.0])];
    if ki != 0.0 {
        terms.push(if ts > 0.0 { (vec![ki * ts], vec![1.0, -1.0]) } else { (vec![ki], vec![1.0, 0.0]) });
    }
    if kd != 0.0 {
        terms.push(match (ts > 0.0, tf == 0.0) {
            (false, true) => (vec![kd, 0.0], vec![1.0]),
            (false, false) => (vec![kd, 0.0], vec![tf, 1.0]),
            (true, true) => (vec![kd / ts, -kd / ts], vec![1.0]),
            (true, false) => (vec![kd, -kd], vec![tf, ts - tf]),
        });
    }
    let mut num = vec![0.0];
    let mut den = vec![1.0];
    for (n, d) in terms {
        num = poly::add(&poly::mul(&num, &d), &poly::mul(&n, &den));
        den = poly::mul(&den, &d);
    }
    norm_tf(&num, &den)
}

fn tf_str(num: &[f64], den: &[f64], v: &str) -> String {
    let n = poly_str(num, v);
    if den.len() == 1 {
        return poly_str(&poly::scale(num, 1.0 / den[0]), v);
    }
    let nn = if num.iter().filter(|c| **c != 0.0).count() > 1 { format!("({n})") } else { n };
    let d = poly_str(den, v);
    let dd = if den.iter().filter(|c| **c != 0.0).count() > 1 { format!("({d})") } else { d };
    format!("{nn} / {dd}")
}

/// Short number with five significant digits and no trailing zeros.
pub fn fmt_c(x: f64) -> String {
    if !x.is_finite() || x == 0.0 || x == x.trunc() && x.abs() < 1e15 || x.abs() >= 1e5 || x.abs() < 1e-4 {
        let s = fmt_num(x);
        return if s.contains('.') && !s.contains('e') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s };
    }
    let digits = (4 - x.abs().log10().floor() as i32).clamp(0, 10) as usize;
    let s = format!("{x:.digits$}");
    if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s }
}

/// `s^2 + 3 s + 2` style polynomial.
pub fn poly_str(p: &[f64], v: &str) -> String {
    let n = p.len() - 1;
    let mut out = String::new();
    for (i, &c) in p.iter().enumerate() {
        if c == 0.0 {
            continue;
        }
        let pow = n - i;
        let mag = c.abs();
        let coef = if mag == 1.0 && pow > 0 { String::new() } else { fmt_c(mag) };
        let var = match pow {
            0 => String::new(),
            1 => v.to_string(),
            k => format!("{v}^{k}"),
        };
        let term = match (coef.is_empty(), var.is_empty()) {
            (true, _) => var,
            (false, true) => coef,
            (false, false) => format!("{coef} {var}"),
        };
        if out.is_empty() {
            if c < 0.0 {
                out.push('-');
            }
            out.push_str(&term);
        } else {
            out.push_str(if c < 0.0 { " - " } else { " + " });
            out.push_str(&term);
        }
    }
    if out.is_empty() { "0".into() } else { out }
}

/// Factored form of roots: `(s + 1) (s^2 + 2 s + 5)`; returns the text and the factor count.
fn factors(r: &[(f64, f64)], v: &str) -> (String, usize) {
    let mut parts = Vec::new();
    for &(re, im) in r {
        if im == 0.0 {
            parts.push(if re == 0.0 { v.to_string() } else { format!("({})", poly_str(&[1.0, -re], v)) });
        } else if im > 0.0 {
            parts.push(format!("({})", poly_str(&[1.0, -2.0 * re, re * re + im * im], v)));
        }
    }
    let n = parts.len();
    (parts.join(" "), n)
}

// ------------------------------------------------------------ interconnection

fn common_ts(a: &Lti, b: &Lti) -> Result<f64> {
    if a.is_static() && !a.has_delay() {
        return Ok(b.ts);
    }
    if (b.is_static() && !b.has_delay()) || a.ts == b.ts {
        return Ok(a.ts);
    }
    Err(Error::msg(format!(
        "cannot combine systems with different sample times ({} and {})",
        if a.ts == 0.0 { "continuous".into() } else { fmt_c(a.ts) },
        if b.ts == 0.0 { "continuous".into() } else { fmt_c(b.ts) }
    ))
    .hint("convert first with c2d(sys, Ts) or d2c(sys)"))
}

fn result_kind(a: &Lti, b: &Lti) -> Kind {
    let mimo = !a.is_siso() || !b.is_siso();
    match (a.kind(), b.kind()) {
        (Kind::Ss, _) | (_, Kind::Ss) => Kind::Ss,
        (Kind::Zpk, _) | (_, Kind::Zpk) if !mimo => Kind::Zpk,
        _ => Kind::Tf,
    }
}

/// Finish a computation done in state space: convert back to the wanted kind.
fn back(r: Lti, kind: Kind) -> Result<Lti> {
    if kind == Kind::Ss { Ok(r) } else { r.to_kind(kind) }
}

/// Interconnection with delays that do not reduce to input/output delays. Continuous:
/// exact internal delays. Discrete: delays become z^-k states, which is exact too.
fn delay_connect(op: super::delay::Op, g1: &Lti, g2: &Lti, ts: f64) -> Result<Lti> {
    use super::delay::Op;
    let retime = |g: &Lti| -> Lti { if g.is_static() && !g.has_delay() { Lti { ts, ..g.clone() } } else { g.clone() } };
    let (g1, g2) = (retime(g1), retime(g2));
    if ts > 0.0 {
        let (r1, r2) = (pade(&g1, 0)?, pade(&g2, 0)?);
        return match op {
            Op::Series => series(&r1, &r2),
            Op::Parallel(s) => parallel(&r1, &r2, s),
            Op::Feedback(s) => feedback(&r1, &r2, s),
        };
    }
    super::delay::connect(op, &g1, &g2)
}

/// `g2 ∘ g1`: the output of g1 drives g2.
pub fn series(g1: &Lti, g2: &Lti) -> Result<Lti> {
    if is_frd(g1) || is_frd(g2) {
        return super::frd::series(g1, g2);
    }
    if g1.is_unc() || g2.is_unc() {
        return super::uncertain::series(g1, g2);
    }
    let ts = common_ts(g1, g2)?;
    let ((p1, _), (_, m2)) = (g1.io(), g2.io());
    if p1 != m2 {
        return Err(Error::msg(format!("series: the first system has {p1} outputs but the second has {m2} inputs")));
    }
    // delays between the two systems must be equal on every channel, so they can move to the input
    let internal: Vec<f64> = g1.out_delays().iter().zip(g2.in_delays()).map(|(a, b)| a + b).collect();
    let dly = internal.first().copied().unwrap_or(0.0);
    if g1.lft_like() || g2.lft_like() || internal.iter().any(|x| (x - dly).abs() > 1e-12 * dly.max(1.0)) {
        return delay_connect(super::delay::Op::Series, g1, g2, ts);
    }
    let in_d: Vec<f64> = g1.in_delays().iter().map(|x| x + dly).collect();
    let out_d = g2.out_delays();
    let (g1, g2) = (g1.without_delays(), g2.without_delays());
    let kind = result_kind(&g1, &g2);
    let core = if kind == Kind::Ss || !g1.is_siso() || !g2.is_siso() {
        let (a1, b1, c1, d1) = g1.ss_data()?;
        let (a2, b2, c2, d2) = g2.ss_data()?;
        let z12 = Matrix::zeros(a1.rows, a2.rows);
        let a = la::blocks(&[&[&a1, &z12], &[&mm(&b2, &c1)?, &a2]]);
        let b = la::blocks(&[&[&b1], &[&mm(&b2, &d1)?]]);
        let c = la::blocks(&[&[&mm(&d2, &c1)?, &c2]]);
        back(Lti::ss(a, b, c, mm(&d2, &d1)?, ts)?, kind)?
    } else if kind == Kind::Zpk {
        let (z1, p1, k1) = g1.zpk_data()?;
        let (z2, p2, k2) = g2.zpk_data()?;
        Lti::zpk([z1, z2].concat(), [p1, p2].concat(), k1 * k2, ts)?
    } else {
        let (n1, d1) = g1.tf_data()?;
        let (n2, d2) = g2.tf_data()?;
        Lti::tf(&poly::mul(&n1, &n2), &poly::mul(&d1, &d2), ts)?
    };
    core.with_delays(in_d, out_d)
}

/// g1 + sign · g2.
pub fn parallel(g1: &Lti, g2: &Lti, sign: f64) -> Result<Lti> {
    if is_frd(g1) || is_frd(g2) {
        return super::frd::parallel(g1, g2, sign);
    }
    if g1.is_unc() || g2.is_unc() {
        return super::uncertain::parallel(g1, g2, sign);
    }
    let ts = common_ts(g1, g2)?;
    if g1.io() != g2.io() {
        let ((p1, m1), (p2, m2)) = (g1.io(), g2.io());
        return Err(Error::msg(format!("parallel: the systems have different sizes ({p1}×{m1} and {p2}×{m2} outputs × inputs)")));
    }
    let same = |a: Vec<f64>, b: Vec<f64>| a.iter().zip(&b).all(|(x, y)| (x - y).abs() <= 1e-12 * x.max(1.0));
    // equal delays (input, output and pair delays) stay outside the sum
    if g1.is_lft() || g2.is_lft() || !same(g1.in_delays(), g2.in_delays()) || !same(g1.out_delays(), g2.out_delays()) || !same(g1.io_delays(), g2.io_delays()) {
        return delay_connect(super::delay::Op::Parallel(sign), g1, g2, ts);
    }
    let (in_d, out_d, io_d) = (g1.in_delays(), g1.out_delays(), g1.io_delay.clone());
    let (g1, g2) = (g1.without_delays(), g2.without_delays());
    let kind = result_kind(&g1, &g2);
    let core = if kind == Kind::Ss || !g1.is_siso() {
        let (a1, b1, c1, d1) = g1.ss_data()?;
        let (a2, b2, c2, d2) = g2.ss_data()?;
        let a = la::blocks(&[&[&a1, &Matrix::zeros(a1.rows, a2.rows)], &[&Matrix::zeros(a2.rows, a1.rows), &a2]]);
        let b = la::blocks(&[&[&b1], &[&b2]]);
        let c = la::blocks(&[&[&c1, &la::scale(&c2, sign)]]);
        back(Lti::ss(a, b, c, la::add(&d1, &la::scale(&d2, sign)), ts)?, kind)?
    } else {
        let (n1, d1) = g1.tf_data()?;
        let (n2, d2) = g2.tf_data()?;
        let (num, den) = if d1 == d2 {
            (poly::add(&n1, &poly::scale(&n2, sign)), d1)
        } else {
            (poly::add(&poly::mul(&n1, &d2), &poly::scale(&poly::mul(&n2, &d1), sign)), poly::mul(&d1, &d2))
        };
        Lti::tf(&num, &den, ts)?.to_kind(kind)?
    };
    let out = core.with_delays(in_d, out_d)?;
    if io_d.is_empty() { Ok(out) } else { out.with_io_delay(io_d) }
}

/// Closed loop of `g` with `h` in the feedback path: u = r + sign · h(y).
/// sign = -1 is negative feedback.
pub fn feedback(g: &Lti, h: &Lti, sign: f64) -> Result<Lti> {
    if is_frd(g) || is_frd(h) {
        return super::frd::feedback(g, h, sign);
    }
    if g.is_unc() || h.is_unc() {
        return super::uncertain::feedback(g, h, sign);
    }
    let ts = common_ts(g, h)?;
    if g.has_delay() || h.has_delay() {
        if g.io().1 != h.io().0 || h.io().1 != g.io().0 {
            return Err(Error::msg("feedback: the sizes do not match (H must map the outputs of G back to its inputs)"));
        }
        return delay_connect(super::delay::Op::Feedback(sign), g, h, ts);
    }
    let kind = result_kind(g, h);
    if kind == Kind::Ss || !g.is_siso() || !h.is_siso() {
        let (a1, b1, c1, d1) = g.ss_data()?;
        let (a2, b2, c2, d2) = h.ss_data()?;
        if b2.cols != c1.rows || c2.rows != b1.cols {
            return Err(Error::msg("feedback: the sizes do not match (H must map the outputs of G back to its inputs)"));
        }
        let m = b1.cols;
        let e = la::sub(&la::eye(m), &la::scale(&mm(&d2, &d1)?, sign));
        let f = la::inv(&e).map_err(|_| Error::msg("feedback: the loop is algebraic (I - sign·D2·D1 is singular), so it is ill-posed"))?;
        let kx = la::blocks(&[&[&la::scale(&mm(&f, &mm(&d2, &c1)?)?, sign), &la::scale(&mm(&f, &c2)?, sign)]]);
        let bb = la::blocks(&[&[&b1], &[&mm(&b2, &d1)?]]);
        let a0 = la::blocks(&[&[&a1, &Matrix::zeros(a1.rows, a2.rows)], &[&mm(&b2, &c1)?, &a2]]);
        let a = la::add(&a0, &mm(&bb, &kx)?);
        let b = mm(&bb, &f)?;
        let c0 = la::blocks(&[&[&c1, &Matrix::zeros(c1.rows, a2.rows)]]);
        let c = la::add(&c0, &mm(&d1, &kx)?);
        return back(Lti::ss(a, b, c, mm(&d1, &f)?, ts)?, kind);
    }
    let (ng, dg) = g.tf_data()?;
    let (nh, dh) = h.tf_data()?;
    let num = poly::mul(&ng, &dh);
    let (open, loop_) = (poly::mul(&dg, &dh), poly::scale(&poly::mul(&ng, &nh), -sign));
    let den = poly::add(&open, &loop_);
    // a leading coefficient is dropped only when the two terms cancel there (relative to
    // their own size: a loop gain of 1e10 must not make the s^n term look like round-off)
    let (lo, ll) = (open.len(), loop_.len());
    let width = den.len();
    let term = |p: &[f64], len: usize, k: usize| if k + len >= width { p[k + len - width] } else { 0.0 };
    let cut = (0..width.saturating_sub(1)).take_while(|&k| den[k].abs() <= 1e-10 * (term(&open, lo, k).abs() + term(&loop_, ll, k).abs())).count();
    let den = den[cut..].to_vec();
    if poly::is_zero(&den) {
        return Err(Error::msg("feedback: the closed loop is ill-posed (1 - sign·G·H is identically zero)"));
    }
    Lti::tf(&num, &den, ts)?.to_kind(kind)
}

/// The inverse system 1/g.
pub fn inverse(g: &Lti) -> Result<Lti> {
    if g.has_delay() {
        return Err(Error::msg("a system with a time delay cannot be inverted (that would need a prediction)"));
    }
    match &g.model {
        Model::Tf { num, den } => {
            if poly::is_zero(num) {
                return Err(Error::msg("cannot invert a zero system"));
            }
            Lti::tf(den, num, g.ts)
        }
        Model::Pid { .. } => inverse(&g.to_kind(Kind::Tf)?),
        Model::Lft { .. } => Err(internal_error("an inverse")),
        Model::Frd(_) => super::frd::inverse(g),
        Model::Unc(_) | Model::URat { .. } => super::uncertain::inverse(g),
        Model::Zpk { z, p, k } => {
            if *k == 0.0 {
                return Err(Error::msg("cannot invert a zero system"));
            }
            Lti::zpk(p.clone(), z.clone(), 1.0 / k, g.ts)
        }
        Model::TfMat { .. } => inverse(&g.to_kind(Kind::Ss)?)?.to_kind(Kind::Tf),
        Model::Ss { a, b, c, d } => {
            if d.rows != d.cols {
                return Err(Error::msg("only square systems (as many inputs as outputs) can be inverted"));
            }
            let di = la::inv(d).map_err(|_| {
                Error::msg("this state-space system has a singular D matrix, so its inverse is improper").hint("convert to a transfer function with tf(sys) first")
            })?;
            let a2 = la::sub(a, &mm(b, &mm(&di, c)?)?);
            Lti::ss(a2, mm(b, &di)?, la::scale(&mm(&di, c)?, -1.0), di, g.ts)
        }
    }
}

fn place(dst: &mut Matrix, src: &Matrix, r0: usize, c0: usize) {
    for c in 0..src.cols {
        for r in 0..src.rows {
            dst.set(r0 + r, c0 + c, src.get(r, c));
        }
    }
}

/// Block-diagonal combination (inputs and outputs stacked), in state space.
pub fn append(gs: &[Lti]) -> Result<Lti> {
    if gs.iter().any(is_frd) {
        let ts = gs.iter().find(|g| is_frd(g)).map_or(0.0, |g| g.ts);
        let rows: Vec<Vec<Lti>> = (0..gs.len())
            .map(|i| (0..gs.len()).map(|j| if i == j { gs[i].clone() } else { Lti::gain_matrix(&Matrix::zeros(gs[i].io().0, gs[j].io().1), ts) }).collect())
            .collect();
        return super::frd::concat(&rows);
    }
    if gs.iter().any(|g| g.is_unc()) {
        return super::uncertain::append(gs);
    }
    let ts = gs.iter().find(|g| !g.is_static()).map_or(gs[0].ts, |g| g.ts);
    let data: Vec<SsData> = gs.iter().map(|g| g.without_delays().ss_data()).collect::<Result<_>>()?;
    let n: usize = data.iter().map(|d| d.0.rows).sum();
    let m: usize = data.iter().map(|d| d.1.cols).sum();
    let p: usize = data.iter().map(|d| d.2.rows).sum();
    let (mut a, mut b, mut c, mut d) = (Matrix::zeros(n, n), Matrix::zeros(n, m), Matrix::zeros(p, n), Matrix::zeros(p, m));
    let (mut k, mut j, mut i) = (0, 0, 0);
    for (ga, gb, gc, gd) in &data {
        place(&mut a, ga, k, k);
        place(&mut b, gb, k, j);
        place(&mut c, gc, i, k);
        place(&mut d, gd, i, j);
        k += ga.rows;
        j += gb.cols;
        i += gc.rows;
    }
    let ind: Vec<f64> = gs.iter().flat_map(|g| g.in_delays()).collect();
    let outd: Vec<f64> = gs.iter().flat_map(|g| g.out_delays()).collect();
    if gs.iter().any(Lti::has_io_delay) {
        // the pair delays of each block on the diagonal; the zero blocks off it have none
        let (p, m) = (c.rows, b.cols);
        let mut io = vec![0.0; p * m];
        let (mut r0, mut c0) = (0, 0);
        for g in gs {
            let (gp, gm) = g.io();
            let gio = g.io_delays();
            for j in 0..gm {
                for i in 0..gp {
                    io[(c0 + j) * p + r0 + i] = gio[j * gp + i];
                }
            }
            r0 += gp;
            c0 += gm;
        }
        return Lti::ss(a, b, c, d, ts)?.with_delays(ind, outd)?.with_pair_delays(io);
    }
    Lti::ss(a, b, c, d, ts)?.with_delays(ind, outd)
}

/// Select outputs `rows` and inputs `cols` (0-based).
pub fn index(g: &Lti, rows: &[usize], cols: &[usize]) -> Result<Lti> {
    let (p, m) = g.io();
    if rows.iter().any(|&r| r >= p) || cols.iter().any(|&c| c >= m) {
        return Err(Error::msg(format!("index exceeds the system's size ({p} outputs × {m} inputs)")).hint("G(i, j) picks output i and input j"));
    }
    if g.is_lft() {
        return super::delay::index(g, rows, cols);
    }
    if g.has_io_delay() {
        let p = g.io().0;
        let io: Vec<f64> = cols.iter().flat_map(|&j| rows.iter().map(move |&i| g.io_delay[j * p + i])).collect();
        let g0 = Lti { io_delay: Vec::new(), ..g.clone() };
        return index(&g0, rows, cols)?.with_pair_delays(io);
    }
    if is_frd(g) {
        return super::frd::index(g, rows, cols);
    }
    if g.is_unc() {
        return super::uncertain::index(g, rows, cols);
    }
    let pick = |v: Vec<f64>, idx: &[usize]| idx.iter().map(|&i| v[i]).collect::<Vec<f64>>();
    let (ind, outd) = (pick(g.in_delays(), cols), pick(g.out_delays(), rows));
    let out = match &g.model {
        Model::Ss { a, b, c, d } => {
            let sel = |mat: &Matrix, r: &[usize], cc: &[usize]| {
                let mut o = Matrix::zeros(r.len(), cc.len());
                for (j, &cj) in cc.iter().enumerate() {
                    for (i, &ri) in r.iter().enumerate() {
                        o.set(i, j, mat.get(ri, cj));
                    }
                }
                o
            };
            let all: Vec<usize> = (0..a.rows).collect();
            Lti::ss(a.clone(), sel(b, &all, cols), sel(c, rows, &all), sel(d, rows, cols), g.ts)?
        }
        Model::TfMat { rows: nr, num, den, .. } => {
            let (mut ns, mut ds) = (Vec::new(), Vec::new());
            for &j in cols {
                for &i in rows {
                    ns.push(num[j * nr + i].clone());
                    ds.push(den[j * nr + i].clone());
                }
            }
            Lti::tf_matrix(rows.len(), cols.len(), ns, ds, g.ts)?
        }
        _ => {
            if rows.len() != 1 || cols.len() != 1 {
                return Err(Error::msg("repeating channels of a SISO system is not supported").hint("build a matrix with [G G]"));
            }
            g.without_delays()
        }
    };
    out.with_delays(ind, outd)
}

/// Block matrix of systems `[G11 G12; G21 G22]`.
pub fn concat(blocks: &[Vec<Lti>]) -> Result<Lti> {
    if blocks.iter().flatten().any(is_frd) {
        return super::frd::concat(blocks);
    }
    if blocks.iter().flatten().any(|g| g.is_unc()) {
        return super::uncertain::concat(blocks);
    }
    let ts = blocks.iter().flatten().find(|g| !g.is_static() || g.has_delay()).map_or(0.0, |g| g.ts);
    if blocks.iter().flatten().any(|g| (!g.is_static() || g.has_delay()) && g.ts != ts) {
        return Err(Error::msg("cannot concatenate systems with different sample times").hint("convert first with c2d(sys, Ts) or d2c(sys)"));
    }
    let heights: Vec<usize> = blocks.iter().map(|r| r[0].io().0).collect();
    let widths: Vec<usize> = blocks[0].iter().map(|g| g.io().1).collect();
    for (bi, row) in blocks.iter().enumerate() {
        if row.len() != widths.len() {
            return Err(Error::msg("each block row must have the same number of systems"));
        }
        for (bj, g) in row.iter().enumerate() {
            if g.io() != (heights[bi], widths[bj]) {
                return Err(Error::msg("system sizes do not line up in this block matrix")
                    .hint("systems in one row need the same number of outputs, in one column the same number of inputs"));
            }
        }
    }
    if blocks.iter().flatten().any(Lti::is_lft) {
        return Err(Error::msg("a block matrix of systems with internal delays is not supported").hint("approximate the delays with pade(sys, N) first"));
    }
    let (p, m): (usize, usize) = (heights.iter().sum(), widths.iter().sum());
    // delays: input delays shared down each block column stay input delays; anything else
    // becomes the delays of the single input-output pairs (IODelay)
    let mut in_d = Vec::new();
    let mut shared = true;
    for bj in 0..widths.len() {
        let col: Vec<Vec<f64>> = blocks.iter().map(|r| r[bj].in_delays()).collect();
        if col.iter().any(|d| *d != col[0]) || blocks.iter().any(|r| r[bj].out_delays().iter().any(|d| *d != 0.0) || r[bj].has_io_delay()) {
            shared = false;
        }
        in_d.extend(col[0].clone());
    }
    if !shared {
        let mut total = vec![0.0; p * m];
        let mut i0 = 0;
        for (bi, row) in blocks.iter().enumerate() {
            let mut j0 = 0;
            for (bj, g) in row.iter().enumerate() {
                let t = g.total_delays();
                for j in 0..widths[bj] {
                    for i in 0..heights[bi] {
                        total[(j0 + j) * p + i0 + i] = t[j * heights[bi] + i];
                    }
                }
                j0 += widths[bj];
            }
            i0 += heights[bi];
        }
        let plain: Vec<Vec<Lti>> = blocks.iter().map(|r| r.iter().map(Lti::without_delays).collect()).collect();
        return concat(&plain)?.with_pair_delays(total);
    }
    let any_ss = blocks.iter().flatten().any(|g| g.kind() == Kind::Ss);
    let core = if any_ss {
        let data: Vec<Vec<SsData>> =
            blocks.iter().map(|r| r.iter().map(|g| g.without_delays().ss_data()).collect::<Result<_>>()).collect::<Result<_>>()?;
        let n: usize = data.iter().flatten().map(|d| d.0.rows).sum();
        let (mut a, mut b, mut c, mut d) = (Matrix::zeros(n, n), Matrix::zeros(n, m), Matrix::zeros(p, n), Matrix::zeros(p, m));
        let (mut k, mut i0) = (0, 0);
        for (bi, row) in data.iter().enumerate() {
            let mut j0 = 0;
            for (bj, (ga, gb, gc, gd)) in row.iter().enumerate() {
                place(&mut a, ga, k, k);
                place(&mut b, gb, k, j0);
                place(&mut c, gc, i0, k);
                place(&mut d, gd, i0, j0);
                k += ga.rows;
                j0 += widths[bj];
            }
            i0 += heights[bi];
        }
        Lti::ss(a, b, c, d, ts)?
    } else {
        let mut num = vec![Vec::new(); p * m];
        let mut den = vec![Vec::new(); p * m];
        let mut i0 = 0;
        for (bi, row) in blocks.iter().enumerate() {
            let mut j0 = 0;
            for (bj, g) in row.iter().enumerate() {
                let g = g.without_delays();
                for j in 0..widths[bj] {
                    for i in 0..heights[bi] {
                        let (n, d) = g.tf_entry(i, j)?;
                        num[(j0 + j) * p + i0 + i] = n;
                        den[(j0 + j) * p + i0 + i] = d;
                    }
                }
                j0 += widths[bj];
            }
            i0 += heights[bi];
        }
        Lti::tf_matrix(p, m, num, den, ts)?
    };
    core.with_delays(in_d, vec![])
}

// ------------------------------------------------------------ minimal realization

/// Remove cancelling poles and zeros (SISO) or redundant states (state space).
pub fn minreal(g: &Lti, tol: f64) -> Result<Lti> {
    match &g.model {
        Model::Lft { .. } | Model::Frd(_) => Ok(g.clone()),
        Model::Unc(_) | Model::URat { .. } => super::uncertain::map_plant(g, |p| minreal(p, tol)),
        Model::Ss { a, b, c, d } => {
            let (a, b, c) = la::minreal_ss(a, b, c, tol)?;
            Ok(Lti::ss(a, b, c, d.clone(), g.ts)?.copy_delays(g))
        }
        Model::TfMat { rows, cols, num, den } => {
            let (mut ns, mut ds) = (Vec::new(), Vec::new());
            for (n, d) in num.iter().zip(den) {
                let e = minreal(&Lti::tf(n, d, g.ts)?, tol)?;
                let (n2, d2) = e.tf_data()?;
                ns.push(n2);
                ds.push(d2);
            }
            Ok(Lti::tf_matrix(*rows, *cols, ns, ds, g.ts)?.copy_delays(g))
        }
        _ => {
            let kind = if g.kind() == Kind::Pid { Kind::Tf } else { g.kind() };
            let (mut z, mut p, k) = g.zpk_data()?;
            let mut i = 0;
            while i < z.len() {
                let zi = z[i];
                let near = |q: &(f64, f64)| (q.0 - zi.0).hypot(q.1 - zi.1) <= tol.max(1e-6) * zi.0.hypot(zi.1).max(1.0);
                if let Some(j) = p.iter().position(near) {
                    p.remove(j);
                    z.remove(i);
                } else {
                    i += 1;
                }
            }
            Ok(Lti::zpk(z, p, k, g.ts)?.to_kind(kind)?.copy_delays(g))
        }
    }
}

// ------------------------------------------------------------ delays

/// Padé approximation of e^(-sT) of order n: (num, den), highest power first.
pub fn pade_tf(t: f64, n: usize) -> (Vec<f64>, Vec<f64>) {
    let mut c = vec![1.0];
    for k in 0..n {
        let next = c[k] * (n - k) as f64 / ((2 * n - k) as f64 * (k + 1) as f64);
        c.push(next);
    }
    let den: Vec<f64> = (0..=n).rev().map(|k| c[k] * t.powi(k as i32)).collect();
    let num: Vec<f64> = (0..=n).rev().map(|k| c[k] * (-t).powi(k as i32)).collect();
    (num, den)
}

/// Replace time delays by rational approximations (Padé of order n for continuous
/// systems, exact z^-k shift registers for discrete ones).
pub fn pade(g: &Lti, n: usize) -> Result<Lti> {
    if !g.has_delay() {
        return Ok(g.clone());
    }
    if g.lft_like() {
        return super::delay::pade(g, n);
    }
    let block = |d: f64| -> Result<Lti> {
        if d == 0.0 {
            return Ok(Lti::gain(1.0, g.ts));
        }
        if g.is_discrete() {
            let k = (d / g.ts).round() as usize;
            let mut den = vec![0.0; k + 1];
            den[0] = 1.0;
            Lti::tf(&[1.0], &den, g.ts)
        } else {
            let (num, den) = pade_tf(d, n);
            Lti::tf(&num, &den, 0.0)
        }
    };
    let kind = if g.kind() == Kind::Pid { Kind::Tf } else { g.kind() };
    let core = g.without_delays();
    let out = if g.is_siso() {
        series(&block(g.siso_delay())?, &core)?
    } else {
        let pin = append(&g.in_delays().into_iter().map(block).collect::<Result<Vec<_>>>()?)?;
        let pout = append(&g.out_delays().into_iter().map(block).collect::<Result<Vec<_>>>()?)?;
        series(&series(&pin, &core)?, &pout)?
    };
    out.to_kind(kind)
}

// ------------------------------------------------------------ discretization

pub fn c2d(g: &Lti, ts: f64, method: &str) -> Result<Lti> {
    c2d_with(g, ts, method, 0.0)
}

/// Discretize with `method`: "zoh", "foh" (triangle hold), "tustin" (bilinear; with
/// `prewarp` > 0 the response matches exactly at that frequency, rad/s) or "matched"
/// (poles and zeros mapped by z = e^(sTs), SISO). Input delays that are not whole samples
/// are exact under "zoh": the fraction adds one state per input.
pub fn c2d_with(g: &Lti, ts: f64, method: &str, prewarp: f64) -> Result<Lti> {
    if g.is_discrete() {
        return Err(Error::msg("the system is already discrete").hint("use d2c(sys) to go back to continuous time"));
    }
    if is_frd(g) {
        return Err(frd_error("c2d"));
    }
    if g.is_lft() {
        if ts <= 0.0 || !ts.is_finite() {
            return Err(Error::msg("the sample time must be a positive number"));
        }
        return super::delay::c2d(g, ts, method);
    }
    if g.has_io_delay() {
        // each pair on its own, its whole delay with it; the discrete pairs then take their
        // delays into the transfer functions
        let (p, m) = g.io();
        let total = g.total_delays();
        let core = g.without_delays();
        let mut rows = Vec::new();
        for i in 0..p {
            let mut row = Vec::new();
            for j in 0..m {
                let e = index(&core, &[i], &[j])?.with_delays(vec![total[j * p + i]], vec![])?;
                row.push(c2d_with(&e, ts, method, prewarp)?);
            }
            rows.push(row);
        }
        return concat(&rows);
    }
    if g.is_unc() {
        return super::uncertain::map_plant(g, |p| c2d_with(p, ts, method, prewarp));
    }
    if ts <= 0.0 || !ts.is_finite() {
        return Err(Error::msg("the sample time must be a positive number"));
    }
    if !(prewarp >= 0.0 && prewarp.is_finite()) || (prewarp > 0.0 && prewarp >= std::f64::consts::PI / ts) {
        return Err(Error::msg("the prewarp frequency must be positive and below the Nyquist frequency π/Ts"));
    }
    let kind = if g.kind() == Kind::Pid { Kind::Tf } else { g.kind() };
    // delays: whole samples stay delays; under zoh an input delay may have a fraction
    let whole = |d: f64| {
        let k = d / ts;
        (k - k.round()).abs() <= 1e-9 * k.max(1.0)
    };
    let (in_d, out_d) = (g.in_delays(), g.out_delays());
    let fractional = in_d.iter().any(|d| !whole(*d));
    if fractional && method != "zoh" {
        return Err(Error::msg(format!("the delay is not a whole number of samples of {}; only \"zoh\" handles a fraction exactly", fmt_c(ts)))
            .hint("use c2d(sys, Ts, \"zoh\"), pick a sample time that divides the delay, or approximate it with pade(sys) first"));
    }
    if out_d.iter().any(|d| !whole(*d)) {
        return Err(Error::msg(format!("the output delay is not a whole number of samples of {}", fmt_c(ts)))
            .hint("pick a sample time that divides the delay, or move the delay to the inputs"));
    }
    let (a, b, c, d) = g.without_delays().ss_data()?;
    let (n, m) = (a.rows, b.cols);
    let out = match method {
        "zoh" if fractional => {
            // input j delayed by (l + f) Ts: x[k+1] = Φ x[k] + Γ0 u[k-l] + Γ1 u[k-l-1], with
            // Γ0 = ∫₀^(Ts-τ) e^(Aσ)dσ B and Γ1 = e^(A(Ts-τ)) ∫₀^τ e^(Aσ)dσ B, τ = f Ts. The
            // older input u[k-l-1] is one extra state; the l whole samples stay a delay.
            let phi = super::analysis::zoh_parts(&a, &Matrix::zeros(n, 0), ts)?.0;
            let frac: Vec<usize> = (0..m).filter(|&j| !whole(in_d[j])).collect();
            let nf = frac.len();
            let mut ad = la::blocks(&[&[&phi, &Matrix::zeros(n, nf)], &[&Matrix::zeros(nf, n), &Matrix::zeros(nf, nf)]]);
            let mut bd = Matrix::zeros(n + nf, m);
            for (j, &dj) in in_d.iter().enumerate() {
                let bj = la::part(&b, 0, n, j, j + 1);
                let lj = (dj / ts + 1e-9).floor();
                let tau = dj - lj * ts;
                let g0 = match frac.iter().position(|&x| x == j) {
                    Some(pos) => {
                        let rest = super::analysis::zoh_parts(&a, &Matrix::zeros(n, 0), ts - tau)?.0;
                        let g1 = mm(&rest, &super::analysis::zoh_parts(&a, &bj, tau)?.1)?;
                        bd.set(n + pos, j, 1.0);
                        for r in 0..n {
                            ad.set(r, n + pos, g1.get(r, 0));
                        }
                        super::analysis::zoh_parts(&a, &bj, ts - tau)?.1
                    }
                    None => super::analysis::zoh_parts(&a, &bj, ts)?.1,
                };
                for r in 0..n {
                    bd.set(r, j, g0.get(r, 0));
                }
            }
            let cd = la::blocks(&[&[&c, &Matrix::zeros(c.rows, nf)]]);
            let shifted: Vec<f64> = in_d.iter().map(|&dj| (dj / ts + 1e-9).floor() * ts).collect();
            let sys = Lti::ss(ad, bd, cd, d, ts)?;
            return sys.to_kind(kind)?.with_delays(shifted, out_d);
        }
        "zoh" => {
            let big = la::blocks(&[&[&a, &b], &[&Matrix::zeros(m, n), &Matrix::zeros(m, m)]]);
            let e = if n + m == 0 { big } else { crate::builtins::expm(&la::scale(&big, ts))? };
            Lti::ss(la::part(&e, 0, n, 0, n), la::part(&e, 0, n, n, n + m), c, d, ts)?
        }
        "foh" => {
            // triangle hold: expm([A B 0; 0 0 I/Ts; 0 0 0] Ts) gives Φ, Γ1 and Γ2 with
            // x[k+1] = Φ x[k] + Γ1 u[k] + Γ2 (u[k+1] - u[k]); the state ξ = x - Γ2 u is proper
            let big = la::blocks(&[
                &[&la::scale(&a, ts), &la::scale(&b, ts), &Matrix::zeros(n, m)],
                &[&Matrix::zeros(m, n), &Matrix::zeros(m, m), &la::eye(m)],
                &[&Matrix::zeros(m, n), &Matrix::zeros(m, m), &Matrix::zeros(m, m)],
            ]);
            let e = crate::builtins::expm(&big)?;
            let phi = la::part(&e, 0, n, 0, n);
            let g1 = la::part(&e, 0, n, n, n + m);
            let g2 = la::part(&e, 0, n, n + m, n + 2 * m);
            let bd = la::add(&la::sub(&g1, &g2), &mm(&phi, &g2)?);
            let dd = la::add(&d, &mm(&c, &g2)?);
            Lti::ss(phi, bd, c, dd, ts)?
        }
        "tustin" | "bilinear" => {
            // s = (2/T')(z - 1)/(z + 1); prewarping picks T' = 2 tan(wc Ts/2)/wc
            let t = if prewarp > 0.0 { 2.0 * (prewarp * ts / 2.0).tan() / prewarp } else { ts };
            let half = la::scale(&a, t / 2.0);
            let e = la::inv(&la::sub(&la::eye(n), &half)).map_err(|_| Error::msg("Tustin discretization fails: the system has a pole at s = 2/Ts"))?;
            let ad = mm(&e, &la::add(&la::eye(n), &half))?;
            let bd = la::scale(&mm(&e, &b)?, t);
            let cd = mm(&c, &e)?;
            let dd = la::add(&d, &la::scale(&mm(&cd, &b)?, t / 2.0));
            Lti::ss(ad, bd, cd, dd, ts)?
        }
        "matched" => {
            g.require_siso("the matched discretization")?;
            let (z, p, k) = g.without_delays().zpk_data()?;
            let map = |r: &(f64, f64)| {
                let e = (r.0 * ts).exp();
                (e * (r.1 * ts).cos(), e * (r.1 * ts).sin())
            };
            let zd: Vec<(f64, f64)> = z.iter().map(map).collect();
            let pd: Vec<(f64, f64)> = p.iter().map(map).collect();
            // the same gain at low frequency: G(s) ≈ K s^r there and Gd(z) ≈ Kd (z - 1)^r,
            // with z - 1 ≈ s Ts, where r counts zeros minus poles at the origin
            let at0 = |r: &&(f64, f64)| r.0.hypot(r.1) == 0.0;
            let r = z.iter().filter(at0).count() as i32 - p.iter().filter(at0).count() as i32;
            let prod = |v: &[(f64, f64)], pt: f64| {
                v.iter().filter(|q| q.0.hypot(q.1) > 0.0 && (q.0 - pt).hypot(q.1) > 0.0).fold(poly::C::new(1.0, 0.0), |acc, q| acc * (poly::C::new(pt, 0.0) - poly::C::from(*q)))
            };
            let kc = k * (prod(&z, 0.0) / prod(&p, 0.0)).re;
            let nonunit = |v: &[(f64, f64)]| v.iter().filter(|q| (q.0 - 1.0).hypot(q.1) > 0.0).copied().collect::<Vec<_>>();
            let kd = kc * ts.powi(-r) / (prod(&nonunit(&zd), 1.0) / prod(&nonunit(&pd), 1.0)).re;
            Lti::zpk(zd, pd, kd, ts)?.to_kind(Kind::Ss)?
        }
        other => return Err(Error::msg(format!("unknown discretization method \"{other}\"")).hint("use \"zoh\", \"foh\", \"tustin\" or \"matched\"")),
    };
    out.to_kind(kind)?.with_delays(in_d, out_d)
}

pub fn d2c(g: &Lti, method: &str) -> Result<Lti> {
    if !g.is_discrete() {
        return Err(Error::msg("the system is already continuous").hint("use c2d(sys, Ts) to discretize it"));
    }
    if is_frd(g) {
        return Err(frd_error("d2c"));
    }
    if g.is_unc() {
        return super::uncertain::map_plant(g, |p| d2c(p, method));
    }
    let ts = g.ts;
    let kind = if g.kind() == Kind::Pid { Kind::Tf } else { g.kind() };
    let (a, b, c, d) = g.without_delays().ss_data()?;
    let (n, m) = (a.rows, b.cols);
    let out = match method {
        "zoh" => {
            let big = la::blocks(&[&[&a, &b], &[&Matrix::zeros(m, n), &la::eye(m)]]);
            let l = if n + m == 0 {
                big
            } else {
                la::logm(&big).map_err(|_| {
                    Error::msg("d2c with \"zoh\" fails: the system has a pole at z = 0 or on the negative real axis").hint("try d2c(sys, \"tustin\")")
                })?
            };
            let l = la::scale(&l, 1.0 / ts);
            Lti::ss(la::part(&l, 0, n, 0, n), la::part(&l, 0, n, n, n + m), c, d, 0.0)?
        }
        "tustin" | "bilinear" => {
            let w = la::inv(&la::add(&la::eye(n), &a)).map_err(|_| Error::msg("Tustin conversion fails: the system has a pole at z = -1"))?;
            let ac = la::scale(&mm(&la::sub(&a, &la::eye(n)), &w)?, 2.0 / ts);
            let bc = la::scale(&mm(&w, &b)?, 2.0 / ts);
            let cc = la::scale(&mm(&c, &w)?, 2.0);
            let dc = la::sub(&d, &mm(&c, &mm(&w, &b)?)?);
            Lti::ss(ac, bc, cc, dc, 0.0)?
        }
        other => return Err(Error::msg(format!("unknown conversion method \"{other}\"")).hint("use \"zoh\" or \"tustin\"")),
    };
    out.to_kind(kind)?.with_delays(g.in_delays(), g.out_delays())
}

/// A discrete system whose input-output pairs have their own delays (seconds, whole samples,
/// column-major): each delay becomes z^-k in that pair's transfer function, which is exact.
fn absorb_discrete(core: &Lti, total: &[f64]) -> Result<Lti> {
    let (p, m) = core.io();
    let ts = core.ts;
    let (mut nums, mut dens) = (Vec::new(), Vec::new());
    for j in 0..m {
        for i in 0..p {
            let d = total[j * p + i];
            let k = d / ts;
            if (k - k.round()).abs() > 1e-9 * k.max(1.0) {
                return Err(Error::msg(format!("the delay {} is not a whole number of samples (Ts = {})", fmt_c(d), fmt_c(ts))).hint("discrete-time delays must be multiples of the sample time"));
            }
            let (n, mut de) = core.tf_entry(i, j)?;
            de.extend(std::iter::repeat_n(0.0, k.round() as usize));
            nums.push(n);
            dens.push(de);
        }
    }
    Lti::tf_matrix(p, m, nums, dens, ts)
}
