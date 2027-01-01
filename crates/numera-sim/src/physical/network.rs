//! From connected components to an ODE: instantiate the components, write the connection
//! equations, eliminate aliases, match equations to unknowns, sort them into blocks (BLT) and
//! solve each block — symbolically when it is one equation linear in its unknown, as a linear
//! system when the block is linear, and with Newton's method otherwise.
//!
//! Higher-index networks (a loop of capacitors, rigidly joined inertias, a pendulum in
//! Cartesian coordinates) are reduced by Pantelides' algorithm, which differentiates equations
//! until each has a highest derivative of its own, and the dummy derivative method, which picks
//! the states: in each set of differentiated equations as many derivatives become algebraic as
//! there are equations, chosen by the largest pivots at the start values.
//!
//! When that choice can turn bad as the network moves (M8: the pendulum's x is a poor state as
//! it passes the horizontal, its y at the bottom), every other valid choice is compiled too, as
//! a variant of the network, and an extra mode says which one runs: a crossing function
//! compares the determinant of the current choice's pivot block with the best of the others,
//! and at its event the states move to the better variant, their values taken from the full
//! solution (dynamic state selection).
//!
//! The initial values solve the equations, the components' initial equations and enough start
//! values (those with `fixed = true` first, then start values set on the blocks, then
//! defaults), or a steady state, all together.
//!
//! Events (M4): `Boolean` and `Integer` variables and the conditions of if-expressions are
//! modes. A mode is a value held between events, like a parameter: an if-expression becomes
//! `m * a + (1 - m) * b`, so the equations keep one structure in every mode (components are
//! written in the parametric form of the Modelica library: an ideal diode is `v = s * (if off
//! then 1 else Ron)`, `i = s * (if off then Goff else 1)`). Each relation of real values in a
//! mode's equation is a crossing function `a - b`; the engine locates its zero crossings, and
//! at an event the modes are evaluated again until they settle (event iteration).

use super::lang::{Ex, Prefix};
use super::library::Component;
use super::tape::{Leaf, Tape};
use numera_sym::{diff, subs_many, Expr, Func};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Mutex;

mod c;

/// One component of a network: its block id, its class and the parameter values given.
pub struct Instance<'a> {
    pub id: &'a str,
    pub comp: &'a Component,
    pub params: &'a BTreeMap<String, f64>,
}

/// A compiled network: from the inputs (signals into source components) and the states, it
/// gives the outputs (sensor signals) and the state derivatives.
#[derive(Debug)]
pub struct Network {
    /// The ids of the blocks it was made of.
    pub members: Vec<String>,
    /// Names of the states (`C1.v`, `M1.s`, …), in order.
    pub state_names: Vec<String>,
    pub x0: Vec<f64>,
    n_in: usize,
    /// The equations read `time`: it is the last input (the model gives it the clock).
    pub uses_time: bool,
    n_slots: usize,
    steps: Vec<Step>,
    /// Solves states and unknowns together at the start.
    init_steps: Vec<Step>,
    der_slots: Vec<usize>,
    outputs: Vec<Tape>,
    /// Per input, whether an output of the network block (`main`) depends on it at once.
    feedthrough: Vec<bool>,
    /// The outputs that follow an input at once (`tap`) are given by a second block, so
    /// the others never wait for the inputs (no false algebraic loops); `main` are the rest.
    /// Without a mix, `main` is every output.
    main: Vec<usize>,
    tap: Vec<usize>,
    tap_feedthrough: Vec<bool>,
    guess: Mutex<Vec<f64>>,
    /// The guesses as built, which every run starts from (see [`Network::reset`]).
    guess0: Vec<f64>,
    /// Where the modes are in the values (after the inputs, states and unknowns).
    mode_base: usize,
    /// Names of the modes (`D1.off`, `S1.$c0` for a condition).
    pub mode_names: Vec<String>,
    /// The modes that are Booleans, for messages.
    mode_bool: BTreeSet<String>,
    /// The parameters that are zero (`S1.Ron`), for messages.
    zero_params: Vec<String>,
    /// The modes at the start (settled with zero inputs).
    pub m0: Vec<i64>,
    /// How each mode follows from the values, the crossing functions and the other modes.
    rules: Vec<Dx>,
    /// Crossing functions: the relations of real values in the rules, as `a - b`.
    cross: Vec<Tape>,
    /// Where the unknowns start in the values (after the inputs and states).
    base: usize,
    /// The exact Jacobian: per equation (in the unknowns' order) and per output, the partial
    /// derivatives by the inputs, states and unknowns they read.
    jac_eqs: Vec<Vec<(usize, Tape)>>,
    jac_out: Vec<Vec<(usize, Tape)>>,
    /// Names of the outputs: the components' signal outputs, then the probes.
    pub output_names: Vec<String>,
    /// Dynamic state selection: how this variant judges the choices of states.
    sel: Option<Selection>,
    /// The other variants (in the network built first; empty in a variant).
    variants: Vec<Network>,
}

/// The choices of states of a network whose best choice changes as it moves.
#[derive(Debug)]
struct Selection {
    /// Which variant this is.
    index: usize,
    /// ∂g/∂c of the highest differentiated equations g by the candidate derivatives c, by rows,
    /// on this variant's slots.
    jac: Vec<Vec<Tape>>,
    /// Per variant, the columns of `jac` it makes algebraic.
    combos: Vec<Vec<usize>>,
    /// Per variant, for each of its slots below its modes, the slot here holding the same value.
    remap: Vec<Vec<usize>>,
}

/// How strongly the current choice of states must lose before the states move.
const SWITCH: f64 = 0.5;

fn det(mut a: Vec<f64>, n: usize) -> f64 {
    let mut d = 1.0;
    for c in 0..n {
        let p = (c..n).max_by(|&i, &j| a[i * n + c].abs().total_cmp(&a[j * n + c].abs())).unwrap_or(c);
        if a[p * n + c] == 0.0 {
            return 0.0;
        }
        if p != c {
            for k in 0..n {
                a.swap(p * n + k, c * n + k);
            }
            d = -d;
        }
        d *= a[c * n + c];
        for r in c + 1..n {
            let f = a[r * n + c] / a[c * n + c];
            for k in c..n {
                a[r * n + k] -= f * a[c * n + k];
            }
        }
    }
    d
}

/// The linearization of a network at a point: `dx = A x + B u`, `y = C x + D u`, by rows.
#[derive(Debug, Clone, PartialEq)]
pub struct NetLin {
    pub a: Vec<Vec<f64>>,
    pub b: Vec<Vec<f64>>,
    pub c: Vec<Vec<f64>>,
    pub d: Vec<Vec<f64>>,
}

