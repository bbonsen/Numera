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
    /// `self^o`; real powers of real numbers stay real where possible (odd roots of
    /// negative numbers are real, matching how the engine simplifies them).
    pub fn pow(self, o: Complex) -> Complex {
        if o.is_real() && self.is_real() {
            let (a, b) = (self.re, o.re);
            if a >= 0.0 || b.fract() == 0.0 {
                return Complex::real(a.powf(b));
            }
            // odd denominators: real root
            if let Some((p, q)) = crate::num::approx_rational(b, 1000) {
                if q % 2 == 1 && (p as f64 / q as f64 - b).abs() < 1e-15 {
                    let r = (-a).powf(b);
                    return Complex::real(if p % 2 == 0 { r } else { -r });
                }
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
        Node::Ufun(f, ..) => return Err(format!("{f}(...)")),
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

#[cfg(test)]
mod tests {
    use super::*;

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
