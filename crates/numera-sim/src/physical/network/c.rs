//! A network as C: the same steps, Newton iterations, mode rules and guesses as
//! [`Network::values`], [`Network::update_modes`] and [`Network::initial`], operation for
//! operation, so the generated code follows the simulator (see `codegen.rs`).
//!
//! For a prefix `p` the code has `p_V` (the values of the last evaluation), `p_G` (the
//! guesses Newton starts from), `p_values(u, x, m)`, and where the network needs them
//! `p_update(u, x, m)` (the event iteration) and `p_initial(u, m, x)` (consistent initial
//! states for the inputs).
//!
//! A network that switches its states (dynamic state selection, M8) gets these functions for
//! each of its variants (prefix `p_0`, `p_1`, …) and, under `p`, functions that pass each call
//! to the variant its selection mode names; `p_update` also compares the variants' pivot
//! determinants and moves the values into a better one, as [`Network::update_modes`].
//! Outputs and derivatives are then read through `p_y(k)` and `p_dx(k)`.

use super::{Dx, Network, Step, SWITCH};
use crate::codegen::c_num;
use std::fmt::Write;

impl Network {
    /// The C declarations and functions of this network, named with prefix `p`.
    pub fn c_functions(&self, p: &str) -> String {
        if self.variants.is_empty() {
            return self.c_plain(p);
        }
        self.c_selecting(p)
    }

    /// The statement that puts the guesses back to where they were when the code was made.
    pub fn c_reset(&self, p: &str) -> String {
        if self.variants.is_empty() {
            return format!("memcpy({p}_G, {p}_G0, sizeof {p}_G);");
        }
        (0..=self.variants.len()).map(|k| format!("memcpy({p}_{k}_G, {p}_{k}_G0, sizeof {p}_{k}_G);")).collect::<Vec<_>>().join(" ")
    }

