//! Symbolic expressions compiled to a small stack machine, so a network is evaluated without
//! the (single-threaded) symbolic engine.

use numera_sym::{Const, Expr, Func, Node};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Op {
    Num(f64),
    Load(usize),
    Add(u32),
    Mul(u32),
    Pow,
    PowI(i32),
    /// A power of ½: a square root, rounded correctly (C compilers turn `pow(x, 0.5)` into
    /// `sqrt`, which can differ from `pow` in the last bit).
    Sqrt,
    Exp,
    Fun(Func),
}

/// One expression, ready to evaluate on the network's values.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Tape {
    ops: Vec<Op>,
}

impl Tape {
    /// Compile `e`; `leaf` gives each symbol's slot, or its value when it is a parameter.
    pub fn new(e: &Expr, leaf: &dyn Fn(&str) -> Result<Leaf, String>) -> Result<Tape, String> {
        let mut ops = Vec::new();
        emit(e, leaf, &mut ops)?;
        Ok(Tape { ops })
    }

    /// The slots this tape reads.
    pub fn slots(&self) -> impl Iterator<Item = usize> + '_ {
        self.ops.iter().filter_map(|o| if let Op::Load(s) = o { Some(*s) } else { None })
    }

    /// The tape as a C expression that gives the same value, operation for operation (sums
    /// and products left to right, integer powers by `nm_powi` as Rust's `powi`); `slot`
    /// names a value.
    pub fn to_c(&self, slot: &dyn Fn(usize) -> String) -> String {
        let mut st: Vec<String> = Vec::new();
        for op in &self.ops {
            match *op {
                // a float literal on a single-precision board (the rest: `codegen::c_float_text`)
                Op::Num(x) => st.push(crate::codegen::c_real(x)),
                Op::Load(s) => st.push(slot(s)),
                Op::Add(n) | Op::Mul(n) => {
                    let at = st.len() - n as usize;
                    let parts = st.split_off(at);
                    let sep = if matches!(op, Op::Add(_)) { " + " } else { " * " };
                    st.push(match parts.len() {
                        0 => (if matches!(op, Op::Add(_)) { "0.0" } else { "1.0" }).to_string(),
                        1 => parts.into_iter().next().unwrap(),
                        _ => format!("({})", parts.join(sep)),
                    });
                }
                Op::Pow => {
                    let e = st.pop().unwrap();
                    let b = st.pop().unwrap();
                    st.push(format!("pow({b}, {e})"));
                }
                Op::PowI(k) => {
                    let b = st.pop().unwrap();
                    st.push(format!("nm_powi({b}, {k})"));
                }
                Op::Sqrt => {
                    let b = st.pop().unwrap();
                    st.push(format!("sqrt({b})"));
                }
                Op::Exp => {
                    let a = st.pop().unwrap();
                    st.push(format!("exp({a})"));
                }
                Op::Fun(f) => {
                    let a = st.pop().unwrap();
                    let name = match f {
                        Func::Sin => "sin",
                        Func::Cos => "cos",
                        Func::Tan => "tan",
                        Func::Asin => "asin",
                        Func::Acos => "acos",
                        Func::Atan => "atan",
                        Func::Sinh => "sinh",
                        Func::Cosh => "cosh",
                        Func::Tanh => "tanh",
                        Func::Log => "log",
                        Func::Abs => "fabs",
                        Func::Sign => "nm_sign",
                        _ => "NAN * ",
                    };
                    st.push(format!("{name}({a})"));
                }
            }
        }
        st.pop().unwrap_or_else(|| "0.0".into())
    }

    pub fn eval(&self, v: &[f64], stack: &mut Vec<f64>) -> f64 {
        stack.clear();
        for op in &self.ops {
            match *op {
                Op::Num(x) => stack.push(x),
                Op::Load(s) => stack.push(v[s]),
                Op::Add(n) => {
                    let at = stack.len() - n as usize;
                    let s: f64 = stack[at..].iter().sum();
                    stack.truncate(at);
                    stack.push(s);
                }
                Op::Mul(n) => {
                    let at = stack.len() - n as usize;
                    let p: f64 = stack[at..].iter().product();
                    stack.truncate(at);
                    stack.push(p);
                }
                Op::Pow => {
                    let e = stack.pop().unwrap();
                    let b = stack.pop().unwrap();
                    stack.push(b.powf(e));
                }
                Op::PowI(k) => {
                    let b = stack.pop().unwrap();
                    stack.push(b.powi(k));
                }
                Op::Sqrt => {
                    let b = stack.pop().unwrap();
                    stack.push(b.sqrt());
                }
                Op::Exp => {
                    let a = stack.pop().unwrap();
                    stack.push(a.exp());
                }
                Op::Fun(f) => {
                    let a = stack.pop().unwrap();
                    stack.push(match f {
                        Func::Sin => a.sin(),
                        Func::Cos => a.cos(),
                        Func::Tan => a.tan(),
                        Func::Asin => a.asin(),
                        Func::Acos => a.acos(),
                        Func::Atan => a.atan(),
                        Func::Sinh => a.sinh(),
                        Func::Cosh => a.cosh(),
                        Func::Tanh => a.tanh(),
                        Func::Log => a.ln(),
                        Func::Abs => a.abs(),
                        Func::Sign => {
                            if a > 0.0 {
                                1.0
                            } else if a < 0.0 {
                                -1.0
                            } else {
                                0.0
                            }
                        }
                        _ => f64::NAN,
                    });
                }
            }
        }
        stack.pop().unwrap_or(0.0)
    }
}