/// A mode's rule, ready to evaluate.
#[derive(Debug)]
enum Dx {
    Num(f64),
    /// The mode's value in this round of the event iteration.
    Mode(usize),
    /// The value before this round: `pre(x)`.
    Pre(usize),
    Neg(Box<Dx>),
    Bin(char, Box<Dx>, Box<Dx>),
    /// A relation of discrete values.
    Rel(&'static str, Box<Dx>, Box<Dx>),
    /// A relation of real values: crossing function k compared with zero.
    Cross(&'static str, usize),
    If(Box<Dx>, Box<Dx>, Box<Dx>),
    And(Box<Dx>, Box<Dx>),
    Or(Box<Dx>, Box<Dx>),
    Not(Box<Dx>),
}

fn compare(op: &str, a: f64, b: f64) -> bool {
    match op {
        "<" => a < b,
        "<=" => a <= b,
        ">" => a > b,
        ">=" => a >= b,
        "==" => a == b,
        _ => a != b,
    }
}

impl Dx {
    fn eval(&self, cur: &[f64], pre: &[f64], g: &[f64]) -> f64 {
        let b = |x: bool| x as u8 as f64;
        let t = |d: &Dx| d.eval(cur, pre, g) != 0.0;
        match self {
            Dx::Num(x) => *x,
            Dx::Mode(k) => cur[*k],
            Dx::Pre(k) => pre[*k],
            Dx::Neg(a) => -a.eval(cur, pre, g),
            Dx::Bin(op, x, y) => {
                let (x, y) = (x.eval(cur, pre, g), y.eval(cur, pre, g));
                match op {
                    '+' => x + y,
                    '-' => x - y,
                    '*' => x * y,
                    '/' => x / y,
                    _ => x.powf(y),
                }
            }
            Dx::Rel(op, x, y) => b(compare(op, x.eval(cur, pre, g), y.eval(cur, pre, g))),
            Dx::Cross(op, k) => b(compare(op, g[*k], 0.0)),
            Dx::If(c, x, y) => {
                if t(c) {
                    x.eval(cur, pre, g)
                } else {
                    y.eval(cur, pre, g)
                }
            }
            Dx::And(x, y) => b(t(x) && t(y)),
            Dx::Or(x, y) => b(t(x) || t(y)),
            Dx::Not(x) => b(!t(x)),
        }
    }
}

impl PartialEq for Network {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

impl Step {
    /// The slots a step writes and the tapes it reads.
    fn parts(&self) -> (Vec<usize>, Vec<&Tape>) {
        match self {
            Step::Assign(s, t) => (vec![*s], vec![t]),
            Step::Linear { slots, a, b, .. } => (slots.clone(), a.iter().chain(b).collect()),
            Step::Newton { slots, f, jac, .. } => (slots.clone(), f.iter().chain(jac).collect()),
        }
    }
}

#[derive(Debug)]
enum Step {
    /// `slot = tape`
    Assign(usize, Tape),
    /// `A x = b` for the slots, `A` by rows; `eqs` are the equations' origins, for messages.
    Linear { slots: Vec<usize>, a: Vec<Tape>, b: Vec<Tape>, eqs: Vec<String> },
    /// `f(x) = 0` by Newton's method with the Jacobian `jac` (by rows).
    Newton { slots: Vec<usize>, f: Vec<Tape>, jac: Vec<Tape>, eqs: Vec<String> },
}

thread_local! {
    static STACK: std::cell::RefCell<Vec<f64>> = const { std::cell::RefCell::new(Vec::new()) };
}

impl Network {
    pub fn n_inputs(&self) -> usize {
        self.n_in
    }
    /// The outputs of the network block (see [`Network::tap_outputs`]).
    pub fn n_outputs(&self) -> usize {
        self.main.len()
    }
    /// Which of all outputs the network block gives, and which its tap.
    pub fn main_outputs(&self) -> &[usize] {
        &self.main
    }
    pub fn tap_outputs(&self) -> &[usize] {
        &self.tap
    }
    /// Whether some output of the tap depends on input `p` at the same instant.
    pub fn tap_feedthrough(&self, p: usize) -> bool {
        self.tap_feedthrough.get(p).copied().unwrap_or(false)
    }
    pub fn n_states(&self) -> usize {
        self.x0.len()
    }
    /// Whether some output depends on input `p` at the same instant.
    pub fn feedthrough(&self, p: usize) -> bool {
        self.feedthrough.get(p).copied().unwrap_or(false)
    }

    pub fn n_modes(&self) -> usize {
        self.rules.len() + usize::from(!self.variants.is_empty())
    }
    pub fn n_crossings(&self) -> usize {
        self.cross.len() + usize::from(!self.variants.is_empty())
    }
    /// Whether the network changes its choice of states as it moves.
    pub fn selects_states(&self) -> bool {
        !self.variants.is_empty()
    }

    /// Back to the guesses it was built with, so that a run does not depend on the runs before
    /// it (Newton starts from the latest solution, which a run would otherwise leave behind).
    pub fn reset(&self) {
        for net in std::iter::once(self).chain(&self.variants) {
            if let Ok(mut g) = net.guess.lock() {
                g.clone_from(&net.guess0);
            }
        }
    }

    /// The variant that runs in modes `m`.
    fn at(&self, m: &[i64]) -> &Network {
        if self.variants.is_empty() {
            return self;
        }
        match m.get(self.rules.len()).copied().unwrap_or(0) {
            k if k >= 1 && (k as usize) <= self.variants.len() => &self.variants[k as usize - 1],
            _ => self,
        }
    }

    /// Names of the states in modes `m`.
    pub fn state_names_at(&self, m: &[i64]) -> &[String] {
        &self.at(m).state_names
    }

    /// The determinants of every variant's pivot block at the values `v` of this variant.
    fn dets(&self, v: &[f64]) -> Vec<f64> {
        let Some(sel) = &self.sel else { return Vec::new() };
        let n = sel.jac.len();
        let j: Vec<Vec<f64>> = STACK.with(|st| {
            let st = &mut *st.borrow_mut();
            sel.jac.iter().map(|row| row.iter().map(|t| t.eval(v, st)).collect()).collect()
        });
        sel.combos.iter().map(|cs| det((0..n * n).map(|q| j[q / n][cs[q % n]]).collect(), n).abs()).collect()
    }

    /// The selection's crossing: positive while the current choice is good enough.
    fn sel_crossing(&self, d: &[f64]) -> f64 {
        let Some(sel) = &self.sel else { return 1.0 };
        let other = d.iter().enumerate().filter(|&(k, _)| k != sel.index).map(|(_, &x)| x).fold(0.0, f64::max);
        let own = d[sel.index];
        if own.is_finite() {
            own - SWITCH * other
        } else {
            -other.max(1.0)
        }
    }

    /// Consistent initial states for inputs `u`, with the modes `m` settled at them (None if
    /// they cannot be found); also sets the guesses of the unknowns.
    pub fn initial(&self, u: &[f64], m: &mut [i64]) -> Option<Vec<f64>> {
        let net = self.at(m);
        let r = self.rules.len();
        net.initial_in(u, &mut m[..r])
    }

    fn initial_in(&self, u: &[f64], m: &mut [i64]) -> Option<Vec<f64>> {
        for _ in 0..=4 * self.rules.len() {
            let mut v = self.guess.lock().map(|g| g.clone()).unwrap_or_else(|_| vec![0.0; self.n_slots]);
            v[..self.n_in].copy_from_slice(&u[..self.n_in]);
            self.put_modes(&mut v, m);
            Self::run(&self.init_steps, &mut v);
            if !v.iter().all(|x| x.is_finite()) {
                return None;
            }
            if let Ok(mut g) = self.guess.lock() {
                g.clone_from(&v);
            }
            let next = self.next_modes(&v, m);
            if next == m {
                return Some(v[self.n_in..self.n_in + self.x0.len()].to_vec());
            }
            m.copy_from_slice(&next);
        }
        None
    }

    fn put_modes(&self, v: &mut [f64], m: &[i64]) {
        for (k, &x) in m.iter().enumerate() {
            v[self.mode_base + k] = x as f64;
        }
    }

    /// One round of the event iteration: the modes that the values `v` (computed with the
    /// modes `m`) give.
    fn next_modes(&self, v: &[f64], m: &[i64]) -> Vec<i64> {
        if self.rules.is_empty() {
            return Vec::new();
        }
        let g = STACK.with(|st| {
            let st = &mut *st.borrow_mut();
            self.cross.iter().map(|t| t.eval(v, st)).collect::<Vec<f64>>()
        });
        let pre: Vec<f64> = m.iter().map(|&x| x as f64).collect();
        let mut cur = pre.clone();
        for (k, r) in self.rules.iter().enumerate() {
            let x = r.eval(&cur, &pre, &g);
            if x.is_finite() {
                cur[k] = x.round();
            }
        }
        cur.iter().map(|&x| x as i64).collect()
    }

    /// At an event: evaluate the modes again until they settle, and move the states to a
    /// better choice if the current one has turned poor. Returns whether something changed.
    pub fn update_modes(&self, u: &[f64], x: &mut [f64], m: &mut [i64]) -> Result<bool, String> {
        let r = self.rules.len();
        let net = self.at(m);
        let mut changed = net.update_modes_in(u, x, &mut m[..r])?;
        let Some(sel) = &net.sel else { return Ok(changed) };
        if self.variants.is_empty() {
            return Ok(changed);
        }
        let v = net.values(u, x, &m[..r]);
        let d = net.dets(&v);
        if net.sel_crossing(&d) < 0.0 {
            let best = (0..d.len()).filter(|&k| d[k].is_finite()).max_by(|&a, &b| d[a].total_cmp(&d[b])).unwrap_or(sel.index);
            if best != sel.index {
                let to = if best == 0 { self } else { &self.variants[best - 1] };
                let vb: Vec<f64> = sel.remap[best].iter().map(|&s| v[s]).collect();
                x.copy_from_slice(&vb[to.n_in..to.n_in + to.x0.len()]);
                if let Ok(mut g) = to.guess.lock() {
                    g[..vb.len()].copy_from_slice(&vb);
                }
                m[r] = best as i64;
                changed = true;
            }
        }
        Ok(changed)
    }

    fn update_modes_in(&self, u: &[f64], x: &[f64], m: &mut [i64]) -> Result<bool, String> {
        let mut changed = false;
        for _ in 0..=4 * self.rules.len() + 2 {
            let v = self.values(u, x, m);
            let next = self.next_modes(&v, m);
            if next == m {
                return Ok(changed);
            }
            m.copy_from_slice(&next);
            changed = true;
        }
        Err(format!("the modes of the network of {} do not settle at an event ({})", self.members.join(", "), self.mode_names.iter().zip(m.iter()).map(|(n, v)| format!("{n} = {v}")).collect::<Vec<_>>().join(", ")))
    }

    /// The exact linearization at inputs `u`, states `x` and modes `m`: the partial
    /// derivatives of the equations at the solved point, and the unknowns' derivatives from
    /// them (implicit differentiation). None if the equations are singular there.
    pub fn linearize(&self, u: &[f64], x: &[f64], m: &[i64]) -> Option<NetLin> {
        let net = self.at(m);
        net.linearize_in(u, x, &m[..self.rules.len()])
    }

    fn linearize_in(&self, u: &[f64], x: &[f64], m: &[i64]) -> Option<NetLin> {
        let v = self.values(u, x, m);
        let (nu, nx, nz) = (self.n_in, self.x0.len(), self.jac_eqs.len());
        let base = self.base;
        let (mut jz, mut jxu) = (vec![0.0; nz * nz], vec![vec![0.0; nz]; nx + nu]);
        STACK.with(|st| {
            let st = &mut *st.borrow_mut();
            for (e, parts) in self.jac_eqs.iter().enumerate() {
                for (s, t) in parts {
                    let d = t.eval(&v, st);
                    match *s {
                        s if s < nu => jxu[nx + s][e] += d,
                        s if s < base => jxu[s - nu][e] += d,
                        s => jz[e * nz + (s - base)] += d,
                    }
                }
            }
        });
        // dz/d(x, u) = -Jz⁻¹ J(x, u), by columns
        let mut dz = Vec::with_capacity(nx + nu);
        for col in jxu {
            let mut r: Vec<f64> = col.iter().map(|x| -x).collect();
            let mut m = jz.clone();
            if !lu_solve(nz, &mut m, &mut r) {
                return None;
            }
            dz.push(r);
        }
        // the derivative of slot s by column q
        let by = |s: usize, q: usize| -> f64 {
            if s < nu {
                (q == nx + s) as u8 as f64
            } else if s < base {
                (q == s - nu) as u8 as f64
            } else {
                dz[q][s - base]
            }
        };
        let rows = |f: &dyn Fn(usize) -> f64, n: usize| (0..n).map(f).collect::<Vec<f64>>();
        let a = self.der_slots.iter().map(|&s| rows(&|q| by(s, q), nx)).collect();
        let b = self.der_slots.iter().map(|&s| rows(&|q| by(s, nx + q), nu)).collect();
        let mut c = Vec::new();
        let mut d = Vec::new();
        STACK.with(|st| {
            let st = &mut *st.borrow_mut();
            for parts in &self.jac_out {
                let (mut cr, mut dr) = (vec![0.0; nx], vec![0.0; nu]);
                for (s, t) in parts {
                    let g = t.eval(&v, st);
                    for (q, x) in cr.iter_mut().enumerate() {
                        *x += g * by(*s, q);
                    }
                    for (q, x) in dr.iter_mut().enumerate() {
                        *x += g * by(*s, nx + q);
                    }
                }
                c.push(cr);
                d.push(dr);
            }
        });
        let all = |m: &Vec<Vec<f64>>| m.iter().flatten().all(|x| x.is_finite());
        let lin = NetLin { a, b, c, d };
        (all(&lin.a) && all(&lin.b) && all(&lin.c) && all(&lin.d)).then_some(lin)
    }

    /// The crossing functions at inputs `u`, states `x` and modes `m`.
    pub fn crossings(&self, u: &[f64], x: &[f64], m: &[i64]) -> Vec<f64> {
        if self.n_crossings() == 0 {
            return Vec::new();
        }
        let net = self.at(m);
        let v = net.values(u, x, &m[..self.rules.len()]);
        let mut g: Vec<f64> = STACK.with(|st| {
            let st = &mut *st.borrow_mut();
            net.cross.iter().map(|t| t.eval(&v, st)).collect()
        });
        if !self.variants.is_empty() {
            g.push(net.sel_crossing(&net.dets(&v)));
        }
        g
    }

    /// All values of the network at inputs `u`, states `x` and modes `m`.
    fn values(&self, u: &[f64], x: &[f64], m: &[i64]) -> Vec<f64> {
        let mut v = self.guess.lock().map(|g| g.clone()).unwrap_or_else(|_| vec![0.0; self.n_slots]);
        v[..self.n_in].copy_from_slice(&u[..self.n_in]);
        v[self.n_in..self.n_in + x.len()].copy_from_slice(x);
        self.put_modes(&mut v, m);
        let newton = Self::run(&self.steps, &mut v);
        if newton && v.iter().all(|x| x.is_finite()) {
            if let Ok(mut g) = self.guess.lock() {
                g.clone_from(&v);
            }
        }
        v
    }

    /// Evaluate `steps` in order on `v`; true if one of them iterates.
    fn run(steps: &[Step], v: &mut [f64]) -> bool {
        let mut newton = false;
        STACK.with(|st| {
            let st = &mut *st.borrow_mut();
            for step in steps {
                match step {
                    Step::Assign(s, t) => v[*s] = t.eval(v, st),
                    Step::Linear { slots, a, b, .. } => {
                        let n = slots.len();
                        let mut m: Vec<f64> = a.iter().map(|t| t.eval(v, st)).collect();
                        let mut r: Vec<f64> = b.iter().map(|t| t.eval(v, st)).collect();
                        if !lu_solve(n, &mut m, &mut r) {
                            r.iter_mut().for_each(|x| *x = f64::NAN);
                        }
                        for (k, s) in slots.iter().enumerate() {
                            v[*s] = r[k];
                        }
                    }
                    Step::Newton { slots, f, jac, .. } => {
                        newton = true;
                        let n = slots.len();
                        let mut ok = false;
                        let norm = |v: &[f64], st: &mut Vec<f64>| f.iter().map(|t| t.eval(v, st).powi(2)).sum::<f64>();
                        let mut fx = norm(v, st);
                        for _ in 0..100 {
                            let mut r: Vec<f64> = f.iter().map(|t| -t.eval(v, st)).collect();
                            let mut m: Vec<f64> = jac.iter().map(|t| t.eval(v, st)).collect();
                            if !lu_solve(n, &mut m, &mut r) {
                                break;
                            }
                            // damped: halve the step until the residual goes down
                            let x0: Vec<f64> = slots.iter().map(|s| v[*s]).collect();
                            let mut alpha = 1.0;
                            let mut finite = true;
                            loop {
                                for (k, s) in slots.iter().enumerate() {
                                    v[*s] = x0[k] + alpha * r[k];
                                }
                                let fy = norm(v, st);
                                if fy.is_finite() && (fy <= (1.0 - 1e-4 * alpha) * fx || alpha < 1e-8) {
                                    fx = fy;
                                    break;
                                }
                                // a residual that stays NaN or infinite (a NaN input, say) ends
                                // the solve as failed instead of halving for ever
                                if alpha < 1e-8 {
                                    finite = false;
                                    break;
                                }
                                alpha *= 0.5;
                            }
                            if !finite {
                                break;
                            }
                            if fx == 0.0 || slots.iter().enumerate().all(|(k, s)| (alpha * r[k]).abs() <= 1e-12 * (1.0 + v[*s].abs())) {
                                ok = true;
                                break;
                            }
                        }
                        if !ok {
                            for s in slots {
                                v[*s] = f64::NAN;
                            }
                        }
                    }
                }
            }
        });
        newton
    }

    /// The outputs in the start modes.
    pub fn outputs(&self, u: &[f64], x: &[f64], y: &mut [f64]) {
        self.outputs_at(u, x, &self.m0, y)
    }

    /// The state derivatives in the start modes.
    pub fn derivatives(&self, u: &[f64], x: &[f64], dx: &mut [f64]) {
        self.derivatives_at(u, x, &self.m0, dx)
    }

    /// The outputs of the network block.
    pub fn outputs_at(&self, u: &[f64], x: &[f64], m: &[i64], y: &mut [f64]) {
        self.some_outputs(&self.main, u, x, m, y)
    }

    /// The outputs of the tap.
    pub fn tap_outputs_at(&self, u: &[f64], x: &[f64], m: &[i64], y: &mut [f64]) {
        self.some_outputs(&self.tap, u, x, m, y)
    }

    fn some_outputs(&self, which: &[usize], u: &[f64], x: &[f64], m: &[i64], y: &mut [f64]) {
        if which.is_empty() {
            return;
        }
        let net = self.at(m);
        let v = net.values(u, x, &m[..self.rules.len()]);
        STACK.with(|st| {
            let st = &mut *st.borrow_mut();
            for (k, &o) in which.iter().enumerate() {
                y[k] = net.outputs[o].eval(&v, st);
            }
        });
    }

    pub fn derivatives_at(&self, u: &[f64], x: &[f64], m: &[i64], dx: &mut [f64]) {
        let net = self.at(m);
        let v = net.values(u, x, &m[..self.rules.len()]);
        for (k, s) in net.der_slots.iter().enumerate() {
            dx[k] = v[*s];
        }
    }

    /// Why the equations cannot be solved at inputs `u`, states `x` and modes `m`: the block
    /// of equations that fails and, when it is singular there, the ones among them that
    /// depend on each other (they fix one quantity twice and leave another free), the modes
    /// they are in, and what to change.
    pub fn why_unsolved(&self, u: &[f64], x: &[f64], m: &[i64]) -> String {
        let net = self.at(m);
        let r = self.rules.len();
        let mut v = net.guess.lock().map(|g| g.clone()).unwrap_or_else(|_| vec![0.0; net.n_slots]);
        v[..net.n_in].copy_from_slice(&u[..net.n_in]);
        v[net.n_in..net.n_in + x.len()].copy_from_slice(x);
        net.put_modes(&mut v, &m[..r]);
        for step in &net.steps {
            let before = v.clone();
            Self::run(std::slice::from_ref(step), &mut v);
            let (slots, a, eqs) = match step {
                Step::Assign(..) => continue,
                Step::Linear { slots, a, eqs, .. } => (slots, a, eqs),
                Step::Newton { slots, jac, eqs, .. } => (slots, jac, eqs),
            };
            if slots.iter().all(|s| v[*s].is_finite()) {
                continue;
            }
            if before.iter().any(|x| !x.is_finite()) {
                break;
            }
            let mat: Vec<f64> = STACK.with(|st| {
                let st = &mut *st.borrow_mut();
                a.iter().map(|t| t.eval(&before, st)).collect()
            });
            let dep = dependent_rows(slots.len(), &mat);
            if dep.is_empty() {
                return format!(
                    "the Newton iteration for {} did not converge from the values so far: try a smaller step or tighter tolerances, or start values nearer the solution",
                    eqs.iter().take(4).cloned().collect::<Vec<_>>().join("; ")
                );
            }
            let ids: BTreeSet<String> = dep.iter().flat_map(|&k| origin_ids(&eqs[k])).collect();
            let modes: Vec<String> = net
                .mode_names
                .iter()
                .zip(m)
                .filter(|(n, _)| !n.contains('$') && n.split_once('.').is_some_and(|(id, _)| ids.contains(id)))
                .map(|(n, v)| format!("{n} = {}", if net.mode_bool.contains(n) { (if *v != 0 { "true" } else { "false" }).to_string() } else { v.to_string() }))
                .collect();
            let zero: Vec<&String> = net.zero_params.iter().filter(|p| p.split_once('.').is_some_and(|(id, _)| ids.contains(id))).collect();
            let list = dep.iter().map(|&k| eqs[k].as_str()).collect::<Vec<_>>().join("; ");
            let mut msg = if dep.len() == 1 {
                format!("the equation {list} gives nothing to solve for")
            } else {
                format!("these equations depend on each other, so together they fix one quantity twice and leave another free: {list}")
            };
            if !modes.is_empty() {
                msg.push_str(&format!(" (with {})", modes.join(", ")));
            }
            msg.push_str(". ");
            if !zero.is_empty() {
                let shown: Vec<String> = zero.iter().map(|p| format!("{p} = 0")).collect();
                let name = |p: &str| p.rsplit('.').next().unwrap_or_default().to_string();
                let hint = match name(zero[0]).as_str() {
                    "Ron" => " (Ron = 1e-5 Ω, say), or put a resistor in the loop",
                    "Goff" => " (Goff = 1e-5 S, say), or put a resistor across it",
                    _ => "",
                };
                msg.push_str(&format!(
                    "{} {} ideal here: give {} a small value above 0{hint}",
                    shown.join(" and "),
                    if zero.len() == 1 { "makes it" } else { "make them" },
                    if zero.len() == 1 { "it" } else { "them" }
                ));
            } else {
                msg.push_str(&format!(
                    "Look for sources or closed switches that fix the same voltage (position, temperature), or sources or open switches that fix the same current (force, heat flow), among {}: remove one, or put a resistor (spring, conductor) between them",
                    ids.iter().cloned().collect::<Vec<_>>().join(", ")
                ));
            }
            return msg;
        }
        "a value came out infinite or NaN (a division by zero, or the root or logarithm of a negative number, in one of its equations)".into()
    }
}

use crate::ode::lu_solve;

/// Whether `e` names something `pred` accepts.
fn uses_any(e: &Ex, pred: &dyn Fn(&str) -> bool) -> bool {
    e.uses(pred)
}

/// A number from an expression of the parameters (defaults and start values).
fn number(e: &Ex, env: &dyn Fn(&str) -> Option<f64>) -> Result<f64, String> {
    Ok(match e {
        Ex::Num(x) => *x,
        Ex::Bool(b) => *b as u8 as f64,
        Ex::Name(n) => env(n).ok_or_else(|| format!("`{n}` is not a parameter"))?,
        Ex::If(..) | Ex::Rel(..) | Ex::And(..) | Ex::Or(..) | Ex::Not(_) => return Err(format!("`{e}`: conditions are not used for parameters")),
        Ex::Neg(a) => -number(a, env)?,
        Ex::Bin(op, a, b) => {
            let (a, b) = (number(a, env)?, number(b, env)?);
            match op {
                '+' => a + b,
                '-' => a - b,
                '*' => a * b,
                '/' => a / b,
                _ => a.powf(b),
            }
        }
        Ex::Call(f, args) => {
            let a = args.iter().map(|x| number(x, env)).collect::<Result<Vec<_>, _>>()?;
            match (f.as_str(), a.as_slice()) {
                ("sqrt", [x]) => x.sqrt(),
                ("exp", [x]) => x.exp(),
                ("log", [x]) => x.ln(),
                ("sin", [x]) => x.sin(),
                ("cos", [x]) => x.cos(),
                ("abs", [x]) => x.abs(),
                _ => return Err(format!("`{e}` cannot be computed from the parameters")),
            }
        }
    })
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Var(usize),
    Input(usize),
    Param,
    /// A derivative of a variable: the variable and the order (1 or more).
    Der(usize, u32),
    /// A mode: a value held between events.
    Mode(usize),
    Other,
}

/// A mode: a `Boolean` or `Integer` variable, or the condition of an if-expression.
struct ModeVar {
    name: String,
    start: f64,
    /// The component (its id) and the expression that gives the mode.
    rule: Option<(String, Ex)>,
}

struct Var {
    name: String,
    start: Option<f64>,
    explicit_start: bool,
    /// `fixed = true`: the start value must hold at the initial time.
    fixed: bool,
    /// The start value comes from a parameter set on the block (not only from defaults).
    user_start: bool,
    /// Declared in the component (not a connector variable).
    own: bool,
    potential_pin: bool,
    /// Kept as a state where there is a choice (`stateSelect = StateSelect.prefer`).
    prefer: bool,
    /// The parameter its start value is (`C1.v0`), for messages.
    start_from: Option<String>,
}

impl Var {
    /// How to change its start value, for messages.
    fn set_start(&self) -> String {
        match &self.start_from {
            Some(p) => format!("the parameter {p}"),
            None => format!("the start value of {}", self.name),
        }
    }
}

struct Equation {
    r: Expr,
    origin: String,
}

fn der_name(v: &str) -> String {
    dname(v, 1)
}

/// The name of the `k`-th derivative of `v`: `v`, `der(v)`, `der2(v)`, …
fn dname(v: &str, k: u32) -> String {
    match k {
        0 => v.to_string(),
        1 => format!("der({v})"),
        k => format!("der{k}({v})"),
    }
}

/// The network's symbols and how to read them.
struct Names {
    vars: Vec<Var>,
    var_index: HashMap<String, usize>,
    inputs: HashMap<String, usize>,
    params: HashMap<String, f64>,
    modes: RefCell<Vec<ModeVar>>,
    mode_index: RefCell<HashMap<String, usize>>,
}

impl Names {
    fn kind(&self, s: &str) -> Kind {
        if let Some(&k) = self.var_index.get(s) {
            return Kind::Var(k);
        }
        if let Some(&k) = self.mode_index.borrow().get(s) {
            return Kind::Mode(k);
        }
        if let Some(&k) = self.inputs.get(s) {
            return Kind::Input(k);
        }
        if self.params.contains_key(s) {
            return Kind::Param;
        }
        if let Some(rest) = s.strip_prefix("der") {
            let digits = rest.chars().take_while(char::is_ascii_digit).count();
            let order = if digits == 0 { 1 } else { rest[..digits].parse().unwrap_or(0) };
            if let Some(inner) = rest[digits..].strip_prefix('(').and_then(|x| x.strip_suffix(')')) {
                if let (Some(&v), true) = (self.var_index.get(inner), order >= 1) {
                    return Kind::Der(v, order);
                }
            }
        }
        Kind::Other
    }

    /// `d/dt e` for `e` in variables, their derivatives and parameters: Σ ∂e/∂v · v'.
    fn der(&self, e: &Expr) -> Result<Expr, String> {
        let mut terms = Vec::new();
        for s in e.symbols() {
            let name = s.as_sym().unwrap_or_default().to_string();
            match self.kind(&name) {
                Kind::Var(_) => terms.push(Expr::mul(vec![diff(e, &s), Expr::sym(&der_name(&name))])),
                Kind::Der(v, k) => terms.push(Expr::mul(vec![diff(e, &s), Expr::sym(&dname(&self.vars[v].name, k + 1))])),
                // modes are constant between events
                Kind::Param | Kind::Mode(_) => {}
                Kind::Input(_) => return Err(format!("the derivative of the input `{name}` would be needed (for example a capacitor directly across a driven voltage source): put a resistor in between or drive a state of the network")),
                Kind::Other => return Err(format!("`{name}` is unknown")),
            }
        }
        Ok(Expr::add(terms))
    }

    /// The variable and derivative order of a symbol, if it is one.
    fn order(&self, s: &str) -> Option<(usize, u32)> {
        match self.kind(s) {
            Kind::Var(v) => Some((v, 0)),
            Kind::Der(v, k) => Some((v, k)),
            _ => None,
        }
    }
}

/// An equation of a component as a residual `lhs - rhs` in the network's names.
fn residual(lhs: &Ex, rhs: &Ex, id: &str, comp: &Component, names: &Names) -> Result<Expr, String> {
    let l = to_expr(lhs, id, comp, names)?;
    let r = to_expr(rhs, id, comp, names)?;
    Ok(Expr::add(vec![l, r.neg()]))
}

fn to_expr(e: &Ex, id: &str, comp: &Component, names: &Names) -> Result<Expr, String> {
    let go = |x: &Ex| to_expr(x, id, comp, names);
    Ok(match e {
        Ex::Num(x) => {
            if x.fract() == 0.0 && x.abs() < 1e15 {
                Expr::int(*x as i128)
            } else {
                Expr::float(*x)
            }
        }
        Ex::Name(n) if n == "time" && !comp.knows(n) => Expr::sym("time"),
        Ex::Name(n) => {
            if !comp.knows(n) {
                return Err(format!("`{n}` is not declared"));
            }
            Expr::sym(&format!("{id}.{n}"))
        }
        Ex::Neg(a) => go(a)?.neg(),
        Ex::Bin(op, a, b) => {
            let (a, b) = (go(a)?, go(b)?);
            match op {
                '+' => Expr::add(vec![a, b]),
                '-' => Expr::add(vec![a, b.neg()]),
                '*' => Expr::mul(vec![a, b]),
                '/' => Expr::mul(vec![a, b.recip()]),
                _ => Expr::pow(a, b),
            }
        }
        Ex::If(c, a, b) => {
            let m = condition(c, id, comp, names)?;
            let (a, b) = (go(a)?, go(b)?);
            Expr::add(vec![Expr::mul(vec![m.clone(), a]), Expr::mul(vec![Expr::add(vec![Expr::int(1), m.neg()]), b])])
        }
        Ex::Rel(..) | Ex::And(..) | Ex::Or(..) | Ex::Not(_) | Ex::Bool(_) => {
            return Err(format!("`{e}` is a condition: use it in `if … then … else …`, or give it to a Boolean variable"));
        }
        Ex::Call(f, _) if f == "pre" => return Err("`pre(…)` belongs in the equation of a Boolean or Integer variable".into()),
        Ex::Call(f, args) => {
            let [a] = args.as_slice() else {
                return Err(format!("`{f}` takes one argument"));
            };
            let a = go(a)?;
            match f.as_str() {
                "der" => names.der(&a)?,
                "sqrt" => a.sqrt(),
                "exp" => a.exp(),
                "log" => a.log(),
                "sin" => Expr::fun(Func::Sin, a),
                "cos" => Expr::fun(Func::Cos, a),
                "tan" => Expr::fun(Func::Tan, a),
                "asin" => Expr::fun(Func::Asin, a),
                "acos" => Expr::fun(Func::Acos, a),
                "atan" => Expr::fun(Func::Atan, a),
                "sinh" => Expr::fun(Func::Sinh, a),
                "cosh" => Expr::fun(Func::Cosh, a),
                "tanh" => Expr::fun(Func::Tanh, a),
                "abs" => Expr::fun(Func::Abs, a),
                "sign" => Expr::fun(Func::Sign, a),
                _ => return Err(format!("there is no function `{f}`")),
            }
        }
    })
}

/// The mode for the condition of an if-expression: a Boolean variable, a constant, or a new
/// mode with the condition as its rule (the same condition of a component shares one).
fn condition(c: &Ex, id: &str, comp: &Component, names: &Names) -> Result<Expr, String> {
    match c {
        Ex::Bool(b) => return Ok(Expr::int(*b as i128)),
        Ex::Name(n) if comp.vars.iter().any(|v| v.name == *n && v.discrete) => return Ok(Expr::sym(&format!("{id}.{n}"))),
        Ex::Name(n) if comp.knows(n) => return Err(format!("`{n}` is a real variable or a parameter, not a condition: compare it (`{n} > 0`)")),
        _ => {}
    }
    let text = c.to_string();
    let mut modes = names.modes.borrow_mut();
    if let Some(m) = modes.iter().find(|m| matches!(&m.rule, Some((i, e)) if i == id && e.to_string() == text)) {
        return Ok(Expr::sym(&m.name));
    }
    let k = modes.iter().filter(|m| m.name.starts_with(&format!("{id}.$c"))).count();
    let name = format!("{id}.$c{k}");
    names.mode_index.borrow_mut().insert(name.clone(), modes.len());
    modes.push(ModeVar { name: name.clone(), start: 0.0, rule: Some((id.to_string(), c.clone())) });
    Ok(Expr::sym(&name))
}

/// Compile the rule of a mode. Relations of real values become crossing functions (`a - b`,
/// through `real`, which gives them in the network's names and slots).
fn rule(e: &Ex, id: &str, comp: &Component, names: &Names, real: &mut dyn FnMut(&Ex, &Ex) -> Result<usize, String>) -> Result<Dx, String> {
    let discrete = |n: &str| comp.vars.iter().any(|v| v.name == n && v.discrete) || comp.params.iter().any(|p| p.name == n);
    let mode = |n: &str| names.mode_index.borrow().get(&format!("{id}.{n}")).copied();
    let go = |x: &Ex, real: &mut dyn FnMut(&Ex, &Ex) -> Result<usize, String>| rule(x, id, comp, names, real);
    let bx = Box::new;
    Ok(match e {
        Ex::Num(x) => Dx::Num(*x),
        Ex::Bool(b) => Dx::Num(*b as u8 as f64),
        Ex::Name(n) => match mode(n) {
            Some(k) => Dx::Mode(k),
            None => match names.params.get(&format!("{id}.{n}")) {
                Some(&x) => Dx::Num(x),
                None if comp.knows(n) => return Err(format!("`{n}` is a real variable: compare it (`{n} > 0`) to make a condition")),
                None => return Err(format!("`{n}` is not declared")),
            },
        },
        Ex::Call(f, args) if f == "pre" => match args.as_slice() {
            [Ex::Name(n)] => Dx::Pre(mode(n).ok_or_else(|| format!("`pre({n})`: {n} is not a Boolean or Integer variable"))?),
            _ => return Err("`pre` takes the name of a Boolean or Integer variable".into()),
        },
        Ex::Call(f, _) => return Err(format!("`{f}(…)` of discrete values is not supported")),
        Ex::Neg(a) => Dx::Neg(bx(go(a, real)?)),
        Ex::Bin(op, a, b) => Dx::Bin(*op, bx(go(a, real)?), bx(go(b, real)?)),
        Ex::If(c, a, b) => Dx::If(bx(go(c, real)?), bx(go(a, real)?), bx(go(b, real)?)),
        Ex::And(a, b) => Dx::And(bx(go(a, real)?), bx(go(b, real)?)),
        Ex::Or(a, b) => Dx::Or(bx(go(a, real)?), bx(go(b, real)?)),
        Ex::Not(a) => Dx::Not(bx(go(a, real)?)),
        Ex::Rel(op, a, b) => {
            let is_real = |x: &Ex| x.uses(&|n| !discrete(n)) || x.uses(&|n| n == "time");
            if !is_real(a) && !is_real(b) {
                Dx::Rel(op, bx(go(a, real)?), bx(go(b, real)?))
            } else {
                if *op == "==" || *op == "<>" {
                    return Err(format!("`{e}`: real values are compared with <, <=, > or >=, not with {op}"));
                }
                let conditional = |x: &Ex| matches!(x, Ex::If(..) | Ex::Rel(..) | Ex::And(..) | Ex::Or(..) | Ex::Not(_)) || x.to_string().contains("if ");
                if conditional(a) || conditional(b) {
                    return Err(format!("`{e}`: the sides of a comparison of real values cannot hold conditions"));
                }
                Dx::Cross(op, real(a, b)?)
            }
        }
    })
}

/// Union–find over port names.
struct Sets {
    parent: Vec<usize>,
}

impl Sets {
    fn new(n: usize) -> Sets {
        Sets { parent: (0..n).collect() }
    }
    fn find(&mut self, mut a: usize) -> usize {
        while self.parent[a] != a {
            self.parent[a] = self.parent[self.parent[a]];
            a = self.parent[a];
        }
        a
    }
    fn union(&mut self, a: usize, b: usize) {
        let (a, b) = (self.find(a), self.find(b));
        if a != b {
            self.parent[b] = a;
        }
    }
}

/// Compile the network of `insts` joined by `links` (`["R1.p", "C1.n"]`).
/// A network as built, with what dynamic state selection needs to join it to its variants.
struct Built {
    net: Network,
    slot: HashMap<String, usize>,
    /// The highest differentiated equations' candidate derivatives and the ones chosen as
    /// dummies, with ∂g/∂c on this network's slots and whether any of it varies.
    top: Option<Top>,
}

/// A variable and its order of derivative.
type Col = (usize, u32);
/// The candidates, the dummies chosen, ∂g/∂c and whether it varies (see [`Built`]).
type Top = (Vec<Col>, Vec<Col>, Vec<Vec<Tape>>, bool);

/// Build a network from its components and links (see the module docs).
pub fn build(insts: &[Instance], links: &[(String, String)], opts: Options) -> Result<Network, String> {
    let first = build_with(insts, links, opts.clone(), None)?;
    let Some((cols, chosen, _, varies)) = &first.top else { return Ok(first.net) };
    let (n, m) = (chosen.len(), cols.len());
    if !*varies || m <= n {
        return Ok(first.net);
    }
    // every other choice of n of the m candidates
    let mut combos: Vec<Vec<usize>> = Vec::new();
    let mut c: Vec<usize> = (0..n).collect();
    loop {
        combos.push(c.clone());
        if combos.len() > 16 {
            return Ok(first.net);
        }
        let Some(i) = (0..n).rev().find(|&i| c[i] < m - n + i) else { break };
        c[i] += 1;
        for j in i + 1..n {
            c[j] = c[j - 1] + 1;
        }
    }
    let mut own: Vec<usize> = chosen.iter().filter_map(|x| cols.iter().position(|y| y == x)).collect();
    own.sort_unstable();
    let (cols, first_net) = (cols.clone(), &first.net);
    let mut built = vec![];
    let mut kept = vec![own.clone()];
    for combo in combos.into_iter().filter(|c| *c != own) {
        let force: Vec<(usize, u32)> = combo.iter().map(|&k| cols[k]).collect();
        let Ok(b) = build_with(insts, links, opts.clone(), Some(&force)) else { continue };
        let (a, z) = (first_net, &b.net);
        let same = a.x0.len() == z.x0.len() && a.main == z.main && a.tap == z.tap && a.feedthrough == z.feedthrough && a.tap_feedthrough == z.tap_feedthrough && a.rules.len() == z.rules.len() && a.cross.len() == z.cross.len() && a.outputs.len() == z.outputs.len() && a.n_in == z.n_in;
        if same && b.top.as_ref().is_some_and(|t| t.0 == cols) {
            built.push(b);
            kept.push(combo);
        }
    }
    if built.is_empty() {
        return Ok(first.net);
    }
    built.insert(0, first);
    // each variant's slots by name, to move the values between them
    let names_of = |b: &Built| -> Vec<String> {
        let mut v = vec![String::new(); b.net.mode_base];
        for (name, &s) in &b.slot {
            if s < b.net.mode_base {
                v[s] = name.clone();
            }
        }
        v
    };
    let all_names: Vec<Vec<String>> = built.iter().map(names_of).collect();
    let mut nets: Vec<Network> = Vec::new();
    for (a, b) in built.into_iter().enumerate() {
        let remap: Vec<Vec<usize>> = all_names.iter().map(|ns| ns.iter().map(|nm| b.slot.get(nm).copied().unwrap_or(0)).collect()).collect();
        let (_, _, jac, _) = b.top.expect("checked");
        let mut net = b.net;
        net.sel = Some(Selection { index: a, jac, combos: kept.clone(), remap });
        nets.push(net);
    }
    let mut top = nets.remove(0);
    top.m0.push(0);
    top.variants = nets;
    Ok(top)
}

fn build_with(insts: &[Instance], links: &[(String, String)], opts: Options, force: Option<&[(usize, u32)]>) -> Result<Built, String> {
    let members: Vec<String> = insts.iter().map(|i| i.id.to_string()).collect();
    let mut names = Names { vars: vec![], var_index: HashMap::new(), inputs: HashMap::new(), params: HashMap::new(), modes: RefCell::new(vec![]), mode_index: RefCell::new(HashMap::new()) };
    let mut outputs_named = Vec::new();

    // parameters, variables, inputs and outputs
    for inst in insts {
        let (id, comp) = (inst.id, inst.comp);
        for k in inst.params.keys() {
            if !comp.params.iter().any(|p| &p.name == k && !p.constant) {
                let all: Vec<&str> = comp.params.iter().filter(|p| !p.constant).map(|p| p.name.as_str()).collect();
                return Err(format!("{id}: a {} has no parameter `{k}` (its parameters: {})", comp.name, if all.is_empty() { "none".into() } else { all.join(", ") }));
            }
        }
        let mut local: HashMap<&str, f64> = HashMap::new();
        for p in &comp.params {
            let scale = p.unit.as_deref().map(|u| super::units::parse(u).map(|(_, s)| s)).transpose()?.unwrap_or(1.0);
            let value = match inst.params.get(&p.name) {
                Some(v) => v * scale,
                None => match &p.default {
                    Some(d) => number(d, &|n| local.get(n).copied()).map_err(|e| format!("{id}: the default of `{}`: {e}", p.name))? * scale,
                    None => return Err(format!("{id}: the parameter `{}` of a {} needs a value", p.name, comp.name)),
                },
            };
            if !value.is_finite() {
                return Err(format!("{id}: the parameter `{}` must be a finite number", p.name));
            }
            local.insert(&p.name, value);
            names.params.insert(format!("{id}.{}", p.name), value);
        }
        for v in &comp.vars {
            let name = format!("{id}.{}", v.name);
            if v.prefix == Prefix::Input {
                let k = names.inputs.len();
                names.inputs.insert(name, k);
                continue;
            }
            if v.prefix == Prefix::Output {
                outputs_named.push(name.clone());
            }
            let start = v.start.as_ref().map(|s| number(s, &|n| local.get(n).copied())).transpose().map_err(|e| format!("{id}: the start value of `{}`: {e}", v.name))?;
            if v.discrete {
                names.mode_index.borrow_mut().insert(name.clone(), names.modes.borrow().len());
                names.modes.borrow_mut().push(ModeVar { name, start: start.unwrap_or(0.0), rule: None });
                continue;
            }
            names.var_index.insert(name.clone(), names.vars.len());
            let user_start = v.start.as_ref().is_some_and(|s| uses_any(s, &|n| inst.params.contains_key(n)));
            let start_from = match &v.start {
                Some(Ex::Name(p)) if comp.params.iter().any(|q| q.name == *p && !q.constant) => Some(format!("{id}.{p}")),
                _ => None,
            };
            names.vars.push(Var { name, explicit_start: start.is_some(), start, fixed: v.fixed, user_start, own: true, potential_pin: false, prefer: v.prefer, start_from });
        }
        for p in &comp.ports {
            for cv in &p.vars {
                let name = format!("{id}.{}.{}", p.name, cv.name);
                names.var_index.insert(name.clone(), names.vars.len());
                names.vars.push(Var { name, start: None, explicit_start: false, fixed: false, user_start: false, own: false, potential_pin: !cv.flow && p.connector == "Pin", prefer: false, start_from: None });
            }
        }
    }

    // `time` is an input after the components' own, which the model feeds from a clock
    let reads_time = |e: &Ex| e.uses(&|n| n == "time");
    let uses_time = insts.iter().any(|i| {
        !i.comp.knows("time") && i.comp.equations.iter().chain(&i.comp.initial_equations).any(|eq| reads_time(&eq.lhs) || reads_time(&eq.rhs))
    });
    if uses_time {
        let k = names.inputs.len();
        names.inputs.insert("time".into(), k);
    }

    // the components' equations
    let mut eqs: Vec<Equation> = Vec::new();
    let mut initial: Vec<Equation> = Vec::new();
    for inst in insts {
        for eq in &inst.comp.equations {
            if let Ex::Name(n) = &eq.lhs {
                if inst.comp.vars.iter().any(|v| v.name == *n && v.discrete) {
                    let k = names.mode_index.borrow()[&format!("{}.{n}", inst.id)];
                    let m = &mut names.modes.borrow_mut()[k];
                    if m.rule.is_some() {
                        return Err(format!("{} ({}, line {}): `{n}` is given by two equations", inst.id, inst.comp.name, eq.line));
                    }
                    m.rule = Some((inst.id.to_string(), eq.rhs.clone()));
                    continue;
                }
            }
            let r = residual(&eq.lhs, &eq.rhs, inst.id, inst.comp, &names).map_err(|e| format!("{} ({}, line {}): {e}", inst.id, inst.comp.name, eq.line))?;
            eqs.push(Equation { r, origin: format!("{} ({}): {} = {}", inst.id, inst.comp.name, eq.lhs, eq.rhs) });
        }
        for eq in &inst.comp.initial_equations {
            let r = residual(&eq.lhs, &eq.rhs, inst.id, inst.comp, &names).map_err(|e| format!("{} ({}, line {}): {e}", inst.id, inst.comp.name, eq.line))?;
            initial.push(Equation { r, origin: format!("{} ({}), initial equation: {} = {}", inst.id, inst.comp.name, eq.lhs, eq.rhs) });
        }
    }

    if let Some(m) = names.modes.borrow().iter().find(|m| m.rule.is_none()) {
        return Err(format!("{}: the Boolean or Integer variable needs an equation (`{} = …;`)", m.name, m.name.rsplit('.').next().unwrap_or_default()));
    }
    // the rules' mistakes first (they are compiled for real once the slots are known)
    let rule_list: Vec<(String, String, Ex)> = names.modes.borrow().iter().filter_map(|m| m.rule.clone().map(|(id, e)| (m.name.clone(), id, e))).collect();
    for (name, id, e) in &rule_list {
        let inst = insts.iter().find(|i| i.id == id).expect("a member");
        rule(e, id, inst.comp, &names, &mut |_, _| Ok(0)).map_err(|m| format!("{id} ({}): the condition `{e}` of {name}: {m}", inst.comp.name))?;
    }

    // connections
    let mut port_ids: Vec<(usize, usize)> = Vec::new(); // (instance, port)
    let mut port_index: HashMap<String, usize> = HashMap::new();
    for (ii, inst) in insts.iter().enumerate() {
        for (pi, p) in inst.comp.ports.iter().enumerate() {
            port_index.insert(format!("{}.{}", inst.id, p.name), port_ids.len());
            port_ids.push((ii, pi));
        }
    }
    let port_name = |k: usize| {
        let (ii, pi) = port_ids[k];
        format!("{}.{}", insts[ii].id, insts[ii].comp.ports[pi].name)
    };
    let mut sets = Sets::new(port_ids.len());
    for (a, b) in links {
        let find = |r: &str| {
            port_index.get(r).copied().ok_or_else(|| match r.split_once('.') {
                Some((id, port)) => match insts.iter().find(|i| i.id == id) {
                    Some(i) => format!("{id} has no port `{port}` (its ports: {})", i.comp.ports.iter().map(|p| p.name.as_str()).collect::<Vec<_>>().join(", ")),
                    None => format!("there is no physical component `{id}`"),
                },
                None => format!("a link end is `block.port`, not `{r}`"),
            })
        };
        let (ka, kb) = (find(a)?, find(b)?);
        let (ca, cb) = (&insts[port_ids[ka].0].comp.ports[port_ids[ka].1], &insts[port_ids[kb].0].comp.ports[port_ids[kb].1]);
        if ca.connector != cb.connector {
            return Err(format!("{a} ({}) cannot be connected to {b} ({})", domain_name(&ca.connector), domain_name(&cb.connector)));
        }
        sets.union(ka, kb);
    }
    let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for k in 0..port_ids.len() {
        groups.entry(sets.find(k)).or_default().push(k);
    }
    for group in groups.values() {
        let (ii, pi) = port_ids[group[0]];
        let port = &insts[ii].comp.ports[pi];
        let what = if group.len() == 1 { format!("{} is not connected", port_name(group[0])) } else { format!("the connection of {}", group.iter().map(|&k| port_name(k)).collect::<Vec<_>>().join(", ")) };
        for cv in &port.vars {
            let sym = |k: usize| Expr::sym(&format!("{}.{}", port_name(k), cv.name));
            if cv.flow {
                eqs.push(Equation { r: Expr::add(group.iter().map(|&k| sym(k)).collect()), origin: format!("{what}: the {} into it add up to 0 ({})", domain_words(&port.connector).1, cv.name) });
            } else {
                for &k in &group[1..] {
                    eqs.push(Equation { r: Expr::add(vec![sym(group[0]), sym(k).neg()]), origin: format!("{what}: equal {}", cv.name) });
                }
            }
        }
    }

    // every circuit needs a ground
    let mut islands = Sets::new(insts.len());
    for group in groups.values() {
        for &k in &group[1..] {
            islands.union(port_ids[group[0]].0, port_ids[k].0);
        }
    }
    let mut grounded: HashMap<usize, bool> = HashMap::new();
    for (ii, inst) in insts.iter().enumerate() {
        if inst.comp.ports.iter().any(|p| p.connector == "Pin") {
            let root = islands.find(ii);
            *grounded.entry(root).or_default() |= inst.comp.name == "Ground";
        }
    }
    if let Some((&root, _)) = grounded.iter().find(|(_, &g)| !g) {
        let island: Vec<&str> = (0..insts.len()).filter(|&i| islands.find(i) == root && insts[i].comp.ports.iter().any(|p| p.connector == "Pin")).map(|i| insts[i].id).collect();
        return Err(format!("the circuit of {} has no Ground: add a Ground component and connect it to the circuit", island.join(", ")));
    }

    // alias elimination; what each equation was made of and each alias's equation are kept
    // to name the parts of a contradiction
    let mut alias: Vec<(usize, Expr)> = Vec::new();
    let mut alias_of: HashMap<usize, usize> = HashMap::new(); // var -> index in `alias`
    let syms_of = |r: &Expr| -> BTreeSet<String> { r.symbols().iter().filter_map(|s| s.as_sym().map(str::to_string)).collect() };
    let mut made_of: Vec<BTreeSet<String>> = eqs.iter().map(|e| syms_of(&e.r)).collect();
    // (origin, symbols, whether it fixes its variable to parameters alone)
    let mut alias_src: Vec<(String, BTreeSet<String>, bool)> = Vec::new();
    loop {
        let mut changed = false;
        let mut k = 0;
        while k < eqs.len() {
            let before = syms_of(&eqs[k].r);
            made_of[k].extend(before);
            substitute(&mut eqs[k].r, &alias, &alias_of, &names)?;
            if eqs[k].r.is_zero() {
                eqs.remove(k);
                made_of.remove(k);
                continue;
            }
            if let Some((v, val)) = find_alias(&eqs[k].r, &names) {
                for (_, existing) in alias.iter_mut() {
                    if !existing.free_of(&Expr::sym(&names.vars[v].name)) {
                        *existing = subs_many(existing, &[(Expr::sym(&names.vars[v].name), val.clone())]);
                    }
                }
                check_starts(v, &val, &names)?;
                pass_start(v, &val, &mut names);
                // as written it held one variable and parameters: it fixes that variable
                let fixes = made_of[k].iter().filter(|s| matches!(names.kind(s), Kind::Var(_))).count() <= 1;
                alias_of.insert(v, alias.len());
                alias.push((v, val));
                alias_src.push((eqs[k].origin.clone(), made_of[k].clone(), fixes));
                eqs.remove(k);
                made_of.remove(k);
                changed = true;
                continue;
            }
            k += 1;
        }
        if !changed {
            break;
        }
    }
    for (k, e) in eqs.iter().enumerate() {
        if e.r.symbols().iter().all(|s| matches!(names.kind(s.as_sym().unwrap_or_default()), Kind::Param)) {
            // the equations it was reduced with, through the aliases it used
            let mut origins = vec![(e.origin.clone(), false)];
            let mut seen = BTreeSet::new();
            let mut todo: Vec<String> = made_of[k].iter().cloned().collect();
            let mut connector = None;
            while let Some(sy) = todo.pop() {
                if connector.is_none() {
                    if let Some(c) = sy.rsplit_once('.').and_then(|(port, _)| port_index.get(port)).map(|&q| insts[port_ids[q].0].comp.ports[port_ids[q].1].connector.clone()) {
                        connector = Some(c);
                    }
                }
                if let Kind::Var(v) = names.kind(&sy) {
                    if let Some(&ai) = alias_of.get(&v) {
                        if seen.insert(ai) {
                            origins.push((alias_src[ai].0.clone(), alias_src[ai].2));
                            todo.extend(alias_src[ai].1.iter().cloned());
                        }
                    }
                }
            }
            return Err(contradiction(&origins, connector.as_deref().unwrap_or("")));
        }
    }

    for e in initial.iter_mut() {
        substitute(&mut e.r, &alias, &alias_of, &names)?;
    }
    for e in eqs.iter().chain(&initial) {
        for s in e.r.symbols() {
            if names.kind(s.as_sym().unwrap_or_default()) == Kind::Other {
                return Err(format!("{}: `{s}` is unknown", e.origin));
            }
        }
    }
    let n_in = names.inputs.len();
    let live: Vec<usize> = (0..names.vars.len()).filter(|v| !alias_of.contains_key(v)).collect();
    if eqs.len() != live.len() {
        return Err(diagnose(&eqs, &names, &live, &members, false));
    }

    // index reduction: differentiate equations until every one has a highest derivative of its own
    let mut pant = Pantelides::new(&eqs, &names);
    if !pant.run(&mut eqs, &names)? {
        return Err(diagnose(&eqs[..pant.n_orig], &names, &live, &members, true));
    }

    // dummy derivatives: in each set of differentiated equations, as many derivatives become
    // algebraic as there are equations; the rest stay states
    let guess_of = |s: &str| -> f64 {
        match names.kind(s) {
            Kind::Var(v) => names.vars[v].start.unwrap_or(0.0),
            Kind::Param => names.params[s],
            Kind::Mode(k) => names.modes.borrow()[k].start,
            _ => 0.0,
        }
    };
    let mut dummies: BTreeSet<(usize, u32)> = BTreeSet::new();
    let mut g: Vec<usize> = (0..eqs.len()).filter(|&e| pant.child[e].is_none() && pant.level[e] >= 1).collect();
    let mut allowed: Option<BTreeSet<(usize, u32)>> = None;
    let mut top_sel: Option<(Vec<usize>, Vec<Col>, Vec<Col>)> = None;
    while !g.is_empty() {
        let mut cols: Vec<(usize, u32)> = Vec::new();
        for &e in &g {
            for &(v, k) in &pant.vars[e] {
                let ok = match &allowed {
                    Some(a) => a.contains(&(v, k)),
                    None => k >= 1 && k == pant.amax[&v],
                };
                if ok && !cols.contains(&(v, k)) {
                    cols.push((v, k));
                }
            }
        }
        let chosen = match (force, &top_sel) {
            (Some(f), None) => f.to_vec(),
            _ => select_columns(&g, &cols, &eqs, &names, &guess_of).ok_or_else(|| diagnose(&eqs[..pant.n_orig], &names, &live, &members, true))?,
        };
        if top_sel.is_none() {
            top_sel = Some((g.clone(), cols.clone(), chosen.clone()));
        }
        dummies.extend(chosen.iter().copied());
        g = g.iter().filter_map(|&e| pant.parent[e]).filter(|&p| pant.level[p] >= 1).collect();
        allowed = Some(chosen.iter().filter(|(_, k)| *k >= 2).map(|&(v, k)| (v, k - 1)).collect());
    }

    // states: derivatives (of order 0 and up) whose next derivative is not a dummy
    let mut states: Vec<(usize, u32)> = Vec::new();
    let mut unknowns: Vec<(usize, u32)> = Vec::new();
    for &v in &live {
        let a = pant.amax.get(&v).copied().unwrap_or(0);
        for k in 0..=a {
            if k < a && !dummies.contains(&(v, k + 1)) {
                states.push((v, k));
            } else {
                unknowns.push((v, k));
            }
        }
    }
    let sym = |&(v, k): &(usize, u32)| dname(&names.vars[v].name, k);
    if unknowns.len() != eqs.len() {
        return Err(diagnose(&eqs[..pant.n_orig], &names, &live, &members, true));
    }

    // slots: inputs, states, unknowns
    let mut slot: HashMap<String, usize> = HashMap::new();
    for (name, &k) in &names.inputs {
        slot.insert(name.clone(), k);
    }
    for (k, s) in states.iter().enumerate() {
        slot.insert(sym(s), n_in + k);
    }
    let base = n_in + states.len();
    for (k, s) in unknowns.iter().enumerate() {
        slot.insert(sym(s), base + k);
    }
    let mode_base = base + unknowns.len();
    let n_modes = names.modes.borrow().len();
    for (k, m) in names.modes.borrow().iter().enumerate() {
        slot.insert(m.name.clone(), mode_base + k);
    }
    let n_slots = mode_base + n_modes;
    let is_mode = |s: &str| matches!(names.kind(s), Kind::Mode(_));
    let leaf = |s: &str| -> Result<Leaf, String> {
        if let Some(&k) = slot.get(s) {
            return Ok(Leaf::Slot(k));
        }
        names.params.get(s).map(|&x| Leaf::Value(x)).ok_or_else(|| format!("`{s}` has no value"))
    };
    let unknown_slots: Vec<(String, usize)> = unknowns.iter().map(|u| (sym(u), slot[&sym(u)])).collect();
    let all: Vec<&Equation> = eqs.iter().collect();
    let steps = match plan(&all, &unknown_slots, &leaf, &is_mode)? {
        Ok(s) => s,
        Err(_) => return Err(diagnose(&eqs[..pant.n_orig], &names, &live, &members, true)),
    };

    // the partial derivatives by the inputs, states and unknowns, for the exact Jacobian
    let partials = |e: &Expr| -> Result<Vec<(usize, Tape)>, String> {
        let mut out = Vec::new();
        for s in e.symbols() {
            if let Some(&k) = slot.get(s.as_sym().unwrap_or_default()) {
                if k < mode_base {
                    out.push((k, Tape::new(&diff(e, &s), &leaf)?));
                }
            }
        }
        Ok(out)
    };
    // the equations in the order of their unknowns
    let mut jac_eqs: Vec<Vec<(usize, Tape)>> = vec![Vec::new(); eqs.len()];
    {
        let index: HashMap<&str, usize> = unknown_slots.iter().enumerate().map(|(k, (s, _))| (s.as_str(), k)).collect();
        let incidence: Vec<Vec<usize>> = eqs.iter().map(|e| {
            let mut v: Vec<usize> = e.r.symbols().iter().filter_map(|s| index.get(s.as_sym().unwrap_or_default()).copied()).collect();
            v.sort_unstable();
            v.dedup();
            v
        }).collect();
        // any order works (Jz is solved as a whole), but a matched order keeps the pivots large
        let (eq_of, _) = matching(&incidence, unknown_slots.len());
        for (u, e) in eq_of.iter().enumerate() {
            let e = e.expect("the plan matched every unknown");
            jac_eqs[u] = partials(&eqs[e].r).map_err(|m| format!("{}: {m}", eqs[e].origin))?;
        }
    }

    // outputs, through the aliases; then the probes
    let mut outputs = Vec::new();
    let mut jac_out = Vec::new();
    let mut output_names = Vec::new();
    for name in &outputs_named {
        let v = names.var_index[name];
        let e = match alias_of.get(&v) {
            Some(&a) => alias[a].1.clone(),
            None => Expr::sym(name),
        };
        outputs.push(Tape::new(&e, &leaf).map_err(|m| format!("the output {name}: {m}"))?);
        jac_out.push(partials(&e)?);
        output_names.push(name.clone());
    }
    for name in &opts.probes {
        let e = match names.var_index.get(name) {
            Some(&v) => match alias_of.get(&v) {
                Some(&a) => alias[a].1.clone(),
                None => Expr::sym(name),
            },
            None if names.mode_index.borrow().contains_key(name) => Expr::sym(name),
            None => {
                let (id, var) = name.split_once('.').unwrap_or((name, ""));
                let known: Vec<String> = names.vars.iter().filter_map(|v| v.name.strip_prefix(&format!("{id}.")).map(str::to_string)).chain(names.modes.borrow().iter().filter_map(|m| m.name.strip_prefix(&format!("{id}.")).filter(|n| !n.starts_with('$')).map(str::to_string))).collect();
                return Err(if known.is_empty() { format!("the probe {name}: there is no component {id} in this network") } else { format!("the probe {name}: {id} has no variable `{var}` (its variables: {})", known.join(", ")) });
            }
        };
        outputs.push(Tape::new(&e, &leaf).map_err(|m| format!("the probe {name}: {m}"))?);
        jac_out.push(partials(&e)?);
        output_names.push(name.clone());
    }

    // the modes' rules and their crossing functions
    let mut cross: Vec<Tape> = Vec::new();
    let mut rules = Vec::new();
    let mode_list: Vec<(String, Option<(String, Ex)>)> = names.modes.borrow().iter().map(|m| (m.name.clone(), m.rule.clone())).collect();
    for (name, r) in &mode_list {
        let (id, e) = r.as_ref().expect("checked above");
        let inst = insts.iter().find(|i| i.id == id).expect("a member");
        let mut real = |a: &Ex, b: &Ex| -> Result<usize, String> {
            let mut g = residual(a, b, id, inst.comp, &names)?;
            substitute(&mut g, &alias, &alias_of, &names)?;
            cross.push(Tape::new(&g, &leaf)?);
            Ok(cross.len() - 1)
        };
        let d = rule(e, id, inst.comp, &names, &mut real).map_err(|m| format!("{id} ({}): the condition `{e}` of {name}: {m}", inst.comp.name))?;
        rules.push(d);
    }
    if names.modes.borrow().len() != n_modes {
        return Err("a condition inside the condition of a Boolean variable is not supported".into());
    }

    // which outputs an input reaches without passing a state
    let mut deps: Vec<BTreeSet<usize>> = (0..n_slots).map(|s| if s < n_in { BTreeSet::from([s]) } else { BTreeSet::new() }).collect();
    for step in &steps {
        let (targets, tapes) = step.parts();
        let mut d = BTreeSet::new();
        for t in tapes {
            for s in t.slots() {
                if !targets.contains(&s) {
                    d.extend(deps[s].iter().copied());
                }
            }
        }
        for s in targets {
            deps[s] = d.clone();
        }
    }
    let out_deps: Vec<BTreeSet<usize>> = outputs.iter().map(|t| t.slots().flat_map(|s| deps[s].iter().copied()).collect()).collect();
    let (tap, main): (Vec<usize>, Vec<usize>) = (0..outputs.len()).partition(|&k| !out_deps[k].is_empty());
    let (main, tap) = if main.is_empty() { (tap, vec![]) } else { (main, tap) };
    let ft = |which: &[usize]| {
        let mut f = vec![false; n_in];
        for &k in which {
            for &p in &out_deps[k] {
                f[p] = true;
            }
        }
        f
    };
    let (feedthrough, tap_feedthrough) = (ft(&main), ft(&tap));

    // initialization: the equations, the initial equations, and start values (or a steady
    // state) for as many of the variables as needed, solved for states and unknowns together
    let mut init_eqs: Vec<Equation> = eqs.iter().map(|e| Equation { r: e.r.clone(), origin: e.origin.clone() }).collect();
    init_eqs.extend(initial);
    if opts.steady {
        for s in &states {
            let (v, k) = *s;
            init_eqs.push(Equation { r: Expr::sym(&dname(&names.vars[v].name, k + 1)), origin: format!("steady start: der({}) = 0", sym(s)) });
        }
    }
    let mut init_unknowns: Vec<(String, usize)> = states.iter().map(|s| (sym(s), slot[&sym(s)])).collect();
    init_unknowns.extend(unknown_slots.iter().cloned());
    let mut candidates: Vec<((usize, u32), bool)> = Vec::new(); // (variable, must hold)
    let push = |c: (usize, u32), must: bool, list: &mut Vec<((usize, u32), bool)>| {
        if !list.iter().any(|(x, _)| *x == c) {
            list.push((c, must));
        }
    };
    if !opts.steady {
        for &v in &live {
            if names.vars[v].fixed {
                push((v, 0), true, &mut candidates);
            }
        }
        for user in [true, false] {
            for s in &states {
                if s.1 == 0 && names.vars[s.0].explicit_start && names.vars[s.0].user_start >= user {
                    push(*s, false, &mut candidates);
                }
            }
            for &v in &live {
                if names.vars[v].explicit_start && names.vars[v].user_start >= user {
                    push((v, 0), false, &mut candidates);
                }
            }
        }
        for &v in &live {
            if names.vars[v].explicit_start {
                push((v, 0), false, &mut candidates);
            }
        }
        for s in &states {
            push(*s, false, &mut candidates);
        }
    }
    let index: HashMap<&str, usize> = init_unknowns.iter().enumerate().map(|(k, (s, _))| (s.as_str(), k)).collect();
    let incid = |e: &Equation| -> Vec<usize> {
        let mut v: Vec<usize> = e.r.symbols().iter().filter_map(|s| index.get(s.as_sym().unwrap_or_default()).copied()).collect();
        v.sort_unstable();
        v.dedup();
        v
    };
    let mut inc: Vec<Vec<usize>> = init_eqs.iter().map(incid).collect();
    let (mut eq_of, mut var_of) = matching(&inc, init_unknowns.len());
    if let Some(e) = (0..init_eqs.len()).find(|&e| var_of[e].is_none()) {
        return Err(format!(
            "the initial conditions of the network of {} conflict: {} cannot hold as well, because the other equations already determine everything it reads; remove it (or the start value, fixed = true or steady start that it comes from)",
            members.join(", "),
            init_eqs[e].origin
        ));
    }
    for ((v, k), must) in candidates {
        if eq_of.iter().all(Option::is_some) {
            break;
        }
        let name = dname(&names.vars[v].name, k);
        let start = if k == 0 { names.vars[v].start.unwrap_or(0.0) } else { 0.0 };
        let e = Equation { r: Expr::add(vec![Expr::sym(&name), Expr::float(-start)]), origin: format!("start value {name} = {start}") };
        inc.push(incid(&e));
        var_of.push(None);
        let at = inc.len() - 1;
        if augment(at, &inc, &mut eq_of, &mut var_of, &mut vec![usize::MAX; init_unknowns.len()]) {
            init_eqs.push(e);
        } else {
            inc.pop();
            var_of.pop();
            if must {
                let id = names.vars[v].name.split('.').next().unwrap_or_default().to_string();
                return Err(format!(
                    "{name} has fixed = true, but the other equations already determine it (a source, or a part joined rigidly to one that is fixed): take fixed = true away from {id}, or remove what sets it"
                ));
            }
        }
    }
    if let Some(u) = (0..init_unknowns.len()).find(|&u| eq_of[u].is_none()) {
        let name = &init_unknowns[u].0;
        let how = names.var_index.get(name.as_str()).map_or_else(|| format!("the start value of {name}"), |&v| names.vars[v].set_start());
        return Err(format!("the network of {} has no initial value for {name}: set {how}", members.join(", ")));
    }
    let init_refs: Vec<&Equation> = init_eqs.iter().collect();
    let init_steps = match plan(&init_refs, &init_unknowns, &leaf, &is_mode)? {
        Ok(s) => s,
        Err((ue, uv)) => {
            let eqs_left: Vec<&str> = ue.iter().take(4).map(|&e| init_refs[e].origin.as_str()).collect();
            let vars_left: Vec<&str> = uv.iter().take(6).map(|&u| init_unknowns[u].0.as_str()).collect();
            return Err(format!(
                "the initial conditions of the network of {} are singular{}{}: change the start values (or fixed = true) there",
                members.join(", "),
                if eqs_left.is_empty() { String::new() } else { format!(": {} fix what is already fixed", eqs_left.join("; ")) },
                if vars_left.is_empty() { String::new() } else { format!(", and {} is left free", vars_left.join(", ")) }
            ));
        }
    };

    let der_slots = states.iter().map(|&(v, k)| slot[&dname(&names.vars[v].name, k + 1)]).collect();
    let mut guess = vec![0.0; n_slots];
    for (name, &s) in &slot {
        if let Some((v, 0)) = names.order(name) {
            if let Some(x) = names.vars[v].start {
                guess[s] = x;
            }
        }
    }
    // the pivot block of the highest differentiated equations, for dynamic state selection
    let top = match top_sel {
        Some((g, cols, chosen)) => {
            let mut varies = false;
            let mut jac = Vec::new();
            for &e in &g {
                let mut row = Vec::new();
                for &(v, k) in &cols {
                    let d = diff(&eqs[e].r, &Expr::sym(&dname(&names.vars[v].name, k)));
                    // only the chosen dummies' block decides whether the choice can turn bad
                    varies |= chosen.contains(&(v, k)) && d.symbols().iter().any(|s| !matches!(names.kind(s.as_sym().unwrap_or_default()), Kind::Param));
                    row.push(Tape::new(&d, &leaf)?);
                }
                jac.push(row);
            }
            Some((cols, chosen, jac, varies))
        }
        None => None,
    };
    let m_start: Vec<i64> = names.modes.borrow().iter().map(|m| m.start.round() as i64).collect();
    let mut net = Network {
        sel: None,
        variants: Vec::new(),
        base,
        jac_eqs,
        jac_out,
        output_names,
        mode_base,
        mode_names: mode_list.iter().map(|m| m.0.clone()).collect(),
        mode_bool: insts.iter().flat_map(|i| i.comp.vars.iter().filter(|v| v.boolean).map(move |v| format!("{}.{}", i.id, v.name))).collect(),
        zero_params: { let mut z: Vec<String> = names.params.iter().filter(|(_, &x)| x == 0.0).map(|(n, _)| n.clone()).collect(); z.sort(); z },
        m0: m_start.clone(),
        rules,
        cross,
        members,
        state_names: states.iter().map(sym).collect(),
        x0: vec![0.0; states.len()],
        n_in,
        uses_time,
        n_slots,
        steps,
        init_steps,
        der_slots,
        outputs,
        feedthrough,
        main,
        tap,
        tap_feedthrough,
        guess0: guess.clone(),
        guess: Mutex::new(guess),
    };
    let mut m = m_start;
    match net.initial(&vec![0.0; n_in], &mut m) {
        Some(x0) => {
            net.x0 = x0;
            net.m0 = m;
        }
        // a variant of dynamic state selection never starts the run
        None if n_in > 0 || force.is_some() => net.x0 = states.iter().map(|&(v, k)| if k == 0 { names.vars[v].start.unwrap_or(0.0) } else { 0.0 }).collect(),
        None => return Err(format!("no consistent initial values found for the network of {}: check the start values", net.members.join(", "))),
    }
    // the guesses the settling above found are where every run starts
    net.guess0 = net.guess.lock().map(|g| g.clone()).unwrap_or_else(|_| net.guess0.clone());
    Ok(Built { net, slot, top })
}

/// Options of a network.
#[derive(Clone, Debug, Default)]
pub struct Options {
    /// Start in a steady state (all state derivatives zero) instead of at the start values.
    pub steady: bool,
    /// Variables given as extra outputs after the components' own (`C1.v`, `R1.p.v`).
    pub probes: Vec<String>,
}

/// Index reduction by Pantelides' algorithm: equations are differentiated until a matching
/// assigns every (highest-version) equation a highest derivative of its own.
struct Pantelides {
    n_orig: usize,
    /// Variable derivatives in each equation.
    vars: Vec<Vec<(usize, u32)>>,
    /// The highest derivative order of each variable.
    amax: HashMap<usize, u32>,
    parent: Vec<Option<usize>>,
    child: Vec<Option<usize>>,
    /// How often each equation was differentiated.
    level: Vec<u32>,
    assign: HashMap<(usize, u32), usize>,
    eq_var: Vec<Option<(usize, u32)>>,
}

impl Pantelides {
    fn new(eqs: &[Equation], names: &Names) -> Pantelides {
        let vars: Vec<Vec<(usize, u32)>> = eqs.iter().map(|e| Self::incidence(&e.r, names)).collect();
        let mut amax = HashMap::new();
        for vs in &vars {
            for &(v, k) in vs {
                let a = amax.entry(v).or_insert(0);
                *a = (*a).max(k);
            }
        }
        let n = eqs.len();
        Pantelides { n_orig: n, vars, amax, parent: vec![None; n], child: vec![None; n], level: vec![0; n], assign: HashMap::new(), eq_var: vec![None; n] }
    }

    fn incidence(r: &Expr, names: &Names) -> Vec<(usize, u32)> {
        let mut v: Vec<(usize, u32)> = r.symbols().iter().filter_map(|s| names.order(s.as_sym().unwrap_or_default())).collect();
        v.sort_unstable();
        v.dedup();
        v
    }

    fn highest(&self, j: (usize, u32)) -> bool {
        self.amax.get(&j.0).copied().unwrap_or(0) == j.1
    }

    fn augment(&mut self, i: usize, ceq: &mut Vec<usize>, cvar: &mut BTreeSet<(usize, u32)>) -> bool {
        ceq.push(i);
        let vs: Vec<(usize, u32)> = self.vars[i].iter().copied().filter(|&j| self.highest(j)).collect();
        for &j in &vs {
            if let std::collections::hash_map::Entry::Vacant(e) = self.assign.entry(j) {
                e.insert(i);
                self.eq_var[i] = Some(j);
                return true;
            }
        }
        for &j in &vs {
            if cvar.insert(j) {
                let k = self.assign[&j];
                if self.augment(k, ceq, cvar) {
                    self.assign.insert(j, i);
                    self.eq_var[i] = Some(j);
                    return true;
                }
            }
        }
        false
    }

    /// Returns false when the network is structurally singular.
    fn run(&mut self, eqs: &mut Vec<Equation>, names: &Names) -> Result<bool, String> {
        let limit = 8 * self.n_orig + 16;
        for k0 in 0..self.n_orig {
            let mut i = k0;
            while let Some(c) = self.child[i] {
                i = c;
            }
            if self.eq_var[i].is_some() {
                continue;
            }
            loop {
                let (mut ceq, mut cvar) = (Vec::new(), BTreeSet::new());
                if self.augment(i, &mut ceq, &mut cvar) {
                    break;
                }
                if eqs.len() > limit || ceq.iter().any(|&e| self.level[e] >= 4) {
                    return Ok(false);
                }
                // differentiate the colored variables and equations
                for &(v, _) in &cvar {
                    *self.amax.get_mut(&v).unwrap() += 1;
                }
                let mut new_of: HashMap<usize, usize> = HashMap::new();
                for &l in &ceq {
                    let r = names.der(&eqs[l].r).map_err(|m| format!("{}: {m}", eqs[l].origin))?;
                    let n = eqs.len();
                    eqs.push(Equation { r, origin: format!("d/dt of {}", eqs[l].origin) });
                    let inc = Self::incidence(&eqs[n].r, names);
                    for &(v, k) in &inc {
                        let a = self.amax.entry(v).or_insert(0);
                        *a = (*a).max(k);
                    }
                    self.vars.push(inc);
                    self.parent.push(Some(l));
                    self.child.push(None);
                    self.level.push(self.level[l] + 1);
                    self.eq_var.push(None);
                    self.child[l] = Some(n);
                    new_of.insert(l, n);
                }
                for &(v, k) in &cvar {
                    if let Some(e) = self.assign.remove(&(v, k)) {
                        self.eq_var[e] = None;
                        let ne = new_of[&e];
                        self.assign.insert((v, k + 1), ne);
                        self.eq_var[ne] = Some((v, k + 1));
                    }
                }
                i = new_of[&i];
            }
        }
        Ok(true)
    }
}

/// Choose `g.len()` of `cols` so that the Jacobian of the equations `g` with respect to them
/// is nonsingular: the largest pivots at the start values first, then by structure.
fn select_columns(g: &[usize], cols: &[(usize, u32)], eqs: &[Equation], names: &Names, guess: &dyn Fn(&str) -> f64) -> Option<Vec<(usize, u32)>> {
    let (n, m) = (g.len(), cols.len());
    if m < n {
        return None;
    }
    let syms: Vec<Expr> = cols.iter().map(|&(v, k)| Expr::sym(&dname(&names.vars[v].name, k))).collect();
    let mut structural = vec![vec![false; m]; n];
    let mut jac = vec![vec![0.0; m]; n];
    let mut stack = Vec::new();
    let value = |s: &str| Ok(Leaf::Value(guess(s)));
    for (r, &e) in g.iter().enumerate() {
        for (c, x) in syms.iter().enumerate() {
            let d = diff(&eqs[e].r, x);
            if !d.is_zero() {
                structural[r][c] = true;
                jac[r][c] = Tape::new(&d, &value).map(|t| t.eval(&[], &mut stack)).unwrap_or(0.0);
                if !jac[r][c].is_finite() {
                    jac[r][c] = 0.0;
                }
            }
        }
    }
    // numeric: full pivoting, first among the columns of variables not preferred as states
    // (a preferred state becomes a dummy only where nothing else can)
    let prefer: Vec<bool> = cols.iter().map(|&(v, _)| names.vars[v].prefer).collect();
    let (mut rows, mut free): (Vec<usize>, Vec<usize>) = ((0..n).collect(), (0..m).collect());
    let mut chosen = Vec::new();
    let mut a = jac.clone();
    let scale = jac.iter().flatten().fold(0.0f64, |x, y| x.max(y.abs()));
    let mut all = !prefer.iter().any(|&p| p);
    while !rows.is_empty() {
        let mut best = (0.0, 0, 0);
        for &r in &rows {
            for &c in &free {
                if (all || !prefer[c]) && a[r][c].abs() > best.0 {
                    best = (a[r][c].abs(), r, c);
                }
            }
        }
        if !all && best.0 <= 1e-8 * scale {
            all = true;
            continue;
        }
        if best.0 <= 1e-12 {
            break;
        }
        let (_, pr, pc) = best;
        for &r in &rows {
            if r != pr {
                let f = a[r][pc] / a[pr][pc];
                for c in 0..m {
                    a[r][c] -= f * a[pr][c];
                }
            }
        }
        rows.retain(|&r| r != pr);
        free.retain(|&c| c != pc);
        chosen.push(pc);
    }
    if !rows.is_empty() {
        // singular at the start values: by structure, the larger entries first
        let inc: Vec<Vec<usize>> = (0..n)
            .map(|r| {
                let mut cs: Vec<usize> = (0..m).filter(|&c| structural[r][c]).collect();
                cs.sort_by(|&x, &y| prefer[x].cmp(&prefer[y]).then(jac[r][y].abs().total_cmp(&jac[r][x].abs())));
                cs
            })
            .collect();
        let (eq_of, var_of) = matching(&inc, m);
        if var_of.iter().any(Option::is_none) {
            return None;
        }
        chosen = (0..m).filter(|&c| eq_of[c].is_some()).collect();
    }
    Some(chosen.into_iter().map(|c| cols[c]).collect())
}

/// Match equations to unknowns, sort them into blocks and solve each block (see the module
/// docs). The inner error lists the unmatched equations and unknowns.
#[allow(clippy::type_complexity)]
fn plan(eqs: &[&Equation], unknowns: &[(String, usize)], leaf: &dyn Fn(&str) -> Result<Leaf, String>, is_mode: &dyn Fn(&str) -> bool) -> Result<Result<Vec<Step>, (Vec<usize>, Vec<usize>)>, String> {
    let index: HashMap<&str, usize> = unknowns.iter().enumerate().map(|(k, (s, _))| (s.as_str(), k)).collect();
    let incidence: Vec<Vec<usize>> = eqs
        .iter()
        .map(|e| {
            let mut v: Vec<usize> = e.r.symbols().iter().filter_map(|s| index.get(s.as_sym().unwrap_or_default()).copied()).collect();
            v.sort_unstable();
            v.dedup();
            v
        })
        .collect();
    let (eq_of, var_of) = matching(&incidence, unknowns.len());
    let ue: Vec<usize> = (0..eqs.len()).filter(|&e| var_of[e].is_none()).collect();
    let uv: Vec<usize> = (0..unknowns.len()).filter(|&u| eq_of[u].is_none()).collect();
    if !ue.is_empty() || !uv.is_empty() {
        return Ok(Err((ue, uv)));
    }
    let mut steps = Vec::new();
    for blk in tarjan(&incidence, &eq_of, &var_of) {
        let vars: Vec<usize> = blk.iter().map(|&e| var_of[e].unwrap()).collect();
        let syms: Vec<Expr> = vars.iter().map(|&u| Expr::sym(&unknowns[u].0)).collect();
        let slots: Vec<usize> = vars.iter().map(|&u| unknowns[u].1).collect();
        let tape = |x: &Expr, e: usize| Tape::new(x, leaf).map_err(|m| format!("{}: {m}", eqs[e].origin));
        if blk.len() == 1 {
            let (e, x) = (blk[0], &syms[0]);
            let r = &eqs[e].r;
            let d = diff(r, x);
            let moded = d.symbols().iter().any(|s| is_mode(s.as_sym().unwrap_or_default()));
            if d.free_of(x) && moded {
                // the coefficient changes with the modes: solved as it is evaluated (an error,
                // not a division by zero, if it vanishes in some mode)
                let rest = subs_many(r, &[(x.clone(), Expr::zero())]);
                steps.push(Step::Linear { slots, a: vec![tape(&d, e)?], b: vec![tape(&rest.neg(), e)?], eqs: vec![eqs[e].origin.clone()] });
            } else if d.free_of(x) {
                let rest = subs_many(r, &[(x.clone(), Expr::zero())]);
                let sol = Expr::mul(vec![Expr::int(-1), rest, d.recip()]);
                steps.push(Step::Assign(slots[0], tape(&sol, e)?));
            } else {
                steps.push(Step::Newton { slots, f: vec![tape(r, e)?], jac: vec![tape(&d, e)?], eqs: vec![eqs[e].origin.clone()] });
            }
            continue;
        }
        let n = blk.len();
        let mut jac = Vec::new();
        let mut linear = true;
        for &e in &blk {
            for x in &syms {
                let d = diff(&eqs[e].r, x);
                linear &= syms.iter().all(|y| d.free_of(y));
                jac.push(d);
            }
        }
        let jac_t = jac.iter().enumerate().map(|(k, d)| tape(d, blk[k / n])).collect::<Result<Vec<_>, _>>()?;
        if linear {
            let zero: Vec<(Expr, Expr)> = syms.iter().map(|x| (x.clone(), Expr::zero())).collect();
            let b = blk.iter().map(|&e| tape(&subs_many(&eqs[e].r, &zero).neg(), e)).collect::<Result<Vec<_>, _>>()?;
            steps.push(Step::Linear { slots, a: jac_t, b, eqs: blk.iter().map(|&e| eqs[e].origin.clone()).collect() });
        } else {
            let f = blk.iter().map(|&e| tape(&eqs[e].r, e)).collect::<Result<Vec<_>, _>>()?;
            steps.push(Step::Newton { slots, f, jac: jac_t, eqs: blk.iter().map(|&e| eqs[e].origin.clone()).collect() });
        }
    }
    Ok(Ok(steps))
}

/// What a connector's potential and flow are called, and the element that joins two points.
fn domain_words(connector: &str) -> (&'static str, &'static str, &'static str) {
    match connector {
        "Pin" => ("voltage", "currents", "resistor"),
        "Flange" | "Frame" => ("position", "forces", "spring"),
        "RotFlange" => ("angle", "torques", "torsion spring"),
        "HeatPort" => ("temperature", "heat flows", "thermal conductor"),
        "FluidPort" | "GasPort" => ("pressure", "flows", "orifice"),
        _ => ("potential", "flows", "resistance"),
    }
}

/// The message for equations that cannot hold together (the first one, and the ones it was
/// reduced with, each marked if it fixes a variable to parameters alone, as a source does):
/// which components fix the same quantity twice, and what to change.
fn contradiction(origins: &[(String, bool)], connector: &str) -> String {
    let (pot, flows, elem) = domain_words(connector);
    let flow = origins[0].0.contains(" add up to 0");
    let fixing: Vec<&str> = origins[1..].iter().filter(|(_, f)| *f).map(|(o, _)| o.as_str()).collect();
    // the components that fix it (a ground only if nothing else does)
    let mut who: Vec<String> = Vec::new();
    for o in fixing.iter().filter(|o| !o.contains(" (Ground): ")) {
        for id in origin_ids(o) {
            if !who.contains(&id) {
                who.push(id);
            }
        }
    }
    if who.len() < 2 {
        // a component whose equation ties two points (an op amp's inputs) takes part too
        for id in origins.iter().filter(|(o, _)| !o.starts_with("the connection of ") && !o.contains(" (Ground): ")).flat_map(|(o, _)| origin_ids(o)) {
            if !who.contains(&id) {
                who.push(id);
            }
        }
    }
    who.sort();
    let opamp = origins.iter().any(|(o, _)| o.contains(" (IdealOpAmp): "));
    let who = match who.len() {
        0 => "two of its parts".to_string(),
        1 => who[0].clone(),
        n => format!("{} and {}", who[..n - 1].join(", "), who[n - 1]),
    };
    let mut msg = format!("the network contradicts itself: {} cannot hold", origins[0].0);
    if !fixing.is_empty() {
        msg.push_str(&format!(" together with {}", fixing.join("; ")));
    }
    if flow {
        let one = flows.trim_end_matches('s');
        msg.push_str(&format!(". {who} fix the {one} through the same branch (sources in series, or a source with nothing to close its loop): remove one, or put a {elem} across one of them"));
    } else {
        msg.push_str(&format!(". {who} fix the {pot} between the same points (sources in parallel, or two fixed points on one rigid part): remove one, or put a {elem} between them"));
    }
    if opamp {
        msg.push_str(" (an ideal op amp holds its inputs at the same voltage, so it needs feedback from out to in_n, not a source across its inputs)");
    }
    msg
}

/// Rows of the n×n matrix `a` (by rows) that add up to zero with some weights (c with
/// cᵀa ≈ 0): the indices with a weight, or none if the matrix is regular.
fn dependent_rows(n: usize, a: &[f64]) -> Vec<usize> {
    let mut m = a.to_vec();
    let mut t: Vec<f64> = (0..n * n).map(|q| if q / n == q % n { 1.0 } else { 0.0 }).collect();
    let scale = a.iter().fold(0.0_f64, |s, x| s.max(x.abs())).max(f64::MIN_POSITIVE);
    let tol = 1e-10 * scale * n as f64;
    let mut used = vec![false; n];
    for c in 0..n {
        let Some(p) = (0..n).filter(|&r| !used[r]).max_by(|&i, &j| m[i * n + c].abs().total_cmp(&m[j * n + c].abs())) else { break };
        if m[p * n + c].abs() <= tol {
            continue;
        }
        used[p] = true;
        for r in (0..n).filter(|&r| !used[r]) {
            let f = m[r * n + c] / m[p * n + c];
            if f != 0.0 {
                for k in 0..n {
                    m[r * n + k] -= f * m[p * n + k];
                    t[r * n + k] -= f * t[p * n + k];
                }
            }
        }
    }
    let Some(r) = (0..n).find(|&r| !used[r]) else { return Vec::new() };
    let w = &t[r * n..(r + 1) * n];
    let big = w.iter().fold(0.0_f64, |s, x| s.max(x.abs()));
    (0..n).filter(|&k| w[k].abs() > 1e-9 * big).collect()
}

/// The components an equation's origin names (`R1 (Resistor): …`, `the connection of R1.n,
/// C1.p: …`, `d/dt of …`).
fn origin_ids(origin: &str) -> Vec<String> {
    let mut o = origin;
    while let Some(rest) = o.strip_prefix("d/dt of ") {
        o = rest;
    }
    if let Some(rest) = o.strip_prefix("the connection of ") {
        return rest.split(':').next().unwrap_or_default().split(", ").map(|p| p.split('.').next().unwrap_or_default().to_string()).collect();
    }
    if let Some((port, _)) = o.split_once(" is not connected") {
        return vec![port.split('.').next().unwrap_or_default().to_string()];
    }
    o.split_once(" (").map(|(id, _)| vec![id.to_string()]).unwrap_or_default()
}

/// Why a network cannot be solved: the equations and unknowns that the matching of the
/// original (index-1) formulation leaves over.
fn diagnose(eqs: &[Equation], names: &Names, live: &[usize], members: &[String], reduced: bool) -> String {
    let mut states = BTreeSet::new();
    for e in eqs {
        for s in e.r.symbols() {
            if let Kind::Der(v, _) = names.kind(s.as_sym().unwrap_or_default()) {
                states.insert(v);
            }
        }
    }
    let unknown_syms: Vec<String> = live.iter().map(|&v| if states.contains(&v) { der_name(&names.vars[v].name) } else { names.vars[v].name.clone() }).collect();
    let unknown_index: HashMap<&str, usize> = unknown_syms.iter().enumerate().map(|(k, s)| (s.as_str(), k)).collect();
    let incidence: Vec<Vec<usize>> = eqs.iter().map(|e| e.r.symbols().iter().filter_map(|s| unknown_index.get(s.as_sym().unwrap_or_default()).copied()).collect()).collect();
    let (eq_of, var_of) = matching(&incidence, unknown_syms.len());
    let unmatched_eqs: Vec<usize> = (0..eqs.len()).filter(|&e| var_of[e].is_none()).collect();
    let unmatched_vars: Vec<usize> = (0..unknown_syms.len()).filter(|&u| eq_of[u].is_none()).collect();
    let who = members.join(", ");
    let mut msg = if eqs.len() > unknown_syms.len() {
        format!("the physical network of {who} is over-determined ({} equations for {} unknowns)", eqs.len(), unknown_syms.len())
    } else if eqs.len() < unknown_syms.len() {
        format!("the physical network of {who} is under-determined ({} equations for {} unknowns)", eqs.len(), unknown_syms.len())
    } else {
        format!("the physical network of {who} is singular")
    };
    if !unmatched_eqs.is_empty() {
        let shown: Vec<&str> = unmatched_eqs.iter().take(4).map(|&e| eqs[e].origin.as_str()).collect();
        msg.push_str(&format!(". Equations with nothing left to determine: {}", shown.join("; ")));
        if reduced {
            msg.push_str(" (differentiating them does not help either)");
        }
    }
    if !unmatched_vars.is_empty() {
        let shown: Vec<&str> = unmatched_vars.iter().take(6).map(|&u| unknown_syms[u].as_str()).collect();
        msg.push_str(&format!(". Not determined: {}", shown.join(", ")));
        if unmatched_vars.iter().any(|&u| names.var_index.get(&unknown_syms[u]).is_some_and(|&v| names.vars[v].potential_pin)) {
            msg.push_str(" (is a pin left unconnected or a part of the circuit not grounded?)");
        }
    }
    msg
}

pub fn domain_name(connector: &str) -> &str {
    match connector {
        "Pin" => "an electrical pin",
        "Flange" => "a translational flange",
        "RotFlange" => "a rotational flange",
        "FluidPort" => "a hydraulic port",
        "GasPort" => "a pneumatic port",
        "HeatPort" => "a heat port",
        "Frame" => "a planar frame",
        c => c,
    }
}

/// A variable with a start value made equal to ±another with a different one.
fn check_starts(gone: usize, val: &Expr, names: &Names) -> Result<(), String> {
    let g = &names.vars[gone];
    let Some(sg) = g.start.filter(|_| g.explicit_start) else { return Ok(()) };
    let syms = val.symbols();
    let [k] = syms.as_slice() else { return Ok(()) };
    let Kind::Var(kept) = names.kind(k.as_sym().unwrap_or_default()) else { return Ok(()) };
    let kv = &names.vars[kept];
    let (Some(sk), true) = (kv.start, kv.explicit_start) else { return Ok(()) };
    let Some(c) = diff(val, k).as_num().map(|n| n.to_f64()) else { return Ok(()) };
    if subs_many(val, &[(k.clone(), Expr::zero())]).is_zero() && (sg - c * sk).abs() > 1e-12 * (1.0 + sg.abs()) {
        return Err(format!(
            "{} and {} are joined rigidly, so they cannot start at different values ({sg} and {}): give {} and {} values that agree, or leave one of them at its default",
            g.name,
            kv.name,
            c * sk,
            g.set_start(),
            kv.set_start()
        ));
    }
    Ok(())
}

/// The start value of an eliminated variable, as a guess for the one that replaces it.
fn pass_start(gone: usize, val: &Expr, names: &mut Names) {
    let Some(sg) = names.vars[gone].start else { return };
    let syms: Vec<Expr> = val.symbols().into_iter().filter(|s| matches!(names.kind(s.as_sym().unwrap_or_default()), Kind::Var(_))).collect();
    let [k] = syms.as_slice() else { return };
    let Kind::Var(kept) = names.kind(k.as_sym().unwrap_or_default()) else { return };
    if names.vars[kept].start.is_some() {
        return;
    }
    let (Some(c), Ok(rest)) = (diff(val, k).as_num().map(|n| n.to_f64()), Tape::new(&subs_many(val, &[(k.clone(), Expr::zero())]), &|s| names.params.get(s).map(|&x| Leaf::Value(x)).ok_or_else(String::new))) else { return };
    let rest = rest.eval(&[], &mut Vec::new());
    if c != 0.0 && rest.is_finite() {
        names.vars[kept].start = Some((sg - rest) / c);
        names.vars[kept].explicit_start = names.vars[gone].explicit_start;
        names.vars[kept].fixed |= names.vars[gone].fixed;
        names.vars[kept].user_start = names.vars[gone].user_start;
    }
}

/// Replace the eliminated variables (and their derivatives) in `r`.
fn substitute(r: &mut Expr, alias: &[(usize, Expr)], alias_of: &HashMap<usize, usize>, names: &Names) -> Result<(), String> {
    let mut pairs = Vec::new();
    for s in r.symbols() {
        let name = s.as_sym().unwrap_or_default();
        match names.kind(name) {
            Kind::Var(v) => {
                if let Some(&a) = alias_of.get(&v) {
                    pairs.push((s.clone(), alias[a].1.clone()));
                }
            }
            Kind::Der(v, k) => {
                if let Some(&a) = alias_of.get(&v) {
                    let mut d = alias[a].1.clone();
                    for _ in 0..k {
                        d = names.der(&d)?;
                    }
                    pairs.push((s.clone(), d));
                }
            }
            _ => {}
        }
    }
    if !pairs.is_empty() {
        *r = subs_many(r, &pairs);
    }
    Ok(())
}

/// An equation that makes a variable equal to ±another (or an input) plus a constant, or to
/// a constant: the variable to eliminate and its value.
fn find_alias(r: &Expr, names: &Names) -> Option<(usize, Expr)> {
    let mut vars = Vec::new();
    let mut inputs = Vec::new();
    for s in r.symbols() {
        match names.kind(s.as_sym()?) {
            Kind::Var(v) => vars.push((v, s.clone())),
            Kind::Input(_) => inputs.push(s.clone()),
            Kind::Param => {}
            _ => return None,
        }
    }
    let coef = |x: &Expr| diff(r, x).as_num().map(|n| n.to_f64()).filter(|c| *c != 0.0);
    match (vars.as_slice(), inputs.as_slice()) {
        ([(v, x)], []) => {
            let c = coef(x)?;
            let rest = subs_many(r, &[(x.clone(), Expr::zero())]);
            let k = if c.abs() == 1.0 { Expr::int(-c as i128) } else { Expr::float(-1.0 / c) };
            rest.free_of(x).then(|| (*v, Expr::mul(vec![k, rest])))
        }
        ([(v, x)], [u]) => {
            let (cx, cu) = (coef(x)?, coef(u)?);
            if cx.abs() != 1.0 || cu.abs() != 1.0 {
                return None;
            }
            let rest = subs_many(r, &[(x.clone(), Expr::zero()), (u.clone(), Expr::zero())]);
            (rest.free_of(x) && rest.free_of(u)).then(|| (*v, Expr::mul(vec![Expr::int(-cx as i128), Expr::add(vec![Expr::mul(vec![Expr::int(cu as i128), u.clone()]), rest])])))
        }
        ([(va, xa), (vb, xb)], []) => {
            let (ca, cb) = (coef(xa)?, coef(xb)?);
            if ca.abs() != 1.0 || cb.abs() != 1.0 {
                return None;
            }
            let rest = subs_many(r, &[(xa.clone(), Expr::zero()), (xb.clone(), Expr::zero())]);
            if !(rest.free_of(xa) && rest.free_of(xb)) {
                return None;
            }
            // keep the variable with a start value, else the component's own, else the first
            let score = |v: usize| (names.vars[v].prefer, names.vars[v].explicit_start, names.vars[v].own, std::cmp::Reverse(v));
            let (gone, cg, keep, ck) = if score(*va) >= score(*vb) { (*vb, cb, xa, ca) } else { (*va, ca, xb, cb) };
            Some((gone, Expr::mul(vec![Expr::int(-cg as i128), Expr::add(vec![Expr::mul(vec![Expr::int(ck as i128), keep.clone()]), rest])])))
        }
        _ => None,
    }
}

/// Maximum bipartite matching of equations to unknowns (augmenting paths).
/// Returns the equation of each unknown and the unknown of each equation.
fn matching(incidence: &[Vec<usize>], n_vars: usize) -> (Vec<Option<usize>>, Vec<Option<usize>>) {
    let mut eq_of: Vec<Option<usize>> = vec![None; n_vars];
    let mut var_of: Vec<Option<usize>> = vec![None; incidence.len()];
    // cheap first pass
    for (e, vs) in incidence.iter().enumerate() {
        if let Some(&v) = vs.iter().find(|&&v| eq_of[v].is_none()) {
            eq_of[v] = Some(e);
            var_of[e] = Some(v);
        }
    }
    let mut seen = vec![usize::MAX; n_vars];
    for e0 in 0..incidence.len() {
        if var_of[e0].is_none() {
            augment(e0, incidence, &mut eq_of, &mut var_of, &mut seen);
        }
    }
    (eq_of, var_of)
}

/// Look for an augmenting path from the unmatched equation `e0` and apply it.
fn augment(e0: usize, incidence: &[Vec<usize>], eq_of: &mut [Option<usize>], var_of: &mut [Option<usize>], seen: &mut [usize]) -> bool {
    let mut stack: Vec<(usize, usize)> = vec![(e0, 0)];
    let mut path: Vec<usize> = Vec::new(); // the variable each frame takes
    let mut found = false;
    while let Some(&mut (e, ref mut next)) = stack.last_mut() {
        if *next >= incidence[e].len() {
            stack.pop();
            path.pop();
            continue;
        }
        let v = incidence[e][*next];
        *next += 1;
        if seen[v] == e0 {
            continue;
        }
        seen[v] = e0;
        path.push(v);
        match eq_of[v] {
            None => {
                found = true;
                break;
            }
            Some(e2) => stack.push((e2, 0)),
        }
    }
    if found {
        for (k, &(e, _)) in stack.iter().enumerate() {
            eq_of[path[k]] = Some(e);
            var_of[e] = Some(path[k]);
        }
    }
    found
}

/// The strongly connected blocks of the matched equations, in evaluation order.
fn tarjan(incidence: &[Vec<usize>], eq_of: &[Option<usize>], var_of: &[Option<usize>]) -> Vec<Vec<usize>> {
    let n = incidence.len();
    // e depends on the equations that compute its other unknowns
    let succ: Vec<Vec<usize>> = (0..n).map(|e| incidence[e].iter().filter(|&&v| Some(v) != var_of[e]).filter_map(|&v| eq_of[v]).collect()).collect();
    let mut index = vec![usize::MAX; n];
    let mut low = vec![0; n];
    let mut on = vec![false; n];
    let mut st = Vec::new();
    let mut out = Vec::new();
    let mut counter = 0;
    for root in 0..n {
        if index[root] != usize::MAX {
            continue;
        }
        let mut call: Vec<(usize, usize)> = vec![(root, 0)];
        index[root] = counter;
        low[root] = counter;
        counter += 1;
        st.push(root);
        on[root] = true;
        while let Some(&mut (v, ref mut i)) = call.last_mut() {
            if *i < succ[v].len() {
                let w = succ[v][*i];
                *i += 1;
                if index[w] == usize::MAX {
                    index[w] = counter;
                    low[w] = counter;
                    counter += 1;
                    st.push(w);
                    on[w] = true;
                    call.push((w, 0));
                } else if on[w] {
                    low[v] = low[v].min(index[w]);
                }
            } else {
                call.pop();
                if let Some(&(p, _)) = call.last() {
                    low[p] = low[p].min(low[v]);
                }
                if low[v] == index[v] {
                    let mut comp = Vec::new();
                    loop {
                        let w = st.pop().unwrap();
                        on[w] = false;
                        comp.push(w);
                        if w == v {
                            break;
                        }
                    }
                    comp.reverse();
                    out.push(comp);
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matching_and_blocks() {
        // e0: x0 ; e1: x0 x1 ; e2: x1 x2 x3 ; e3: x2 x3  ->  e0, e1, then e2 and e3 together
        let inc = vec![vec![0], vec![0, 1], vec![1, 2, 3], vec![2, 3]];
        let (eq_of, var_of) = matching(&inc, 4);
        assert!(eq_of.iter().all(Option::is_some) && var_of.iter().all(Option::is_some));
        let mut blocks = tarjan(&inc, &eq_of, &var_of);
        blocks.iter_mut().for_each(|b| b.sort());
        assert_eq!(blocks, vec![vec![0], vec![1], vec![2, 3]]);
        // one equation too many: e2 and e3 both only see x1
        let inc = vec![vec![0], vec![0, 1], vec![1], vec![1]];
        let (_, var_of) = matching(&inc, 2);
        assert_eq!(var_of.iter().filter(|v| v.is_none()).count(), 2);
        // a matching that needs an augmenting path: e0 takes x0 first, e1 only has x0
        let inc = vec![vec![0, 1], vec![0]];
        let (eq_of, _) = matching(&inc, 2);
        assert_eq!(eq_of, vec![Some(1), Some(0)]);
    }

    #[test]
    fn solves_a_small_linear_system() {
        let mut m = vec![2.0, 1.0, 1.0, 3.0];
        let mut r = vec![3.0, 5.0];
        assert!(lu_solve(2, &mut m, &mut r));
        assert!((r[0] - 0.8).abs() < 1e-12 && (r[1] - 1.4).abs() < 1e-12);
    }
}
