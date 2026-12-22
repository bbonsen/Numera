//! Linear tetrahedra for scalar 3-D problems  m u'' + d u' − ∇·(c∇u) + a u = f  (m = 0 here):
//! assembly, Dirichlet and Neumann/Robin conditions on faces, static, transient (SDIRK2 with
//! step-size control) and eigenvalue solvers, and point location for interpolation.
//!
//! Coefficients are the 2-D ones ([`Coef`]): numbers or functions @(location, state) with
//! location.x, .y, .z, .subdomain (and .nx, .ny, .nz on faces) and state.u, .ux, .uy, .uz,
//! .time. c is a scalar (isotropic) per point. c is taken at each element's centroid, a, d
//! and f with the 4-point rule (exact for quadratics), boundary terms with the 3-point
//! midpoint rule on triangles.

use super::fem::{Bc, BcKind, Coef, CoefSet};
use super::solid::{TetMesh, P3};
use crate::containers::{struct_val, StructArray};
use crate::error::{Error, Result};
use crate::interp::Interpreter;
use crate::matrix::Matrix;
use crate::sparse::SparseMatrix;
use crate::value::Value;

/// Points and normals (faces) where a coefficient is evaluated.
pub struct Loc3<'a> {
    pub p: &'a [P3],
    pub n: Option<&'a [P3]>,
}

/// u and its gradient at those points.
pub struct State3<'a> {
    pub u: &'a [f64],
    pub g: &'a [P3],
    pub time: f64,
}

fn row(v: impl Iterator<Item = f64>) -> Value {
    let v: Vec<f64> = v.collect();
    Value::Num(Matrix::new(1, v.len(), v))
}

/// One value per point.
pub fn eval(it: &mut Interpreter, c: &Coef, loc: &Loc3, st: &State3, what: &str) -> Result<Vec<f64>> {
    let n = loc.p.len();
    match c {
        Coef::Const(v) => {
            if v.len() != 1 {
                return Err(Error::msg(format!("3-D models take one value for {what} (scalar equations, isotropic c); got {}", v.len())));
            }
            Ok(vec![v[0]; n])
        }
        Coef::Func(f) => {
            if n == 0 {
                return Ok(vec![]);
            }
            let mut lf = vec![
                ("x".to_string(), row(loc.p.iter().map(|q| q[0]))),
                ("y".to_string(), row(loc.p.iter().map(|q| q[1]))),
                ("z".to_string(), row(loc.p.iter().map(|q| q[2]))),
                ("subdomain".to_string(), row(std::iter::repeat_n(1.0, n))),
            ];
            if let Some(nn) = loc.n {
                for (k, name) in ["nx", "ny", "nz"].iter().enumerate() {
                    lf.push((name.to_string(), row(nn.iter().map(|q| q[k]))));
                }
            }
            let sf = vec![
                ("u".to_string(), row(st.u.iter().copied())),
                ("ux".to_string(), row(st.g.iter().map(|g| g[0]))),
                ("uy".to_string(), row(st.g.iter().map(|g| g[1]))),
                ("uz".to_string(), row(st.g.iter().map(|g| g[2]))),
                ("time".to_string(), Value::scalar(st.time)),
            ];
            let out = it.call_function(f, vec![struct_val(StructArray::scalar(lf)), struct_val(StructArray::scalar(sf))], 1)?;
            let m = out.into_iter().next().ok_or_else(|| Error::msg(format!("the {what} function returned nothing")))?.to_matrix()?;
            if m.data.len() == 1 {
                return Ok(vec![m.data[0]; n]);
            }
            if m.data.len() == n {
                return Ok(m.data);
            }
            Err(Error::msg(format!("the {what} function returned {} values for {n} points", m.data.len())).hint("return a row vector the size of location.x"))
        }
    }
}

