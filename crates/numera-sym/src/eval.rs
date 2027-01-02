//! Numeric evaluation of expressions (in complex arithmetic).
// Copy-type arithmetic helpers named like the operators on purpose (`a.add(b)`).
#![allow(clippy::should_implement_trait)]

use crate::expr::{Const, Expr, Func, Node};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Complex {
    pub re: f64,
    pub im: f64,
}

impl Complex {
    pub const ZERO: Complex = Complex { re: 0.0, im: 0.0 };
    pub const ONE: Complex = Complex { re: 1.0, im: 0.0 };
    pub fn new(re: f64, im: f64) -> Complex {
        Complex { re, im }
    }
    pub fn real(re: f64) -> Complex {
        Complex { re, im: 0.0 }
    }
    pub fn add(self, o: Complex) -> Complex {
        Complex::new(self.re + o.re, self.im + o.im)
    }
    pub fn sub(self, o: Complex) -> Complex {
        Complex::new(self.re - o.re, self.im - o.im)
    }
    pub fn mul(self, o: Complex) -> Complex {
        Complex::new(self.re * o.re - self.im * o.im, self.re * o.im + self.im * o.re)
    }
    pub fn div(self, o: Complex) -> Complex {
        let d = o.re * o.re + o.im * o.im;
        Complex::new((self.re * o.re + self.im * o.im) / d, (self.im * o.re - self.re * o.im) / d)
    }
    pub fn abs(self) -> f64 {
        self.re.hypot(self.im)
    }
    pub fn arg(self) -> f64 {
        self.im.atan2(self.re)
    }
    pub fn exp(self) -> Complex {
        let r = self.re.exp();
        Complex::new(r * self.im.cos(), r * self.im.sin())
    }
    pub fn ln(self) -> Complex {
        Complex::new(self.abs().ln(), self.arg())
    }
    pub fn is_real(self) -> bool {
        self.im == 0.0
    }
    /// `self^o` on the principal branch, as numeric code computes it: `(-8)^(1/3)` is
    /// `1 + 1.732i`; real powers of nonnegative numbers and integer powers stay real.
    pub fn pow(self, o: Complex) -> Complex {
        if o.is_real() && self.is_real() {
            let (a, b) = (self.re, o.re);
            if a >= 0.0 || b.fract() == 0.0 {
                return Complex::real(a.powf(b));
            }
        }
        if self.re == 0.0 && self.im == 0.0 {
            return if o.re > 0.0 { Complex::ZERO } else { Complex::real(f64::INFINITY) };
        }
        o.mul(self.ln()).exp()
    }
    fn i() -> Complex {
        Complex::new(0.0, 1.0)
    }
    fn sqrt(self) -> Complex {
        self.pow(Complex::real(0.5))
    }
}

