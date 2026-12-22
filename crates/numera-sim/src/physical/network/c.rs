//! A network as C: the same steps, Newton iterations, mode rules and guesses as
//! [`Network::values`], [`Network::update_modes`] and [`Network::initial`], operation for
//! operation, so the generated code follows the simulator (see `codegen.rs`).
//!
//! For a prefix `p` the code has `p_V` (the values of the last evaluation), `p_G` (the
//! guesses Newton starts from), `p_values(u, x, m)`, and where the network needs them
//! `p_update(u, x, m)` (the event iteration) and `p_initial(u, m, x)` (consistent initial
//! states for the inputs).

use super::{Dx, Network, Step};
use crate::codegen::c_num;
use std::fmt::Write;

impl Network {
    /// The C declarations and functions of this network, named with prefix `p`.
    pub fn c_functions(&self, p: &str) -> String {
        let mut s = String::new();
        let ns = self.n_slots.max(1);
        let (nin, nx, nm) = (self.n_in, self.x0.len(), self.rules.len());
        let _ = writeln!(s, "/* physical network of {} */", self.members.join(", "));
        let _ = writeln!(s, "static real_t {p}_V[{ns}];  /* its values */");
        let _ = writeln!(s, "static real_t {p}_G[{ns}];  /* where Newton starts */");
        let _ = writeln!(s, "static const real_t {p}_G0[{ns}] = {{ {} }};", self.guess_now().iter().map(|x| c_num(*x)).collect::<Vec<_>>().join(", "));
        steps_c(&mut s, &format!("{p}_steps"), &format!("{p}_n"), &self.steps);
        let need_initial = nin > 0;
        if need_initial {
            steps_c(&mut s, &format!("{p}_init_steps"), &format!("{p}_in"), &self.init_steps);
        }
        // values
        let _ = writeln!(s, "static void {p}_values(const real_t *u, const real_t *x, const signed char *m)\n{{");
        let _ = writeln!(s, "    int k;\n    (void)u; (void)x; (void)m;");
        let _ = writeln!(s, "    for (k = 0; k < {}; ++k) {p}_V[k] = {p}_G[k];", self.n_slots);
        self.load_c(&mut s, p, true);
        let _ = writeln!(s, "    if ({p}_steps({p}_V)) {{");
        let _ = writeln!(s, "        int ok = 1;\n        for (k = 0; k < {}; ++k) if (!isfinite({p}_V[k])) ok = 0;", self.n_slots);
        let _ = writeln!(s, "        if (ok) for (k = 0; k < {}; ++k) {p}_G[k] = {p}_V[k];\n    }}\n}}\n", self.n_slots);
        // one round of the event iteration
        if nm > 0 || need_initial {
            let _ = writeln!(s, "static int {p}_next(const real_t *v, signed char *m)\n{{");
            if nm == 0 {
                let _ = writeln!(s, "    (void)v; (void)m;\n    return 0;\n}}\n");
            } else {
                let _ = writeln!(s, "    real_t pre[{nm}], cur[{nm}], r;\n    int k, changed = 0;\n    (void)v;");
                if !self.cross.is_empty() {
                    let _ = writeln!(s, "    real_t g[{}];", self.cross.len());
                    for (k, t) in self.cross.iter().enumerate() {
                        let _ = writeln!(s, "    g[{k}] = {};", t.to_c(&|q| format!("v[{q}]")));
                    }
                }
                let _ = writeln!(s, "    for (k = 0; k < {nm}; ++k) pre[k] = cur[k] = (real_t)m[k];\n    (void)pre;");
                for (k, r) in self.rules.iter().enumerate() {
                    let _ = writeln!(s, "    r = {};  /* {} */\n    if (isfinite(r)) cur[{k}] = round(r);", dx_c(r), self.mode_names[k]);
                }
                let _ = writeln!(s, "    for (k = 0; k < {nm}; ++k) {{ if ((signed char)cur[k] != m[k]) changed = 1; m[k] = (signed char)cur[k]; }}");
                let _ = writeln!(s, "    return changed;\n}}\n");
            }
        }
        if nm > 0 {
            let _ = writeln!(s, "/* At an event: the modes again until they settle; 1 if one changed. */");
            let _ = writeln!(s, "static int {p}_update(const real_t *u, const real_t *x, signed char *m)\n{{");
            let _ = writeln!(s, "    int it, changed = 0;");
            let _ = writeln!(s, "    for (it = 0; it <= {}; ++it) {{", 4 * nm + 2);
            let _ = writeln!(s, "        {p}_values(u, x, m);\n        if (!{p}_next({p}_V, m)) return changed;\n        changed = 1;\n    }}");
            let _ = writeln!(s, "    return changed;\n}}\n");
        }
        if need_initial {
            let _ = writeln!(s, "/* Consistent initial states for the inputs u, with the modes settled; 0 if not found. */");
            let _ = writeln!(s, "static int {p}_initial(const real_t *u, signed char *m, real_t *x)\n{{");
            let _ = writeln!(s, "    signed char mm[{}];\n    int it, k;\n    (void)x;", nm.max(1));
            let _ = writeln!(s, "    for (k = 0; k < {nm}; ++k) mm[k] = m[k];");
            let _ = writeln!(s, "    for (it = 0; it <= {}; ++it) {{", 4 * nm);
            let _ = writeln!(s, "        for (k = 0; k < {}; ++k) {p}_V[k] = {p}_G[k];", self.n_slots);
            let _ = writeln!(s, "        for (k = 0; k < {nin}; ++k) {p}_V[k] = u[k];");
            if nm > 0 {
                let _ = writeln!(s, "        for (k = 0; k < {nm}; ++k) {p}_V[{} + k] = (real_t)mm[k];", self.mode_base);
            }
            let _ = writeln!(s, "        {p}_init_steps({p}_V);");
            let _ = writeln!(s, "        for (k = 0; k < {}; ++k) if (!isfinite({p}_V[k])) return 0;", self.n_slots);
            let _ = writeln!(s, "        for (k = 0; k < {}; ++k) {p}_G[k] = {p}_V[k];", self.n_slots);
            let _ = writeln!(s, "        if (!{p}_next({p}_V, mm)) {{");
            let _ = writeln!(s, "            for (k = 0; k < {nx}; ++k) x[k] = {p}_V[{nin} + k];");
            let _ = writeln!(s, "            for (k = 0; k < {nm}; ++k) m[k] = mm[k];\n            return 1;\n        }}\n    }}\n    return 0;\n}}\n");
        }
        s
    }

