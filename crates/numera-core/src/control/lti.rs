//! Linear time-invariant system values: transfer function, zero-pole-gain and
//! state space, continuous or discrete, plus conversions and interconnections.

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
}

#[derive(Clone, Debug, PartialEq)]
pub enum Model {
    /// SISO transfer function, coefficients highest power first; `den` is monic.
    Tf { num: Vec<f64>, den: Vec<f64> },
    /// SISO zeros, poles (as (re, im)) and gain.
    Zpk { z: Vec<(f64, f64)>, p: Vec<(f64, f64)>, k: f64 },
    /// x' = A x + B u, y = C x + D u (MIMO allowed).
    Ss { a: Matrix, b: Matrix, c: Matrix, d: Matrix },
}

/// An LTI system. `ts` is 0 for continuous time, the sample time otherwise.
#[derive(Clone, Debug, PartialEq)]
pub struct Lti {
    pub model: Model,
    pub ts: f64,
}

pub type ZpkData = (Vec<(f64, f64)>, Vec<(f64, f64)>, f64);
pub type SsData = (Matrix, Matrix, Matrix, Matrix);

fn siso_only(what: &str, (p, m): (usize, usize)) -> Error {
    Error::msg(format!("{what} needs a single-input single-output system; this one has {m} inputs and {p} outputs"))
        .hint("pick one input/output pair, e.g. ss(A, B(:, 1), C(1, :), D(1, 1))")
}

impl Lti {
    pub fn tf(num: &[f64], den: &[f64], ts: f64) -> Result<Lti> {
        let den = poly::trim(den);
        if poly::is_zero(&den) {
            return Err(Error::msg("the denominator is zero").hint("e.g. tf([1], [1 2 1]) for 1 / (s^2 + 2 s + 1)"));
        }
        if num.iter().chain(&den).any(|v| !v.is_finite()) {
            return Err(Error::msg("transfer function coefficients must be finite"));
        }
        let lead = den[0];
        let num = poly::scale(&poly::trim(num), 1.0 / lead);
        let den = poly::scale(&den, 1.0 / lead);
        Ok(Lti { model: Model::Tf { num, den }, ts })
    }

    pub fn gain(k: f64, ts: f64) -> Lti {
        Lti { model: Model::Tf { num: vec![k], den: vec![1.0] }, ts }
    }

    pub fn zpk(z: Vec<(f64, f64)>, p: Vec<(f64, f64)>, k: f64, ts: f64) -> Result<Lti> {
        if !poly::conjugate_pairs(&z) || !poly::conjugate_pairs(&p) {
            return Err(Error::msg("complex zeros and poles must come in conjugate pairs")
                .hint("give [re im] rows for both members, e.g. [-1 2; -1 -2]"));
        }
        let (mut z, mut p) = (poly::clean(z), poly::clean(p));
        let order = |a: &(f64, f64), b: &(f64, f64)| b.0.total_cmp(&a.0).then(b.1.total_cmp(&a.1));
        z.sort_by(order);
        p.sort_by(order);
        Ok(Lti { model: Model::Zpk { z, p, k }, ts })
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
        Ok(Lti { model: Model::Ss { a, b, c, d }, ts })
    }