/// The coefficients of [`erf`] and [`erfc`]: a numerator and a denominator for each range.
///
/// The ranges and coefficients are those of `s_erf.c` in FDLIBM:
///
/// Copyright (C) 1993 by Sun Microsystems, Inc. All rights reserved.
/// Developed at SunPro, a Sun Microsystems, Inc. business.
/// Permission to use, copy, modify, and distribute this software is freely granted, provided
/// that this notice is preserved.
#[allow(clippy::excessive_precision)] // the digits as published
mod erf_coefficients {
    // |x| < 0.84375, in x²
    pub const P0: [f64; 5] = [
        1.28379167095512558561e-01,
        -3.25042107247001499370e-01,
        -2.84817495755985104766e-02,
        -5.77027029648944159157e-03,
        -2.37630166566501626084e-05,
    ];
    pub const Q0: [f64; 6] = [
        1.0,
        3.97917223959155352819e-01,
        6.50222499887672944485e-02,
        5.08130628187576562776e-03,
        1.32494738004321644526e-04,
        -3.96022827877536812320e-06,
    ];
    // |x| < 1.25, in |x| - 1, around erf(1) ≈ ONE
    pub const ONE: f64 = 8.45062911510467529297e-01;
    pub const P1: [f64; 7] = [
        -2.36211856075265944077e-03,
        4.14856118683748331666e-01,
        -3.72207876035701323847e-01,
        3.18346619901161753674e-01,
        -1.10894694282396677476e-01,
        3.54783043256182359371e-02,
        -2.16637559486879084300e-03,
    ];
    pub const Q1: [f64; 7] = [
        1.0,
        1.06420880400844228286e-01,
        5.40397917702171048937e-01,
        7.18286544141962662868e-02,
        1.26171219808761642112e-01,
        1.36370839120290507362e-02,
        1.19844998467991074170e-02,
    ];
    // |x| < 1/0.35, in 1/x²
    pub const R2: [f64; 8] = [
        -9.86494403484714822705e-03,
        -6.93858572707181764372e-01,
        -1.05586262253232909814e+01,
        -6.23753324503260060396e+01,
        -1.62396669462573470355e+02,
        -1.84605092906711035994e+02,
        -8.12874355063065934246e+01,
        -9.81432934416914548592e+00,
    ];
    pub const S2: [f64; 9] = [
        1.0,
        1.96512716674392571292e+01,
        1.37657754143519042600e+02,
        4.34565877475229228821e+02,
        6.45387271733267880336e+02,
        4.29008140027567833386e+02,
        1.08635005541779435134e+02,
        6.57024977031928170135e+00,
        -6.04244152148580987438e-02,
    ];
    // beyond, in 1/x²
    pub const R3: [f64; 7] = [
        -9.86494292470009928597e-03,
        -7.99283237680523006574e-01,
        -1.77579549177547519889e+01,
        -1.60636384855821916062e+02,
        -6.37566443368389627722e+02,
        -1.02509513161107724954e+03,
        -4.83519191608651397019e+02,
    ];
    pub const S3: [f64; 8] = [
        1.0,
        3.03380607434824582924e+01,
        3.25792512996573918826e+02,
        1.53672958608443695994e+03,
        3.19985821950859553908e+03,
        2.55305040643316442583e+03,
        4.74528541206955367215e+02,
        -2.24409524465858183362e+01,
    ];
}

/// c[0] + c[1]·x + c[2]·x² + …
fn poly(x: f64, c: &[f64]) -> f64 {
    c.iter().rev().fold(0.0, |acc, k| acc * x + k)
}

/// `erfc(a)` for a ≥ 1.25.
fn erfc_tail(a: f64) -> f64 {
    use erf_coefficients::*;
    if a >= 28.0 {
        return 0.0;
    }
    let s = 1.0 / (a * a);
    let q = if a < 1.0 / 0.35 { poly(s, &R2) / poly(s, &S2) } else { poly(s, &R3) / poly(s, &S3) };
    // e^(-a²) in two factors: z is a with the lower half of its digits cleared, so z² is exact
    let z = f64::from_bits(a.to_bits() & 0xffff_ffff_0000_0000);
    (-z * z - 0.5625).exp() * ((z - a) * (z + a) + q).exp() / a
}

/// The error function, to within about one unit in the last place.
pub fn erf(x: f64) -> f64 {
    use erf_coefficients::*;
    if x.is_nan() {
        return f64::NAN;
    }
    let a = x.abs();
    if a < 0.84375 {
        let z = x * x;
        return x + x * (poly(z, &P0) / poly(z, &Q0));
    }
    let r = if a < 1.25 {
        ONE + poly(a - 1.0, &P1) / poly(a - 1.0, &Q1)
    } else if a >= 6.0 {
        1.0
    } else {
        1.0 - erfc_tail(a)
    };
    r.copysign(x)
}

/// The complementary error function 1 - erf(x), with full relative accuracy also where it is
/// tiny: `erfc(10)` is 2.09e-45, where 1 - erf(10) is 0.
pub fn erfc(x: f64) -> f64 {
    use erf_coefficients::*;
    if x.is_nan() {
        return f64::NAN;
    }
    let a = x.abs();
    if a < 0.84375 {
        let z = x * x;
        let y = poly(z, &P0) / poly(z, &Q0);
        return if x < 0.25 { 1.0 - (x + x * y) } else { 0.5 - ((x - 0.5) + x * y) };
    }
    if a < 1.25 {
        let y = poly(a - 1.0, &P1) / poly(a - 1.0, &Q1);
        return if x > 0.0 { (1.0 - ONE) - y } else { 1.0 + (ONE + y) };
    }
    if x > 0.0 { erfc_tail(a) } else { 2.0 - erfc_tail(a) }
}