/// Gradients of the four barycentric functions of tetrahedron e, and its volume.
pub fn grads(m: &TetMesh, e: usize) -> ([P3; 4], f64) {
    let [a, b, c, d] = m.t[e].map(|v| m.p[v]);
    let j = [[b[0] - a[0], c[0] - a[0], d[0] - a[0]], [b[1] - a[1], c[1] - a[1], d[1] - a[1]], [b[2] - a[2], c[2] - a[2], d[2] - a[2]]];
    let det = j[0][0] * (j[1][1] * j[2][2] - j[1][2] * j[2][1]) - j[0][1] * (j[1][0] * j[2][2] - j[1][2] * j[2][0]) + j[0][2] * (j[1][0] * j[2][1] - j[1][1] * j[2][0]);
    // rows of J⁻¹ are the gradients of λ1, λ2, λ3 (λ0 = 1 − λ1 − λ2 − λ3)
    let inv = |r: usize, c: usize| -> f64 {
        let (r1, r2) = ((c + 1) % 3, (c + 2) % 3);
        let (c1, c2) = ((r + 1) % 3, (r + 2) % 3);
        (j[r1][c1] * j[r2][c2] - j[r1][c2] * j[r2][c1]) / det
    };
    let g1 = [inv(0, 0), inv(0, 1), inv(0, 2)];
    let g2 = [inv(1, 0), inv(1, 1), inv(1, 2)];
    let g3 = [inv(2, 0), inv(2, 1), inv(2, 2)];
    let g0 = [-(g1[0] + g2[0] + g3[0]), -(g1[1] + g2[1] + g3[1]), -(g1[2] + g2[2] + g3[2])];
    ([g0, g1, g2, g3], det / 6.0)
}

