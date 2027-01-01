//! Finite elements on triangles: assembly of
//!
//!   m ∂²u/∂t² + d ∂u/∂t − ∇·(c ∇u) + a u = f
//!
//! for one equation or a system of N (u has N components; m, d, a are N×N, c an N×N
//! array of 2×2 blocks, f an N-vector). Unknowns are numbered component-major:
//! component k of node i is k·Np + i, so the nodal solution is an Np×N matrix.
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

/// The equation coefficients for some faces of a 2-D geometry, or cells of a 3-D one (all when
/// `faces` is None).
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
    /// the equations it applies to (0-based; None: all)
    pub comps: Option<Vec<usize>>,
}

impl Bc {
    pub fn comps(&self, n: usize) -> Vec<usize> {
        self.comps.clone().unwrap_or_else(|| (0..n).collect())
    }
}

/// Points where a coefficient is evaluated.
pub struct Loc<'a> {
    pub x: &'a [f64],
    pub y: &'a [f64],
    pub nx: Option<&'a [f64]>,
    pub ny: Option<&'a [f64]>,
    pub sub: &'a [f64],
}

/// The solution at those points (`rows` components per point, point-major).
pub struct State<'a> {
    pub u: &'a [f64],
    pub ux: &'a [f64],
    pub uy: &'a [f64],
    pub time: f64,
    pub rows: usize,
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
            let r = st.rows.max(1);
            let rm = |v: &[f64]| Value::Num(Matrix::new(r, v.len() / r, v.to_vec()));
            let sf = vec![("u".to_string(), rm(st.u)), ("ux".to_string(), rm(st.ux)), ("uy".to_string(), rm(st.uy)), ("time".to_string(), Value::scalar(st.time))];
            let out = it.call_function(f, vec![struct_val(StructArray::scalar(lf)), struct_val(StructArray::scalar(sf))], 1)?;
            let m = out.into_iter().next().ok_or_else(|| Error::msg(format!("the {what} function returned nothing")))?.to_matrix()?;
            if m.data.len() == 1 {
                return Ok((1, vec![m.data[0]; n]));
            }
            if m.cols == n {
                // rows × n, column k for point k: already in the layout we use
                return Ok((m.rows, m.data.to_vec()));
            }
            if m.rows == n && m.cols == 1 {
                return Ok((1, m.data.to_vec()));
            }
            Err(Error::msg(format!("the {what} function returned a {}×{} matrix for {n} points", m.rows, m.cols)).hint("return one column per point: a row vector the size of location.x"))
        }
    }
}

/// c at each point as N×N blocks [c11 c21 c12 c22] (block (i, j) at i·N + j), from MATLAB's
/// forms, tried in this order: 1 (isotropic, every equation), N (isotropic per equation),
/// 2N (c11, c22 per equation), 3N (c11, c12, c22), 4N (c11, c21, c12, c22), N(N+1)/2
/// (isotropic, symmetric coupling: c11; c12 c22; c13 c23 c33 …), N² (isotropic coupling,
/// column-major) and 4N² (all blocks, column-major by block).
fn c_blocks(rows: usize, v: &[f64], n: usize) -> Result<Vec<Vec<[f64; 4]>>> {
    let pts = v.len().checked_div(rows).unwrap_or(0);
    let iso = |x: f64| [x, 0.0, 0.0, x];
    let tri = n * (n + 1) / 2;
    let form = if rows == 1 {
        0
    } else if rows == n {
        1
    } else if rows == 2 * n {
        2
    } else if rows == 3 * n {
        3
    } else if rows == 4 * n {
        4
    } else if rows == tri {
        5
    } else if rows == n * n {
        6
    } else if rows == 4 * n * n {
        7
    } else {
        return Err(Error::msg(format!("c has {rows} entries per point for {n} equation{}", if n == 1 { "" } else { "s" }))
            .hint(if n == 1 { "give 1 (isotropic), 2 (c11, c22), 3 (c11, c12, c22) or 4 (c11, c21, c12, c22) values".to_string() } else { format!("give 1, N, 2N, 3N, 4N, N(N+1)/2, N² or 4N² values (N = {n})") }));
    };
    Ok((0..pts)
        .map(|k| {
            let e = &v[k * rows..(k + 1) * rows];
            let mut b = vec![[0.0; 4]; n * n];
            for i in 0..n {
                match form {
                    0 => b[i * n + i] = iso(e[0]),
                    1 => b[i * n + i] = iso(e[i]),
                    2 => b[i * n + i] = [e[2 * i], 0.0, 0.0, e[2 * i + 1]],
                    3 => b[i * n + i] = [e[3 * i], e[3 * i + 1], e[3 * i + 1], e[3 * i + 2]],
                    4 => b[i * n + i] = [e[4 * i], e[4 * i + 1], e[4 * i + 2], e[4 * i + 3]],
                    _ => {}
                }
            }
            for i in 0..n {
                for j in 0..n {
                    match form {
                        5 => {
                            let (lo, hi) = (i.min(j), i.max(j));
                            b[i * n + j] = iso(e[hi * (hi + 1) / 2 + lo]);
                        }
                        6 => b[i * n + j] = iso(e[j * n + i]),
                        7 => {
                            let o = 4 * (j * n + i);
                            b[i * n + j] = [e[o], e[o + 1], e[o + 2], e[o + 3]];
                        }
                        _ => {}
                    }
                }
            }
            b
        })
        .collect())
}