fn apply(f: Func, z: Complex) -> Complex {
    if z.is_real() {
        let x = z.re;
        let r = match f {
            Func::Sin => Some(x.sin()),
            Func::Cos => Some(x.cos()),
            Func::Tan => Some(x.tan()),
            Func::Asin if x.abs() <= 1.0 => Some(x.asin()),
            Func::Acos if x.abs() <= 1.0 => Some(x.acos()),
            Func::Atan => Some(x.atan()),
            Func::Sinh => Some(x.sinh()),
            Func::Cosh => Some(x.cosh()),
            Func::Tanh => Some(x.tanh()),
            Func::Log if x > 0.0 => Some(x.ln()),
            Func::Abs => Some(x.abs()),
            Func::Sign => Some(if x == 0.0 { 0.0 } else { x.signum() }),
            Func::Erf => Some(erf(x)),
            Func::SinInt => Some(crate::special::sinint(x)),
            Func::CosInt if x > 0.0 => Some(crate::special::cosint(x)),
            Func::Heaviside => Some(if x > 0.0 {
                1.0
            } else if x < 0.0 {
                0.0
            } else {
                0.5
            }),
            _ => None,
        };
        if let Some(r) = r {
            return Complex::real(r);
        }
    }
    let i = Complex::i();
    let half = Complex::real(0.5);
    match f {
        Func::Sin => {
            let a = i.mul(z).exp();
            let b = i.mul(z).mul(Complex::real(-1.0)).exp();
            a.sub(b).div(Complex::new(0.0, 2.0))
        }
        Func::Cos => {
            let a = i.mul(z).exp();
            let b = i.mul(z).mul(Complex::real(-1.0)).exp();
            a.add(b).mul(half)
        }
        Func::Tan => apply(Func::Sin, z).div(apply(Func::Cos, z)),
        Func::Sinh => z.exp().sub(z.mul(Complex::real(-1.0)).exp()).mul(half),
        Func::Cosh => z.exp().add(z.mul(Complex::real(-1.0)).exp()).mul(half),
        Func::Tanh => apply(Func::Sinh, z).div(apply(Func::Cosh, z)),
        Func::Log => z.ln(),
        // asin z = -i ln(iz + sqrt(1 - z²))
        Func::Asin => i.mul(Complex::real(-1.0)).mul(i.mul(z).add(Complex::ONE.sub(z.mul(z)).sqrt()).ln()),
        Func::Acos => Complex::real(std::f64::consts::FRAC_PI_2).sub(apply(Func::Asin, z)),
        // atan z = i/2 · ln((1 - iz)/(1 + iz))
        Func::Atan => i.mul(half).mul(Complex::ONE.sub(i.mul(z)).div(Complex::ONE.add(i.mul(z))).ln()),
        Func::Abs => Complex::real(z.abs()),
        Func::Heaviside => Complex::real(if z.re > 0.0 {
            1.0
        } else if z.re < 0.0 {
            0.0
        } else {
            0.5
        }),
        Func::Dirac => Complex::real(if z.re == 0.0 { f64::INFINITY } else { 0.0 }),
        Func::KroneckerDelta => Complex::real((z.re == 0.0 && z.im == 0.0) as i32 as f64),
        Func::Erf | Func::SinInt => Complex::new(f64::NAN, f64::NAN),
        // Ci(−x) = Ci(x) + iπ
        Func::CosInt if z.im == 0.0 && z.re < 0.0 => Complex::new(crate::special::cosint(-z.re), std::f64::consts::PI),
        Func::CosInt => Complex::new(f64::NAN, f64::NAN),
        Func::Sign => {
            let a = z.abs();
            if a == 0.0 {
                Complex::ZERO
            } else {
                Complex::new(z.re / a, z.im / a)
            }
        }
    }
}

