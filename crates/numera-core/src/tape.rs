//! Fast evaluation of formulas: a function from `matlabFunction` also keeps its formula as a
//! tape, a list of steps in which every shared part appears once.
//!
//! The tape runs over whole arrays in blocks of [`BLOCK`] elements, so the intermediate values
//! stay in the processor's cache and no array is allocated for each operation. It gives exactly
//! what the function's body gives when the interpreter runs it: the same operations in the same
//! order. Whatever it does not cover (complex results, units, other types, arrays of different
//! sizes, functions outside [`Fun`]) makes [`Tape::compile`] or [`Tape::run`] return `None`,
//! and the interpreter runs the body instead.

use crate::ast::{BinOp, Expr, UnOp};
use crate::matrix::Matrix;
use crate::value::Value;
use std::collections::HashMap;

/// Elements computed at a time.
const BLOCK: usize = 512;
/// Longest formula compiled: a longer one is run by the interpreter.
const MAX_STEPS: usize = 2_000_000;

/// `x^q` for real numbers. Small whole powers are multiplications, many times faster than
/// `powf` and exact for the square (to within one rounding).
pub fn pow(x: f64, q: f64) -> f64 {
    match q {
        2.0 => x * x,
        3.0 => x * x * x,
        4.0 => (x * x) * (x * x),
        -1.0 => 1.0 / x,
        // (the square of a very large or small x leaves the range although x^-2 does not)
        -2.0 if (x * x).is_normal() => 1.0 / (x * x),
        _ => x.powf(q),
    }
}