fn dot(a: P3, b: P3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// The 4-point rule on a tetrahedron (barycentric coordinates; weights ¼).
const QA: f64 = 0.585_410_196_624_968_5;
const QB: f64 = 0.138_196_601_125_010_5;
fn quad_bary(k: usize) -> [f64; 4] {
    let mut l = [QB; 4];
    l[k] = QA;
    l
}

pub struct System3 {
    pub k: SparseMatrix,
    pub d: SparseMatrix,
    pub f: Vec<f64>,
}

/// The coefficient set of each element (all are cell 1; a later set wins).
fn set_of(coefs: &[CoefSet]) -> Result<&CoefSet> {
    coefs.last().ok_or_else(|| Error::msg("the model has no coefficients yet"))
}

/// Assemble K (stiffness, reaction and Robin terms), D (d-mass) and F at u (None: zero).
pub fn assemble(it: &mut Interpreter, m: &TetMesh, coefs: &[CoefSet], bcs: &[Bc], u: Option<&[f64]>, time: f64) -> Result<System3> {
    let set = set_of(coefs)?;
    if !set.m.is_zero() {
        return Err(Error::msg("3-D models: m ≠ 0 (second order in time) is not supported yet"));
    }
    let np = m.p.len();
    let ne = m.t.len();
    let zero = vec![0.0; np];
    let u = u.unwrap_or(&zero);
    // element data
    let mut g = Vec::with_capacity(ne);
    let mut vol = Vec::with_capacity(ne);
    for e in 0..ne {
        let (gr, v) = grads(m, e);
        g.push(gr);
        vol.push(v);
    }
    let ugrad: Vec<P3> = (0..ne).map(|e| {
        let mut s = [0.0; 3];
        for (i, &v) in m.t[e].iter().enumerate() {
            for k in 0..3 {
                s[k] += g[e][i][k] * u[v];
            }
        }
        s
    }).collect();
    // c at centroids
    let cen: Vec<P3> = (0..ne).map(|e| {
        let t = m.t[e];
        [0, 1, 2].map(|k| t.iter().map(|&v| m.p[v][k]).sum::<f64>() / 4.0)
    }).collect();
    let uc: Vec<f64> = (0..ne).map(|e| m.t[e].iter().map(|&v| u[v]).sum::<f64>() / 4.0).collect();
    let c = eval(it, &set.c, &Loc3 { p: &cen, n: None }, &State3 { u: &uc, g: &ugrad, time }, "c")?;
    // a, d, f at the 4 quadrature points of every element
    let mut qp = Vec::with_capacity(4 * ne);
    let mut qu = Vec::with_capacity(4 * ne);
    let mut qg = Vec::with_capacity(4 * ne);
    for e in 0..ne {
        for k in 0..4 {
            let l = quad_bary(k);
            let t = m.t[e];
            qp.push([0, 1, 2].map(|c| (0..4).map(|i| l[i] * m.p[t[i]][c]).sum::<f64>()));
            qu.push((0..4).map(|i| l[i] * u[t[i]]).sum::<f64>());
            qg.push(ugrad[e]);
        }
    }
    let at_q = |it: &mut Interpreter, c: &Coef, what: &str| -> Result<Option<Vec<f64>>> {
        if c.is_zero() {
            return Ok(None);
        }
        eval(it, c, &Loc3 { p: &qp, n: None }, &State3 { u: &qu, g: &qg, time }, what).map(Some)
    };
    let av = at_q(it, &set.a, "a")?;
    let dv = at_q(it, &set.d, "d")?;
    let fv = at_q(it, &set.f, "f")?;
    let mut kt = Vec::with_capacity(16 * ne);
    let mut dt = Vec::with_capacity(if dv.is_some() { 16 * ne } else { 0 });
    let mut f = vec![0.0; np];
    for e in 0..ne {
        let t = m.t[e];
        let w = vol[e] / 4.0;
        for i in 0..4 {
            for j in 0..4 {
                let mut kij = c[e] * vol[e] * dot(g[e][i], g[e][j]);
                let mut dij = 0.0;
                for q in 0..4 {
                    let l = quad_bary(q);
                    if let Some(a) = &av {
                        kij += w * a[4 * e + q] * l[i] * l[j];
                    }
                    if let Some(d) = &dv {
                        dij += w * d[4 * e + q] * l[i] * l[j];
                    }
                }
                kt.push((t[i], t[j], kij));
                if dv.is_some() {
                    dt.push((t[i], t[j], dij));
                }
            }
            if let Some(fq) = &fv {
                f[t[i]] += (0..4).map(|q| w * fq[4 * e + q] * quad_bary(q)[i]).sum::<f64>();
            }
        }
    }
    // Neumann / Robin terms on the boundary triangles: the last condition naming a face wins
    let owner = |face: usize| bcs.iter().rposition(|b| b.edges.contains(&(face - 1)));
    let mut by_bc: Vec<Vec<usize>> = vec![vec![]; bcs.len()];
    for (k, (_, face)) in m.tri.iter().enumerate() {
        if let Some(b) = owner(*face) {
            by_bc[b].push(k);
        }
    }
    for (b, tris) in by_bc.iter().enumerate() {
        let BcKind::Neumann { g: gc, q: qc } = &bcs[b].kind else { continue };
        if tris.is_empty() || (gc.is_zero() && qc.is_zero()) {
            continue;
        }
        // midpoints of the edges of each triangle, weights area/3
        let mut pts = Vec::with_capacity(3 * tris.len());
        let mut nrm = Vec::with_capacity(3 * tris.len());
        let mut us = Vec::with_capacity(3 * tris.len());
        let mut areas = Vec::with_capacity(tris.len());
        for &k in tris {
            let v = m.tri[k].0;
            let (p0, p1, p2) = (m.p[v[0]], m.p[v[1]], m.p[v[2]]);
            let a = [p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2]];
            let bb = [p2[0] - p0[0], p2[1] - p0[1], p2[2] - p0[2]];
            let cr = [a[1] * bb[2] - a[2] * bb[1], a[2] * bb[0] - a[0] * bb[2], a[0] * bb[1] - a[1] * bb[0]];
            let len = dot(cr, cr).sqrt();
            areas.push(len / 2.0);
            for (i, j) in [(0, 1), (1, 2), (2, 0)] {
                pts.push([0, 1, 2].map(|c| (m.p[v[i]][c] + m.p[v[j]][c]) / 2.0));
                nrm.push(cr.map(|x| x / len));
                us.push((u[v[i]] + u[v[j]]) / 2.0);
            }
        }
        let zg = vec![[0.0; 3]; pts.len()];
        let loc = Loc3 { p: &pts, n: Some(&nrm) };
        let st = State3 { u: &us, g: &zg, time };
        let gv = if gc.is_zero() { None } else { Some(eval(it, gc, &loc, &st, "g")?) };
        let qv = if qc.is_zero() { None } else { Some(eval(it, qc, &loc, &st, "q")?) };
        // φ at the midpoints: ½ for the two ends, 0 for the third
        let phi = |m_: usize, i: usize| -> f64 {
            let (a, b) = [(0, 1), (1, 2), (2, 0)][m_];
            if i == a || i == b { 0.5 } else { 0.0 }
        };
        for (s, &k) in tris.iter().enumerate() {
            let v = m.tri[k].0;
            let w = areas[s] / 3.0;
            for i in 0..3 {
                if let Some(gv) = &gv {
                    f[v[i]] += (0..3).map(|q| w * gv[3 * s + q] * phi(q, i)).sum::<f64>();
                }
                if let Some(qv) = &qv {
                    for j in 0..3 {
                        let x: f64 = (0..3).map(|q| w * qv[3 * s + q] * phi(q, i) * phi(q, j)).sum();
                        kt.push((v[i], v[j], x));
                    }
                }
            }
        }
    }
    Ok(System3 { k: SparseMatrix::from_triplets(np, np, &kt), d: SparseMatrix::from_triplets(np, np, &dt), f })
}