/// Evaluate numerically; `env` gives values for symbols.
pub fn eval_complex(e: &Expr, env: &dyn Fn(&str) -> Option<Complex>) -> Result<Complex, String> {
    Ok(match e.node() {
        Node::Num(n) => Complex::real(n.to_f64()),
        Node::Big(b) => Complex::real(b.to_f64()),
        Node::Const(Const::Pi) => Complex::real(std::f64::consts::PI),
        Node::Const(Const::E) => Complex::real(std::f64::consts::E),
        Node::Const(Const::I) => Complex::i(),
        Node::Sym(s) => env(s).ok_or_else(|| s.to_string())?,
        Node::Add(v) => {
            let mut acc = Complex::ZERO;
            for t in v {
                acc = acc.add(eval_complex(t, env)?);
            }
            acc
        }
        Node::Mul(v) => {
            let mut acc = Complex::ONE;
            for t in v {
                acc = acc.mul(eval_complex(t, env)?);
            }
            acc
        }
        Node::Pow(b, x) => {
            let (b, x) = (eval_complex(b, env)?, eval_complex(x, env)?);
            b.pow(x)
        }
        Node::Fun(f, a) => apply(*f, eval_complex(a, env)?),
        Node::Eq(a, b) => eval_complex(a, env)?.sub(eval_complex(b, env)?),
        Node::Rel(o, a, b) => {
            let (a, b) = (eval_complex(a, env)?, eval_complex(b, env)?);
            let t = match o {
                crate::expr::Cmp::Lt => a.re < b.re,
                crate::expr::Cmp::Le => a.re <= b.re,
                crate::expr::Cmp::Gt => a.re > b.re,
                crate::expr::Cmp::Ge => a.re >= b.re,
                crate::expr::Cmp::Ne => a != b,
            };
            Complex::real(t as i32 as f64)
        }
        Node::Pfun(f, a, k) if crate::special::is_bessel(f) && k.iter().all(|&o| o == 0) => {
            let (nu, x) = (eval_complex(&a[0], env)?, eval_complex(&a[1], env)?);
            if nu.im != 0.0 || x.im != 0.0 {
                return Err(format!("{f} of a complex argument"));
            }
            match crate::special::bessel_numeric(f, nu.re, x.re) {
                Some(v) => Complex::real(v),
                None => return Err(format!("{f}({}, {})", nu.re, x.re)),
            }
        }
        Node::Pfun(f, a, k) if crate::sum::is_symsum(f, a, k) => crate::sum::eval_sum(a, env)?,
        Node::Pfun(f, a, k) if crate::sum::is_rootsum(f, a, k) => crate::sum::eval_rootsum(a, env)?,
        // n! at a nonnegative integer (the terms of a series such as Σ xⁿ/n!)
        Node::Pfun(f, a, k) if &**f == "factorial" && a.len() == 1 && k.iter().all(|&o| o == 0) => {
            let v = eval_complex(&a[0], env)?;
            if v.im != 0.0 || v.re < 0.0 || v.re.fract() != 0.0 || v.re > 170.0 {
                return Err("factorial(...)".into());
            }
            Complex::real((1..=v.re as u64).fold(1.0, |acc, i| acc * i as f64))
        }
        Node::Pfun(f, a, k) if &**f == "harmonic" && a.len() == 1 && k[0] == 0 => {
            let v = eval_complex(&a[0], env)?;
            if v.im != 0.0 || !v.re.is_finite() {
                return Err("harmonic(...)".into());
            }
            Complex::real(harmonic(v.re).ok_or("harmonic at a negative integer")?)
        }
        // n choose k for a whole number k ≥ 0: n·(n − 1)·…·(n − k + 1)/k!
        Node::Pfun(f, a, k) if &**f == "nchoosek" && a.len() == 2 && k.iter().all(|&o| o == 0) => {
            let (nv, kv) = (eval_complex(&a[0], env)?, eval_complex(&a[1], env)?);
            if kv.im != 0.0 || kv.re.fract() != 0.0 || kv.re > 1000.0 {
                return Err("nchoosek(...)".into());
            }
            if kv.re < 0.0 || (nv.im == 0.0 && nv.re.fract() == 0.0 && nv.re >= 0.0 && kv.re > nv.re) {
                Complex::real(0.0)
            } else {
                (0..kv.re as u64).fold(Complex::real(1.0), |acc, i| acc.mul(nv.sub(Complex::real(i as f64))).div(Complex::real(i as f64 + 1.0)))
            }
        }
        // conditions: all of (a & b), any of (a | b)
        Node::Pfun(f, a, _) if &**f == "&" || &**f == "|" => {
            let vals: Vec<bool> = a.iter().map(|x| eval_complex(x, env).map(|z| z.re != 0.0)).collect::<Result<_, _>>()?;
            Complex::real(if &**f == "&" { vals.iter().all(|&v| v) } else { vals.iter().any(|&v| v) } as i32 as f64)
        }
        Node::Pfun(f, a, _) if &**f == "eulergamma" && a.is_empty() => Complex::real(EULER_GAMMA),
        Node::Pfun(f, a, k) if &**f == "gamma" && a.len() == 1 && k[0] == 0 => {
            let v = eval_complex(&a[0], env)?;
            if v.im != 0.0 || !v.re.is_finite() || (v.re <= 0.0 && v.re.fract() == 0.0) {
                return Err("gamma(...)".into());
            }
            Complex::real(gamma_real(v.re))
        }
        // the derivatives of dirac vanish away from 0
        Node::Ufun(f, a, _) if &**f == "dirac" => match eval_complex(a, env)? {
            z if z.im == 0.0 && z.re != 0.0 && z.re.is_finite() => Complex::real(0.0),
            _ => return Err("dirac(...)".into()),
        },
        Node::Ufun(f, ..) | Node::Pfun(f, ..) => return Err(format!("{f}(...)")),
    })
}

