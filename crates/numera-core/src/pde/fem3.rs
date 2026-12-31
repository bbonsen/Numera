//! Tetrahedral finite elements for systems  m u'' + d u' − ∇·(c ⊗ ∇u) + a u = f  in 3-D:
//! linear (4-node) and quadratic (10-node, isoparametric) tetrahedra, assembled
//! component-major like the 2-D solver, whose static, transient and eigenvalue solvers
//! they share through [`Disc`].
//!
//! Coefficients are numbers or functions @(location, state): location.x, .y, .z,
//! .subdomain (.nx, .ny, .nz on faces), state.u, .ux, .uy, .uz (N rows), .time. Forms:
//! c per point as 1, N, 3N (diagonal per equation), 6N (symmetric per equation: c11 c12 c22
//! c13 c23 c33), 9N (full per equation, by columns), N(N+1)/2, N² (isotropic coupling) or
//! 9N² (all 3×3 blocks, block (i, j) at 9·(j·N + i)); a, d, m (and q, h) as 1, N,
//! N(N+1)/2 or N²; f (and g, r) as 1 or N.
//!
//! Quadrature: 4 points (degree 2) on linear elements, a collapsed 4×3×3 Gauss rule
//! (degree 4) on quadratic ones; 6 points (degree 4) on boundary triangles.

use super::fem::{mat_coef, vec_coef, Bc, BcKind, Coef, CoefSet, Disc, System};
use super::solid::{TetMesh, P3};
use crate::containers::{struct_val, StructArray};
use crate::error::{Error, Result};
use crate::interp::Interpreter;
use crate::matrix::Matrix;
use crate::sparse::SparseMatrix;
use crate::value::Value;

/// Points (and normals on faces) where a coefficient is evaluated, with the solution there:
/// `u`, `g` (gradients) hold N values per point, point-major.
pub struct At<'a> {
    pub p: &'a [P3],
    pub n: Option<&'a [P3]>,
    pub u: &'a [f64],
    pub g: &'a [P3],
    pub neq: usize,
    pub time: f64,
    /// the cell (1-based) of each point; None: all in cell 1
    pub sub: Option<&'a [f64]>,
}

fn row(v: impl Iterator<Item = f64>) -> Value {
    let v: Vec<f64> = v.collect();
    Value::Num(Matrix::new(1, v.len(), v))
}

/// A coefficient at points: (rows, values) with point k at `values[k*rows..]`.
pub fn eval(it: &mut Interpreter, c: &Coef, at: &At, what: &str) -> Result<(usize, Vec<f64>)> {
    let npts = at.p.len();
    match c {
        Coef::Const(v) => {
            let mut out = Vec::with_capacity(v.len() * npts);
            for _ in 0..npts {
                out.extend_from_slice(v);
            }
            Ok((v.len(), out))
        }
        Coef::Func(f) => {
            if npts == 0 {
                return Ok((1, vec![]));
            }
            let mut lf = vec![
                ("x".to_string(), row(at.p.iter().map(|q| q[0]))),
                ("y".to_string(), row(at.p.iter().map(|q| q[1]))),
                ("z".to_string(), row(at.p.iter().map(|q| q[2]))),
                ("subdomain".to_string(), match at.sub {
                    Some(s) => row(s.iter().copied()),
                    None => row(std::iter::repeat_n(1.0, npts)),
                }),
            ];
            if let Some(nn) = at.n {
                for (k, name) in ["nx", "ny", "nz"].iter().enumerate() {
                    lf.push((name.to_string(), row(nn.iter().map(|q| q[k]))));
                }
            }
            let r = at.neq.max(1);
            let rm = |v: Vec<f64>| Value::Num(Matrix::new(r, v.len() / r, v));
            let sf = vec![
                ("u".to_string(), rm(at.u.to_vec())),
                ("ux".to_string(), rm(at.g.iter().map(|g| g[0]).collect())),
                ("uy".to_string(), rm(at.g.iter().map(|g| g[1]).collect())),
                ("uz".to_string(), rm(at.g.iter().map(|g| g[2]).collect())),
                ("time".to_string(), Value::scalar(at.time)),
            ];
            let out = it.call_function(f, vec![struct_val(StructArray::scalar(lf)), struct_val(StructArray::scalar(sf))], 1)?;
            let m = out.into_iter().next().ok_or_else(|| Error::msg(format!("the {what} function returned nothing")))?.to_matrix()?;
            if m.data.len() == 1 {
                return Ok((1, vec![m.data[0]; npts]));
            }
            if m.cols == npts {
                return Ok((m.rows, m.data.to_vec()));
            }
            if m.rows == npts && m.cols == 1 {
                return Ok((1, m.data.to_vec()));
            }
            Err(Error::msg(format!("the {what} function returned a {}×{} matrix for {npts} points", m.rows, m.cols)).hint("return one column per point: a row vector the size of location.x"))
        }
    }
}