/// Dirichlet values per node (None: free); `h` must be a number (u = r/h).
pub fn dirichlet(it: &mut Interpreter, m: &TetMesh, bcs: &[Bc], time: f64) -> Result<Vec<Option<f64>>> {
    let np = m.p.len();
    let mut out = vec![None; np];
    // nodes of each condition's faces, in order (later conditions overwrite)
    let owner = |face: usize| bcs.iter().rposition(|b| b.edges.contains(&(face - 1)));
    let mut nodes: Vec<Vec<usize>> = vec![vec![]; bcs.len()];
    for (tri, face) in &m.tri {
        if let Some(b) = owner(*face) {
            nodes[b].extend(tri);
        }
    }
    // a node on several faces: a Dirichlet face wins over a Neumann one
    for (b, bc) in bcs.iter().enumerate() {
        let BcKind::Dirichlet { r, h } = &bc.kind else { continue };
        let mut ns = std::mem::take(&mut nodes[b]);
        ns.sort_unstable();
        ns.dedup();
        if ns.is_empty() {
            continue;
        }
        let pts: Vec<P3> = ns.iter().map(|&v| m.p[v]).collect();
        let zu = vec![0.0; pts.len()];
        let zg = vec![[0.0; 3]; pts.len()];
        let loc = Loc3 { p: &pts, n: None };
        let st = State3 { u: &zu, g: &zg, time };
        let rv = eval(it, r, &loc, &st, "u")?;
        let hv = eval(it, h, &loc, &st, "h")?;
        for (k, &v) in ns.iter().enumerate() {
            if hv[k] == 0.0 {
                return Err(Error::msg("a Dirichlet condition with h = 0"));
            }
            out[v] = Some(rv[k] / hv[k]);
        }
    }
    Ok(out)
}

/// Free/fixed split and the reduced matrices.
struct Split {
    free: Vec<usize>,
    /// position of each node among the free ones
    pos: Vec<Option<usize>>,
}

fn split(dir: &[Option<f64>]) -> Split {
    let mut pos = vec![None; dir.len()];
    let mut free = Vec::new();
    for (i, d) in dir.iter().enumerate() {
        if d.is_none() {
            pos[i] = Some(free.len());
            free.push(i);
        }
    }
    Split { free, pos }
}

/// The free–free block of a and a·(fixed values) on the free rows.
fn reduce(a: &SparseMatrix, s: &Split, ud: &[f64]) -> (SparseMatrix, Vec<f64>) {
    let nf = s.free.len();
    let mut trip = Vec::with_capacity(a.nnz());
    let mut lift = vec![0.0; nf];
    for (r, c, v) in a.triplets() {
        let Some(ri) = s.pos[r] else { continue };
        match s.pos[c] {
            Some(ci) => trip.push((ri, ci, v)),
            None => lift[ri] += v * ud[c],
        }
    }
    (SparseMatrix::from_triplets(nf, nf, &trip), lift)
}

fn has_func(coefs: &[CoefSet], bcs: &[Bc]) -> bool {
    coefs.iter().any(|c| [&c.c, &c.a, &c.d, &c.f].iter().any(|x| x.is_func()))
        || bcs.iter().any(|b| match &b.kind {
            BcKind::Dirichlet { r, h } => r.is_func() || h.is_func(),
            BcKind::Neumann { g, q } => g.is_func() || q.is_func(),
        })
}

fn singular() -> Error {
    Error::msg("solvepde: the system is singular").hint("a pure Neumann problem with a = 0 has no unique solution: add a Dirichlet condition or a > 0")
}