    /// Inputs, states and modes into `p_V`.
    fn load_c(&self, s: &mut String, p: &str, with_x: bool) {
        if self.n_in > 0 {
            let _ = writeln!(s, "    for (k = 0; k < {}; ++k) {p}_V[k] = u[k];", self.n_in);
        }
        if with_x && !self.x0.is_empty() {
            let _ = writeln!(s, "    for (k = 0; k < {}; ++k) {p}_V[{} + k] = x[k];", self.x0.len(), self.n_in);
        }
        if !self.rules.is_empty() {
            let _ = writeln!(s, "    for (k = 0; k < {}; ++k) {p}_V[{} + k] = (real_t)m[k];", self.rules.len(), self.mode_base);
        }
    }

    /// Output `k` (of all outputs, see [`Network::main_outputs`]) from the values in `p_V`.
    pub fn c_output(&self, p: &str, k: usize) -> String {
        self.outputs[k].to_c(&|q| format!("{p}_V[{q}]"))
    }

    /// The derivative of state `k` in `p_V`.
    pub fn c_derivative(&self, p: &str, k: usize) -> String {
        format!("{p}_V[{}]", self.der_slots[k])
    }

    /// The modes need the event iteration (`p_update`).
    pub fn c_has_update(&self) -> bool {
        !self.rules.is_empty()
    }

    fn guess_now(&self) -> Vec<f64> {
        self.guess.lock().map(|g| g.clone()).unwrap_or_else(|_| vec![0.0; self.n_slots])
    }
}