/// Evaluate an expression without symbols. `Err` names the first free symbol.
pub fn eval_const(e: &Expr) -> Result<Complex, String> {
    eval_complex(e, &|_| None)
}

/// Replace exact numbers and constants by floats (keeps symbols): like `vpa`.
pub fn evalf(e: &Expr) -> Expr {
    if e.is_constant() {
        if let Ok(z) = eval_const(e) {
            if z.im == 0.0 {
                return Expr::float(z.re);
            }
            if z.im.abs() < 1e-14 * z.re.abs() {
                return Expr::float(z.re);
            }
            return Expr::float(z.re) + Expr::float(z.im) * Expr::i();
        }
    }
    let a = e.args();
    if a.is_empty() {
        return e.clone();
    }
    e.with_args(a.iter().map(evalf).collect())
}

/// Variable-precision evaluation: numbers, π and e become `d`-digit decimals and fold
/// through arithmetic and functions; exponents of non-constant bases stay exact.
pub fn vpa(e: &Expr, d: u32) -> Expr {
    use crate::bigfloat::BigFloat;
    match e.node() {
        Node::Num(n) => Expr::big(crate::expr::num_to_big(n.clone(), d)),
        Node::Big(b) => Expr::big(b.with_prec(d)),
        Node::Const(crate::expr::Const::Pi) => Expr::big(BigFloat::pi(d)),
        Node::Const(crate::expr::Const::E) => Expr::big(BigFloat::from_int(1, d).exp()),
        Node::Pow(b, x) if !b.is_constant() && x.as_num().is_some() => Expr::pow(vpa(b, d), x.clone()),
        Node::Pow(b, x) if matches!(b.node(), Node::Const(crate::expr::Const::E)) => Expr::pow(b.clone(), vpa(x, d)),
        Node::Add(v) => vpa_sum(v, d),
        _ => {
            let a = e.args();
            if a.is_empty() {
                return e.clone();
            }
            e.with_args(a.iter().map(|c| vpa(c, d)).collect())
        }
    }
}