/// The static solution (fixed-point iteration when coefficients depend on u).
pub fn solve_static(it: &mut Interpreter, m: &TetMesh, coefs: &[CoefSet], bcs: &[Bc]) -> Result<Vec<f64>> {
    let nonlinear = has_func(coefs, bcs);
    let mut u: Option<Vec<f64>> = None;
    for iter in 0..if nonlinear { 50 } else { 1 } {
        let sys = assemble(it, m, coefs, bcs, u.as_deref(), f64::NAN)?;
        let dir = dirichlet(it, m, bcs, f64::NAN)?;
        let ud: Vec<f64> = dir.iter().map(|d| d.unwrap_or(0.0)).collect();
        let s = split(&dir);
        let (kff, lift) = reduce(&sys.k, &s, &ud);
        let rhs: Vec<f64> = s.free.iter().enumerate().map(|(i, &n)| sys.f[n] - lift[i]).collect();
        let x = if s.free.is_empty() { Matrix::zeros(0, 1) } else { crate::sparse::solve(&kff, &Matrix::col_vec(rhs)).map_err(|_| singular())? };
        let mut new = ud;
        for (i, &n) in s.free.iter().enumerate() {
            new[n] = x.data[i];
        }
        if let Some(old) = &u {
            let diff = old.iter().zip(&new).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max);
            let size = new.iter().map(|x| x.abs()).fold(0.0, f64::max);
            if diff <= 1e-10 * size.max(1e-300) {
                return Ok(new);
            }
            if iter == 49 {
                return Err(Error::msg(format!("solvepde: the nonlinear iteration did not converge (change {diff:.3e})")));
            }
        }
        u = Some(new);
    }
    Ok(u.unwrap_or_else(|| vec![0.0; m.p.len()]))
}

pub struct TimeOpts {
    pub rtol: f64,
    pub atol: f64,
    pub max_steps: usize,
}