/// `static int name(real_t *v)`: the steps in order; 1 if one of them iterates.
fn steps_c(s: &mut String, name: &str, helper: &str, steps: &[Step]) {
    let mut body = String::new();
    let mut helpers = String::new();
    let v = |q: usize| format!("v[{q}]");
    for (q, step) in steps.iter().enumerate() {
        match step {
            Step::Assign(slot, t) => {
                let _ = writeln!(body, "    v[{slot}] = {};", t.to_c(&v));
            }
            Step::Linear { slots, a, b } => {
                let n = slots.len();
                let _ = writeln!(body, "    {{\n        real_t A[{}], r[{n}];", n * n);
                for (k, t) in a.iter().enumerate() {
                    let _ = writeln!(body, "        A[{k}] = {};", t.to_c(&v));
                }
                for (k, t) in b.iter().enumerate() {
                    let _ = writeln!(body, "        r[{k}] = {};", t.to_c(&v));
                }
                let _ = writeln!(body, "        if (!nm_lu({n}, A, r)) {{ int k; for (k = 0; k < {n}; ++k) r[k] = NAN; }}");
                for (k, slot) in slots.iter().enumerate() {
                    let _ = writeln!(body, "        v[{slot}] = r[{k}];");
                }
                let _ = writeln!(body, "    }}");
            }
            Step::Newton { slots, f, jac } => {
                let n = slots.len();
                let (fname, jname) = (format!("{helper}_f{q}"), format!("{helper}_j{q}"));
                let _ = writeln!(helpers, "static void {fname}(const real_t *v, real_t *f)\n{{");
                for (k, t) in f.iter().enumerate() {
                    let _ = writeln!(helpers, "    f[{k}] = {};", t.to_c(&v));
                }
                let _ = writeln!(helpers, "}}\n\nstatic void {jname}(const real_t *v, real_t *A)\n{{");
                for (k, t) in jac.iter().enumerate() {
                    let _ = writeln!(helpers, "    A[{k}] = {};", t.to_c(&v));
                }
                let _ = writeln!(helpers, "}}\n");
                let list: Vec<String> = slots.iter().map(|x| x.to_string()).collect();
                let _ = writeln!(body, "    {{  /* Newton, damped as in the simulator */");
                let _ = writeln!(body, "        static const int s[{n}] = {{ {} }};", list.join(", "));
                let _ = writeln!(body, "        real_t f[{n}], A[{}], r[{n}], x0[{n}], fx, fy, alpha;\n        int it, k, ok = 0, conv;", n * n);
                let _ = writeln!(body, "        newton = 1;");
                let _ = writeln!(body, "        {fname}(v, f); fx = -0.0; for (k = 0; k < {n}; ++k) fx += f[k] * f[k];");
                let _ = writeln!(body, "        for (it = 0; it < 100; ++it) {{");
                let _ = writeln!(body, "            {fname}(v, f); for (k = 0; k < {n}; ++k) r[k] = -f[k];");
                let _ = writeln!(body, "            {jname}(v, A);\n            if (!nm_lu({n}, A, r)) break;");
                let _ = writeln!(body, "            for (k = 0; k < {n}; ++k) x0[k] = v[s[k]];\n            alpha = 1.0;");
                let _ = writeln!(body, "            for (;;) {{");
                let _ = writeln!(body, "                for (k = 0; k < {n}; ++k) v[s[k]] = x0[k] + alpha * r[k];");
                let _ = writeln!(body, "                {fname}(v, f); fy = -0.0; for (k = 0; k < {n}; ++k) fy += f[k] * f[k];");
                let _ = writeln!(body, "                if (isfinite(fy) && (fy <= (1.0 - 1e-4 * alpha) * fx || alpha < 1e-8)) {{ fx = fy; break; }}");
                let _ = writeln!(body, "                if (alpha < 1e-8) break; /* a residual that stays NaN: the solve fails */");
                let _ = writeln!(body, "                alpha *= 0.5;\n            }}");
                let _ = writeln!(body, "            if (!isfinite(fy)) break;");
                let _ = writeln!(body, "            if (fx == 0.0) {{ ok = 1; break; }}");
                let _ = writeln!(body, "            conv = 1;\n            for (k = 0; k < {n}; ++k) if (!(fabs(alpha * r[k]) <= 1e-12 * (1.0 + fabs(v[s[k]])))) conv = 0;");
                let _ = writeln!(body, "            if (conv) {{ ok = 1; break; }}\n        }}");
                let _ = writeln!(body, "        if (!ok) {{\n            for (k = 0; k < {n}; ++k) v[s[k]] = NAN;\n#ifdef NM_FAIL\n            NM_FAIL(3);  /* the fault state of the model */\n#endif\n        }}\n    }}");
            }
        }
    }
    s.push_str(&helpers);
    let _ = writeln!(s, "static int {name}(real_t *v)\n{{\n    int newton = 0;\n    (void)v;\n{body}    return newton;\n}}\n");
}

/// A mode's rule as a C expression over `cur`, `pre` and the crossing values `g`.
fn dx_c(d: &Dx) -> String {
    let t = |d: &Dx| format!("({} != 0.0)", dx_c(d));
    let rel = |op: &str| if matches!(op, "<" | "<=" | ">" | ">=" | "==") { op.to_string() } else { "!=".to_string() };
    match d {
        Dx::Num(x) => c_num(*x),
        Dx::Mode(k) => format!("cur[{k}]"),
        Dx::Pre(k) => format!("pre[{k}]"),
        Dx::Neg(a) => format!("(-{})", dx_c(a)),
        Dx::Bin(op @ ('+' | '-' | '*' | '/'), x, y) => format!("({} {op} {})", dx_c(x), dx_c(y)),
        Dx::Bin(_, x, y) => format!("pow({}, {})", dx_c(x), dx_c(y)),
        Dx::Rel(op, x, y) => format!("(({} {} {}) ? 1.0 : 0.0)", dx_c(x), rel(op), dx_c(y)),
        Dx::Cross(op, k) => format!("((g[{k}] {} 0.0) ? 1.0 : 0.0)", rel(op)),
        Dx::If(c, x, y) => format!("({} ? {} : {})", t(c), dx_c(x), dx_c(y)),
        Dx::And(x, y) => format!("(({} && {}) ? 1.0 : 0.0)", t(x), t(y)),
        Dx::Or(x, y) => format!("(({} || {}) ? 1.0 : 0.0)", t(x), t(y)),
        Dx::Not(x) => format!("({} ? 0.0 : 1.0)", t(x)),
    }
}
