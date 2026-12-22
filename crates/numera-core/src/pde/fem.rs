//! Finite elements on triangles: assembly of
//!
//!   m ∂²u/∂t² + d ∂u/∂t − ∇·(c ∇u) + a u = f
//!
//! with linear (3-node) or quadratic (6-node, isoparametric) elements, boundary conditions
//! u = r/h (Dirichlet) and n·(c∇u) + q u = g (Neumann; Robin when q ≠ 0), and the static,
//! transient and eigenvalue solvers. Coefficients are numbers or functions
//! `@(location, state)` as in MATLAB's PDE Toolbox: `location.x`, `location.y` (and
//! `location.nx`, `location.ny` on boundaries) are row vectors of points, `state.u`,
//! `state.ux`, `state.uy` the solution there and `state.time` the time.

use super::mesh::Mesh;
use crate::containers::{struct_val, StructArray};
use crate::error::{Error, Result};
use crate::interp::Interpreter;
use crate::value::Function;
use crate::matrix::Matrix;
use crate::sparse::SparseMatrix;
use crate::value::Value;
use std::rc::Rc;

/// A coefficient: numbers (one per entry) or a function of (location, state).
#[derive(Clone, Debug)]
pub enum Coef {
    Const(Vec<f64>),
    Func(Rc<Function>),
}

impl Coef {
    pub fn zero() -> Coef {
        Coef::Const(vec![0.0])
    }
    pub fn is_zero(&self) -> bool {
        matches!(self, Coef::Const(v) if v.iter().all(|&x| x == 0.0))
    }
    pub fn is_func(&self) -> bool {
        matches!(self, Coef::Func(_))
    }
}

/// The equation coefficients for some faces (all faces when `faces` is None).
#[derive(Clone, Debug)]
pub struct CoefSet {
    pub faces: Option<Vec<usize>>,
    pub m: Coef,
    pub d: Coef,
    pub c: Coef,
    pub a: Coef,
    pub f: Coef,
}

#[derive(Clone, Debug)]
pub enum BcKind {
    /// h u = r
    Dirichlet { r: Coef, h: Coef },
    /// n·(c∇u) + q u = g
    Neumann { g: Coef, q: Coef },
}

#[derive(Clone, Debug)]
pub struct Bc {
    pub edges: Vec<usize>,
    pub kind: BcKind,
}

/// Points where a coefficient is evaluated.
pub struct Loc<'a> {
    pub x: &'a [f64],
    pub y: &'a [f64],
    pub nx: Option<&'a [f64]>,
    pub ny: Option<&'a [f64]>,
    pub sub: &'a [f64],
}

/// The solution at those points.
pub struct State<'a> {
    pub u: &'a [f64],
    pub ux: &'a [f64],
    pub uy: &'a [f64],
    pub time: f64,
}

fn row(v: &[f64]) -> Value {
    Value::Num(Matrix::new(1, v.len(), v.to_vec()))
}

/// Evaluate a coefficient at n points: returns (rows, values) with the values of point k
/// in `values[k*rows..(k+1)*rows]`. Numbers are the same at every point.
pub fn eval(it: &mut Interpreter, c: &Coef, loc: &Loc, st: &State, what: &str) -> Result<(usize, Vec<f64>)> {
    let n = loc.x.len();
    match c {
        Coef::Const(v) => {
            let r = v.len();
            let mut out = Vec::with_capacity(r * n);
            for _ in 0..n {
                out.extend_from_slice(v);
            }
            Ok((r, out))
        }
        Coef::Func(f) => {
            if n == 0 {
                return Ok((1, vec![]));
            }
            let mut lf = vec![("x".to_string(), row(loc.x)), ("y".to_string(), row(loc.y)), ("subdomain".to_string(), row(loc.sub))];
            if let (Some(nx), Some(ny)) = (loc.nx, loc.ny) {
                lf.push(("nx".to_string(), row(nx)));
                lf.push(("ny".to_string(), row(ny)));
            }
            let sf = vec![("u".to_string(), row(st.u)), ("ux".to_string(), row(st.ux)), ("uy".to_string(), row(st.uy)), ("time".to_string(), Value::scalar(st.time))];
            let out = it.call_function(f, vec![struct_val(StructArray::scalar(lf)), struct_val(StructArray::scalar(sf))], 1)?;
            let m = out.into_iter().next().ok_or_else(|| Error::msg(format!("the {what} function returned nothing")))?.to_matrix()?;
            if m.data.len() == 1 {
                return Ok((1, vec![m.data[0]; n]));
            }
            if m.cols == n {
                // rows × n, column k for point k: already in the layout we use
                return Ok((m.rows, m.data));
            }
            if m.rows == n && m.cols == 1 {
                return Ok((1, m.data));
            }
            Err(Error::msg(format!("the {what} function returned a {}×{} matrix for {n} points", m.rows, m.cols)).hint("return one column per point: a row vector the size of location.x"))
        }
    }
}

/// c as the four entries [c11 c21 c12 c22] at each point.
fn c_tensor(rows: usize, v: &[f64]) -> Result<Vec<[f64; 4]>> {
    let n = v.len().checked_div(rows).unwrap_or(0);
    (0..n)
        .map(|k| {
            let e = &v[k * rows..(k + 1) * rows];
            Ok(match rows {
                1 => [e[0], 0.0, 0.0, e[0]],
                2 => [e[0], 0.0, 0.0, e[1]],
                3 => [e[0], e[1], e[1], e[2]],
                4 => [e[0], e[1], e[2], e[3]],
                r => return Err(Error::msg(format!("c has {r} entries per point; give 1 (isotropic), 2 (diagonal), 3 (symmetric c11 c12 c22) or 4 (c11 c21 c12 c22)"))),
            })
        })
        .collect()
}

// ---------------------------------------------------------------- reference elements

struct Rule {
    pts: Vec<(f64, f64)>,
    w: Vec<f64>,
}