/// An N×N coefficient (a, d, m, q, h) at each point, row-major, from 1 (times the identity),
/// N (diagonal), N(N+1)/2 (symmetric: a11; a12 a22; a13 a23 a33 …) or N² (column-major)
/// values per point.
pub fn mat_coef(rows: usize, v: &[f64], n: usize, what: &str) -> Result<Vec<Vec<f64>>> {
    let pts = v.len().checked_div(rows).unwrap_or(0);
    let tri = n * (n + 1) / 2;
    if ![1, n, tri, n * n].contains(&rows) {
        return Err(Error::msg(format!("{what} has {rows} values per point for {n} equations")).hint(format!("give 1, N, N(N+1)/2 or N² values (N = {n})")));
    }
    Ok((0..pts)
        .map(|k| {
            let e = &v[k * rows..(k + 1) * rows];
            let mut m = vec![0.0; n * n];
            for i in 0..n {
                for j in 0..n {
                    m[i * n + j] = if rows == 1 {
                        if i == j { e[0] } else { 0.0 }
                    } else if rows == n {
                        if i == j { e[i] } else { 0.0 }
                    } else if rows == tri {
                        let (lo, hi) = (i.min(j), i.max(j));
                        e[hi * (hi + 1) / 2 + lo]
                    } else {
                        e[j * n + i]
                    };
                }
            }
            m
        })
        .collect())
}