/// A sum for [`vpa`]. Where its leading digits cancel, as in `1 - erf(10)`, the terms are
/// computed again with as many digits more. A sum that is 0 to several hundred digits is
/// taken for 0 and keeps its first value.
fn vpa_sum(v: &[Expr], d: u32) -> Expr {
    const MOST: u32 = 800;
    let at = |p: u32| -> (Expr, Option<i64>) {
        let terms: Vec<Expr> = v.iter().map(|t| vpa(t, p)).collect();
        let largest = terms.iter().filter_map(|t| t.as_big()?.exponent10()).max();
        let sum = Expr::add(terms);
        // the digits lost; None: all of them
        let lost = match (largest, sum.as_big()) {
            (Some(l), Some(s)) => s.exponent10().map(|e| (l - e).max(0)),
            _ if sum.is_zero() => None,
            _ => Some(0),
        };
        (sum, lost)
    };
    let (first, lost) = at(d);
    // (the numbers carry some digits more than asked for, so a few lost ones do not show)
    if lost.is_some_and(|l| l <= 2) || !v.iter().all(Expr::is_constant) {
        return first;
    }
    let mut extra = 50;
    while extra <= MOST {
        let (sum, lost) = at(d + extra);
        if let (Some(l), Some(s)) = (lost, sum.as_big()) {
            if l <= extra as i64 {
                return Expr::big(s.with_prec(d));
            }
        }
        extra *= 2;
    }
    first
}

/// `H(x) = ψ(x + 1) + γ`, through `H(x) = H(x + 1) − 1/(x + 1)` up to `x ≥ 12` and the
/// asymptotic series of `ψ` there. `None` at the poles `x = −1, −2, …`.
pub fn harmonic(x: f64) -> Option<f64> {
    if x < 0.0 && x.fract() == 0.0 {
        return None;
    }
    if x >= 0.0 && x.fract() == 0.0 && x <= 1000.0 {
        return Some((1..=x as u64).rev().fold(0.0, |acc, i| acc + 1.0 / i as f64));
    }
    let (mut z, mut acc) = (x, 0.0);
    while z < 12.0 {
        acc -= 1.0 / (z + 1.0);
        z += 1.0;
    }
    // ψ(w) ~ ln w − 1/(2w) − Σ B₂ₖ/(2k·w²ᵏ), w = z + 1
    let w = z + 1.0;
    let w2 = 1.0 / (w * w);
    let series = w2 * (1.0 / 12.0 - w2 * (1.0 / 120.0 - w2 * (1.0 / 252.0 - w2 * (1.0 / 240.0 - w2 / 132.0))));
    Some(w.ln() - 0.5 / w - series + std::f64::consts::EULER_GAMMA + acc)
}

/// Γ(x) for a real `x` that is not a whole number ≤ 0 (Lanczos, g = 7, with the
/// reflection formula below 1/2).
pub fn gamma_real(x: f64) -> f64 {
    if x < 0.5 {
        return std::f64::consts::PI / ((std::f64::consts::PI * x).sin() * gamma_real(1.0 - x));
    }
    const C: [f64; 9] = [
        0.999_999_999_999_809_9,
        676.520_368_121_885_1,
        -1_259.139_216_722_402_8,
        771.323_428_777_653_1,
        -176.615_029_162_140_6,
        12.507_343_278_686_905,
        -0.138_571_095_265_720_12,
        9.984_369_578_019_572e-6,
        1.505_632_735_149_311_6e-7,
    ];
    let x = x - 1.0;
    let mut a = C[0];
    let t = x + 7.5;
    for (i, c) in C.iter().enumerate().skip(1) {
        a += c / (x + i as f64);
    }
    (2.0 * std::f64::consts::PI).sqrt() * t.powf(x + 0.5) * (-t).exp() * a
}