fn rule(order: usize) -> Rule {
    if order == 1 {
        Rule { pts: vec![(1.0 / 6.0, 1.0 / 6.0), (2.0 / 3.0, 1.0 / 6.0), (1.0 / 6.0, 2.0 / 3.0)], w: vec![1.0 / 6.0; 3] }
    } else {
        let (a, wa) = (0.445_948_490_915_965, 0.223_381_589_678_011 / 2.0);
        let (b, wb) = (0.091_576_213_509_771, 0.109_951_743_655_322 / 2.0);
        Rule {
            pts: vec![(a, a), (1.0 - 2.0 * a, a), (a, 1.0 - 2.0 * a), (b, b), (1.0 - 2.0 * b, b), (b, 1.0 - 2.0 * b)],
            w: vec![wa, wa, wa, wb, wb, wb],
        }
    }
}

/// Basis values and reference gradients at (ξ, η).
pub fn basis(order: usize, xi: f64, eta: f64) -> (Vec<f64>, Vec<(f64, f64)>) {
    let (l1, l2, l3) = (1.0 - xi - eta, xi, eta);
    if order == 1 {
        return (vec![l1, l2, l3], vec![(-1.0, -1.0), (1.0, 0.0), (0.0, 1.0)]);
    }
    let d1 = (-1.0, -1.0);
    let d2 = (1.0, 0.0);
    let d3 = (0.0, 1.0);
    let sc = |s: f64, d: (f64, f64)| (s * d.0, s * d.1);
    let add = |a: (f64, f64), b: (f64, f64)| (a.0 + b.0, a.1 + b.1);
    let phi = vec![l1 * (2.0 * l1 - 1.0), l2 * (2.0 * l2 - 1.0), l3 * (2.0 * l3 - 1.0), 4.0 * l1 * l2, 4.0 * l2 * l3, 4.0 * l3 * l1];
    let dphi = vec![
        sc(4.0 * l1 - 1.0, d1),
        sc(4.0 * l2 - 1.0, d2),
        sc(4.0 * l3 - 1.0, d3),
        add(sc(4.0 * l2, d1), sc(4.0 * l1, d2)),
        add(sc(4.0 * l3, d2), sc(4.0 * l2, d3)),
        add(sc(4.0 * l1, d3), sc(4.0 * l3, d1)),
    ];
    (phi, dphi)
}

/// Reference coordinates of the nodes of an element.
fn node_ref(order: usize) -> Vec<(f64, f64)> {
    let mut v = vec![(0.0, 0.0), (1.0, 0.0), (0.0, 1.0)];
    if order == 2 {
        v.extend([(0.5, 0.0), (0.5, 0.5), (0.0, 0.5)]);
    }
    v
}

/// The map of an element at a reference point: physical point, |det J| and the physical
/// gradients of the basis.
fn map_at(mesh: &Mesh, nodes: &[usize], phi: &[f64], dphi: &[(f64, f64)]) -> ((f64, f64), f64, Vec<(f64, f64)>) {
    let (mut x, mut y) = (0.0, 0.0);
    let (mut j11, mut j12, mut j21, mut j22) = (0.0, 0.0, 0.0, 0.0);
    for (i, &nd) in nodes.iter().enumerate() {
        let p = mesh.p[nd];
        x += phi[i] * p.0;
        y += phi[i] * p.1;
        j11 += p.0 * dphi[i].0;
        j12 += p.0 * dphi[i].1;
        j21 += p.1 * dphi[i].0;
        j22 += p.1 * dphi[i].1;
    }
    let det = j11 * j22 - j12 * j21;
    // ∇φ = J^{-T} ∇_ref φ
    let g = dphi.iter().map(|d| ((j22 * d.0 - j21 * d.1) / det, (-j12 * d.0 + j11 * d.1) / det)).collect();
    ((x, y), det.abs(), g)
}

// ---------------------------------------------------------------- assembly

/// The assembled system: stiffness (c and a terms plus Robin q), the d and m matrices, and
/// the load (f plus Neumann g).
pub struct System {
    pub k: SparseMatrix,
    pub d: Option<SparseMatrix>,
    pub m: Option<SparseMatrix>,
    pub f: Vec<f64>,
}

/// Which coefficient set applies to each element (the last one naming its face).
pub fn sets_of(mesh: &Mesh, coefs: &[CoefSet]) -> Result<Vec<usize>> {
    let mut which = vec![usize::MAX; mesh.t.len()];
    for (e, w) in which.iter_mut().enumerate() {
        let f = mesh.tface[e];
        for (k, s) in coefs.iter().enumerate() {
            if s.faces.as_ref().is_none_or(|fs| fs.contains(&f)) {
                *w = k;
            }
        }
        if *w == usize::MAX {
            return Err(Error::msg(format!("no coefficients for face {f}")).hint("call specifyCoefficients for every face, or without \"Face\""));
        }
    }
    Ok(which)
}

/// Solution values and gradients at the quadrature points of the given elements.
fn state_at(mesh: &Mesh, elems: &[usize], r: &Rule, u: Option<&[f64]>) -> (Vec<f64>, Vec<f64>, Vec<f64>) {
    let nq = r.pts.len();
    let n = elems.len() * nq;
    let (mut uu, mut ux, mut uy) = (vec![0.0; n], vec![0.0; n], vec![0.0; n]);
    if let Some(u) = u {
        let refs: Vec<_> = r.pts.iter().map(|&(xi, eta)| basis(mesh.order, xi, eta)).collect();
        for (k, &e) in elems.iter().enumerate() {
            let nodes = mesh.element(e);
            for (q, (phi, dphi)) in refs.iter().enumerate() {
                let (_, _, g) = map_at(mesh, &nodes, phi, dphi);
                let i = k * nq + q;
                for (j, &nd) in nodes.iter().enumerate() {
                    uu[i] += phi[j] * u[nd];
                    ux[i] += g[j].0 * u[nd];
                    uy[i] += g[j].1 * u[nd];
                }
            }
        }
    }
    (uu, ux, uy)
}