/// An N-vector coefficient (f, g, r): 1 value (for every component) or N per point.
pub fn vec_coef(rows: usize, v: &[f64], n: usize, what: &str) -> Result<Vec<f64>> {
    let pts = v.len().checked_div(rows).unwrap_or(0);
    if rows == n {
        return Ok(v.to_vec());
    }
    if rows == 1 {
        return Ok((0..pts).flat_map(|k| std::iter::repeat_n(v[k], n)).collect());
    }
    Err(Error::msg(format!("{what} has {rows} values per point for {n} equations")).hint(format!("give one value per equation ({n})")))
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

/// Solution values and gradients (n components, point-major) at the quadrature points of
/// the given elements.
fn state_at(mesh: &Mesh, elems: &[usize], r: &Rule, u: Option<&[f64]>, n: usize) -> (Vec<f64>, Vec<f64>, Vec<f64>) {
    let nq = r.pts.len();
    let np = mesh.p.len();
    let pts = elems.len() * nq;
    let (mut uu, mut ux, mut uy) = (vec![0.0; pts * n], vec![0.0; pts * n], vec![0.0; pts * n]);
    if let Some(u) = u {
        let refs: Vec<_> = r.pts.iter().map(|&(xi, eta)| basis(mesh.order, xi, eta)).collect();
        for (k, &e) in elems.iter().enumerate() {
            let nodes = mesh.element(e);
            for (q, (phi, dphi)) in refs.iter().enumerate() {
                let (_, _, g) = map_at(mesh, &nodes, phi, dphi);
                let i = (k * nq + q) * n;
                for c in 0..n {
                    for (j, &nd) in nodes.iter().enumerate() {
                        let v = u[c * np + nd];
                        uu[i + c] += phi[j] * v;
                        ux[i + c] += g[j].0 * v;
                        uy[i + c] += g[j].1 * v;
                    }
                }
            }
        }
    }
    (uu, ux, uy)
}

/// For each geometry edge and equation, the condition that applies (the last one naming
/// both).
pub fn owners(bcs: &[Bc], nedges: usize, n: usize) -> Vec<Vec<Option<usize>>> {
    let mut of = vec![vec![None; n]; nedges];
    for (k, b) in bcs.iter().enumerate() {
        for &e in &b.edges {
            if e < nedges {
                for c in b.comps(n) {
                    if c < n {
                        of[e][c] = Some(k);
                    }
                }
            }
        }
    }
    of
}

/// Assemble the domain terms (and the boundary terms of the Neumann conditions) for n
/// equations.
#[allow(clippy::too_many_arguments)]
pub fn assemble(it: &mut Interpreter, mesh: &Mesh, coefs: &[CoefSet], bcs: &[Bc], edge_faces: &[(usize, usize)], u: Option<&[f64]>, time: f64, n: usize) -> Result<System> {
    let np = mesh.p.len();
    let dim = n * np;
    let r = rule(mesh.order);
    let nq = r.pts.len();
    let refs: Vec<_> = r.pts.iter().map(|&(xi, eta)| basis(mesh.order, xi, eta)).collect();
    let which = sets_of(mesh, coefs)?;
    let nb = if mesh.order == 2 { 6 } else { 3 };
    let mut tk: Vec<(usize, usize, f64)> = Vec::with_capacity(mesh.t.len() * nb * nb * n);
    let mut td: Vec<(usize, usize, f64)> = Vec::new();
    let mut tm: Vec<(usize, usize, f64)> = Vec::new();
    let mut f = vec![0.0; dim];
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
        let (uu, ux, uy) = state_at(mesh, &elems, &r, u, n);
        let loc = Loc { x: &xs, y: &ys, nx: None, ny: None, sub: &sub };
        let st = State { u: &uu, ux: &ux, uy: &uy, time, rows: n };
        let (cr, cv) = eval(it, &set.c, &loc, &st, "c")?;
        let cten = c_blocks(cr, &cv, n)?;
        let matrix = |it: &mut Interpreter, c: &Coef, what: &str| -> Result<Option<Vec<Vec<f64>>>> {
            if c.is_zero() {
                return Ok(None);
            }
            let (rows, v) = eval(it, c, &loc, &st, what)?;
            Ok(Some(mat_coef(rows, &v, n, what)?))
        };
        let av = matrix(it, &set.a, "a")?;
        let dv = matrix(it, &set.d, "d")?;
        let mv = matrix(it, &set.m, "m")?;
        let fv = if set.f.is_zero() {
            None
        } else {
            let (rows, v) = eval(it, &set.f, &loc, &st, "f")?;
            Some(vec_coef(rows, &v, n, "f")?)
        };
        // which blocks are present anywhere (to keep the matrices sparse)
        let cblk: Vec<bool> = (0..n * n).map(|b| cten.iter().any(|p| p[b].iter().any(|&x| x != 0.0))).collect();
        let used = |v: &Option<Vec<Vec<f64>>>| -> Vec<bool> { (0..n * n).map(|b| v.as_ref().is_some_and(|v| v.iter().any(|p| p[b] != 0.0))).collect() };
        let (ablk, dblk, mblk) = (used(&av), used(&dv), used(&mv));
        let ne = nb * n;
        for (k, &e) in elems.iter().enumerate() {
            let nodes = mesh.element(e);
            let mut ke = vec![0.0; ne * ne];
            let mut de = vec![0.0; ne * ne];
            let mut me = vec![0.0; ne * ne];
            for (q, (phi, dphi)) in refs.iter().enumerate() {
                let i = k * nq + q;
                let (_, det, g) = map_at(mesh, &nodes, phi, dphi);
                let w = r.w[q] * det;
                for ci in 0..n {
                    for cj in 0..n {
                        let blk = ci * n + cj;
                        if !(cblk[blk] || ablk[blk] || dblk[blk] || mblk[blk]) {
                            continue;
                        }
                        let [c11, c21, c12, c22] = cten[i][blk];
                        let a = av.as_ref().map_or(0.0, |v| v[i][blk]);
                        let dd = dv.as_ref().map_or(0.0, |v| v[i][blk]);
                        let mm = mv.as_ref().map_or(0.0, |v| v[i][blk]);
                        for bi in 0..nb {
                            let gi = g[bi];
                            let row = (ci * nb + bi) * ne;
                            for bj in 0..nb {
                                let gj = g[bj];
                                let pp = phi[bi] * phi[bj];
                                let col = cj * nb + bj;
                                ke[row + col] += w * (gi.0 * (c11 * gj.0 + c12 * gj.1) + gi.1 * (c21 * gj.0 + c22 * gj.1) + a * pp);
                                de[row + col] += w * dd * pp;
                                me[row + col] += w * mm * pp;
                            }
                        }
                    }
                }
                if let Some(fv) = &fv {
                    for c in 0..n {
                        for bi in 0..nb {
                            f[c * np + nodes[bi]] += w * fv[i * n + c] * phi[bi];
                        }
                    }
                }
            }
            for ci in 0..n {
                for cj in 0..n {
                    let blk = ci * n + cj;
                    for bi in 0..nb {
                        for bj in 0..nb {
                            let (gr, gc) = (ci * np + nodes[bi], cj * np + nodes[bj]);
                            let l = (ci * nb + bi) * ne + cj * nb + bj;
                            if cblk[blk] || ablk[blk] {
                                tk.push((gr, gc, ke[l]));
                            }
                            if dblk[blk] {
                                td.push((gr, gc, de[l]));
                            }
                            if mblk[blk] {
                                tm.push((gr, gc, me[l]));
                            }
                        }
                    }
                }
            }
        }
    }
    // Neumann and Robin terms on the boundary pieces
    let own = owners(bcs, edge_faces.len(), n);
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
        let comps = bc.comps(n);
        let nc = comps.len();
        let pieces: Vec<usize> = (0..mesh.segs.len()).filter(|&k| comps.iter().any(|&c| own[mesh.segs[k].edge][c] == Some(bi)) && is_boundary(edge_faces[mesh.segs[k].edge])).collect();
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
        let zeros = vec![0.0; npts * n];
        let ub = match u {
            Some(u) => {
                let mut v = Vec::with_capacity(npts * n);
                let mut i = 0;
                for &k in &pieces {
                    let nodes = mesh.seg_nodes(k);
                    for _ in 0..gs.len() {
                        for c in 0..n {
                            v.push(nodes.iter().enumerate().map(|(j, &nd)| psis[i][j] * u[c * np + nd]).sum());
                        }
                        i += 1;
                    }
                }
                v
            }
            None => zeros.clone(),
        };
        let loc = Loc { x: &xs, y: &ys, nx: Some(&nxs), ny: Some(&nys), sub: &sub };
        let st = State { u: &ub, ux: &zeros, uy: &zeros, time, rows: n };
        let (gr, gv) = eval(it, g, &loc, &st, "g")?;
        let gv = vec_coef(gr, &gv, nc, "g")?;
        let (qr, qv) = eval(it, q, &loc, &st, "q")?;
        let qv = mat_coef(qr, &qv, nc, "q")?;
        let mut i = 0;
        for &k in &pieces {
            let nodes = mesh.seg_nodes(k);
            let active: Vec<bool> = comps.iter().map(|&c| own[mesh.segs[k].edge][c] == Some(bi)).collect();
            for _ in 0..gs.len() {
                let psi = &psis[i];
                for (ia, &ca) in comps.iter().enumerate() {
                    if !active[ia] {
                        continue;
                    }
                    for (a, &na) in nodes.iter().enumerate() {
                        f[ca * np + na] += jw[i] * gv[i * nc + ia] * psi[a];
                        for (ib, &cb) in comps.iter().enumerate() {
                            let qq = qv[i][ia * nc + ib];
                            if qq != 0.0 {
                                for (b, &nbd) in nodes.iter().enumerate() {
                                    tk.push((ca * np + na, cb * np + nbd, jw[i] * qq * psi[a] * psi[b]));
                                }
                            }
                        }
                    }
                }
                i += 1;
            }
        }
    }
    Ok(System {
        k: SparseMatrix::from_triplets(dim, dim, &tk),
        d: if td.is_empty() { None } else { Some(SparseMatrix::from_triplets(dim, dim, &td)) },
        m: if tm.is_empty() { None } else { Some(SparseMatrix::from_triplets(dim, dim, &tm)) },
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

/// Dirichlet values: unknown → value at `time` (the listed equations at the nodes of all
/// Dirichlet boundary pieces).
pub fn dirichlet(it: &mut Interpreter, mesh: &Mesh, bcs: &[Bc], edge_faces: &[(usize, usize)], u: Option<&[f64]>, time: f64, n: usize) -> Result<Vec<Option<f64>>> {
    let np = mesh.p.len();
    let mut out = vec![None; n * np];
    let own = owners(bcs, edge_faces.len(), n);
    for (bi, bc) in bcs.iter().enumerate() {
        let BcKind::Dirichlet { r, h } = &bc.kind else { continue };
        let comps = bc.comps(n);
        let nc = comps.len();
        let mut nodes: Vec<usize> = Vec::new();
        let mut nxs = Vec::new();
        let mut nys = Vec::new();
        let mut act: Vec<Vec<bool>> = Vec::new();
        for (k, sg) in mesh.segs.iter().enumerate() {
            if !is_boundary(edge_faces[sg.edge]) {
                continue;
            }
            let a: Vec<bool> = comps.iter().map(|&c| own[sg.edge][c] == Some(bi)).collect();
            if !a.iter().any(|&x| x) {
                continue;
            }
            let (pa, pb) = (mesh.p[sg.a], mesh.p[sg.b]);
            let (tx, ty) = (pb.0 - pa.0, pb.1 - pa.1);
            let l = tx.hypot(ty).max(1e-300);
            let (nx, ny) = if edge_faces[sg.edge].0 != 0 { (ty / l, -tx / l) } else { (-ty / l, tx / l) };
            for nd in mesh.seg_nodes(k) {
                nodes.push(nd);
                nxs.push(nx);
                nys.push(ny);
                act.push(a.clone());
            }
        }
        if nodes.is_empty() {
            continue;
        }
        let xs: Vec<f64> = nodes.iter().map(|&nd| mesh.p[nd].0).collect();
        let ys: Vec<f64> = nodes.iter().map(|&nd| mesh.p[nd].1).collect();
        let sub = vec![0.0; nodes.len()];
        let zeros = vec![0.0; nodes.len() * n];
        let un: Vec<f64> = match u {
            Some(u) => nodes.iter().flat_map(|&nd| (0..n).map(move |c| u[c * np + nd])).collect(),
            None => zeros.clone(),
        };
        let loc = Loc { x: &xs, y: &ys, nx: Some(&nxs), ny: Some(&nys), sub: &sub };
        let st = State { u: &un, ux: &zeros, uy: &zeros, time, rows: n };
        let (rr, rv) = eval(it, r, &loc, &st, "u (or r)")?;
        let rv = vec_coef(rr, &rv, nc, "u (or r)")?;
        let (hr, hv) = eval(it, h, &loc, &st, "h")?;
        let hv = mat_coef(hr, &hv, nc, "h")?;
        for (i, &nd) in nodes.iter().enumerate() {
            for (ia, &c) in comps.iter().enumerate() {
                if !act[i][ia] {
                    continue;
                }
                if (0..nc).any(|ib| ib != ia && hv[i][ia * nc + ib] != 0.0) {
                    return Err(Error::msg("a Dirichlet condition with a non-diagonal h is not supported").hint("give h as one value per equation, or use EquationIndex"));
                }
                let hh = hv[i][ia * nc + ia];
                if hh == 0.0 {
                    return Err(Error::msg("a Dirichlet condition has h = 0"));
                }
                out[c * np + nd] = Some(rv[i * nc + ia] / hh);
            }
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

pub fn has_func(coefs: &[CoefSet], bcs: &[Bc]) -> bool {
    coefs.iter().any(|s| [&s.m, &s.d, &s.c, &s.a, &s.f].iter().any(|c| c.is_func()))
        || bcs.iter().any(|b| match &b.kind {
            BcKind::Dirichlet { r, h } => r.is_func() || h.is_func(),
            BcKind::Neumann { g, q } => g.is_func() || q.is_func(),
        })
}

/// The problem a model poses.
pub struct Problem<'a> {
    pub mesh: &'a Mesh,
    /// the number of equations
    pub n: usize,
    pub coefs: &'a [CoefSet],
    pub bcs: &'a [Bc],
    pub edge_faces: &'a [(usize, usize)],
}

/// A discretized problem: what the static, transient and eigenvalue solvers need from a
/// mesh and its coefficients (the 2-D [`Problem`] and the 3-D `fem3::Problem3`).
pub trait Disc {
    /// unknowns: nodes × equations, component-major
    fn dofs(&self) -> usize;
    fn assemble(&self, it: &mut Interpreter, u: Option<&[f64]>, time: f64) -> Result<System>;
    fn dirichlet(&self, it: &mut Interpreter, u: Option<&[f64]>, time: f64) -> Result<Vec<Option<f64>>>;
    /// whether anything is a function (of location, state or time)
    fn dynamic(&self) -> bool;
}

impl Disc for Problem<'_> {
    fn dofs(&self) -> usize {
        self.mesh.p.len() * self.n
    }
    fn assemble(&self, it: &mut Interpreter, u: Option<&[f64]>, time: f64) -> Result<System> {
        assemble(it, self.mesh, self.coefs, self.bcs, self.edge_faces, u, time, self.n)
    }
    fn dirichlet(&self, it: &mut Interpreter, u: Option<&[f64]>, time: f64) -> Result<Vec<Option<f64>>> {
        dirichlet(it, self.mesh, self.bcs, self.edge_faces, u, time, self.n)
    }
    fn dynamic(&self) -> bool {
        has_func(self.coefs, self.bcs)
    }
}

/// Static solution; coefficients that depend on u are handled by fixed-point iteration.
pub fn solve_static(it: &mut Interpreter, pb: &Problem) -> Result<Vec<f64>> {
    solve_static_from(it, pb, None, 1e-10, 50)
}

/// Static solution; coefficients that depend on u are handled by fixed-point (Picard)
/// iteration from `init` (zero when None) until the largest change is under
/// tol·max|u|, in at most maxit steps.
pub fn solve_static_from<P: Disc + ?Sized>(it: &mut Interpreter, pb: &P, init: Option<Vec<f64>>, tol: f64, maxit: usize) -> Result<Vec<f64>> {
    let np = pb.dofs();
    let nonlinear = pb.dynamic();
    let maxit = maxit.max(2);
    let mut u: Option<Vec<f64>> = init.filter(|v| v.len() == np);
    for iter in 0..if nonlinear { maxit } else { 1 } {
        let sys = pb.assemble(it, u.as_deref(), f64::NAN)?;
        let dir = pb.dirichlet(it, u.as_deref(), f64::NAN)?;
        let new = solve_reduced(&sys, &dir)?;
        if let Some(old) = &u {
            let diff = old.iter().zip(&new).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max);
            let size = new.iter().map(|x| x.abs()).fold(0.0, f64::max);
            if diff <= tol * size.max(1e-300) || diff == 0.0 {
                return Ok(new);
            }
            if iter + 1 == maxit {
                return Err(Error::msg(format!("solvepde: the nonlinear iteration did not converge (change {diff:.3e})")));
            }
        }
        u = Some(new);
    }
    Ok(u.unwrap_or_else(|| vec![0.0; np]))
}

/// A matrix symmetric up to rounding (elasticity's blocks are assembled in different orders)
/// made exactly symmetric, so the sparse solver takes Cholesky rather than LU (5× faster on a
/// 3-D elastic body).
fn symmetric_if_close(k: SparseMatrix) -> SparseMatrix {
    if k.rows != k.cols || k.is_symmetric() {
        return k;
    }
    let kt = k.transpose();
    let big = k.vals.iter().fold(0.0f64, |a, v| a.max(v.abs()));
    let diff = k.add(&kt, 1.0, -1.0);
    if diff.vals.iter().all(|v| v.abs() <= 1e-12 * big) {
        k.add(&kt, 0.5, 0.5)
    } else {
        k
    }
}

fn solve_reduced(sys: &System, dir: &[Option<f64>]) -> Result<Vec<f64>> {
    let np = dir.len();
    let ud: Vec<f64> = dir.iter().map(|d| d.unwrap_or(0.0)).collect();
    let s = split(dir);
    let (kii, lift) = reduce(&sys.k, &s, &ud);
    let kii = symmetric_if_close(kii);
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

fn reduced_at<P: Disc + ?Sized>(it: &mut Interpreter, pb: &P, s: &Split, u: &[f64], t: f64, time_dep_bc: bool) -> Result<Reduced> {
    let sys = pb.assemble(it, Some(u), t)?;
    let dir = pb.dirichlet(it, Some(u), t)?;
    let ud: Vec<f64> = dir.iter().map(|d| d.unwrap_or(0.0)).collect();
    let (k, lk) = reduce(&sys.k, s, &ud);
    let mut f: Vec<f64> = s.free.iter().enumerate().map(|(i, &n)| sys.f[n] - lk[i]).collect();
    let n = pb.dofs();
    let dsys = sys.d.clone().unwrap_or_else(|| SparseMatrix::zeros(n, n));
    // rates of the Dirichlet values by central differences
    let (udot, uddot) = if time_dep_bc {
        let dt = 1e-6 * t.abs().max(1.0);
        let a = pb.dirichlet(it, Some(u), t - dt)?;
        let b = pb.dirichlet(it, Some(u), t + dt)?;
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
/// for second order in time). Alexander's L-stable 3-stage SDIRK of order 3 with step-size
/// control by an embedded second-order solution (the local error estimate is O(h³)); each
/// stage solves one sparse system with the same matrix.
pub fn solve_transient<P: Disc + ?Sized>(it: &mut Interpreter, pb: &P, tlist: &[f64], u0: &[f64], v0: Option<&[f64]>, o: &TimeOpts) -> Result<Vec<Vec<f64>>> {
    let np = pb.dofs();
    let t0 = tlist[0];
    let dynamic = pb.dynamic();
    // the free nodes are fixed: those not on a Dirichlet edge
    let dir0 = pb.dirichlet(it, Some(u0), t0)?;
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
    // Alexander's 3-stage SDIRK of order 3, L-stable and stiffly accurate; the embedded
    // solution (b̂, order 2, from stages 1 and 2) gives the error estimate h·Σ(bᵢ − b̂ᵢ)kᵢ = O(h³)
    let gamma = 0.435_866_521_508_459;
    let tau = (1.0 + gamma) / 2.0;
    let b1 = -(6.0 * gamma * gamma - 16.0 * gamma + 1.0) / 4.0;
    let b2 = (6.0 * gamma * gamma - 20.0 * gamma + 5.0) / 4.0;
    let tab_a = [[0.0, 0.0], [tau - gamma, 0.0], [b1, b2]];
    let tab_c = [gamma, tau, 1.0];
    let tab_b = [b1, b2, gamma];
    let bh2 = (0.5 - gamma) / (tau - gamma);
    let tab_bh = [1.0 - bh2, bh2, 0.0];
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
            let stages: Vec<Reduced> = if dynamic {
                let ufull = assemble_full(&u, &r.ud);
                tab_c.iter().map(|&c| reduced_at(it, pb, &s, &ufull, t + c * hstep, true)).collect::<Result<_>>()?
            } else {
                vec![Reduced { k: r.k.clone(), d: r.d.clone(), m: r.m.clone(), f: r.f.clone(), ud: r.ud.clone() }]
            };
            let at = |i: usize| if dynamic { &stages[i] } else { &stages[0] };
            let gh = gamma * hstep;
            let matrix = |rr: &Reduced| -> SparseMatrix {
                if second {
                    let m = rr.m.as_ref().expect("m");
                    m.add(&rr.d, 1.0, gh).add(&rr.k, 1.0, gh * gh)
                } else {
                    rr.d.add(&rr.k, 1.0, gh)
                }
            };
            if !dynamic && cached.as_ref().is_none_or(|(hc, _)| *hc != hstep) {
                cached = Some((hstep, factor(&matrix(&stages[0]))?));
            }
            let own: Vec<Lu> = if dynamic { stages.iter().map(|rr| factor(&matrix(rr))).collect::<Result<_>>()? } else { vec![] };
            let lu_at = |i: usize| -> &Lu { if dynamic { &own[i] } else { &cached.as_ref().expect("factored").1 } };
            let comb = |base: &[f64], ks: &[Vec<f64>], w: &[f64]| -> Vec<f64> { (0..nf).map(|q| base[q] + hstep * ks.iter().zip(w).map(|(k, wj)| wj * k[q]).sum::<f64>()).collect() };
            let (unew, vnew, err) = if !second {
                // stage i: (D + γhK) kᵢ = F(tᵢ) − K (u + h Σⱼ aᵢⱼ kⱼ)
                let mut ks: Vec<Vec<f64>> = Vec::with_capacity(3);
                for i in 0..3 {
                    let y = comb(&u, &ks, &tab_a[i][..i]);
                    let rr = at(i);
                    let ky = mulv(&rr.k, &y);
                    let rhs: Vec<f64> = (0..nf).map(|q| rr.f[q] - ky[q]).collect();
                    ks.push(lu_solve(lu_at(i), &rhs));
                }
                let unew = comb(&u, &ks, &tab_b);
                let w: Vec<f64> = (0..3).map(|i| tab_b[i] - tab_bh[i]).collect();
                let est = comb(&vec![0.0; nf], &ks, &w);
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
                let (mut us, mut vs): (Vec<Vec<f64>>, Vec<Vec<f64>>) = (Vec::with_capacity(3), Vec::with_capacity(3));
                for i in 0..3 {
                    let ut = comb(&u, &us, &tab_a[i][..i]);
                    let vt = comb(&v, &vs, &tab_a[i][..i]);
                    let (up, vp) = stage(at(i), lu_at(i), &ut, &vt);
                    us.push(up);
                    vs.push(vp);
                }
                let unew = comb(&u, &us, &tab_b);
                let vnew = comb(&v, &vs, &tab_b);
                let w: Vec<f64> = (0..3).map(|i| tab_b[i] - tab_bh[i]).collect();
                let eu = comb(&vec![0.0; nf], &us, &w);
                let err = norm(&eu, &u, &unew);
                (unew, vnew, err)
            };
            if err <= 1.0 || hs <= 1e-12 * span {
                t += hstep;
                u = unew;
                v = vnew;
                if dynamic {
                    r = stages.into_iter().next_back().expect("three stages");
                }
                // grow the step only by large factors so the factorization is reused
                let fac = 0.9 / err.max(1e-10).cbrt();
                if fac > 2.0 && hs >= h * 0.999 {
                    h = hs * fac.min(4.0);
                }
            } else {
                h = hs * (0.9 / err.cbrt()).clamp(0.1, 0.5);
            }
        }
        out.push(assemble_full(&u, &r.ud));
    }
    let _ = np;
    Ok(out)
}

// ---------------------------------------------------------------- error indicators

/// Residual error indicators per triangle of a linear mesh: ηₖ² = hₖ²·‖f − a·u‖²ₖ plus half
/// of h_E·‖[n·c∇u]‖²_E over the interior edges of the triangle (the jumps of the normal flux),
/// as MATLAB's adaptmesh uses.
pub fn indicators(it: &mut Interpreter, pb: &Problem, u: &[f64]) -> Result<Vec<f64>> {
    let mesh = pb.mesh;
    let n = pb.n;
    let np = mesh.p.len();
    let ne = mesh.t.len();
    let which = sets_of(mesh, pb.coefs)?;
    let (phi, dphi) = basis(1, 1.0 / 3.0, 1.0 / 3.0);
    let mut eta2 = vec![0.0; ne];
    // flux c∇u of each component, per element
    let mut flux = vec![vec![(0.0, 0.0); n]; ne];
    for (si, set) in pb.coefs.iter().enumerate() {
        let elems: Vec<usize> = (0..ne).filter(|&e| which[e] == si).collect();
        if elems.is_empty() {
            continue;
        }
        let (mut xs, mut ys, mut sub) = (Vec::new(), Vec::new(), Vec::new());
        let (mut uu, mut ux, mut uy) = (Vec::new(), Vec::new(), Vec::new());
        for &e in &elems {
            let nodes = mesh.t[e].to_vec();
            let (p, _, g) = map_at(mesh, &nodes, &phi, &dphi);
            xs.push(p.0);
            ys.push(p.1);
            sub.push(mesh.tface[e] as f64);
            for c in 0..n {
                let v = |j: usize| u[c * np + nodes[j]];
                uu.push((0..3).map(|j| phi[j] * v(j)).sum::<f64>());
                ux.push((0..3).map(|j| g[j].0 * v(j)).sum::<f64>());
                uy.push((0..3).map(|j| g[j].1 * v(j)).sum::<f64>());
            }
        }
        let loc = Loc { x: &xs, y: &ys, nx: None, ny: None, sub: &sub };
        let st = State { u: &uu, ux: &ux, uy: &uy, time: f64::NAN, rows: n };
        let (cr, cv) = eval(it, &set.c, &loc, &st, "c")?;
        let cten = c_blocks(cr, &cv, n)?;
        let av = if set.a.is_zero() { None } else {
            let (r, v) = eval(it, &set.a, &loc, &st, "a")?;
            Some(mat_coef(r, &v, n, "a")?)
        };
        let fv = if set.f.is_zero() { None } else {
            let (r, v) = eval(it, &set.f, &loc, &st, "f")?;
            Some(vec_coef(r, &v, n, "f")?)
        };
        for (k, &e) in elems.iter().enumerate() {
            let [a0, b0, c0] = mesh.t[e];
            let h2 = [(a0, b0), (b0, c0), (c0, a0)].iter().map(|&(i, j)| (mesh.p[i].0 - mesh.p[j].0).powi(2) + (mesh.p[i].1 - mesh.p[j].1).powi(2)).fold(0.0, f64::max);
            let mut r2 = 0.0;
            for i in 0..n {
                let mut r = fv.as_ref().map_or(0.0, |f| f[k * n + i]);
                if let Some(a) = &av {
                    for j in 0..n {
                        r -= a[k][i * n + j] * uu[k * n + j];
                    }
                }
                r2 += r * r;
                let mut fl = (0.0, 0.0);
                for j in 0..n {
                    let [c11, c21, c12, c22] = cten[k][i * n + j];
                    let (gx, gy) = (ux[k * n + j], uy[k * n + j]);
                    fl.0 += c11 * gx + c12 * gy;
                    fl.1 += c21 * gx + c22 * gy;
                }
                flux[e][i] = fl;
            }
            eta2[e] += h2 * mesh.area(e).abs() * r2;
        }
    }
    let mut first: std::collections::HashMap<(usize, usize), usize> = std::collections::HashMap::new();
    for (e, t) in mesh.t.iter().enumerate() {
        for i in 0..3 {
            let (a, b) = (t[i], t[(i + 1) % 3]);
            let key = (a.min(b), a.max(b));
            if let Some(o) = first.remove(&key) {
                let (pa, pb2) = (mesh.p[a], mesh.p[b]);
                let len = (pb2.0 - pa.0).hypot(pb2.1 - pa.1);
                let (nx, ny) = ((pb2.1 - pa.1) / len, -(pb2.0 - pa.0) / len);
                let jump: f64 = (0..n).map(|c| ((flux[e][c].0 - flux[o][c].0) * nx + (flux[e][c].1 - flux[o][c].1) * ny).powi(2)).sum();
                let add = 0.5 * len * len * jump;
                eta2[e] += add;
                eta2[o] += add;
            } else {
                first.insert(key, e);
            }
        }
    }
    Ok(eta2.into_iter().map(f64::sqrt).collect())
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

/// K and the right-side matrix of an eigenvalue problem over the free unknowns:
/// −∇·(c∇u) + a·u = λ·d·u, or = λ²·m·u when m ≠ 0 (then the flag is true).
pub fn matrices_for_eigen<P: Disc + ?Sized>(it: &mut Interpreter, pb: &P) -> Result<(SparseMatrix, SparseMatrix, Split, bool)> {
    let sys = pb.assemble(it, None, f64::NAN)?;
    let np = pb.dofs();
    let (d, squared) = match (sys.d, sys.m) {
        (Some(_), Some(_)) => return Err(Error::msg("solvepdeeig: give d or m, not both").hint("−∇·(c∇u) + a u = λ d u, or = λ² m u")),
        (Some(d), None) => (d, false),
        (None, Some(m)) => (m, true),
        (None, None) => return Err(Error::msg("solvepdeeig needs d ≠ 0 (−∇·(c∇u) + a u = λ d u) or m ≠ 0 (= λ² m u)")),
    };
    let dir: Vec<Option<f64>> = pb.dirichlet(it, None, f64::NAN)?.into_iter().map(|d| d.map(|_| 0.0)).collect();
    let s = split(&dir);
    let zeros = vec![0.0; np];
    let (k, _) = reduce(&sys.k, &s, &zeros);
    let (m, _) = reduce(&d, &s, &zeros);
    Ok((k, m, s, squared))
}