/// c at each point as N×N blocks of 3×3 matrices (column-major), block (i, j) at i·N + j.
fn c_blocks(rows: usize, v: &[f64], n: usize) -> Result<Vec<Vec<[f64; 9]>>> {
    let pts = v.len().checked_div(rows).unwrap_or(0);
    let iso = |x: f64| [x, 0.0, 0.0, 0.0, x, 0.0, 0.0, 0.0, x];
    let sym = |e: &[f64]| [e[0], e[1], e[3], e[1], e[2], e[4], e[3], e[4], e[5]];
    let tri = n * (n + 1) / 2;
    let form = [1, n, 3 * n, 6 * n, 9 * n, tri, n * n, 9 * n * n].iter().position(|&r| r == rows).ok_or_else(|| {
        Error::msg(format!("c has {rows} entries per point for {n} equation{}", if n == 1 { "" } else { "s" }))
            .hint(if n == 1 { "3-D: give 1 (isotropic), 3 (cxx, cyy, czz), 6 (c11 c12 c22 c13 c23 c33) or 9 (by columns) values".to_string() } else { format!("3-D: give 1, N, 3N, 6N, 9N, N(N+1)/2, N² or 9N² values (N = {n})") })
    })?;
    Ok((0..pts)
        .map(|k| {
            let e = &v[k * rows..(k + 1) * rows];
            let mut b = vec![[0.0; 9]; n * n];
            for i in 0..n {
                for j in 0..n {
                    let blk = &mut b[i * n + j];
                    match form {
                        0 if i == j => *blk = iso(e[0]),
                        1 if i == j => *blk = iso(e[i]),
                        2 if i == j => *blk = [e[3 * i], 0.0, 0.0, 0.0, e[3 * i + 1], 0.0, 0.0, 0.0, e[3 * i + 2]],
                        3 if i == j => *blk = sym(&e[6 * i..6 * i + 6]),
                        4 if i == j => blk.copy_from_slice(&e[9 * i..9 * i + 9]),
                        5 => {
                            let (lo, hi) = (i.min(j), i.max(j));
                            *blk = iso(e[hi * (hi + 1) / 2 + lo]);
                        }
                        6 => *blk = iso(e[j * n + i]),
                        7 => blk.copy_from_slice(&e[9 * (j * n + i)..9 * (j * n + i) + 9]),
                        _ => {}
                    }
                }
            }
            b
        })
        .collect())
}

// ------------------------------------------------------------------ reference elements