/// Assemble the domain terms (and the boundary terms of the Neumann conditions).
pub fn assemble(it: &mut Interpreter, mesh: &Mesh, coefs: &[CoefSet], bcs: &[Bc], edge_faces: &[(usize, usize)], u: Option<&[f64]>, time: f64) -> Result<System> {
    let np = mesh.p.len();
    let r = rule(mesh.order);
    let nq = r.pts.len();
    let refs: Vec<_> = r.pts.iter().map(|&(xi, eta)| basis(mesh.order, xi, eta)).collect();
    let which = sets_of(mesh, coefs)?;
    let nb = if mesh.order == 2 { 6 } else { 3 };
    let any_d = coefs.iter().any(|s| !s.d.is_zero());
    let any_m = coefs.iter().any(|s| !s.m.is_zero());
    let mut tk: Vec<(usize, usize, f64)> = Vec::with_capacity(mesh.t.len() * nb * nb);
    let mut td: Vec<(usize, usize, f64)> = Vec::new();
    let mut tm: Vec<(usize, usize, f64)> = Vec::new();
    let mut f = vec![0.0; np];
    for (si, set) in coefs.iter().enumerate() {
        let elems: Vec<usize> = (0..mesh.t.len()).filter(|&e| which[e] == si).collect();
        if elems.is_empty() {
            continue;
        }
        // quadrature points of these elements
        let mut xs = Vec::with_capacity(elems.len() * nq);
        let mut ys = Vec::with_capacity(elems.len() * nq);
        let mut sub = Vec::with_capacity(elems.len() * nq);
        for &e in &elems {
            let nodes = mesh.element(e);
            for (phi, dphi) in &refs {
                let (p, _, _) = map_at(mesh, &nodes, phi, dphi);
                xs.push(p.0);
                ys.push(p.1);
                sub.push(mesh.tface[e] as f64);
            }
        }
        let (uu, ux, uy) = state_at(mesh, &elems, &r, u);
        let loc = Loc { x: &xs, y: &ys, nx: None, ny: None, sub: &sub };
        let st = State { u: &uu, ux: &ux, uy: &uy, time };
        let (cr, cv) = eval(it, &set.c, &loc, &st, "c")?;
        let cten = c_tensor(cr, &cv)?;
        let scalar = |it: &mut Interpreter, c: &Coef, what: &str| -> Result<Option<Vec<f64>>> {
            if c.is_zero() {
                return Ok(None);
            }
            let (rows, v) = eval(it, c, &loc, &st, what)?;
            if rows != 1 {
                return Err(Error::msg(format!("{what} must be one value per point for a single equation, got {rows}")));
            }
            Ok(Some(v))
        };
        let av = scalar(it, &set.a, "a")?;
        let fv = scalar(it, &set.f, "f")?;
        let dv = scalar(it, &set.d, "d")?;
        let mv = scalar(it, &set.m, "m")?;
        for (k, &e) in elems.iter().enumerate() {
            let nodes = mesh.element(e);
            let mut ke = vec![0.0; nb * nb];
            let mut de = vec![0.0; nb * nb];
            let mut me = vec![0.0; nb * nb];
            for (q, (phi, dphi)) in refs.iter().enumerate() {
                let i = k * nq + q;
                let (_, det, g) = map_at(mesh, &nodes, phi, dphi);
                let w = r.w[q] * det;
                let [c11, c21, c12, c22] = cten[i];
                let a = av.as_ref().map_or(0.0, |v| v[i]);
                for bi in 0..nb {
                    for bj in 0..nb {
                        let gi = g[bi];
                        let gj = g[bj];
                        ke[bi * nb + bj] += w * (gi.0 * (c11 * gj.0 + c12 * gj.1) + gi.1 * (c21 * gj.0 + c22 * gj.1) + a * phi[bi] * phi[bj]);
                        if let Some(dv) = &dv {
                            de[bi * nb + bj] += w * dv[i] * phi[bi] * phi[bj];
                        }
                        if let Some(mv) = &mv {
                            me[bi * nb + bj] += w * mv[i] * phi[bi] * phi[bj];
                        }
                    }
                    if let Some(fv) = &fv {
                        f[nodes[bi]] += w * fv[i] * phi[bi];
                    }
                }
            }
            for bi in 0..nb {
                for bj in 0..nb {
                    tk.push((nodes[bi], nodes[bj], ke[bi * nb + bj]));
                    if dv.is_some() {
                        td.push((nodes[bi], nodes[bj], de[bi * nb + bj]));
                    }
                    if mv.is_some() {
                        tm.push((nodes[bi], nodes[bj], me[bi * nb + bj]));
                    }
                }
            }
        }
    }
    // Neumann and Robin terms on the boundary pieces
    let bc_of = edge_bcs(bcs, edge_faces.len());
    let (gs, gw): (Vec<f64>, Vec<f64>) = if mesh.order == 1 {
        let s = 0.5 / 3f64.sqrt();
        (vec![0.5 - s, 0.5 + s], vec![0.5, 0.5])
    } else {
        let s = 0.5 * (0.6f64).sqrt();
        (vec![0.5 - s, 0.5, 0.5 + s], vec![5.0 / 18.0, 4.0 / 9.0, 5.0 / 18.0])
    };
    for (bi, bc) in bcs.iter().enumerate() {
        let BcKind::Neumann { g, q } = &bc.kind else { continue };
        if g.is_zero() && q.is_zero() {
            continue;
        }
        let pieces: Vec<usize> = (0..mesh.segs.len()).filter(|&k| bc_of[mesh.segs[k].edge] == Some(bi) && is_boundary(edge_faces[mesh.segs[k].edge])).collect();
        if pieces.is_empty() {
            continue;
        }
        let mut xs = Vec::new();
        let mut ys = Vec::new();
        let mut nxs = Vec::new();
        let mut nys = Vec::new();
        let mut jw = Vec::new();
        let mut psis = Vec::new();
        for &k in &pieces {
            let nodes = mesh.seg_nodes(k);
            let (lf, _) = edge_faces[mesh.segs[k].edge];
            for (qi, &s) in gs.iter().enumerate() {
                let (psi, dpsi) = basis_1d(mesh.order, s);
                let (mut x, mut y, mut tx, mut ty) = (0.0, 0.0, 0.0, 0.0);
                for (j, &nd) in nodes.iter().enumerate() {
                    x += psi[j] * mesh.p[nd].0;
                    y += psi[j] * mesh.p[nd].1;
                    tx += dpsi[j] * mesh.p[nd].0;
                    ty += dpsi[j] * mesh.p[nd].1;
                }
                let l = tx.hypot(ty);
                let (nx, ny) = if lf != 0 { (ty / l, -tx / l) } else { (-ty / l, tx / l) };
                xs.push(x);
                ys.push(y);
                nxs.push(nx);
                nys.push(ny);
                jw.push(gw[qi] * l);
                psis.push(psi);
            }
        }
        let npts = xs.len();
        let sub = vec![0.0; npts];
        let zeros = vec![0.0; npts];
        let ub = match u {
            Some(u) => {
                let mut v = Vec::with_capacity(npts);
                let mut i = 0;
                for &k in &pieces {
                    let nodes = mesh.seg_nodes(k);
                    for _ in 0..gs.len() {
                        v.push(nodes.iter().enumerate().map(|(j, &nd)| psis[i][j] * u[nd]).sum());
                        i += 1;
                    }
                }
                v
            }
            None => zeros.clone(),
        };
        let loc = Loc { x: &xs, y: &ys, nx: Some(&nxs), ny: Some(&nys), sub: &sub };
        let st = State { u: &ub, ux: &zeros, uy: &zeros, time };
        let (_, gv) = eval(it, g, &loc, &st, "g")?;
        let (_, qv) = eval(it, q, &loc, &st, "q")?;
        let mut i = 0;
        for &k in &pieces {
            let nodes = mesh.seg_nodes(k);
            for _ in 0..gs.len() {
                let psi = &psis[i];
                for (a, &na) in nodes.iter().enumerate() {
                    f[na] += jw[i] * gv[i] * psi[a];
                    if qv[i] != 0.0 {
                        for (b, &nbd) in nodes.iter().enumerate() {
                            tk.push((na, nbd, jw[i] * qv[i] * psi[a] * psi[b]));
                        }
                    }
                }
                i += 1;
            }
        }
    }
    let _ = (any_d, any_m);
    Ok(System {
        k: SparseMatrix::from_triplets(np, np, &tk),
        d: if td.is_empty() { None } else { Some(SparseMatrix::from_triplets(np, np, &td)) },
        m: if tm.is_empty() { None } else { Some(SparseMatrix::from_triplets(np, np, &tm)) },
        f,
    })
}