    /// A network with variants: each variant's functions, and dispatchers by the selection mode.
    fn c_selecting(&self, p: &str) -> String {
        let all: Vec<&Network> = std::iter::once(self).chain(self.variants.iter()).collect();
        let nv = all.len();
        let r = self.rules.len();
        let mut s = String::new();
        let _ = writeln!(s, "/* physical network of {}: {nv} choices of states, switched as it moves */", self.members.join(", "));
        for (k, n) in all.iter().enumerate() {
            s.push_str(&n.c_plain(&format!("{p}_{k}")));
        }
        let _ = writeln!(s, "static int {p}_cur;  /* the variant of the last evaluation */\n");
        // which variant: the selection mode, after the network's own modes
        let _ = writeln!(s, "static int {p}_which(const signed char *m)\n{{\n    int k = m[{r}];\n    return k >= 1 && k < {nv} ? k : 0;\n}}\n");
        let _ = writeln!(s, "static void {p}_values(const real_t *u, const real_t *x, const signed char *m)\n{{");
        let _ = writeln!(s, "    {p}_cur = {p}_which(m);\n    switch ({p}_cur) {{");
        for k in 0..nv {
            let _ = writeln!(s, "    case {k}: {p}_{k}_values(u, x, m); break;");
        }
        let _ = writeln!(s, "    }}\n}}\n");
        // outputs and derivatives of the last evaluation
        for (name, count, get) in [
            ("y", self.outputs.len(), &(|n: &Network, k: usize, q: &str| n.outputs[k].to_c(&|i| format!("{q}_V[{i}]"))) as &dyn Fn(&Network, usize, &str) -> String),
            ("dx", self.x0.len(), &|n: &Network, k: usize, q: &str| format!("{q}_V[{}]", n.der_slots[k])),
        ] {
            let _ = writeln!(s, "static real_t {p}_{name}(int k)\n{{\n    switch ({p}_cur * {} + k) {{", count.max(1));
            for (v, n) in all.iter().enumerate() {
                for k in 0..count {
                    let _ = writeln!(s, "    case {}: return {};", v * count + k, get(n, k, &format!("{p}_{v}")));
                }
            }
            let _ = writeln!(s, "    }}\n    return NAN;\n}}\n");
        }
        // the determinant as `det` in network.rs
        let nj = self.sel.as_ref().map_or(0, |x| x.jac.len());
        let _ = writeln!(
            s,
            "static real_t {p}_det(real_t *a)\n{{\n    real_t d = 1.0, f, t;\n    int c, r, k, q;\n    for (c = 0; c < {nj}; ++c) {{\n        q = c;\n        for (r = c + 1; r < {nj}; ++r) if (fabs(a[r * {nj} + c]) >= fabs(a[q * {nj} + c])) q = r;\n        if (a[q * {nj} + c] == 0.0) return 0.0;\n        if (q != c) {{\n            for (k = 0; k < {nj}; ++k) {{ t = a[q * {nj} + k]; a[q * {nj} + k] = a[c * {nj} + k]; a[c * {nj} + k] = t; }}\n            d = -d;\n        }}\n        d *= a[c * {nj} + c];\n        for (r = c + 1; r < {nj}; ++r) {{\n            f = a[r * {nj} + c] / a[c * {nj} + c];\n            for (k = c; k < {nj}; ++k) a[r * {nj} + k] -= f * a[c * {nj} + k];\n        }}\n    }}\n    return d;\n}}\n"
        );
        // per variant: the determinants of every choice at its values
        let combos = self.sel.as_ref().map_or(&[][..], |x| &x.combos[..]);
        for (v, n) in all.iter().enumerate() {
            let Some(sel) = &n.sel else { continue };
            let cols = sel.jac.first().map_or(0, |r| r.len());
            let _ = writeln!(s, "static void {p}_{v}_dets(real_t *d)\n{{\n    real_t J[{}], a[{}];", (nj * cols).max(1), (nj * nj).max(1));
            for (i, row) in sel.jac.iter().enumerate() {
                for (j, t) in row.iter().enumerate() {
                    let _ = writeln!(s, "    J[{}] = {};", i * cols + j, t.to_c(&|q| format!("{p}_{v}_V[{q}]")));
                }
            }
            for (c, cs) in combos.iter().enumerate() {
                let fill: Vec<String> = (0..nj * nj).map(|q| format!("a[{q}] = J[{}];", (q / nj) * cols + cs[q % nj])).collect();
                let _ = writeln!(s, "    {}\n    d[{c}] = fabs({p}_det(a));", fill.join(" "));
            }
            let _ = writeln!(s, "}}\n");
        }
        // the event iteration, then the choice of states (as `update_modes`)
        let nc = combos.len();
        let _ = writeln!(s, "static int {p}_update(const real_t *u, real_t *x, signed char *m)\n{{");
        let _ = writeln!(s, "    real_t d[{nc}], other = 0.0, own, g;\n    int changed = 0, k, best, v = {p}_which(m);");
        if r > 0 {
            let _ = writeln!(s, "    switch (v) {{");
            for k in 0..nv {
                let _ = writeln!(s, "    case {k}: changed = {p}_{k}_update(u, x, m); break;");
            }
            let _ = writeln!(s, "    }}");
        } else {
            // the simulator's event iteration evaluates once even without modes
            let _ = writeln!(s, "    {p}_values(u, x, m);");
        }
        let _ = writeln!(s, "    {p}_values(u, x, m);\n    switch (v) {{");
        for (k, n) in all.iter().enumerate() {
            if n.sel.is_some() {
                let _ = writeln!(s, "    case {k}: {p}_{k}_dets(d); break;");
            }
        }
        let _ = writeln!(s, "    default: return changed;\n    }}");
        let _ = writeln!(s, "    for (k = 0; k < {nc}; ++k) if (k != v) other = fmax(other, d[k]);");
        let _ = writeln!(s, "    own = d[v];\n    g = isfinite(own) ? own - {} * other : -fmax(other, 1.0);", crate::codegen::c_num(SWITCH));
        let _ = writeln!(s, "    if (!(g < 0.0)) return changed;");
        let _ = writeln!(s, "    best = -1;\n    for (k = 0; k < {nc}; ++k) if (isfinite(d[k]) && (best < 0 || d[k] >= d[best])) best = k;\n    if (best < 0 || best == v) return changed;");
        // move the values by name into the better variant
        let _ = writeln!(s, "    switch (v * {nv} + best) {{");
        for (v, n) in all.iter().enumerate() {
            let Some(sel) = &n.sel else { continue };
            for (b, to) in all.iter().enumerate() {
                if b == v {
                    continue;
                }
                let _ = writeln!(s, "    case {}: {{", v * nv + b);
                for (q, &from) in sel.remap[b].iter().enumerate() {
                    let _ = writeln!(s, "        {p}_{b}_G[{q}] = {p}_{v}_V[{from}];");
                }
                for k in 0..to.x0.len() {
                    let _ = writeln!(s, "        x[{k}] = {p}_{b}_G[{}];", to.n_in + k);
                }
                let _ = writeln!(s, "        break;\n    }}");
            }
        }
        let _ = writeln!(s, "    }}\n    m[{r}] = (signed char)best;\n    return 1;\n}}\n");
        if self.n_in > 0 {
            let _ = writeln!(s, "static int {p}_initial(const real_t *u, signed char *m, real_t *x)\n{{\n    switch ({p}_which(m)) {{");
            for k in 0..nv {
                let _ = writeln!(s, "    case {k}: return {p}_{k}_initial(u, m, x);");
            }
            let _ = writeln!(s, "    }}\n    return 0;\n}}\n");
        }
        s
    }

    /// The functions of a network without variants (or of one variant).
    fn c_plain(&self, p: &str) -> String {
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
        if !self.variants.is_empty() {
            return format!("{p}_y({k})");
        }
        self.outputs[k].to_c(&|q| format!("{p}_V[{q}]"))
    }

    /// The derivative of state `k` in `p_V`.
    pub fn c_derivative(&self, p: &str, k: usize) -> String {
        if !self.variants.is_empty() {
            return format!("{p}_dx({k})");
        }
        format!("{p}_V[{}]", self.der_slots[k])
    }

    /// The modes need the event iteration (`p_update`).
    pub fn c_has_update(&self) -> bool {
        !self.rules.is_empty() || !self.variants.is_empty()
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
            Step::Linear { slots, a, b, .. } => {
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
            Step::Newton { slots, f, jac, .. } => {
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
                // converged: a step below the number format's resolution (float cannot reach 1e-12)
                let _ = writeln!(body, "            conv = 1;\n            for (k = 0; k < {n}; ++k) if (!(fabs(alpha * r[k]) <= (sizeof(real_t) == sizeof(float) ? 1e-5 : 1e-12) * (1.0 + fabs(v[s[k]])))) conv = 0;");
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
        Dx::Num(x) => crate::codegen::c_real(*x),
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