/// Shape functions and their reference gradients at barycentric (λ1, λ2, λ3).
pub fn basis(order: usize, l: [f64; 3]) -> (Vec<f64>, Vec<P3>) {
    let lam = [1.0 - l[0] - l[1] - l[2], l[0], l[1], l[2]];
    let dl: [P3; 4] = [[-1.0, -1.0, -1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    if order == 1 {
        return (lam.to_vec(), dl.to_vec());
    }
    let mut phi = Vec::with_capacity(10);
    let mut d = Vec::with_capacity(10);
    for i in 0..4 {
        phi.push(lam[i] * (2.0 * lam[i] - 1.0));
        d.push(dl[i].map(|x| (4.0 * lam[i] - 1.0) * x));
    }
    for (i, j) in super::solid::TET_EDGES {
        phi.push(4.0 * lam[i] * lam[j]);
        d.push([0, 1, 2].map(|k| 4.0 * (lam[j] * dl[i][k] + lam[i] * dl[j][k])));
    }
    (phi, d)
}

/// Quadrature on the reference tetrahedron (volume 1/6): points (λ1, λ2, λ3) and weights.
fn tet_rule(order: usize) -> Vec<([f64; 3], f64)> {
    if order == 1 {
        let (a, b) = (0.585_410_196_624_968_5, 0.138_196_601_125_010_5);
        return (0..4)
            .map(|k| {
                let mut l = [b; 4];
                l[k] = a;
                ([l[1], l[2], l[3]], 1.0 / 24.0)
            })
            .collect();
    }
    // collapsed (Duffy) Gauss–Legendre: ξ = u, η = v(1−u), ζ = w(1−u)(1−v)
    let g4 = gauss01(4);
    let g3 = gauss01(3);
    let mut out = Vec::with_capacity(36);
    for &(u, wu) in &g4 {
        for &(v, wv) in &g3 {
            for &(w, ww) in &g3 {
                out.push(([u, v * (1.0 - u), w * (1.0 - u) * (1.0 - v)], wu * wv * ww * (1.0 - u) * (1.0 - u) * (1.0 - v)));
            }
        }
    }
    out
}

/// Gauss–Legendre points and weights on [0, 1].
fn gauss01(n: usize) -> Vec<(f64, f64)> {
    let (x, w): (Vec<f64>, Vec<f64>) = match n {
        3 => (vec![-(0.6f64).sqrt(), 0.0, (0.6f64).sqrt()], vec![5.0 / 9.0, 8.0 / 9.0, 5.0 / 9.0]),
        _ => (
            vec![-0.861_136_311_594_052_6, -0.339_981_043_584_856_3, 0.339_981_043_584_856_3, 0.861_136_311_594_052_6],
            vec![0.347_854_845_137_453_9, 0.652_145_154_862_546_1, 0.652_145_154_862_546_1, 0.347_854_845_137_453_9],
        ),
    };
    x.iter().zip(&w).map(|(&x, &w)| ((x + 1.0) / 2.0, w / 2.0)).collect()
}

/// Degree-4 rule on the reference triangle (area 1/2): barycentric points, weights summing to 1/2.
fn tri_rule() -> Vec<([f64; 3], f64)> {
    let (a, wa) = (0.445_948_490_915_965, 0.223_381_589_678_011);
    let (c, wc) = (0.091_576_213_509_771, 0.109_951_743_655_322);
    let (b, d) = (1.0 - 2.0 * a, 1.0 - 2.0 * c);
    vec![([a, a, b], wa), ([a, b, a], wa), ([b, a, a], wa), ([c, c, d], wc), ([c, d, c], wc), ([d, c, c], wc)].into_iter().map(|(l, w)| (l, w / 2.0)).collect()
}

/// Triangle shape functions at barycentric (λ0, λ1, λ2) and their derivatives along
/// (s, t) = (λ1, λ2).
fn tri_basis(order: usize, l: [f64; 3]) -> (Vec<f64>, Vec<[f64; 2]>) {
    let dl = [[-1.0, -1.0], [1.0, 0.0], [0.0, 1.0]];
    if order == 1 {
        return (l.to_vec(), dl.to_vec());
    }
    let mut phi = Vec::with_capacity(6);
    let mut d = Vec::with_capacity(6);
    for i in 0..3 {
        phi.push(l[i] * (2.0 * l[i] - 1.0));
        d.push(dl[i].map(|x| (4.0 * l[i] - 1.0) * x));
    }
    for (i, j) in [(0, 1), (1, 2), (2, 0)] {
        phi.push(4.0 * l[i] * l[j]);
        d.push([0, 1].map(|k| 4.0 * (l[j] * dl[i][k] + l[i] * dl[j][k])));
    }
    (phi, d)
}

fn cross(a: P3, b: P3) -> P3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

/// The map of element `nodes` at a reference point: x, det J, physical gradients.
pub fn map_at(m: &TetMesh, nodes: &[usize], phi: &[f64], dphi: &[P3]) -> (P3, f64, Vec<P3>) {
    let mut x = [0.0; 3];
    let mut j = [[0.0; 3]; 3];
    for (k, &nd) in nodes.iter().enumerate() {
        let p = m.p[nd];
        for r in 0..3 {
            x[r] += phi[k] * p[r];
            for c in 0..3 {
                j[r][c] += p[r] * dphi[k][c];
            }
        }
    }
    let det = j[0][0] * (j[1][1] * j[2][2] - j[1][2] * j[2][1]) - j[0][1] * (j[1][0] * j[2][2] - j[1][2] * j[2][0]) + j[0][2] * (j[1][0] * j[2][1] - j[1][1] * j[2][0]);
    // (J⁻¹)[c][r] = cof(r, c) / det, so (J⁻ᵀ g)[r] = Σ_c cof(r, c) g[c] / det
    let cof = |r: usize, c: usize| {
        let (r1, r2) = ((r + 1) % 3, (r + 2) % 3);
        let (c1, c2) = ((c + 1) % 3, (c + 2) % 3);
        j[r1][c1] * j[r2][c2] - j[r1][c2] * j[r2][c1]
    };
    let g = dphi.iter().map(|d| [0, 1, 2].map(|r| (0..3).map(|c| cof(r, c) * d[c]).sum::<f64>() / det)).collect();
    (x, det, g)
}

// ------------------------------------------------------------------ the problem

/// A 3-D problem: mesh, number of equations, coefficients (cell 1), conditions on faces.
pub struct Problem3<'a> {
    pub mesh: &'a TetMesh,
    pub n: usize,
    pub coefs: &'a [CoefSet],
    pub bcs: &'a [Bc],
    /// number of faces of the geometry
    pub faces: usize,
}

impl Problem3<'_> {
    /// The coefficient set of each tetrahedron: the last one naming its cell (or all cells).
    pub(crate) fn sets(&self) -> Result<Vec<usize>> {
        let mut memo: Vec<Option<usize>> = Vec::new();
        (0..self.mesh.t.len())
            .map(|e| {
                let c = self.mesh.cell_of(e);
                if memo.len() <= c {
                    memo.resize(c + 1, None);
                }
                if memo[c].is_none() {
                    let k = (0..self.coefs.len()).rev().find(|&k| self.coefs[k].faces.as_ref().is_none_or(|f| f.contains(&(c + 1))));
                    memo[c] = Some(k.ok_or_else(|| Error::msg(format!("no coefficients for cell {}", c + 1)).hint("call specifyCoefficients for every cell, or without \"Cell\""))?);
                }
                Ok(memo[c].expect("set above"))
            })
            .collect()
    }
    /// For each face (1-based) and equation: the condition that applies (the last naming both).
    fn owners(&self) -> Vec<Vec<Option<usize>>> {
        let mut of = vec![vec![None; self.n]; self.faces + 1];
        for (k, b) in self.bcs.iter().enumerate() {
            for &e in &b.edges {
                if e < self.faces {
                    for c in b.comps(self.n) {
                        if c < self.n {
                            of[e + 1][c] = Some(k);
                        }
                    }
                }
            }
        }
        of
    }
}