fn basis_1d(order: usize, s: f64) -> (Vec<f64>, Vec<f64>) {
    if order == 1 {
        (vec![1.0 - s, s], vec![-1.0, 1.0])
    } else {
        (vec![(1.0 - s) * (1.0 - 2.0 * s), s * (2.0 * s - 1.0), 4.0 * s * (1.0 - s)], vec![4.0 * s - 3.0, 4.0 * s - 1.0, 4.0 - 8.0 * s])
    }
}

fn is_boundary((l, r): (usize, usize)) -> bool {
    (l == 0) != (r == 0)
}

/// The condition that applies to each geometry edge (the last one naming it).
pub fn edge_bcs(bcs: &[Bc], nedges: usize) -> Vec<Option<usize>> {
    let mut of = vec![None; nedges];
    for (k, b) in bcs.iter().enumerate() {
        for &e in &b.edges {
            if e < nedges {
                of[e] = Some(k);
            }
        }
    }
    of
}

/// Dirichlet values: node → value at `time` (nodes of all Dirichlet boundary pieces).
pub fn dirichlet(it: &mut Interpreter, mesh: &Mesh, bcs: &[Bc], edge_faces: &[(usize, usize)], u: Option<&[f64]>, time: f64) -> Result<Vec<Option<f64>>> {
    let np = mesh.p.len();
    let mut out = vec![None; np];
    let bc_of = edge_bcs(bcs, edge_faces.len());
    for (bi, bc) in bcs.iter().enumerate() {
        let BcKind::Dirichlet { r, h } = &bc.kind else { continue };
        let mut nodes: Vec<usize> = Vec::new();
        let mut nxs = Vec::new();
        let mut nys = Vec::new();
        for (k, s) in mesh.segs.iter().enumerate() {
            if bc_of[s.edge] != Some(bi) || !is_boundary(edge_faces[s.edge]) {
                continue;
            }
            let (pa, pb) = (mesh.p[s.a], mesh.p[s.b]);
            let (tx, ty) = (pb.0 - pa.0, pb.1 - pa.1);
            let l = tx.hypot(ty).max(1e-300);
            let (nx, ny) = if edge_faces[s.edge].0 != 0 { (ty / l, -tx / l) } else { (-ty / l, tx / l) };
            for nd in mesh.seg_nodes(k) {
                nodes.push(nd);
                nxs.push(nx);
                nys.push(ny);
            }
        }
        if nodes.is_empty() {
            continue;
        }
        let xs: Vec<f64> = nodes.iter().map(|&n| mesh.p[n].0).collect();
        let ys: Vec<f64> = nodes.iter().map(|&n| mesh.p[n].1).collect();
        let sub = vec![0.0; nodes.len()];
        let zeros = vec![0.0; nodes.len()];
        let un: Vec<f64> = match u {
            Some(u) => nodes.iter().map(|&n| u[n]).collect(),
            None => zeros.clone(),
        };
        let loc = Loc { x: &xs, y: &ys, nx: Some(&nxs), ny: Some(&nys), sub: &sub };
        let st = State { u: &un, ux: &zeros, uy: &zeros, time };
        let (_, rv) = eval(it, r, &loc, &st, "u (or r)")?;
        let (_, hv) = eval(it, h, &loc, &st, "h")?;
        for (i, &n) in nodes.iter().enumerate() {
            if hv[i] == 0.0 {
                return Err(Error::msg("a Dirichlet condition has h = 0"));
            }
            out[n] = Some(rv[i] / hv[i]);
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------- reduced systems

/// Free (non-Dirichlet) nodes and the map node → free index.
pub struct Split {
    pub free: Vec<usize>,
    pub index: Vec<usize>,
}

pub fn split(dir: &[Option<f64>]) -> Split {
    let mut index = vec![usize::MAX; dir.len()];
    let mut free = Vec::new();
    for (i, d) in dir.iter().enumerate() {
        if d.is_none() {
            index[i] = free.len();
            free.push(i);
        }
    }
    Split { free, index }
}

/// A_II, and A_ID · u_D as a vector over the free nodes.
pub fn reduce(a: &SparseMatrix, s: &Split, ud: &[f64]) -> (SparseMatrix, Vec<f64>) {
    let n = s.free.len();
    let mut trip = Vec::with_capacity(a.nnz());
    let mut lift = vec![0.0; n];
    for c in 0..a.cols {
        for k in a.colptr[c]..a.colptr[c + 1] {
            let r = a.rowind[k];
            let ri = s.index[r];
            if ri == usize::MAX {
                continue;
            }
            let ci = s.index[c];
            if ci == usize::MAX {
                lift[ri] += a.vals[k] * ud[c];
            } else {
                trip.push((ri, ci, a.vals[k]));
            }
        }
    }
    (SparseMatrix::from_triplets(n, n, &trip), lift)
}

fn has_func(coefs: &[CoefSet], bcs: &[Bc]) -> bool {
    coefs.iter().any(|s| [&s.m, &s.d, &s.c, &s.a, &s.f].iter().any(|c| c.is_func()))
        || bcs.iter().any(|b| match &b.kind {
            BcKind::Dirichlet { r, h } => r.is_func() || h.is_func(),
            BcKind::Neumann { g, q } => g.is_func() || q.is_func(),
        })
}

/// The problem a model poses.
pub struct Problem<'a> {
    pub mesh: &'a Mesh,
    pub coefs: &'a [CoefSet],
    pub bcs: &'a [Bc],
    pub edge_faces: &'a [(usize, usize)],
}

/// Static solution; coefficients that depend on u are handled by fixed-point iteration.
pub fn solve_static(it: &mut Interpreter, pb: &Problem) -> Result<Vec<f64>> {
    let np = pb.mesh.p.len();
    let nonlinear = has_func(pb.coefs, pb.bcs);
    let mut u: Option<Vec<f64>> = None;
    for iter in 0..if nonlinear { 50 } else { 1 } {
        let sys = assemble(it, pb.mesh, pb.coefs, pb.bcs, pb.edge_faces, u.as_deref(), f64::NAN)?;
        let dir = dirichlet(it, pb.mesh, pb.bcs, pb.edge_faces, u.as_deref(), f64::NAN)?;
        let new = solve_reduced(&sys, &dir)?;
        if let Some(old) = &u {
            let diff = old.iter().zip(&new).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max);
            let size = new.iter().map(|x| x.abs()).fold(0.0, f64::max);
            if diff <= 1e-10 * size.max(1e-300) || diff == 0.0 {
                return Ok(new);
            }
            if iter == 49 {
                return Err(Error::msg(format!("solvepde: the nonlinear iteration did not converge (change {diff:.3e})")));
            }
        }
        u = Some(new);
    }
    Ok(u.unwrap_or_else(|| vec![0.0; np]))
}

fn solve_reduced(sys: &System, dir: &[Option<f64>]) -> Result<Vec<f64>> {
    let np = dir.len();
    let ud: Vec<f64> = dir.iter().map(|d| d.unwrap_or(0.0)).collect();
    let s = split(dir);
    let (kii, lift) = reduce(&sys.k, &s, &ud);
    let rhs: Vec<f64> = s.free.iter().enumerate().map(|(i, &n)| sys.f[n] - lift[i]).collect();
    let x = if s.free.is_empty() { Matrix::zeros(0, 1) } else { crate::sparse::solve(&kii, &Matrix::col_vec(rhs)).map_err(|_| singular_problem())? };
    let mut u = ud;
    for (i, &n) in s.free.iter().enumerate() {
        u[n] = x.data[i];
    }
    debug_assert_eq!(u.len(), np);
    Ok(u)
}

fn singular_problem() -> Error {
    Error::msg("solvepde: the system is singular").hint("a pure Neumann problem with a = 0 has no unique solution: add a Dirichlet condition or a > 0")
}

// ---------------------------------------------------------------- time stepping

pub struct TimeOpts {
    pub rtol: f64,
    pub atol: f64,
    pub max_steps: usize,
}

type Lu = faer::sparse::linalg::solvers::Lu<usize, f64>;

fn factor(a: &SparseMatrix) -> Result<Lu> {
    a.to_faer().sp_lu().map_err(|_| singular_problem())
}

fn lu_solve(lu: &Lu, b: &[f64]) -> Vec<f64> {
    use faer::linalg::solvers::Solve;
    let mut x = faer::Mat::<f64>::from_fn(b.len(), 1, |i, _| b[i]);
    lu.solve_in_place(x.as_mut());
    (0..b.len()).map(|i| x[(i, 0)]).collect()
}

fn mulv(a: &SparseMatrix, x: &[f64]) -> Vec<f64> {
    let mut y = vec![0.0; a.rows];
    a.mul_vec(x, &mut y);
    y
}

/// The reduced matrices and load at a time: K, D, M over the free nodes, and the load with
/// the Dirichlet values (and their rates) moved to the right side.
struct Reduced {
    k: SparseMatrix,
    d: SparseMatrix,
    m: Option<SparseMatrix>,
    f: Vec<f64>,
    ud: Vec<f64>,
}

fn reduced_at(it: &mut Interpreter, pb: &Problem, s: &Split, u: &[f64], t: f64, time_dep_bc: bool) -> Result<Reduced> {
    let sys = assemble(it, pb.mesh, pb.coefs, pb.bcs, pb.edge_faces, Some(u), t)?;
    let dir = dirichlet(it, pb.mesh, pb.bcs, pb.edge_faces, Some(u), t)?;
    let ud: Vec<f64> = dir.iter().map(|d| d.unwrap_or(0.0)).collect();
    let (k, lk) = reduce(&sys.k, s, &ud);
    let mut f: Vec<f64> = s.free.iter().enumerate().map(|(i, &n)| sys.f[n] - lk[i]).collect();
    let n = pb.mesh.p.len();
    let dsys = sys.d.clone().unwrap_or_else(|| SparseMatrix::zeros(n, n));
    // rates of the Dirichlet values by central differences
    let (udot, uddot) = if time_dep_bc {
        let dt = 1e-6 * t.abs().max(1.0);
        let a = dirichlet(it, pb.mesh, pb.bcs, pb.edge_faces, Some(u), t - dt)?;
        let b = dirichlet(it, pb.mesh, pb.bcs, pb.edge_faces, Some(u), t + dt)?;
        let v = |d: &[Option<f64>]| d.iter().map(|x| x.unwrap_or(0.0)).collect::<Vec<f64>>();
        let (va, vb) = (v(&a), v(&b));
        let udot: Vec<f64> = (0..n).map(|i| (vb[i] - va[i]) / (2.0 * dt)).collect();
        let uddot: Vec<f64> = (0..n).map(|i| (vb[i] - 2.0 * ud[i] + va[i]) / (dt * dt)).collect();
        (udot, uddot)
    } else {
        (vec![0.0; n], vec![0.0; n])
    };
    let (d, ld) = reduce(&dsys, s, &udot);
    for i in 0..f.len() {
        f[i] -= ld[i];
    }
    let m = match &sys.m {
        Some(msys) => {
            let (m, lm) = reduce(msys, s, &uddot);
            for i in 0..f.len() {
                f[i] -= lm[i];
            }
            Some(m)
        }
        None => None,
    };
    Ok(Reduced { k, d, m, f, ud })
}

/// Transient solution at the times in `tlist` (columns of the result), from `u0` (and `v0`
/// for second order in time). L-stable SDIRK2 (Alexander) with step-size control; each
/// stage solves one sparse system with the same matrix.
pub fn solve_transient(it: &mut Interpreter, pb: &Problem, tlist: &[f64], u0: &[f64], v0: Option<&[f64]>, o: &TimeOpts) -> Result<Vec<Vec<f64>>> {
    let np = pb.mesh.p.len();
    let t0 = tlist[0];
    let dynamic = has_func(pb.coefs, pb.bcs);
    // the free nodes are fixed: those not on a Dirichlet edge
    let dir0 = dirichlet(it, pb.mesh, pb.bcs, pb.edge_faces, Some(u0), t0)?;
    let s = split(&dir0);
    let nf = s.free.len();
    let mut full = u0.to_vec();
    for (i, d) in dir0.iter().enumerate() {
        if let Some(v) = d {
            full[i] = *v;
        }
    }
    let mut r = reduced_at(it, pb, &s, &full, t0, dynamic)?;
    let second = r.m.is_some();
    if !second && r.d.nnz() == 0 {
        return Err(Error::msg("solvepde with a time list needs d ≠ 0 or m ≠ 0").hint("for a static problem call solvepde(model) without times"));
    }
    let gamma = 1.0 - std::f64::consts::FRAC_1_SQRT_2;
    let mut u: Vec<f64> = s.free.iter().map(|&n| full[n]).collect();
    let mut v: Vec<f64> = match v0 {
        Some(v0) => s.free.iter().map(|&n| v0[n]).collect(),
        None => vec![0.0; nf],
    };
    let mut out = Vec::with_capacity(tlist.len());
    let assemble_full = |u: &[f64], ud: &[f64]| -> Vec<f64> {
        let mut f = ud.to_vec();
        for (i, &n) in s.free.iter().enumerate() {
            f[n] = u[i];
        }
        f
    };
    out.push(assemble_full(&u, &r.ud));
    let span = (tlist[tlist.len() - 1] - t0).abs();
    let dir_sign = if tlist[tlist.len() - 1] >= t0 { 1.0 } else { -1.0 };
    let mut h = span * 1e-4;
    if h == 0.0 {
        h = 1e-6;
    }
    let mut t = t0;
    let mut steps = 0;
    let mut cached: Option<(f64, Lu)> = None;
    let norm = |e: &[f64], a: &[f64], b: &[f64]| -> f64 {
        if e.is_empty() {
            return 0.0;
        }
        (e.iter().zip(a.iter().zip(b)).map(|(e, (a, b))| (e / (o.atol + o.rtol * a.abs().max(b.abs()))).powi(2)).sum::<f64>() / e.len() as f64).sqrt()
    };
    for &target in &tlist[1..] {
        while (target - t) * dir_sign > 1e-12 * span.max(1e-300) {
            steps += 1;
            if steps > o.max_steps {
                return Err(Error::msg(format!("solvepde: more than {} time steps", o.max_steps)).hint("the problem may be very stiff or the tolerances too tight"));
            }
            crate::interrupt::check()?;
            let mut hs = h.min((target - t).abs());
            if (target - t).abs() - hs < 1e-12 * span {
                hs = (target - t).abs();
            }
            let hstep = hs * dir_sign;
            // coefficients at the stage times when they may change
            let (r1, r2) = if dynamic {
                let ufull = assemble_full(&u, &r.ud);
                (reduced_at(it, pb, &s, &ufull, t + gamma * hstep, true)?, Some(reduced_at(it, pb, &s, &ufull, t + hstep, true)?))
            } else {
                (Reduced { k: r.k.clone(), d: r.d.clone(), m: r.m.clone(), f: r.f.clone(), ud: r.ud.clone() }, None)
            };
            let r2ref = r2.as_ref().unwrap_or(&r1);
            let gh = gamma * hstep;
            let matrix = |rr: &Reduced| -> SparseMatrix {
                if second {
                    let m = rr.m.as_ref().expect("m");
                    m.add(&rr.d, 1.0, gh).add(&rr.k, 1.0, gh * gh)
                } else {
                    rr.d.add(&rr.k, 1.0, gh)
                }
            };
            if dynamic || cached.as_ref().is_none_or(|(hc, _)| *hc != hstep) {
                cached = Some((hstep, factor(&matrix(&r1))?));
            }
            let lu1 = &cached.as_ref().expect("factored").1;
            let (unew, vnew, err) = if !second {
                // stage 1: (D + γhK) k1 = F(t1) − K u
                let ku = mulv(&r1.k, &u);
                let rhs1: Vec<f64> = (0..nf).map(|i| r1.f[i] - ku[i]).collect();
                let k1 = lu_solve(lu1, &rhs1);
                let lu2_own;
                let lu2 = if dynamic {
                    lu2_own = factor(&matrix(r2ref))?;
                    &lu2_own
                } else {
                    lu1
                };
                let y1: Vec<f64> = (0..nf).map(|i| u[i] + hstep * (1.0 - gamma) * k1[i]).collect();
                let ky = mulv(&r2ref.k, &y1);
                let rhs2: Vec<f64> = (0..nf).map(|i| r2ref.f[i] - ky[i]).collect();
                let k2 = lu_solve(lu2, &rhs2);
                let unew: Vec<f64> = (0..nf).map(|i| y1[i] + hstep * gamma * k2[i]).collect();
                let est: Vec<f64> = (0..nf).map(|i| hstep * (1.0 - gamma) * (k1[i] - k2[i])).collect();
                let err = norm(&est, &u, &unew);
                (unew, v.clone(), err)
            } else {
                // u' = v, M v' = F − K u − D v; stage derivatives (U', V') with U' = ṽ + γh V'
                let stage = |rr: &Reduced, lu: &Lu, ut: &[f64], vt: &[f64]| -> (Vec<f64>, Vec<f64>) {
                    let kut = mulv(&rr.k, ut);
                    let kvt = mulv(&rr.k, vt);
                    let dvt = mulv(&rr.d, vt);
                    let rhs: Vec<f64> = (0..nf).map(|i| rr.f[i] - kut[i] - gh * kvt[i] - dvt[i]).collect();
                    let vp = lu_solve(lu, &rhs);
                    let up: Vec<f64> = (0..nf).map(|i| vt[i] + gh * vp[i]).collect();
                    (up, vp)
                };
                let (u1, v1) = stage(&r1, lu1, &u, &v);
                let lu2_own;
                let lu2 = if dynamic {
                    lu2_own = factor(&matrix(r2ref))?;
                    &lu2_own
                } else {
                    lu1
                };
                let ut: Vec<f64> = (0..nf).map(|i| u[i] + hstep * (1.0 - gamma) * u1[i]).collect();
                let vt: Vec<f64> = (0..nf).map(|i| v[i] + hstep * (1.0 - gamma) * v1[i]).collect();
                let (u2, v2) = stage(r2ref, lu2, &ut, &vt);
                let unew: Vec<f64> = (0..nf).map(|i| ut[i] + hstep * gamma * u2[i]).collect();
                let vnew: Vec<f64> = (0..nf).map(|i| vt[i] + hstep * gamma * v2[i]).collect();
                let eu: Vec<f64> = (0..nf).map(|i| hstep * (1.0 - gamma) * (u1[i] - u2[i])).collect();
                let err = norm(&eu, &u, &unew);
                (unew, vnew, err)
            };
            if err <= 1.0 || hs <= 1e-12 * span {
                t += hstep;
                u = unew;
                v = vnew;
                if dynamic {
                    r = r2.unwrap_or(r1);
                }
                // grow the step only by large factors so the factorization is reused
                let fac = 0.9 / err.max(1e-10).sqrt();
                if fac > 2.0 && hs >= h * 0.999 {
                    h = hs * fac.min(4.0);
                }
            } else {
                h = hs * (0.9 / err.sqrt()).clamp(0.1, 0.5);
            }
        }
        out.push(assemble_full(&u, &r.ud));
    }
    let _ = np;
    Ok(out)
}

// ---------------------------------------------------------------- gradients and queries

/// Gradients at the nodes: the average over the elements around each node, weighted by
/// element area.
pub fn nodal_gradients(mesh: &Mesh, u: &[f64]) -> (Vec<f64>, Vec<f64>) {
    let np = mesh.p.len();
    let (mut gx, mut gy, mut w) = (vec![0.0; np], vec![0.0; np], vec![0.0; np]);
    let refs: Vec<_> = node_ref(mesh.order).into_iter().map(|(a, b)| basis(mesh.order, a, b)).collect();
    for e in 0..mesh.t.len() {
        let nodes = mesh.element(e);
        let area = mesh.area(e).abs();
        for (k, (phi, dphi)) in refs.iter().enumerate() {
            let (_, _, g) = map_at(mesh, &nodes, phi, dphi);
            let (sx, sy) = nodes.iter().enumerate().fold((0.0, 0.0), |acc, (j, &nd)| (acc.0 + g[j].0 * u[nd], acc.1 + g[j].1 * u[nd]));
            gx[nodes[k]] += area * sx;
            gy[nodes[k]] += area * sy;
            w[nodes[k]] += area;
        }
    }
    for i in 0..np {
        if w[i] > 0.0 {
            gx[i] /= w[i];
            gy[i] /= w[i];
        }
    }
    (gx, gy)
}

/// Locates points in a mesh with a bucket grid over the triangles.
pub struct Locator<'a> {
    mesh: &'a Mesh,
    x0: f64,
    y0: f64,
    cw: f64,
    ch: f64,
    nx: usize,
    ny: usize,
    cells: Vec<Vec<usize>>,
}

