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

/// The error function, accurate to about 1e-15: a series of positive terms for |x| < 3,
/// the continued fraction of erfc beyond.
pub fn erf(x: f64) -> f64 {
    if x.is_nan() {
        return f64::NAN;
    }
    let a = x.abs();
    let r = if a < 3.0 {
        // erf x = 2/√π e^(-x²) Σ 2^n x^(2n+1) / (1·3·…·(2n+1))
        let mut term = a;
        let mut sum = a;
        let mut n = 0.0;
        while term > sum * 1e-17 {
            n += 1.0;
            term *= 2.0 * a * a / (2.0 * n + 1.0);
            sum += term;
        }
        2.0 / std::f64::consts::PI.sqrt() * (-a * a).exp() * sum
    } else if a > 6.0 {
        1.0
    } else {
        // erfc x = e^(-x²)/√π · 1/(x + (1/2)/(x + 1/(x + (3/2)/(x + …)))), evaluated backwards
        let mut f = a;
        for k in (1..60).rev() {
            f = a + (k as f64 / 2.0) / f;
        }
        1.0 - (-a * a).exp() / std::f64::consts::PI.sqrt() / f
    };
    r.copysign(x)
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
        _ => {
            let a = e.args();
            if a.is_empty() {
                return e.clone();
            }
            e.with_args(a.iter().map(|c| vpa(c, d)).collect())
        }
    }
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
}