/// What a symbol is on a tape.
pub enum Leaf {
    Slot(usize),
    Value(f64),
}

fn emit(e: &Expr, leaf: &dyn Fn(&str) -> Result<Leaf, String>, ops: &mut Vec<Op>) -> Result<(), String> {
    match e.node() {
        Node::Num(n) => ops.push(Op::Num(n.to_f64())),
        Node::Const(Const::Pi) => ops.push(Op::Num(std::f64::consts::PI)),
        Node::Const(Const::E) => ops.push(Op::Num(std::f64::consts::E)),
        Node::Sym(s) => ops.push(match leaf(s)? {
            Leaf::Slot(k) => Op::Load(k),
            Leaf::Value(x) => Op::Num(x),
        }),
        Node::Add(v) => {
            for t in v {
                emit(t, leaf, ops)?;
            }
            ops.push(Op::Add(v.len() as u32));
        }
        Node::Mul(v) => {
            for t in v {
                emit(t, leaf, ops)?;
            }
            ops.push(Op::Mul(v.len() as u32));
        }
        Node::Pow(b, x) => {
            if matches!(b.node(), Node::Const(Const::E)) {
                emit(x, leaf, ops)?;
                ops.push(Op::Exp);
            } else if x.as_num().is_some_and(|n| n.to_f64() == 0.5) {
                emit(b, leaf, ops)?;
                ops.push(Op::Sqrt);
            } else if let Some(k) = x.as_num().map(|n| n.to_f64()).filter(|k| k.fract() == 0.0 && k.abs() < 1e6) {
                emit(b, leaf, ops)?;
                ops.push(Op::PowI(k as i32));
            } else {
                emit(b, leaf, ops)?;
                emit(x, leaf, ops)?;
                ops.push(Op::Pow);
            }
        }
        Node::Fun(f, a) => {
            if !matches!(f, Func::Sin | Func::Cos | Func::Tan | Func::Asin | Func::Acos | Func::Atan | Func::Sinh | Func::Cosh | Func::Tanh | Func::Log | Func::Abs | Func::Sign) {
                return Err(format!("`{e}` cannot be evaluated in a physical network"));
            }
            emit(a, leaf, ops)?;
            ops.push(Op::Fun(*f));
        }
        _ => return Err(format!("`{e}` cannot be evaluated in a physical network")),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evaluates_like_the_formula() {
        let (x, y) = (Expr::sym("x"), Expr::sym("y"));
        // 3*x^2 + sin(y)/x - exp(y) + sqrt(x) + k   with k = 0.5
        let e = Expr::add(vec![
            Expr::mul(vec![Expr::int(3), x.powi(2)]),
            Expr::mul(vec![Expr::fun(Func::Sin, y.clone()), x.recip()]),
            y.exp().neg(),
            x.sqrt(),
            Expr::sym("k"),
        ]);
        let t = Tape::new(&e, &|s| Ok(match s {
            "x" => Leaf::Slot(0),
            "y" => Leaf::Slot(1),
            _ => Leaf::Value(0.5),
        }))
        .unwrap();
        let (xv, yv): (f64, f64) = (1.7, 0.3);
        let want = 3.0 * xv * xv + yv.sin() / xv - yv.exp() + xv.sqrt() + 0.5;
        assert!((t.eval(&[xv, yv], &mut vec![]) - want).abs() < 1e-12);
    }
}