impl<'a> Locator<'a> {
    pub fn new(mesh: &'a Mesh) -> Locator<'a> {
        let (mut x0, mut x1, mut y0, mut y1) = (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY);
        for p in &mesh.p {
            x0 = x0.min(p.0);
            x1 = x1.max(p.0);
            y0 = y0.min(p.1);
            y1 = y1.max(p.1);
        }
        let nt = mesh.t.len().max(1);
        let n = ((nt as f64).sqrt().ceil() as usize).clamp(1, 1024);
        let (cw, ch) = (((x1 - x0) / n as f64).max(1e-300), ((y1 - y0) / n as f64).max(1e-300));
        let mut cells = vec![Vec::new(); n * n];
        for (e, tri) in mesh.t.iter().enumerate() {
            let xs = tri.map(|v| mesh.p[v].0);
            let ys = tri.map(|v| mesh.p[v].1);
            let cx = |x: f64| (((x - x0) / cw).floor().max(0.0) as usize).min(n - 1);
            let cy = |y: f64| (((y - y0) / ch).floor().max(0.0) as usize).min(n - 1);
            let (i0, i1) = (cx(xs.iter().copied().fold(f64::INFINITY, f64::min)), cx(xs.iter().copied().fold(f64::NEG_INFINITY, f64::max)));
            let (j0, j1) = (cy(ys.iter().copied().fold(f64::INFINITY, f64::min)), cy(ys.iter().copied().fold(f64::NEG_INFINITY, f64::max)));
            for j in j0..=j1 {
                for i in i0..=i1 {
                    cells[j * n + i].push(e);
                }
            }
        }
        Locator { mesh, x0, y0, cw, ch, nx: n, ny: n, cells }
    }

    /// The element containing (x, y) and the reference coordinates there (from the corners).
    pub fn find(&self, x: f64, y: f64) -> Option<(usize, f64, f64)> {
        if !x.is_finite() || !y.is_finite() {
            return None;
        }
        let i = ((x - self.x0) / self.cw).floor();
        let j = ((y - self.y0) / self.ch).floor();
        if i < -1.0 || j < -1.0 || i > self.nx as f64 || j > self.ny as f64 {
            return None;
        }
        let i = (i.max(0.0) as usize).min(self.nx - 1);
        let j = (j.max(0.0) as usize).min(self.ny - 1);
        let mut best: Option<(f64, usize, f64, f64)> = None;
        for &e in &self.cells[j * self.nx + i] {
            let [a, b, c] = self.mesh.t[e].map(|v| self.mesh.p[v]);
            let det = (b.0 - a.0) * (c.1 - a.1) - (c.0 - a.0) * (b.1 - a.1);
            let xi = ((x - a.0) * (c.1 - a.1) - (c.0 - a.0) * (y - a.1)) / det;
            let eta = ((b.0 - a.0) * (y - a.1) - (x - a.0) * (b.1 - a.1)) / det;
            let worst = (-xi).max(-eta).max(xi + eta - 1.0);
            if best.is_none_or(|bb| worst < bb.0) {
                best = Some((worst, e, xi, eta));
            }
        }
        match best {
            Some((w, e, xi, eta)) if w <= 1e-9 => Some((e, xi, eta)),
            _ => None,
        }
    }

    /// The solution at (x, y) (NaN outside the mesh).
    pub fn value(&self, u: &[f64], x: f64, y: f64) -> f64 {
        match self.find(x, y) {
            Some((e, xi, eta)) => {
                let nodes = self.mesh.element(e);
                let (phi, _) = basis(self.mesh.order, xi, eta);
                nodes.iter().enumerate().map(|(k, &nd)| phi[k] * u[nd]).sum()
            }
            None => f64::NAN,
        }
    }

    /// The gradient at (x, y) (NaN outside).
    pub fn gradient(&self, u: &[f64], x: f64, y: f64) -> (f64, f64) {
        match self.find(x, y) {
            Some((e, xi, eta)) => {
                let nodes = self.mesh.element(e);
                let (phi, dphi) = basis(self.mesh.order, xi, eta);
                let (_, _, g) = map_at(self.mesh, &nodes, &phi, &dphi);
                nodes.iter().enumerate().fold((0.0, 0.0), |acc, (k, &nd)| (acc.0 + g[k].0 * u[nd], acc.1 + g[k].1 * u[nd]))
            }
            None => (f64::NAN, f64::NAN),
        }
    }
}

/// The L2 error ‖u_h − exact‖ by quadrature, for tests.
pub fn l2_error(mesh: &Mesh, u: &[f64], exact: impl Fn(f64, f64) -> f64) -> f64 {
    let r = rule(2);
    let mut s = 0.0;
    for e in 0..mesh.t.len() {
        let nodes = mesh.element(e);
        for (q, &(xi, eta)) in r.pts.iter().enumerate() {
            let (phi, dphi) = basis(mesh.order, xi, eta);
            let (p, det, _) = map_at(mesh, &nodes, &phi, &dphi);
            let uh: f64 = nodes.iter().enumerate().map(|(k, &nd)| phi[k] * u[nd]).sum();
            s += r.w[q] * det * (uh - exact(p.0, p.1)).powi(2);
        }
    }
    s.sqrt()
}

/// The mass matrix of the mesh (∫ φᵢ φⱼ), e.g. for eigenvalue problems with d = 1.
pub fn matrices_for_eigen(it: &mut Interpreter, pb: &Problem) -> Result<(SparseMatrix, SparseMatrix, Split)> {
    let sys = assemble(it, pb.mesh, pb.coefs, pb.bcs, pb.edge_faces, None, f64::NAN)?;
    let np = pb.mesh.p.len();
    let d = sys.d.ok_or_else(|| Error::msg("solvepdeeig needs d ≠ 0: the problem is −∇·(c∇u) + a u = λ d u"))?;
    if sys.m.is_some() {
        return Err(Error::msg("solvepdeeig with m ≠ 0 (λ² terms) is not supported yet"));
    }
    let dir: Vec<Option<f64>> = dirichlet(it, pb.mesh, pb.bcs, pb.edge_faces, None, f64::NAN)?.into_iter().map(|d| d.map(|_| 0.0)).collect();
    let s = split(&dir);
    let zeros = vec![0.0; np];
    let (k, _) = reduce(&sys.k, &s, &zeros);
    let (m, _) = reduce(&d, &s, &zeros);
    Ok((k, m, s))
}