/// `x .^ y` for real matrices whose result is real.
pub fn el_pow(x: &Matrix, y: &Matrix) -> crate::error::Result<Matrix> {
    if y.is_scalar() {
        // one exponent for all: the choice is made once, so the loop is a plain one
        return Ok(match y.data[0] {
            2.0 => x.map(|v| v * v),
            3.0 => x.map(|v| v * v * v),
            q => x.map(|v| pow(v, q)),
        });
    }
    x.zip(y, ".^", pow)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Fun {
    Neg,
    Sin,
    Cos,
    Tan,
    Asin,
    Acos,
    Atan,
    Sinh,
    Cosh,
    Tanh,
    Exp,
    Log,
    Sqrt,
    Abs,
    Erf,
    Erfc,
}

impl Fun {
    fn named(s: &str) -> Option<Fun> {
        Some(match s {
            "sin" => Fun::Sin,
            "cos" => Fun::Cos,
            "tan" => Fun::Tan,
            "asin" => Fun::Asin,
            "acos" => Fun::Acos,
            "atan" => Fun::Atan,
            "sinh" => Fun::Sinh,
            "cosh" => Fun::Cosh,
            "tanh" => Fun::Tanh,
            "exp" => Fun::Exp,
            "log" => Fun::Log,
            "sqrt" => Fun::Sqrt,
            "abs" => Fun::Abs,
            "erf" => Fun::Erf,
            "erfc" => Fun::Erfc,
            _ => return None,
        })
    }

    /// Whether the function of any of these values is complex.
    fn leaves_reals(self, x: &[f64]) -> bool {
        match self {
            Fun::Log | Fun::Sqrt => x.iter().any(|&v| v < 0.0),
            Fun::Asin | Fun::Acos => x.iter().any(|&v| v.abs() > 1.0),
            _ => false,
        }
    }

    fn fill(self, out: &mut [f64], x: &[f64]) {
        fn go(out: &mut [f64], x: &[f64], f: impl Fn(f64) -> f64) {
            for (o, &v) in out.iter_mut().zip(x) {
                *o = f(v);
            }
        }
        match self {
            Fun::Neg => go(out, x, |v| -v),
            Fun::Sin => go(out, x, f64::sin),
            Fun::Cos => go(out, x, f64::cos),
            Fun::Tan => go(out, x, f64::tan),
            Fun::Asin => go(out, x, f64::asin),
            Fun::Acos => go(out, x, f64::acos),
            Fun::Atan => go(out, x, f64::atan),
            Fun::Sinh => go(out, x, f64::sinh),
            Fun::Cosh => go(out, x, f64::cosh),
            Fun::Tanh => go(out, x, f64::tanh),
            Fun::Exp => go(out, x, f64::exp),
            Fun::Log => go(out, x, f64::ln),
            Fun::Sqrt => go(out, x, f64::sqrt),
            Fun::Abs => go(out, x, f64::abs),
            Fun::Erf => go(out, x, numera_sym::eval::erf),
            Fun::Erfc => go(out, x, numera_sym::eval::erfc),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Arith {
    Add,
    Sub,
    Mul,
    Div,
    Pow,
}

impl Arith {
    fn of(op: BinOp) -> Option<Arith> {
        Some(match op {
            BinOp::Add => Arith::Add,
            BinOp::Sub => Arith::Sub,
            BinOp::ElMul => Arith::Mul,
            BinOp::ElDiv => Arith::Div,
            BinOp::ElPow => Arith::Pow,
            _ => return None,
        })
    }

    fn at(self, p: f64, q: f64) -> f64 {
        match self {
            Arith::Add => p + q,
            Arith::Sub => p - q,
            Arith::Mul => p * q,
            Arith::Div => p / q,
            Arith::Pow => pow(p, q),
        }
    }
}

/// Where a step finds a value: a literal, an argument or the result of an earlier step.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Src {
    Const(f64),
    Arg(u32),
    Reg(u32),
}

/// Equal for the same value: the kind of source, and its number or bits.
type SrcKey = (u8, u64);

impl Src {
    fn key(self) -> SrcKey {
        match self {
            Src::Const(c) => (0, c.to_bits()),
            Src::Arg(i) => (1, i as u64),
            Src::Reg(i) => (2, i as u64),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    Fun(Fun, Src),
    Arith(Arith, Src, Src),
}

#[derive(Debug, PartialEq)]
pub struct Tape {
    args: usize,
    /// Each step with the register it writes.
    steps: Vec<(Step, u32)>,
    regs: usize,
    /// The result: one row of values (a scalar formula gives one).
    out: Vec<Src>,
    /// Bit `i` of entry `k` in the flattened table: output `k` depends on argument `i`.
    uses: Vec<Vec<bool>>,
}

enum View<'a> {
    Const(f64),
    Slice(&'a [f64]),
}

#[derive(Default)]
struct Builder<'a> {
    params: HashMap<&'a str, u32>,
    steps: Vec<Step>,
    /// The steps so far by kind, operation and operands.
    seen: HashMap<(u8, u8, SrcKey, SrcKey), Src>,
}

impl Builder<'_> {
    fn push(&mut self, s: Step) -> Option<Src> {
        let key = match s {
            Step::Fun(f, a) => (0, f as u8, a.key(), (3, 0)),
            Step::Arith(o, a, b) => (1, o as u8, a.key(), b.key()),
        };
        if let Some(&r) = self.seen.get(&key) {
            return Some(r);
        }
        if self.steps.len() >= MAX_STEPS {
            return None;
        }
        let r = Src::Reg(self.steps.len() as u32);
        self.steps.push(s);
        self.seen.insert(key, r);
        Some(r)
    }

    fn add(&mut self, e: &Expr) -> Option<Src> {
        Some(match e {
            Expr::At(_, e) => self.add(e)?,
            Expr::Num(v) => Src::Const(*v),
            Expr::Ident(n) => match self.params.get(n.as_str()) {
                Some(&i) => Src::Arg(i),
                None if n == "pi" => Src::Const(std::f64::consts::PI),
                None => return None,
            },
            Expr::Unary(UnOp::Plus, a) => self.add(a)?,
            Expr::Unary(UnOp::Neg, a) => self.fun(Fun::Neg, a)?,
            Expr::Binary(op, a, b) => {
                let op = Arith::of(*op)?;
                let (a, b) = (self.add(a)?, self.add(b)?);
                match (a, b) {
                    (Src::Const(p), Src::Const(q)) if op != Arith::Pow || p >= 0.0 => Src::Const(op.at(p, q)),
                    _ => self.push(Step::Arith(op, a, b))?,
                }
            }
            Expr::Call(f, a) => match (&**f, a.as_slice()) {
                (Expr::Ident(n), [x]) if !self.params.contains_key(n.as_str()) => self.fun(Fun::named(n)?, x)?,
                _ => return None,
            },
            _ => return None,
        })
    }

    fn fun(&mut self, f: Fun, a: &Expr) -> Option<Src> {
        match self.add(a)? {
            Src::Const(c) if !f.leaves_reals(&[c]) => {
                let mut r = [0.0];
                f.fill(&mut r, &[c]);
                Some(Src::Const(r[0]))
            }
            a => self.push(Step::Fun(f, a)),
        }
    }
}

impl Tape {
    /// The tape of an anonymous function without captured values, or `None` when its body holds
    /// something other than element-wise real arithmetic.
    pub fn compile(params: &[String], body: &Expr) -> Option<Tape> {
        let mut b = Builder { params: params.iter().enumerate().map(|(i, p)| (p.as_str(), i as u32)).collect(), ..Default::default() };
        if b.params.len() != params.len() {
            return None;
        }
        let out = match body {
            Expr::Matrix(rows) => match rows.as_slice() {
                [row] => row.iter().map(|e| b.add(e)).collect::<Option<Vec<_>>>()?,
                _ => return None,
            },
            e => vec![b.add(e)?],
        };
        let uses = b.uses(&out, params.len());
        let (steps, out, regs) = assign_registers(b.steps, out);
        Some(Tape { args: params.len(), steps, regs, out, uses })
    }

    /// The function at real arguments: scalars, or arrays of one size mixed with scalars.
    /// `None` when the interpreter has to run the body.
    pub fn run(&self, args: &[Value]) -> Option<Value> {
        if args.len() != self.args {
            return None;
        }
        let mut ms = Vec::with_capacity(args.len());
        let mut shape: Option<&Matrix> = None;
        for a in args {
            let Value::Num(m) = a else { return None };
            if !m.is_scalar() {
                match shape {
                    Some(s) if s.rows != m.rows || s.cols != m.cols => return None,
                    _ if m.is_nd() || m.numel() == 0 => return None,
                    _ => shape = Some(m),
                }
            }
            ms.push(m);
        }
        let (rows, cols) = shape.map_or((1, 1), |m| (m.rows, m.cols));
        let n = rows * cols;
        // a value that depends on scalars only is a scalar, also next to arrays
        if shape.is_some() && self.uses.iter().any(|u| !u.iter().zip(&ms).any(|(&u, m)| u && !m.is_scalar())) {
            return None;
        }
        let width = n.min(BLOCK);
        let spread: Vec<Vec<f64>> = ms.iter().map(|m| if m.is_scalar() { vec![m.data[0]; width] } else { Vec::new() }).collect();
        let mut regs = vec![vec![0.0; width]; self.regs];
        let mut out = vec![0.0; n * self.out.len()];
        // a step writes here, and the block then changes places with the one of its register
        let mut target = vec![0.0; width];
        for start in (0..n).step_by(BLOCK) {
            let len = (n - start).min(BLOCK);
            let arg = |i: u32| {
                let i = i as usize;
                if ms[i].is_scalar() { &spread[i][..len] } else { &ms[i].data[start..start + len] }
            };
            for &(step, dst) in &self.steps {
                let view = |s: Src| match s {
                    Src::Const(c) => View::Const(c),
                    Src::Arg(i) => View::Slice(arg(i)),
                    Src::Reg(r) => View::Slice(&regs[r as usize][..len]),
                };
                let t = &mut target[..len];
                match step {
                    Step::Fun(f, a) => match view(a) {
                        // the function of a literal is complex here, or it would be a literal
                        View::Const(_) => return None,
                        View::Slice(x) => {
                            if f.leaves_reals(x) {
                                return None;
                            }
                            f.fill(t, x);
                        }
                    },
                    Step::Arith(op, a, b) => arith(op, t, view(a), view(b))?,
                }
                std::mem::swap(&mut regs[dst as usize], &mut target);
            }
            for (k, &s) in self.out.iter().enumerate() {
                let o = &mut out[k * n + start..][..len];
                match s {
                    Src::Const(c) => o.fill(c),
                    Src::Arg(i) => o.copy_from_slice(arg(i)),
                    Src::Reg(r) => o.copy_from_slice(&regs[r as usize][..len]),
                }
            }
        }
        Some(Value::Num(Matrix::new(rows, cols * self.out.len(), out)))
    }
}

/// One arithmetic step over a block; `None` when the result is complex.
fn arith(op: Arith, out: &mut [f64], a: View, b: View) -> Option<()> {
    fn go(out: &mut [f64], a: View, b: View, f: impl Fn(f64, f64) -> f64) {
        match (a, b) {
            (View::Slice(a), View::Slice(b)) => {
                for ((o, &p), &q) in out.iter_mut().zip(a).zip(b) {
                    *o = f(p, q);
                }
            }
            (View::Slice(a), View::Const(q)) => {
                for (o, &p) in out.iter_mut().zip(a) {
                    *o = f(p, q);
                }
            }
            (View::Const(p), View::Slice(b)) => {
                for (o, &q) in out.iter_mut().zip(b) {
                    *o = f(p, q);
                }
            }
            (View::Const(p), View::Const(q)) => out.fill(f(p, q)),
        }
    }
    match op {
        Arith::Add => go(out, a, b, |p, q| p + q),
        Arith::Sub => go(out, a, b, |p, q| p - q),
        Arith::Mul => go(out, a, b, |p, q| p * q),
        Arith::Div => go(out, a, b, |p, q| p / q),
        Arith::Pow => {
            let whole = matches!(b, View::Const(q) if q.fract() == 0.0);
            let negative = match &a {
                View::Const(p) => *p < 0.0,
                View::Slice(a) => !whole && a.iter().any(|&p| p < 0.0),
            };
            if negative && !whole {
                return None;
            }
            match b {
                View::Const(2.0) => go(out, a, b, |p, _| p * p),
                View::Const(3.0) => go(out, a, b, |p, _| p * p * p),
                _ => go(out, a, b, pow),
            }
        }
    }
    Some(())
}

impl Builder<'_> {
    /// For each output, the arguments it depends on.
    fn uses(&self, out: &[Src], args: usize) -> Vec<Vec<bool>> {
        out.iter()
            .map(|&o| {
                let mut on = vec![false; args];
                let mut seen = vec![false; self.steps.len()];
                let mut todo = vec![o];
                while let Some(s) = todo.pop() {
                    match s {
                        Src::Const(_) => {}
                        Src::Arg(i) => on[i as usize] = true,
                        Src::Reg(r) if std::mem::replace(&mut seen[r as usize], true) => {}
                        Src::Reg(r) => match self.steps[r as usize] {
                            Step::Fun(_, a) => todo.push(a),
                            Step::Arith(_, a, b) => todo.extend([a, b]),
                        },
                    }
                }
                on
            })
            .collect()
    }
}

/// Give the steps registers: one is free again after the last step that reads it, so a long
/// formula needs few of them.
fn assign_registers(steps: Vec<Step>, out: Vec<Src>) -> (Vec<(Step, u32)>, Vec<Src>, usize) {
    let reads = |s: &Step| match *s {
        Step::Fun(_, a) => [Some(a), None],
        Step::Arith(_, a, b) => [Some(a), (a != b).then_some(b)],
    };
    let mut last = vec![0usize; steps.len()];
    for (i, s) in steps.iter().enumerate() {
        for r in reads(s).into_iter().flatten() {
            if let Src::Reg(r) = r {
                last[r as usize] = i;
            }
        }
    }
    for o in &out {
        if let Src::Reg(r) = *o {
            last[r as usize] = usize::MAX;
        }
    }
    let mut place = vec![0u32; steps.len()];
    let mut free: Vec<u32> = Vec::new();
    let mut regs = 0u32;
    let mut done = Vec::with_capacity(steps.len());
    for (i, s) in steps.iter().enumerate() {
        let at = |x: Src| match x {
            Src::Reg(r) => Src::Reg(place[r as usize]),
            x => x,
        };
        let moved = match *s {
            Step::Fun(f, a) => Step::Fun(f, at(a)),
            Step::Arith(o, a, b) => Step::Arith(o, at(a), at(b)),
        };
        // results are written to a spare block, so a step may take a register it reads
        for r in reads(s).into_iter().flatten() {
            if let Src::Reg(r) = r {
                if last[r as usize] == i {
                    free.push(place[r as usize]);
                }
            }
        }
        let dst = free.pop().unwrap_or_else(|| {
            regs += 1;
            regs - 1
        });
        place[i] = dst;
        done.push((moved, dst));
    }
    let out = out
        .into_iter()
        .map(|o| match o {
            Src::Reg(r) => Src::Reg(place[r as usize]),
            o => o,
        })
        .collect();
    (done, out, regs as usize)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::interp::Interpreter;
    use crate::value::Function;
    use std::rc::Rc;

    /// A formula with a tape, and the same one for the interpreter.
    fn both(src: &str) -> (Option<Rc<Tape>>, Function, Function) {
        let stmts = crate::parser::parse(src).unwrap();
        let Some(crate::ast::StmtKind::Expr(Expr::AnonFn(params, body))) = stmts.into_iter().next().map(|s| s.kind) else { panic!("{src}") };
        let tape = Tape::compile(&params, &body).map(Rc::new);
        let f = |tape| Function::Anon { params: params.clone(), body: body.clone(), captured: Default::default(), tape };
        (tape.clone(), f(tape), f(None))
    }

    /// Every bit of a real result; the text of anything else.
    fn bits(r: crate::error::Result<Vec<Value>>) -> String {
        match r {
            Ok(v) => match &v[0] {
                Value::Num(m) => format!("{}x{} {:?}", m.rows, m.cols, m.data.iter().map(|x| if x.is_nan() { 0 } else { x.to_bits() }).collect::<Vec<_>>()),
                v => format!("{v:?}"),
            },
            Err(e) => format!("error: {}", e.message),
        }
    }

    const FORMULAS: &[&str] = &[
        "@(x, y) sin(x).*cos(y) + 0.1.*(x.^2 + y.^2) - 0.2.*cos(1.5.*x - 1).*sin(2.*y) + erf(x./2).*erf(y./2)",
        "@(x, y) (x.*y + 1)./(x.^2 + y.^2 + 3) - (x.*y + 1).*exp(-x.^2)",
        "@(x, y) -x + y.^3 - y.^4 + x.^5 + 1./x + 2./x.^2 - x.^(-1)",
        "@(x, y) sqrt(x) + log(y)",
        "@(x, y) x.^y + x.^0.5 + x.^(1./3)",
        "@(x, y) asin(x) + acos(y) + atan(x.*y)",
        "@(x, y) sinh(x) - cosh(y).*tanh(x) + abs(x - y) + tan(y)",
        "@(x, y) [x + y, x.*y, sin(x + y)]",
        "@(x, y) [x, y]",
        "@(x, y) [x, 2]",
        "@(x, y) x",
        "@(x, y) x.*2 + sqrt(2).*pi - 3.^2",
        "@(x, y) (-8).^(1./3) + x",
        "@(x, y) sqrt(-4) + x + y",
        "@(x, y) 7",
        "@(x, y) erfc(x.*3)./2 - erfc(y)",
    ];

    #[test]
    fn a_tape_gives_the_bits_of_the_interpreter() {
        let mut it = Interpreter::new();
        let col = |n: usize, f: &dyn Fn(f64) -> f64| Value::Num(Matrix::new(n, 1, (0..n).map(|k| f(k as f64)).collect()));
        let special = vec![0.0, -0.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 1e-310, 1e300, -1e-200, 1.0, -1.0];
        let n = 2 * BLOCK + 37;
        let args: Vec<(Value, Value)> = vec![
            (Value::scalar(0.3), Value::scalar(0.7)),
            (Value::scalar(-0.3), Value::scalar(0.0)),
            (col(n, &|k| (k * 0.37).sin()), col(n, &|k| (k * 0.11).cos())),
            (col(n, &|k| 0.01 + k / 2000.0), col(n, &|k| 0.9 - k / 3000.0)),
            // only the last element leaves the real numbers
            (col(n, &|k| if k == (n - 1) as f64 { -0.5 } else { 0.5 }), col(n, &|_| 0.25)),
            (col(n, &|k| k - 300.5), Value::scalar(0.5)),
            (Value::scalar(2.0), Value::Num(Matrix::new(2, 3, vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0]))),
            (Value::Num(Matrix::new(1, 10, special.clone())), Value::Num(Matrix::new(1, 10, special.into_iter().rev().collect()))),
            (Value::Num(Matrix::new(1, 3, vec![1.0, 2.0, 3.0])), Value::Num(Matrix::new(3, 1, vec![1.0, 2.0, 3.0]))),
            (Value::Num(Matrix::new(1, 3, vec![1.0, 2.0, 3.0])), Value::Num(Matrix::new(1, 2, vec![1.0, 2.0]))),
            (Value::Num(Matrix::zeros(0, 1)), Value::scalar(1.0)),
            (Value::Num(Matrix::nd(&[2, 1, 2], vec![0.1, 0.2, 0.3, 0.4])), Value::scalar(1.0)),
            (Value::boolean(true), Value::scalar(0.5)),
        ];
        let mut ran = 0;
        for src in FORMULAS {
            let (tape, fast, slow) = both(src);
            let tape = tape.unwrap_or_else(|| panic!("no tape for {src}"));
            for (x, y) in &args {
                let a = vec![x.clone(), y.clone()];
                ran += tape.run(&a).is_some() as usize;
                assert_eq!(bits(it.call_function(&fast, a.clone(), 1)), bits(it.call_function(&slow, a, 1)), "{src} at {x:?}, {y:?}");
            }
        }
        assert!(ran > 70, "the tape ran {ran} times only");
    }

    #[test]
    fn a_shared_part_is_one_step() {
        let (tape, ..) = both("@(x, y) sin(x).*cos(y) + sin(x).^2 + cos(y).*sin(x)");
        let tape = tape.unwrap();
        // sin x, cos y, their product once each way round, the square, and two sums
        assert_eq!(tape.steps.len(), 7);
        assert!(tape.regs <= 4, "{}", tape.regs);
    }

    #[test]
    fn other_bodies_have_no_tape() {
        for src in ["@(x) x*2", "@(x) x > 1", "@(x) gamma(x)", "@(x) x + z", "@(x) [x; 1]", "@(sin) sin(2)", "@(x) x'", "@(x) max(x, 2)"] {
            assert!(both(src).0.is_none(), "{src}");
        }
    }
}