/// d·u' − ∇·(c∇u) + a·u = f from u0 at tlist[0]: the solution at each time in tlist.
/// L-stable SDIRK2 (γ = 1 − 1/√2) with an embedded first-order estimate. Coefficients and
/// boundary values may depend on t (taken at the stage times) but not on u.
pub fn solve_transient(it: &mut Interpreter, m: &TetMesh, coefs: &[CoefSet], bcs: &[Bc], tlist: &[f64], u0: &[f64], o: &TimeOpts) -> Result<Vec<Vec<f64>>> {
    let np = m.p.len();
    let t0 = tlist[0];
    let dir0 = dirichlet(it, m, bcs, t0)?;
    let s = split(&dir0);
    let nf = s.free.len();
    let timed = has_func(coefs, bcs);
    // the reduced system at time t: D_ff, K_ff, F_f − K_fd·u_d(t) − D_fd·u_d'(t)
    let at = |it: &mut Interpreter, t: f64| -> Result<(SparseMatrix, SparseMatrix, Vec<f64>, Vec<f64>)> {
        let sys = assemble(it, m, coefs, bcs, None, t)?;
        let ud: Vec<f64> = dirichlet(it, m, bcs, t)?.iter().map(|d| d.unwrap_or(0.0)).collect();
        let dt = 1e-7 * (1.0 + t.abs());
        let udp: Vec<f64> = if timed {
            let a: Vec<f64> = dirichlet(it, m, bcs, t + dt)?.iter().map(|d| d.unwrap_or(0.0)).collect();
            let b: Vec<f64> = dirichlet(it, m, bcs, t - dt)?.iter().map(|d| d.unwrap_or(0.0)).collect();
            a.iter().zip(&b).map(|(a, b)| (a - b) / (2.0 * dt)).collect()
        } else {
            vec![0.0; np]
        };
        let (kff, lk) = reduce(&sys.k, &s, &ud);
        let (dff, ld) = reduce(&sys.d, &s, &udp);
        let rhs: Vec<f64> = s.free.iter().enumerate().map(|(i, &n)| sys.f[n] - lk[i] - ld[i]).collect();
        Ok((dff, kff, rhs, ud))
    };
    let (d0, _, _, ud0) = at(it, t0)?;
    if d0.nnz() == 0 {
        return Err(Error::msg("solvepde with a time list needs d ≠ 0").hint("for a static problem call solvepde(model) without times"));
    }
    let full = |u: &[f64], ud: &[f64]| -> Vec<f64> {
        let mut f = ud.to_vec();
        for (i, &n) in s.free.iter().enumerate() {
            f[n] = u[i];
        }
        f
    };
    let mut u: Vec<f64> = s.free.iter().map(|&n| u0[n]).collect();
    let mut out = vec![full(&u, &ud0)];
    let gamma = 1.0 - std::f64::consts::FRAC_1_SQRT_2;
    let span = (tlist[tlist.len() - 1] - t0).abs().max(1e-300);
    let sign = if tlist[tlist.len() - 1] >= t0 { 1.0 } else { -1.0 };
    let mut h = span * 1e-3;
    let mut t = t0;
    let mut steps = 0;
    // without time dependence the matrices and load are assembled once
    let mut cache: Option<(SparseMatrix, SparseMatrix, Vec<f64>)> = None;
    for &target in &tlist[1..] {
        while (target - t) * sign > 1e-12 * span {
            steps += 1;
            if steps > o.max_steps {
                return Err(Error::msg(format!("solvepde: more than {} time steps", o.max_steps)));
            }
            crate::interrupt::check()?;
            let hs = h.min((target - t).abs());
            let hs = if (target - t).abs() - hs < 1e-9 * span { (target - t).abs() } else { hs };
            let hstep = hs * sign;
            let (t1, t2) = (t + gamma * hstep, t + hstep);
            let (dm, km, f1) = match (&cache, timed) {
                (Some(c), false) => (c.0.clone(), c.1.clone(), c.2.clone()),
                _ => {
                    let (d, k, f, _) = at(it, t1)?;
                    if !timed {
                        cache = Some((d.clone(), k.clone(), f.clone()));
                    }
                    (d, k, f)
                }
            };
            let f2 = if timed { at(it, t2)?.2 } else { f1.clone() };
            // (D + γhK) k1 = F(t1) − K u ;  (D + γhK) k2 = F(t2) − K (u + h(1−γ) k1)
            let a = dm.add(&km, 1.0, gamma * hstep);
            let mut ku = vec![0.0; nf];
            km.mul_vec(&u, &mut ku);
            let r1: Vec<f64> = f1.iter().zip(&ku).map(|(f, k)| f - k).collect();
            let k1 = crate::sparse::solve(&a, &Matrix::col_vec(r1)).map_err(|_| singular())?.data;
            let mid: Vec<f64> = u.iter().zip(&k1).map(|(u, k)| u + hstep * (1.0 - gamma) * k).collect();
            km.mul_vec(&mid, &mut ku);
            let r2: Vec<f64> = f2.iter().zip(&ku).map(|(f, k)| f - k).collect();
            let k2 = crate::sparse::solve(&a, &Matrix::col_vec(r2)).map_err(|_| singular())?.data;
            let new: Vec<f64> = mid.iter().zip(&k2).map(|(m, k)| m + hstep * gamma * k).collect();
            // error: the step against the first-order u + h·k1
            let err = if nf == 0 {
                0.0
            } else {
                (k1.iter().zip(&k2).zip(new.iter().zip(&u)).map(|((a, b), (x, y))| (hstep * gamma * (b - a) / (o.atol + o.rtol * x.abs().max(y.abs()))).powi(2)).sum::<f64>() / nf as f64).sqrt()
            };
            if err <= 1.0 {
                t = if (target - t2) * sign < 1e-12 * span { target } else { t2 };
                u = new;
            }
            let fac = if err == 0.0 { 2.0 } else { (0.9 / err.sqrt()).clamp(0.2, 2.0) };
            h = hs * fac;
        }
        let ud: Vec<f64> = dirichlet(it, m, bcs, t)?.iter().map(|d| d.unwrap_or(0.0)).collect();
        out.push(full(&u, &ud));
    }
    Ok(out)
}

/// K and the d-mass over the free nodes (Dirichlet nodes are u = 0), for eigenproblems.
pub fn eigen_matrices(it: &mut Interpreter, m: &TetMesh, coefs: &[CoefSet], bcs: &[Bc]) -> Result<(SparseMatrix, SparseMatrix, Vec<usize>)> {
    let sys = assemble(it, m, coefs, bcs, None, f64::NAN)?;
    if sys.d.nnz() == 0 {
        return Err(Error::msg("solvepdeeig needs d ≠ 0: the problem is −∇·(c∇u) + a u = λ d u"));
    }
    let dir = dirichlet(it, m, bcs, f64::NAN)?;
    let s = split(&dir);
    let z = vec![0.0; m.p.len()];
    let (k, _) = reduce(&sys.k, &s, &z);
    let (d, _) = reduce(&sys.d, &s, &z);
    Ok((k, d, s.free))
}