impl Disc for Problem3<'_> {
    fn dofs(&self) -> usize {
        self.mesh.p.len() * self.n
    }
    fn dynamic(&self) -> bool {
        super::fem::has_func(self.coefs, self.bcs)
    }

    fn assemble(&self, it: &mut Interpreter, u: Option<&[f64]>, time: f64) -> Result<System> {
        let m = self.mesh;
        let n = self.n;
        let np = m.p.len();
        let dim = np * n;
        let order = m.order();
        let which = self.sets()?;
        let rule = tet_rule(order);
        let refs: Vec<(Vec<f64>, Vec<P3>)> = rule.iter().map(|(l, _)| basis(order, *l)).collect();
        let ne = m.t.len();
        let nq = rule.len();
        // geometry and state at every quadrature point
        let mut xs = Vec::with_capacity(ne * nq);
        let mut jw = Vec::with_capacity(ne * nq);
        let mut grads: Vec<Vec<P3>> = Vec::with_capacity(ne * nq);
        let mut us = vec![0.0; ne * nq * n];
        let mut ug = vec![[0.0; 3]; ne * nq * n];
        for e in 0..ne {
            let nodes = m.element(e);
            for (q, (phi, dphi)) in refs.iter().enumerate() {
                let (x, det, g) = map_at(m, &nodes, phi, dphi);
                if det <= 0.0 {
                    return Err(Error::msg(format!("element {} is inverted or flat (det J = {det:.3e})", e + 1)).hint("the mesh is invalid; generate it again with generateMesh"));
                }
                let i = e * nq + q;
                if let Some(u) = u {
                    for c in 0..n {
                        for (k, &nd) in nodes.iter().enumerate() {
                            let v = u[c * np + nd];
                            us[i * n + c] += phi[k] * v;
                            for d in 0..3 {
                                ug[i * n + c][d] += g[k][d] * v;
                            }
                        }
                    }
                }
                xs.push(x);
                jw.push(det * rule[q].1);
                grads.push(g);
            }
        }
        // the coefficients at every quadrature point, each cell's from its own set
        let npt = ne * nq;
        let mut cb: Vec<Vec<[f64; 9]>> = vec![Vec::new(); npt];
        // a, d, m: one n×n matrix per point, when some cell's is not zero
        type PerPoint = Option<Vec<Vec<f64>>>;
        let (mut av, mut dv, mut mv): (PerPoint, PerPoint, PerPoint) = (None, None, None);
        let mut fv: Option<Vec<f64>> = None;
        for (si, set) in self.coefs.iter().enumerate() {
            let elems: Vec<usize> = (0..ne).filter(|&e| which[e] == si).collect();
            if elems.is_empty() {
                continue;
            }
            let idx: Vec<usize> = elems.iter().flat_map(|&e| (0..nq).map(move |q| e * nq + q)).collect();
            let px: Vec<P3> = idx.iter().map(|&i| xs[i]).collect();
            let pu: Vec<f64> = idx.iter().flat_map(|&i| us[i * n..(i + 1) * n].iter().copied()).collect();
            let pg: Vec<P3> = idx.iter().flat_map(|&i| ug[i * n..(i + 1) * n].iter().copied()).collect();
            let sub: Vec<f64> = elems.iter().flat_map(|&e| std::iter::repeat_n((m.cell_of(e) + 1) as f64, nq)).collect();
            let at = At { p: &px, n: None, u: &pu, g: &pg, neq: n, time, sub: Some(&sub) };
            let (cr, cv) = eval(it, &set.c, &at, "c")?;
            for (k, blk) in c_blocks(cr, &cv, n)?.into_iter().enumerate() {
                cb[idx[k]] = blk;
            }
            for (coef, slot, what) in [(&set.a, &mut av, "a"), (&set.d, &mut dv, "d"), (&set.m, &mut mv, "m")] {
                if coef.is_zero() {
                    continue;
                }
                let (r, v) = eval(it, coef, &at, what)?;
                let full = slot.get_or_insert_with(|| vec![vec![0.0; n * n]; npt]);
                for (k, x) in mat_coef(r, &v, n, what)?.into_iter().enumerate() {
                    full[idx[k]] = x;
                }
            }
            if !set.f.is_zero() {
                let (r, v) = eval(it, &set.f, &at, "f")?;
                let v = vec_coef(r, &v, n, "f")?;
                let full = fv.get_or_insert_with(|| vec![0.0; npt * n]);
                for (k, &i) in idx.iter().enumerate() {
                    full[i * n..(i + 1) * n].copy_from_slice(&v[k * n..(k + 1) * n]);
                }
            }
        }
        let nn = refs[0].0.len();
        let mut tk = Vec::with_capacity(ne * nn * nn * n);
        let mut td = Vec::new();
        let mut tm = Vec::new();
        let mut f = vec![0.0; dim];
        let sz = nn * nn * n * n;
        let mut ke = vec![0.0; sz];
        let mut de = vec![0.0; sz];
        let mut me = vec![0.0; sz];
        let idx = |i: usize, a: usize, j: usize, b: usize| ((i * nn + a) * n + j) * nn + b;
        for e in 0..ne {
            let nodes = m.element(e);
            ke.iter_mut().for_each(|x| *x = 0.0);
            de.iter_mut().for_each(|x| *x = 0.0);
            me.iter_mut().for_each(|x| *x = 0.0);
            for (q, (phi, _)) in refs.iter().enumerate() {
                let i = e * nq + q;
                let w = jw[i];
                let g = &grads[i];
                for ci in 0..n {
                    for cj in 0..n {
                        let c = &cb[i][ci * n + cj];
                        if c.iter().any(|&x| x != 0.0) {
                            for b in 0..nn {
                                // C·∇φ_b
                                let cg = [0, 1, 2].map(|r| c[r] * g[b][0] + c[3 + r] * g[b][1] + c[6 + r] * g[b][2]);
                                for a in 0..nn {
                                    ke[idx(ci, a, cj, b)] += w * (g[a][0] * cg[0] + g[a][1] * cg[1] + g[a][2] * cg[2]);
                                }
                            }
                        }
                        for (vals, out) in [(&av, &mut ke), (&dv, &mut de), (&mv, &mut me)] {
                            if let Some(v) = vals {
                                let s = v[i][ci * n + cj];
                                if s != 0.0 {
                                    for a in 0..nn {
                                        for b in 0..nn {
                                            out[idx(ci, a, cj, b)] += w * s * phi[a] * phi[b];
                                        }
                                    }
                                }
                            }
                        }
                    }
                    if let Some(fv) = &fv {
                        let s = fv[i * n + ci];
                        for a in 0..nn {
                            f[ci * np + nodes[a]] += w * s * phi[a];
                        }
                    }
                }
            }
            for ci in 0..n {
                for a in 0..nn {
                    for cj in 0..n {
                        for b in 0..nn {
                            let (r, c) = (ci * np + nodes[a], cj * np + nodes[b]);
                            let k = idx(ci, a, cj, b);
                            if ke[k] != 0.0 {
                                tk.push((r, c, ke[k]));
                            }
                            if dv.is_some() && de[k] != 0.0 {
                                td.push((r, c, de[k]));
                            }
                            if mv.is_some() && me[k] != 0.0 {
                                tm.push((r, c, me[k]));
                            }
                        }
                    }
                }
            }
        }
        // Neumann and Robin terms on the boundary triangles
        let own = self.owners();
        let trule = tri_rule();
        let trefs: Vec<(Vec<f64>, Vec<[f64; 2]>)> = trule.iter().map(|(l, _)| tri_basis(order, *l)).collect();
        for (bi, bc) in self.bcs.iter().enumerate() {
            let BcKind::Neumann { g, q } = &bc.kind else { continue };
            if g.is_zero() && q.is_zero() {
                continue;
            }
            let comps = bc.comps(n);
            let nc = comps.len();
            let tris: Vec<usize> = (0..m.tri.len()).filter(|&k| comps.iter().any(|&c| c < n && own[m.tri[k].1][c] == Some(bi))).collect();
            if tris.is_empty() {
                continue;
            }
            let mut pts = Vec::new();
            let mut nrm = Vec::new();
            let mut wts = Vec::new();
            let mut ub = Vec::new();
            for &k in &tris {
                let nodes = m.tri_nodes(k);
                for (qi, (phi, d)) in trefs.iter().enumerate() {
                    let mut x = [0.0; 3];
                    let mut ts = [0.0; 3];
                    let mut tt = [0.0; 3];
                    for (j, &nd) in nodes.iter().enumerate() {
                        for r in 0..3 {
                            x[r] += phi[j] * m.p[nd][r];
                            ts[r] += d[j][0] * m.p[nd][r];
                            tt[r] += d[j][1] * m.p[nd][r];
                        }
                    }
                    let cr = cross(ts, tt);
                    let len = (cr[0] * cr[0] + cr[1] * cr[1] + cr[2] * cr[2]).sqrt();
                    pts.push(x);
                    nrm.push(cr.map(|v| v / len));
                    wts.push(len * trule[qi].1);
                    for c in 0..n {
                        ub.push(u.map_or(0.0, |u| nodes.iter().enumerate().map(|(j, &nd)| phi[j] * u[c * np + nd]).sum()));
                    }
                }
            }
            let zg = vec![[0.0; 3]; ub.len()];
            let at = At { p: &pts, n: Some(&nrm), u: &ub, g: &zg, neq: n, time, sub: None };
            let (gr, gv) = eval(it, g, &at, "g")?;
            let gv = vec_coef(gr, &gv, nc, "g")?;
            let (qr, qv) = eval(it, q, &at, "q")?;
            let qv = mat_coef(qr, &qv, nc, "q")?;
            let ntq = trule.len();
            for (s, &k) in tris.iter().enumerate() {
                let nodes = m.tri_nodes(k);
                let face = m.tri[k].1;
                for (qi, (phi, _)) in trefs.iter().enumerate() {
                    let i = s * ntq + qi;
                    let w = wts[i];
                    for (ia, &ca) in comps.iter().enumerate() {
                        if ca >= n || own[face][ca] != Some(bi) {
                            continue;
                        }
                        for (a, &na) in nodes.iter().enumerate() {
                            f[ca * np + na] += w * gv[i * nc + ia] * phi[a];
                            for (ib, &cb) in comps.iter().enumerate() {
                                let qq = qv[i][ia * nc + ib];
                                if qq != 0.0 && cb < n {
                                    for (b, &nb) in nodes.iter().enumerate() {
                                        tk.push((ca * np + na, cb * np + nb, w * qq * phi[a] * phi[b]));
                                    }
                                }
                            }
                        }
                    }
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

    fn dirichlet(&self, it: &mut Interpreter, u: Option<&[f64]>, time: f64) -> Result<Vec<Option<f64>>> {
        let m = self.mesh;
        let n = self.n;
        let np = m.p.len();
        let mut out = vec![None; np * n];
        let own = self.owners();
        for (bi, bc) in self.bcs.iter().enumerate() {
            let BcKind::Dirichlet { r, h } = &bc.kind else { continue };
            let comps = bc.comps(n);
            let nc = comps.len();
            // nodes with the equations this condition owns there
            let mut act: std::collections::BTreeMap<usize, Vec<bool>> = std::collections::BTreeMap::new();
            for k in 0..m.tri.len() {
                let face = m.tri[k].1;
                let a: Vec<bool> = comps.iter().map(|&c| c < n && own[face][c] == Some(bi)).collect();
                if !a.iter().any(|&x| x) {
                    continue;
                }
                for nd in m.tri_nodes(k) {
                    let e = act.entry(nd).or_insert_with(|| vec![false; nc]);
                    for (x, y) in e.iter_mut().zip(&a) {
                        *x |= *y;
                    }
                }
            }
            if act.is_empty() {
                continue;
            }
            let nodes: Vec<usize> = act.keys().copied().collect();
            let pts: Vec<P3> = nodes.iter().map(|&v| m.p[v]).collect();
            let un: Vec<f64> = nodes.iter().flat_map(|&nd| (0..n).map(move |c| u.map_or(0.0, |u| u[c * np + nd]))).collect();
            let zg = vec![[0.0; 3]; un.len()];
            let at = At { p: &pts, n: None, u: &un, g: &zg, neq: n, time, sub: None };
            let (rr, rv) = eval(it, r, &at, "u (or r)")?;
            let rv = vec_coef(rr, &rv, nc, "u (or r)")?;
            let (hr, hv) = eval(it, h, &at, "h")?;
            let hv = mat_coef(hr, &hv, nc, "h")?;
            for (i, &nd) in nodes.iter().enumerate() {
                for (ia, &c) in comps.iter().enumerate() {
                    if !act[&nd][ia] {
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
}

// ------------------------------------------------------------------ results

/// Reference (barycentric λ1..λ3) positions of an element's nodes.
fn node_ref(order: usize) -> Vec<[f64; 3]> {
    let mut v = vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    if order == 2 {
        for (i, j) in super::solid::TET_EDGES {
            v.push([0, 1, 2].map(|k| (v[i][k] + v[j][k]) / 2.0));
        }
    }
    v
}

/// Nodal gradients of one component: volume-weighted means of the element gradients at
/// each node.
pub fn gradients(m: &TetMesh, u: &[f64]) -> Vec<P3> {
    let np = m.p.len();
    let order = m.order();
    let refs: Vec<(Vec<f64>, Vec<P3>)> = node_ref(order).iter().map(|&l| basis(order, l)).collect();
    let mut acc = vec![[0.0; 3]; np];
    let mut w = vec![0.0; np];
    for e in 0..m.t.len() {
        let nodes = m.element(e);
        let vol = m.volume(e).abs();
        for (k, &nd) in nodes.iter().enumerate() {
            let (_, _, g) = map_at(m, &nodes, &refs[k].0, &refs[k].1);
            for (j, &nj) in nodes.iter().enumerate() {
                for d in 0..3 {
                    acc[nd][d] += vol * g[j][d] * u[nj];
                }
            }
            w[nd] += vol;
        }
    }
    acc.iter().zip(&w).map(|(a, &w)| if w > 0.0 { a.map(|x| x / w) } else { [0.0; 3] }).collect()
}

fn dot(a: P3, b: P3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Residual error indicators per tetrahedron of a linear mesh, the 3-D form of the 2-D
/// `adaptmesh` indicator: ηₖ² = hₖ²·‖f − a·u‖²ₖ plus half of h_F·‖[n·c∇u]‖²_F over the
/// interior faces of the tetrahedron (h: longest edge, values at centroids).
pub fn indicators(it: &mut Interpreter, pb: &Problem3, u: &[f64]) -> Result<Vec<f64>> {
    let m = pb.mesh;
    let n = pb.n;
    let np = m.p.len();
    let ne = m.t.len();
    let which = pb.sets()?;
    let mut eta2 = vec![0.0; ne];
    let mut flux = vec![vec![[0.0; 3]; n]; ne];
    for (si, set) in pb.coefs.iter().enumerate() {
        let elems: Vec<usize> = (0..ne).filter(|&e| which[e] == si).collect();
        if elems.is_empty() {
            continue;
        }
        let (mut xs, mut sub, mut uu, mut ug) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for &e in &elems {
            let g = bary_grads(m, e);
            let tet = m.t[e];
            xs.push([0, 1, 2].map(|k| tet.iter().map(|&v| m.p[v][k]).sum::<f64>() / 4.0));
            sub.push((m.cell_of(e) + 1) as f64);
            for c in 0..n {
                let v = |j: usize| u[c * np + tet[j]];
                uu.push((0..4).map(|j| v(j) / 4.0).sum::<f64>());
                ug.push([0, 1, 2].map(|d| (0..4).map(|j| g[j][d] * v(j)).sum::<f64>()));
            }
        }
        let at = At { p: &xs, n: None, u: &uu, g: &ug, neq: n, time: f64::NAN, sub: Some(&sub) };
        let (cr, cv) = eval(it, &set.c, &at, "c")?;
        let cb = c_blocks(cr, &cv, n)?;
        let av = if set.a.is_zero() { None } else {
            let (r, v) = eval(it, &set.a, &at, "a")?;
            Some(mat_coef(r, &v, n, "a")?)
        };
        let fv = if set.f.is_zero() { None } else {
            let (r, v) = eval(it, &set.f, &at, "f")?;
            Some(vec_coef(r, &v, n, "f")?)
        };
        for (k, &e) in elems.iter().enumerate() {
            let tet = m.t[e];
            let h2 = super::solid::TET_EDGES.iter().map(|&(i, j)| (0..3).map(|d| (m.p[tet[i]][d] - m.p[tet[j]][d]).powi(2)).sum::<f64>()).fold(0.0, f64::max);
            let mut r2 = 0.0;
            for i in 0..n {
                let mut r = fv.as_ref().map_or(0.0, |f| f[k * n + i]);
                if let Some(a) = &av {
                    for j in 0..n {
                        r -= a[k][i * n + j] * uu[k * n + j];
                    }
                }
                r2 += r * r;
                let mut fl = [0.0; 3];
                for j in 0..n {
                    let c = &cb[k][i * n + j];
                    let g = ug[k * n + j];
                    for (d, x) in fl.iter_mut().enumerate() {
                        *x += c[d] * g[0] + c[3 + d] * g[1] + c[6 + d] * g[2];
                    }
                }
                flux[e][i] = fl;
            }
            eta2[e] += h2 * m.volume(e).abs() * r2;
        }
    }
    let mut first: std::collections::HashMap<[usize; 3], usize> = std::collections::HashMap::new();
    for (e, tet) in m.t.iter().enumerate() {
        let [a, b, c, d] = *tet;
        for f in [[b, c, d], [a, c, d], [a, b, d], [a, b, c]] {
            let mut key = f;
            key.sort_unstable();
            if let Some(o) = first.remove(&key) {
                let (p0, p1, p2) = (m.p[key[0]], m.p[key[1]], m.p[key[2]]);
                let nrm = cross([0, 1, 2].map(|k| p1[k] - p0[k]), [0, 1, 2].map(|k| p2[k] - p0[k]));
                let area2 = dot(nrm, nrm).sqrt();
                let unit = nrm.map(|x| x / area2);
                let diam = [(p0, p1), (p1, p2), (p0, p2)].iter().map(|&(x, y)| (0..3).map(|k| (x[k] - y[k]).powi(2)).sum::<f64>()).fold(0.0, f64::max).sqrt();
                let jump: f64 = (0..n).map(|c| dot([0, 1, 2].map(|k| flux[e][c][k] - flux[o][c][k]), unit).powi(2)).sum();
                let add = 0.5 * diam * (area2 / 2.0) * jump;
                eta2[e] += add;
                eta2[o] += add;
            } else {
                first.insert(key, e);
            }
        }
    }
    Ok(eta2.into_iter().map(f64::sqrt).collect())
}

/// Gradients of the barycentric coordinates of the straight tetrahedron e.
fn bary_grads(m: &TetMesh, e: usize) -> [P3; 4] {
    let (_, _, g) = map_at(m, &m.t[e], &[0.25; 4], &basis(1, [0.25; 3]).1);
    [g[0], g[1], g[2], g[3]]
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
        for e in 0..m.t.len() {
            let mut a = [usize::MAX; 3];
            let mut b = [0; 3];
            for &v in &m.element(e) {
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
    /// The element and barycentric (λ1, λ2, λ3) of a point (None: outside the mesh).
    pub fn find(&self, q: P3) -> Option<(usize, [f64; 3])> {
        let mut c = [0usize; 3];
        for k in 0..3 {
            let f = (q[k] - self.lo[k]) / self.cell[k];
            if !(f > -1e-9 && f < self.n[k] as f64 + 1e-9) {
                return None;
            }
            c[k] = (f.floor().max(0.0) as usize).min(self.n[k] - 1);
        }
        let mut best: Option<(usize, [f64; 3], f64)> = None;
        for &e in &self.cells[c[0] + self.n[0] * (c[1] + self.n[1] * c[2])] {
            let g = bary_grads(self.m, e);
            let a = self.m.p[self.m.t[e][0]];
            let d = [q[0] - a[0], q[1] - a[1], q[2] - a[2]];
            let l = [dot(g[1], d), dot(g[2], d), dot(g[3], d)];
            let worst = (1.0 - l[0] - l[1] - l[2]).min(l[0]).min(l[1]).min(l[2]);
            if worst >= -1e-9 {
                return Some((e, l));
            }
            if best.as_ref().is_none_or(|b| worst > b.2) {
                best = Some((e, l, worst));
            }
        }
        best.filter(|b| b.2 > -1e-6).map(|b| (b.0, b.1))
    }
}

/// u (one component, over all nodes) at points (NaN outside) and its gradient.
pub fn interpolate(m: &TetMesh, loc: &Locator3, u: &[f64], q: &[P3]) -> (Vec<f64>, Vec<P3>) {
    let order = m.order();
    let mut val = Vec::with_capacity(q.len());
    let mut grad = Vec::with_capacity(q.len());
    for &p in q {
        match loc.find(p) {
            Some((e, l)) => {
                let nodes = m.element(e);
                let (phi, dphi) = basis(order, l);
                let (_, _, g) = map_at(m, &nodes, &phi, &dphi);
                val.push(nodes.iter().enumerate().map(|(k, &nd)| phi[k] * u[nd]).sum());
                let mut ge = [0.0; 3];
                for (k, &nd) in nodes.iter().enumerate() {
                    for d in 0..3 {
                        ge[d] += g[k][d] * u[nd];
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quadrature_integrates_monomials() {
        // ∫ ξ^a η^b ζ^c over the reference tetrahedron = a! b! c! / (a + b + c + 3)!
        let fact = |n: usize| (1..=n).product::<usize>() as f64;
        for (order, deg) in [(1, 2), (2, 4)] {
            let r = tet_rule(order);
            for a in 0..=deg {
                for b in 0..=deg - a {
                    for c in 0..=deg - a - b {
                        let got: f64 = r.iter().map(|(l, w)| w * l[0].powi(a as i32) * l[1].powi(b as i32) * l[2].powi(c as i32)).sum();
                        let want = fact(a) * fact(b) * fact(c) / fact(a + b + c + 3);
                        assert!((got - want).abs() < 1e-14, "order {order}: ξ^{a} η^{b} ζ^{c}: {got} vs {want}");
                    }
                }
            }
        }
        let r = tri_rule();
        for a in 0..=4 {
            for b in 0..=4 - a {
                let got: f64 = r.iter().map(|(l, w)| w * l[1].powi(a as i32) * l[2].powi(b as i32)).sum();
                let want = fact(a) * fact(b) / fact(a + b + 2);
                assert!((got - want).abs() < 1e-12, "triangle s^{a} t^{b}: {got} vs {want}");
            }
        }
    }

    #[test]
    fn shape_functions_are_a_partition_of_unity_and_nodal() {
        for order in [1, 2] {
            let pts = node_ref(order);
            for (k, &l) in pts.iter().enumerate() {
                let (phi, d) = basis(order, l);
                assert!((phi.iter().sum::<f64>() - 1.0).abs() < 1e-14);
                for (j, &v) in phi.iter().enumerate() {
                    assert!((v - if j == k { 1.0 } else { 0.0 }).abs() < 1e-14);
                }
                for c in 0..3 {
                    assert!(d.iter().map(|g| g[c]).sum::<f64>().abs() < 1e-13);
                }
            }
        }
    }
}