/// Euler's constant γ (the value of `eulergamma`).
#[allow(clippy::approx_constant)]
pub const EULER_GAMMA: f64 = 0.577_215_664_901_532_9;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variable_precision() {
        let x = Expr::sym("x");
        assert_eq!(vpa(&Expr::pi(), 40).to_string(), "3.141592653589793238462643383279502884197");
        assert_eq!(vpa(&Expr::int(2).sqrt(), 30).to_string(), "1.41421356237309504880168872421");
        assert_eq!(vpa(&(x.powi(2) / Expr::int(3) + Expr::e()), 10).to_string(), "0.3333333333*x^2 + 2.718281828");
        assert_eq!(vpa(&(Expr::fun(Func::Sin, Expr::one()) - x.clone()), 12).to_string(), "0.841470984808 - 1.0*x"); // as MATLAB prints it
        assert_eq!(vpa(&Expr::int(-2), 5).to_string(), "-2.0");
        let v = eval_const(&vpa(&Expr::pi(), 50)).unwrap();
        assert!((v.re - std::f64::consts::PI).abs() < 1e-15);
    }

    #[test]
    fn evaluates() {
        let x = Expr::sym("x");
        let f = Expr::fun(Func::Sin, x.clone()) + x.powi(2);
        let v = eval_complex(&f, &|s| (s == "x").then_some(Complex::real(2.0))).unwrap();
        assert!((v.re - (2f64.sin() + 4.0)).abs() < 1e-14);
        let z = eval_const(&(Expr::int(-4)).sqrt()).unwrap();
        assert!((z.im - 2.0).abs() < 1e-14);
        assert_eq!(evalf(&Expr::pi()), Expr::float(std::f64::consts::PI));
    }

    #[test]
    fn erf_to_the_last_place() {
        // from mpmath with 120 bits, in each of the ranges erf is computed in
        let known = [
            (1e-9, 1.1283791670955127e-09),
            (0.5, 0.5204998778130465),
            (0.84375, 0.7672256612323416),
            (1.0, 0.8427007929497149),
            (1.25, 0.9229001282564583),
            (2.0, 0.9953222650189527),
            (2.857, 0.9999466417399131),
            (3.0, 0.9999779095030014),
            (4.5, 0.9999999998033839),
            (5.9, 0.9999999999999999),
        ];
        for (x, y) in known {
            assert!((erf(x) - y).abs() <= y * f64::EPSILON, "erf({x}) = {:?}", erf(x));
            assert_eq!(erf(-x), -erf(x));
        }
        assert_eq!((erf(0.0), erf(6.0), erf(f64::INFINITY), erf(f64::NEG_INFINITY)), (0.0, 1.0, 1.0, -1.0));
        assert!(erf(f64::NAN).is_nan() && erf(-0.0).is_sign_negative());
    }

    #[test]
    fn erfc_keeps_its_digits_in_the_tail() {
        // from mpmath with 200 bits
        let known = [
            (-7.0, 2.0),
            (-2.0, 1.9953222650189528),
            (-1.0, 1.8427007929497148),
            (-0.3, 1.3286267594591274),
            (0.2, 0.7772974107895215),
            (0.5, 0.4795001221869535),
            (0.9, 0.20309178757716786),
            (1.2, 0.08968602177036464),
            (1.3, 0.06599205505934755),
            (2.0, 0.004677734981047266),
            (3.0, 2.209049699858544e-05),
            (5.0, 1.537459794428035e-12),
            (6.0, 2.1519736712498913e-17),
            (10.0, 2.088487583762545e-45),
            (26.0, 5.663192408856143e-296),
        ];
        for (x, y) in known {
            assert!((erfc(x) - y).abs() <= 2.0 * y * f64::EPSILON, "erfc({x}) = {:?}", erfc(x));
        }
        assert_eq!((erfc(0.0), erfc(28.0), erfc(f64::INFINITY), erfc(f64::NEG_INFINITY)), (1.0, 0.0, 0.0, 2.0));
        assert!(erfc(f64::NAN).is_nan());
    }

    #[test]
    fn vpa_of_a_sum_whose_digits_cancel() {
        let tail = |x: i128| Expr::one() - Expr::fun(Func::Erf, Expr::int(x));
        assert_eq!(vpa(&tail(10), 20).to_string(), "2.088487583762544757e-45");
        assert!(vpa(&tail(30), 20).to_string().starts_with("2.5646562037561116"), "{}", vpa(&tail(30), 20));
        // exactly 0, and a sum with a symbol, stay as they are
        let s = Expr::fun(Func::Sin, Expr::int(1)).powi(2) + Expr::fun(Func::Cos, Expr::int(1)).powi(2) - Expr::one();
        assert!(evalf(&vpa(&s, 20)).as_num().is_none_or(|v| v.to_f64().abs() < 1e-19));
        assert!(!vpa(&(Expr::sym("x") + tail(10)), 20).is_constant());
    }
}