/// Nodal gradients: the volume-weighted mean of the element gradients around each node.
pub fn gradients(m: &TetMesh, u: &[f64]) -> Vec<P3> {
    let np = m.p.len();
    let mut acc = vec![[0.0; 3]; np];
    let mut w = vec![0.0; np];
    for e in 0..m.t.len() {
        let (g, v) = grads(m, e);
        let t = m.t[e];
        let mut ge = [0.0; 3];
        for i in 0..4 {
            for k in 0..3 {
                ge[k] += g[i][k] * u[t[i]];
            }
        }
        for &n in &t {
            for k in 0..3 {
                acc[n][k] += v * ge[k];
            }
            w[n] += v;
        }
    }
    acc.iter().zip(&w).map(|(a, &w)| if w > 0.0 { a.map(|x| x / w) } else { [0.0; 3] }).collect()
}

/// Finds the tetrahedron that holds a point (a bucket grid over element boxes).
pub struct Locator3<'a> {
    m: &'a TetMesh,
    lo: P3,
    cell: P3,
    n: [usize; 3],
    cells: Vec<Vec<usize>>,
}

impl<'a> Locator3<'a> {
    pub fn new(m: &'a TetMesh) -> Self {
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        for p in &m.p {
            for k in 0..3 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
        let ne = m.t.len().max(1) as f64;
        let side = (ne / 2.0).cbrt().ceil().max(1.0) as usize;
        let n = [side; 3];
        let cell: P3 = std::array::from_fn(|k| ((hi[k] - lo[k]) / side as f64).max(1e-300));
        let mut cells = vec![vec![]; side * side * side];
        let idx = |v: f64, k: usize| (((v - lo[k]) / cell[k]).floor().max(0.0) as usize).min(side - 1);
        for (e, t) in m.t.iter().enumerate() {
            let mut a = [usize::MAX; 3];
            let mut b = [0; 3];
            for &v in t {
                for k in 0..3 {
                    let i = idx(m.p[v][k], k);
                    a[k] = a[k].min(i);
                    b[k] = b[k].max(i);
                }
            }
            for i in a[0]..=b[0] {
                for j in a[1]..=b[1] {
                    for kk in a[2]..=b[2] {
                        cells[i + side * (j + side * kk)].push(e);
                    }
                }
            }
        }
        Locator3 { m, lo, cell, n, cells }
    }
    /// The element and the barycentric coordinates of a point (None: outside the mesh).
    pub fn find(&self, q: P3) -> Option<(usize, [f64; 4])> {
        let mut c = [0usize; 3];
        for k in 0..3 {
            let f = (q[k] - self.lo[k]) / self.cell[k];
            if !(f > -1e-9 && f < self.n[k] as f64 + 1e-9) {
                return None;
            }
            c[k] = (f.floor().max(0.0) as usize).min(self.n[k] - 1);
        }
        let mut best: Option<(usize, [f64; 4], f64)> = None;
        for &e in &self.cells[c[0] + self.n[0] * (c[1] + self.n[1] * c[2])] {
            let (g, _) = grads(self.m, e);
            let a = self.m.p[self.m.t[e][0]];
            let d = [q[0] - a[0], q[1] - a[1], q[2] - a[2]];
            let l1 = dot(g[1], d);
            let l2 = dot(g[2], d);
            let l3 = dot(g[3], d);
            let l = [1.0 - l1 - l2 - l3, l1, l2, l3];
            let worst = l.iter().fold(f64::INFINITY, |a, &b| a.min(b));
            if worst >= -1e-9 {
                return Some((e, l));
            }
            if best.as_ref().is_none_or(|b| worst > b.2) {
                best = Some((e, l, worst));
            }
        }
        // a point just outside a curved boundary: the nearest element if barely outside
        best.filter(|b| b.2 > -1e-6).map(|b| (b.0, b.1))
    }
}

/// u at points (NaN outside the mesh) and its gradient.
pub fn interpolate(m: &TetMesh, u: &[f64], q: &[P3]) -> (Vec<f64>, Vec<P3>) {
    let loc = Locator3::new(m);
    let mut val = Vec::with_capacity(q.len());
    let mut grad = Vec::with_capacity(q.len());
    for &p in q {
        match loc.find(p) {
            Some((e, l)) => {
                let t = m.t[e];
                val.push((0..4).map(|i| l[i] * u[t[i]]).sum());
                let (g, _) = grads(m, e);
                let mut ge = [0.0; 3];
                for i in 0..4 {
                    for k in 0..3 {
                        ge[k] += g[i][k] * u[t[i]];
                    }
                }
                grad.push(ge);
            }
            None => {
                val.push(f64::NAN);
                grad.push([f64::NAN; 3]);
            }
        }
    }
    (val, grad)
}