    pub fn kind(&self) -> Kind {
        match self.model {
            Model::Tf { .. } => Kind::Tf,
            Model::Zpk { .. } => Kind::Zpk,
            Model::Ss { .. } => Kind::Ss,
        }
    }
    pub fn type_name(&self) -> &'static str {
        match self.kind() {
            Kind::Tf => "tf",
            Kind::Zpk => "zpk",
            Kind::Ss => "ss",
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
            _ => (1, 1),
        }
    }
    pub fn is_siso(&self) -> bool {
        self.io() == (1, 1)
    }
    pub fn order(&self) -> usize {
        match &self.model {
            Model::Tf { den, .. } => den.len() - 1,
            Model::Zpk { p, .. } => p.len(),
            Model::Ss { a, .. } => a.rows,
        }
    }
    /// A pure gain (no dynamics) can be combined with systems of any sample time.
    pub fn is_static(&self) -> bool {
        match &self.model {
            Model::Tf { num, den } => num.len() == 1 && den.len() == 1,
            Model::Zpk { z, p, .. } => z.is_empty() && p.is_empty(),
            Model::Ss { a, .. } => a.rows == 0,
        }
    }

    pub fn require_siso(&self, what: &str) -> Result<()> {
        if self.is_siso() { Ok(()) } else { Err(siso_only(what, self.io())) }
    }

    /// (num, den) with `den` monic.
    pub fn tf_data(&self) -> Result<(Vec<f64>, Vec<f64>)> {
        match &self.model {
            Model::Tf { num, den } => Ok((num.clone(), den.clone())),
            Model::Zpk { z, p, k } => Ok((poly::scale(&poly::from_roots(z), *k), poly::from_roots(p))),
            Model::Ss { a, b, c, d } => {
                self.require_siso("a transfer function")?;
                let den = poly::from_roots(&la::eigs(a)?);
                // det(sI - A + BC) = det(sI - A) (1 + C (sI - A)^-1 B)
                let abc = la::sub(a, &mm(b, c)?);
                let pbc = poly::from_roots(&la::eigs(&abc)?);
                let num = poly::add(&poly::add(&pbc, &poly::scale(&den, -1.0)), &poly::scale(&den, d.data[0]));
                let scale = num.iter().chain(&den).fold(0.0f64, |m, v| m.max(v.abs()));
                let num: Vec<f64> = poly::trim_tol(&num, scale).into_iter().map(|v| if v.abs() <= 1e-13 * scale { 0.0 } else { v }).collect();
                Ok((num, den))
            }
        }
    }

    pub fn zpk_data(&self) -> Result<ZpkData> {
        match &self.model {
            Model::Zpk { z, p, k } => Ok((z.clone(), p.clone(), *k)),
            _ => {
                let (num, den) = self.tf_data()?;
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
            _ => {
                let (num, den) = self.tf_data()?;
                let num = poly::trim(&num);
                let n = den.len() - 1;
                if num.len() > den.len() && !poly::is_zero(&num) {
                    return Err(Error::msg("this transfer function is improper (more zeros than poles), so it has no state-space form")
                        .hint("add poles, e.g. multiply by a fast filter 1/(0.01 s + 1)"));
                }
                // controllable canonical form (den is monic)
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
        }
    }

    pub fn to_kind(&self, kind: Kind) -> Result<Lti> {
        if kind == self.kind() {
            return Ok(self.clone());
        }
        match kind {
            Kind::Tf => {
                let (n, d) = self.tf_data()?;
                Lti::tf(&n, &d, self.ts)
            }
            Kind::Zpk => {
                let (z, p, k) = self.zpk_data()?;
                Lti::zpk(z, p, k, self.ts)
            }
            Kind::Ss => {
                let (a, b, c, d) = self.ss_data()?;
                Lti::ss(a, b, c, d, self.ts)
            }
        }
    }

    pub fn poles(&self) -> Result<Vec<(f64, f64)>> {
        match &self.model {
            Model::Tf { den, .. } => poly::roots(den),
            Model::Zpk { p, .. } => Ok(p.clone()),
            Model::Ss { a, .. } => la::eigs(a),
        }
    }

    pub fn zeros(&self) -> Result<Vec<(f64, f64)>> {
        match &self.model {
            Model::Zpk { z, .. } => Ok(z.clone()),
            _ => {
                self.require_siso("zero")?;
                let (num, _) = self.tf_data()?;
                if poly::is_zero(&num) { Ok(Vec::new()) } else { poly::roots(&num) }
            }
        }
    }

    /// Frequency response at the complex point `s` (or `z`).
    pub fn eval(&self, s: poly::C) -> Result<poly::C> {
        Ok(match &self.model {
            Model::Zpk { z, p, k } => {
                let f = |v: &[(f64, f64)]| v.iter().fold(poly::C::new(1.0, 0.0), |acc, &r| acc * (s - r.into()));
                poly::C::new(*k, 0.0) * f(z) / f(p)
            }
            _ => {
                let (num, den) = self.tf_data()?;
                poly::polyval(&num, s) / poly::polyval(&den, s)
            }
        })
    }

    pub fn dcgain(&self) -> Result<Matrix> {
        if let Model::Ss { a, b, c, d } = &self.model {
            if !self.is_siso() {
                // G(0) = D - C A^-1 B, or G(1) = D + C (I - A)^-1 B
                let m = if self.is_discrete() { la::sub(&la::eye(a.rows), a) } else { la::scale(a, -1.0) };
                return match la::solve(&m, b) {
                    Ok(x) => Ok(la::add(d, &mm(c, &x)?)),
                    Err(_) => Ok(Matrix::filled(d.rows, d.cols, f64::INFINITY)),
                };
            }
        }
        let pt = if self.is_discrete() { poly::C::new(1.0, 0.0) } else { poly::C::new(0.0, 0.0) };
        let (num, den) = self.tf_data()?;
        let (n, d) = (poly::polyval(&num, pt).re, poly::polyval(&den, pt).re);
        let scale = den.iter().fold(0.0f64, |m, v| m.max(v.abs()));
        Ok(Matrix::scalar(if d.abs() <= 1e-12 * scale { if n == 0.0 { f64::NAN } else { f64::INFINITY * n.signum() } } else { n / d }))
    }

    // ------------------------------------------------------------ display

    pub fn display(&self, name: &str) -> String {
        let v = self.var();
        let head = if name.is_empty() { String::new() } else { format!("{name}({v}) = ") };
        let tail = if self.is_discrete() { format!("\n  Sample time: {} s\n", fmt_c(self.ts)) } else { "\n".to_string() };
        match &self.model {
            Model::Tf { num, den } => {
                let n = poly_str(num, v);
                let body = if den.len() == 1 {
                    poly_str(&poly::scale(num, 1.0 / den[0]), v)
                } else {
                    let nn = if num.iter().filter(|c| **c != 0.0).count() > 1 { format!("({n})") } else { n };
                    let d = poly_str(den, v);
                    let dd = if den.iter().filter(|c| **c != 0.0).count() > 1 { format!("({d})") } else { d };
                    format!("{nn} / {dd}")
                };
                format!("{head}{body}{tail}")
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
                format!("{head}{body}{tail}")
            }
            Model::Ss { a, b, c, d } => {
                let (p, m) = self.io();
                let plural = |k: usize, w: &str| format!("{k} {w}{}", if k == 1 { "" } else { "s" });
                let time = if self.is_discrete() { format!("discrete, Ts = {}", fmt_c(self.ts)) } else { "continuous".into() };
                let head = if name.is_empty() { String::new() } else { format!("{name} = ") };
                let mut s = format!(
                    "{head}state-space model: {}, {}, {} ({time})\n",
                    plural(a.rows, "state"),
                    plural(m, "input"),
                    plural(p, "output")
                );
                for (lbl, mat) in [("A", a), ("B", b), ("C", c), ("D", d)] {
                    if mat.is_empty() {
                        s.push_str(&format!("\n  {lbl} = []({}×{})\n", mat.rows, mat.cols));
                    } else {
                        s.push_str(&format!("\n  {lbl} =\n{}", format_matrix(mat)));
                    }
                }
                s
            }
        }
    }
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
    if a.is_static() {
        return Ok(b.ts);
    }
    if b.is_static() || a.ts == b.ts {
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
    match (a.kind(), b.kind()) {
        (Kind::Ss, _) | (_, Kind::Ss) => Kind::Ss,
        (Kind::Zpk, _) | (_, Kind::Zpk) => Kind::Zpk,
        _ => Kind::Tf,
    }
}

/// `g2 ∘ g1`: the output of g1 drives g2.
pub fn series(g1: &Lti, g2: &Lti) -> Result<Lti> {
    let ts = common_ts(g1, g2)?;
    match result_kind(g1, g2) {
        Kind::Ss => {
            let (a1, b1, c1, d1) = g1.ss_data()?;
            let (a2, b2, c2, d2) = g2.ss_data()?;
            if c1.rows != b2.cols {
                return Err(Error::msg(format!("series: the first system has {} outputs but the second has {} inputs", c1.rows, b2.cols)));
            }
            let z12 = Matrix::zeros(a1.rows, a2.rows);
            let a = la::blocks(&[&[&a1, &z12], &[&mm(&b2, &c1)?, &a2]]);
            let b = la::blocks(&[&[&b1], &[&mm(&b2, &d1)?]]);
            let c = la::blocks(&[&[&mm(&d2, &c1)?, &c2]]);
            Lti::ss(a, b, c, mm(&d2, &d1)?, ts)
        }
        Kind::Zpk => {
            let (z1, p1, k1) = g1.zpk_data()?;
            let (z2, p2, k2) = g2.zpk_data()?;
            Lti::zpk([z1, z2].concat(), [p1, p2].concat(), k1 * k2, ts)
        }
        Kind::Tf => {
            let (n1, d1) = g1.tf_data()?;
            let (n2, d2) = g2.tf_data()?;
            Lti::tf(&poly::mul(&n1, &n2), &poly::mul(&d1, &d2), ts)
        }
    }
}

/// g1 + sign · g2.
pub fn parallel(g1: &Lti, g2: &Lti, sign: f64) -> Result<Lti> {
    let ts = common_ts(g1, g2)?;
    let kind = result_kind(g1, g2);
    if kind == Kind::Ss {
        let (a1, b1, c1, d1) = g1.ss_data()?;
        let (a2, b2, c2, d2) = g2.ss_data()?;
        if (d1.rows, d1.cols) != (d2.rows, d2.cols) {
            return Err(Error::msg(format!(
                "parallel: the systems have different sizes ({}×{} and {}×{} outputs × inputs)",
                d1.rows, d1.cols, d2.rows, d2.cols
            )));
        }
        let a = la::blocks(&[&[&a1, &Matrix::zeros(a1.rows, a2.rows)], &[&Matrix::zeros(a2.rows, a1.rows), &a2]]);
        let b = la::blocks(&[&[&b1], &[&b2]]);
        let c = la::blocks(&[&[&c1, &la::scale(&c2, sign)]]);
        return Lti::ss(a, b, c, la::add(&d1, &la::scale(&d2, sign)), ts);
    }
    let (n1, d1) = g1.tf_data()?;
    let (n2, d2) = g2.tf_data()?;
    let (num, den) = if d1 == d2 {
        (poly::add(&n1, &poly::scale(&n2, sign)), d1)
    } else {
        (poly::add(&poly::mul(&n1, &d2), &poly::scale(&poly::mul(&n2, &d1), sign)), poly::mul(&d1, &d2))
    };
    Lti::tf(&num, &den, ts)?.to_kind(kind)
}

/// Closed loop of `g` with `h` in the feedback path: u = r + sign · h(y).
/// sign = -1 is negative feedback.
pub fn feedback(g: &Lti, h: &Lti, sign: f64) -> Result<Lti> {
    let ts = common_ts(g, h)?;
    let kind = result_kind(g, h);
    if kind == Kind::Ss {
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
        return Lti::ss(a, b, c, mm(&d1, &f)?, ts);
    }
    let (ng, dg) = g.tf_data()?;
    let (nh, dh) = h.tf_data()?;
    let num = poly::mul(&ng, &dh);
    let den = poly::add(&poly::mul(&dg, &dh), &poly::scale(&poly::mul(&ng, &nh), -sign));
    let den = poly::trim_tol(&den, den.iter().fold(0.0f64, |m, v| m.max(v.abs())));
    if poly::is_zero(&den) {
        return Err(Error::msg("feedback: the closed loop is ill-posed (1 - sign·G·H is identically zero)"));
    }
    Lti::tf(&num, &den, ts)?.to_kind(kind)
}

/// The inverse system 1/g.
pub fn inverse(g: &Lti) -> Result<Lti> {
    match &g.model {
        Model::Tf { num, den } => {
            if poly::is_zero(num) {
                return Err(Error::msg("cannot invert a zero system"));
            }
            Lti::tf(den, num, g.ts)
        }
        Model::Zpk { z, p, k } => {
            if *k == 0.0 {
                return Err(Error::msg("cannot invert a zero system"));
            }
            Lti::zpk(p.clone(), z.clone(), 1.0 / k, g.ts)
        }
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

// ------------------------------------------------------------ discretization

pub fn c2d(g: &Lti, ts: f64, method: &str) -> Result<Lti> {
    if g.is_discrete() {
        return Err(Error::msg("the system is already discrete").hint("use d2c(sys) to go back to continuous time"));
    }
    if ts <= 0.0 || !ts.is_finite() {
        return Err(Error::msg("the sample time must be a positive number"));
    }
    let kind = g.kind();
    let (a, b, c, d) = g.ss_data()?;
    let (n, m) = (a.rows, b.cols);
    let out = match method {
        "zoh" => {
            let big = la::blocks(&[&[&a, &b], &[&Matrix::zeros(m, n), &Matrix::zeros(m, m)]]);
            let e = if n + m == 0 { big } else { crate::builtins::expm(&la::scale(&big, ts))? };
            Lti::ss(la::part(&e, 0, n, 0, n), la::part(&e, 0, n, n, n + m), c, d, ts)?
        }
        "tustin" | "bilinear" => {
            let half = la::scale(&a, ts / 2.0);
            let e = la::inv(&la::sub(&la::eye(n), &half))
                .map_err(|_| Error::msg("Tustin discretization fails: the system has a pole at s = 2/Ts"))?;
            let ad = mm(&e, &la::add(&la::eye(n), &half))?;
            let bd = la::scale(&mm(&e, &b)?, ts);
            let cd = mm(&c, &e)?;
            let dd = la::add(&d, &la::scale(&mm(&cd, &b)?, ts / 2.0));
            Lti::ss(ad, bd, cd, dd, ts)?
        }
        other => return Err(Error::msg(format!("unknown discretization method \"{other}\"")).hint("use \"zoh\" or \"tustin\"")),
    };
    out.to_kind(kind)
}

pub fn d2c(g: &Lti, method: &str) -> Result<Lti> {
    if !g.is_discrete() {
        return Err(Error::msg("the system is already continuous").hint("use c2d(sys, Ts) to discretize it"));
    }
    let ts = g.ts;
    let kind = g.kind();
    let (a, b, c, d) = g.ss_data()?;
    let (n, m) = (a.rows, b.cols);
    let out = match method {
        "zoh" => {
            let big = la::blocks(&[&[&a, &b], &[&Matrix::zeros(m, n), &la::eye(m)]]);
            let l = if n + m == 0 { big } else {
                la::logm(&big).map_err(|_| {
                    Error::msg("d2c with \"zoh\" fails: the system has a pole at z = 0 or on the negative real axis")
                        .hint("try d2c(sys, \"tustin\")")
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
    out.to_kind(kind)
}
