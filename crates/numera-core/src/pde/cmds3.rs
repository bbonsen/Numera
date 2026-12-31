//! The 3-D side of the PDE model: `multicuboid`, `multicylinder`, `multisphere`, and the
//! branches of `generateMesh`, `applyBoundaryCondition`, `solvepde`, `solvepdeeig`,
//! `interpolateSolution` and `evaluateGradient` for models whose geometry is a solid.

use super::super::fem::{self, Coef};
use super::super::fem3;
use super::super::solid::{self, Solid, TetMesh, P3};
use super::super::surface;
use super::{col, eig_range, mat, model_of, one, ModelData, PdeModel};
use crate::containers::{struct_val, StructArray};
use crate::error::{Error, Result};
use crate::handles::{object_ref, object_val, Object};
use crate::interp::Interpreter;
use crate::matrix::Matrix;
use crate::value::Value;

/// A 3-D geometry (`multicuboid` and friends).
#[derive(Clone, Debug)]
pub struct Geometry3(pub Solid);

impl Object for Geometry3 {
    fn class(&self) -> &'static str {
        "DiscreteGeometry"
    }
    fn display(&self, name: &str) -> String {
        let (e, v) = self.0.edges_vertices();
        format!("{name} =\n  DiscreteGeometry ({}) with properties:\n\n       NumCells: {}\n       NumFaces: {}\n       NumEdges: {e}\n    NumVertices: {v}\n", self.0.name(), self.0.cells(), self.0.faces())
    }
    fn describe(&self) -> String {
        format!("3-D geometry ({})", self.0.name())
    }
    fn property(&self, name: &str) -> Option<Value> {
        let (e, v) = self.0.edges_vertices();
        Some(match name {
            "NumCells" => Value::scalar(self.0.cells() as f64),
            "NumFaces" => Value::scalar(self.0.faces() as f64),
            "NumEdges" => Value::scalar(e as f64),
            "NumVertices" => Value::scalar(v as f64),
            _ => return None,
        })
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

fn positive(a: &[Value], i: usize, what: &str, fname: &str) -> Result<f64> {
    let v = a.get(i).ok_or_else(|| Error::msg(format!("{fname} needs {what}")))?.as_scalar()?;
    if v.is_nan() || v <= 0.0 || v.is_infinite() {
        return Err(Error::msg(format!("{fname}: {what} must be a positive number, got {v}")));
    }
    Ok(v)
}

/// A closed surface from an STL file.
fn read_geometry(path: &str) -> Result<Geometry3> {
    let lower = path.to_ascii_lowercase();
    if !lower.ends_with(".stl") {
        return Err(Error::msg(format!("importGeometry reads STL files; `{path}` is not one")).hint("STEP and other CAD formats are not supported: export an STL"));
    }
    let bytes = std::fs::read(path).map_err(|e| Error::msg(format!("importGeometry: cannot read `{path}`: {e}")))?;
    let tris = surface::read_stl(&bytes)?;
    Ok(Geometry3(Solid::Surface(std::rc::Rc::new(surface::TriSurface::new(&tris)?))))
}

pub fn register(it: &mut Interpreter) {
    it.register(
        "importGeometry",
        "gm = importGeometry(model, \"part.stl\") — read a closed surface from an STL file (ASCII or binary) as the model's 3-D geometry;\n  gm = importGeometry(\"part.stl\") reads it on its own (then model.Geometry = gm). Vertices that agree to 1e-9 of the size are merged,\n  triangles are oriented outward, and the surface splits into faces where neighbouring triangles meet at more than 30°\n  (faces numbered in file order). generateMesh then fills it with a Delaunay tetrahedral mesh\n  (graded from the STL's triangles to Hmax where they are more than 5 times finer). The surface must be watertight\n  (every edge in two triangles). Closed parts nested inside the outer one are cells (inclusions): cell 1 is the outer part less\n  the parts inside it, the others follow in file order; give them coefficients with specifyCoefficients(…, \"Cell\", k).\n  Parts may also touch across faces (layers, an assembly): the shared face given in each part or once, with the same\n  triangles (vertices to 1e-9). Then cell 1 is the part of the first outside triangle in the file, the others follow in the\n  order of their first triangle. Parts that meet only along an edge or at a point, or whose shared faces are triangulated\n  differently, are refused.",
        |_, a, _| {
            let (model, file) = match a.len() {
                1 => (None, &a[0]),
                2 => (Some(model_of(a.first(), "importGeometry")?), &a[1]),
                _ => return Err(Error::msg("importGeometry(model, file) or importGeometry(file)")),
            };
            let path = file.text().ok_or_else(|| Error::msg("importGeometry: the file name must be text"))?.to_string();
            let g = read_geometry(&path)?;
            let v = object_val(g.clone());
            if let Some(m) = model {
                let mut d = m.0.borrow_mut();
                if let Some(r) = set_geometry(&mut d, &v) {
                    r?;
                }
            }
            one(v)
        },
    );
    it.register(
        "multicuboid",
        "gm = multicuboid(W, D, H) — a block W wide (x), D deep (y) and H high (z), centred on the z axis with 0 ≤ z ≤ H.\n  model.Geometry = gm; faces: 1 bottom, 2 top, 3 front (y = −D/2), 4 right (x = W/2), 5 back (y = D/2), 6 left.\n  Vectors W, D, H (scalars are repeated) make one cell per entry: nested blocks on z = 0, or stacked with\n  multicuboid(W, D, H, \"ZOffset\", z0) (cell k spans z0(k) ≤ z ≤ z0(k) + H(k)). A cell is its block less the smaller\n  blocks inside it. Faces are numbered cell by cell (bottom, top, front, right, back, left; a face two cells share once).\n  Give each cell its coefficients with specifyCoefficients(model, …, \"Cell\", k).\n  e.g. gm = multicuboid(1, 1, [0.5 0.5], \"ZOffset\", [0 0.5])   % two layers",
        |_, a, _| {
            let nums = a.iter().take_while(|v| v.text().is_none()).count();
            if nums != 3 {
                return Err(Error::msg("multicuboid(W, D, H) or multicuboid(W, D, H, \"ZOffset\", z0)"));
            }
            let o = crate::options::name_values(&a[3..], &["ZOffset"])?;
            let vals = |v: &Value, what: &str| -> Result<Vec<f64>> {
                let m = v.to_matrix()?;
                if m.data.is_empty() || m.data.iter().any(|x| !x.is_finite() || *x <= 0.0) {
                    return Err(Error::msg(format!("multicuboid: {what} must be positive numbers")));
                }
                Ok(m.data.to_vec())
            };
            let (w, d, h) = (vals(&a[0], "W")?, vals(&a[1], "D")?, vals(&a[2], "H")?);
            let z0 = match o.get("ZOffset") {
                Some(v) => {
                    let m = v.to_matrix()?;
                    if m.data.iter().any(|x| !x.is_finite()) {
                        return Err(Error::msg("multicuboid: ZOffset must be finite numbers"));
                    }
                    Some(m.data.into_vec())
                }
                None => None,
            };
            let n = [w.len(), d.len(), h.len(), z0.as_ref().map_or(1, Vec::len)].into_iter().max().unwrap_or(1);
            for (v, what) in [(w.len(), "W"), (d.len(), "D"), (h.len(), "H"), (z0.as_ref().map_or(1, Vec::len), "ZOffset")] {
                if v != 1 && v != n {
                    return Err(Error::msg(format!("multicuboid: {what} has {v} values for {n} cells")).hint("give one value, or one per cell"));
                }
            }
            let at = |v: &[f64], k: usize| if v.len() == 1 { v[0] } else { v[k] };
            if n == 1 && z0.as_ref().is_none_or(|z| z[0] == 0.0) {
                return one(object_val(Geometry3(Solid::Block { w: w[0], d: d[0], h: h[0] })));
            }
            let boxes: Vec<(f64, f64, f64, f64)> = (0..n).map(|k| (at(&w, k), at(&d, k), at(&h, k), z0.as_ref().map_or(0.0, |z| at(z, k)))).collect();
            one(object_val(Geometry3(Solid::Blocks(std::rc::Rc::new(solid::Blocks::new(&boxes)?)))))
        },
    );
    it.register(
        "multicylinder",
        "gm = multicylinder(R, H) — a cylinder of radius R about the z axis, 0 ≤ z ≤ H. model.Geometry = gm; faces: 1 bottom, 2 top, 3 side.",
        |_, a, _| {
            if a.len() > 2 {
                return Err(Error::msg("multicylinder(R, H) makes one cylinder; several cells are not supported yet"));
            }
            one(object_val(Geometry3(Solid::Cylinder { r: positive(&a, 0, "R", "multicylinder")?, h: positive(&a, 1, "H", "multicylinder")? })))
        },
    );
    it.register(
        "multisphere",
        "gm = multisphere(R) — a ball of radius R about the origin. model.Geometry = gm; its surface is face 1.",
        |_, a, _| {
            if a.len() > 1 {
                return Err(Error::msg("multisphere(R) makes one ball; several cells are not supported yet"));
            }
            one(object_val(Geometry3(Solid::Sphere { r: positive(&a, 0, "R", "multisphere")? })))
        },
    );
}

/// `model.Geometry = gm` with a 3-D geometry (None: not one).
pub fn set_geometry(d: &mut ModelData, v: &Value) -> Option<Result<()>> {
    let g = object_ref::<Geometry3>(v)?;
    d.solid = Some(g.0);
    d.tets = None;
    d.geom = None;
    d.mesh = None;
    Some(Ok(()))
}

pub fn geometry_value(s: &Solid) -> Value {
    object_val(Geometry3(s.clone()))
}

/// `model.Mesh` of a 3-D model: Nodes 3×Np, Elements 4×Ne (10×Ne quadratic).
pub fn mesh_value(m: &TetMesh) -> Value {
    let nodes: Vec<f64> = m.p.iter().flat_map(|p| *p).collect();
    let nn = if m.order() == 2 { 10 } else { 4 };
    let elems: Vec<f64> = (0..m.t.len()).flat_map(|e| m.element(e)).map(|v| (v + 1) as f64).collect();
    struct_val(StructArray::scalar(vec![
        ("Nodes".into(), mat(3, m.p.len(), nodes)),
        ("Elements".into(), mat(nn, m.t.len(), elems)),
        ("MaxElementSize".into(), Value::scalar(m.hmax)),
        ("GeometricOrder".into(), Value::Char(if nn == 10 { "quadratic" } else { "linear" }.into())),
    ]))
}

/// A 3-D mesh from a results or mesh struct (Nodes 3×Np), if it is one.
fn mesh_of(v: &Value) -> Option<Result<TetMesh>> {
    let Value::Struct(s) = v else { return None };
    let mv = s.get(0, "Mesh").unwrap_or(v);
    let Value::Struct(ms) = mv else { return None };
    let nodes = ms.get(0, "Nodes")?.to_matrix().ok()?;
    if nodes.rows != 3 {
        return None;
    }
    Some((|| {
        let el = ms.get(0, "Elements").ok_or_else(|| Error::msg("the mesh has no Elements"))?.to_matrix()?;
        if el.rows != 4 && el.rows != 10 {
            return Err(Error::msg("3-D meshes have 4 or 10 nodes per element"));
        }
        let p: Vec<P3> = (0..nodes.cols).map(|c| [nodes.get(0, c), nodes.get(1, c), nodes.get(2, c)]).collect();
        let mut t = Vec::with_capacity(el.cols);
        let mut mid = Vec::new();
        let node = |k: usize, c: usize| -> Result<usize> {
            let v = el.get(k, c);
            if v < 1.0 || v as usize > p.len() {
                return Err(Error::msg("the mesh's Elements refer to missing nodes"));
            }
            Ok(v as usize - 1)
        };
        for c in 0..el.cols {
            t.push([node(0, c)?, node(1, c)?, node(2, c)?, node(3, c)?]);
            if el.rows == 10 {
                mid.push([node(4, c)?, node(5, c)?, node(6, c)?, node(7, c)?, node(8, c)?, node(9, c)?]);
            }
        }
        Ok(TetMesh { p, t, tri: vec![], hmax: 0.0, mid, tri_mid: vec![], cell: vec![] })
    })())
}

/// generateMesh for a 3-D model (quadratic by default, as in MATLAB).
pub fn generate(d: &mut ModelData, hmax: Option<f64>, order: Option<&str>) -> Result<Value> {
    let s = d.solid.clone().expect("a 3-D model");
    let quadratic = match order.map(str::to_ascii_lowercase).as_deref() {
        None | Some("quadratic") => true,
        Some("linear") => false,
        Some(other) => return Err(Error::msg(format!("GeometricOrder is \"linear\" or \"quadratic\", got \"{other}\""))),
    };
    let (lo, hi) = s.extent();
    let size = (0..3).map(|k| hi[k] - lo[k]).fold(0.0, f64::max);
    let mut m = solid::generate(&s, hmax.unwrap_or(size / 8.0))?;
    if quadratic {
        m = m.quadratic(|q, f| s.snap(q, f));
    }
    let v = mesh_value(&m);
    d.tets = Some(m);
    Ok(v)
}

/// Initial values (and rates) at the nodes, component-major: a number, one per equation,
/// one per node and equation, or a function @(location) returning N×Np.
fn initial(it: &mut Interpreter, m: &TetMesh, ic: Option<&(Coef, Option<Coef>)>, neq: usize) -> Result<(Vec<f64>, Option<Vec<f64>>)> {
    let np = m.p.len();
    let dim = np * neq;
    let at = |it: &mut Interpreter, c: &Coef, what: &str| -> Result<Vec<f64>> {
        match c {
            Coef::Const(v) if v.len() == 1 => Ok(vec![v[0]; dim]),
            Coef::Const(v) if v.len() == dim => Ok(v.clone()),
            Coef::Const(v) if v.len() == neq => Ok(v.iter().flat_map(|&x| std::iter::repeat_n(x, np)).collect()),
            Coef::Const(v) => Err(Error::msg(format!("the initial {what} has {} values for {np} nodes and {neq} equation{}", v.len(), if neq == 1 { "" } else { "s" }))),
            Coef::Func(f) => {
                let row = |k: usize| mat(1, np, m.p.iter().map(|p| p[k]).collect());
                let loc = struct_val(StructArray::scalar(vec![("x".into(), row(0)), ("y".into(), row(1)), ("z".into(), row(2)), ("subdomain".into(), mat(1, np, vec![1.0; np]))]));
                let r = it.call_function(f, vec![loc], 1)?.into_iter().next().ok_or_else(|| Error::msg(format!("the initial {what} function returned nothing")))?.to_matrix()?;
                match r.data.len() {
                    1 => Ok(vec![r.data[0]; dim]),
                    n if n == dim && (neq == 1 || r.rows == neq) => Ok((0..neq).flat_map(|c| (0..np).map(move |j| (c, j))).map(|(c, j)| r.data[j * neq + c]).collect()),
                    n if n == dim && r.rows == np => Ok(r.data.to_vec()),
                    n => Err(Error::msg(format!("the initial {what} function returned {n} values for {np} nodes and {neq} equation{}", if neq == 1 { "" } else { "s" })).hint("return an N×M matrix: one column per point")),
                }
            }
        }
    };
    let Some((u0, v0)) = ic else { return Ok((vec![0.0; dim], None)) };
    let u = at(it, u0, "u")?;
    let v = v0.as_ref().map(|c| at(it, c, "ut")).transpose()?;
    Ok((u, v))
}

struct Parts {
    mesh: TetMesh,
    coefs: Vec<super::CoefSet>,
    bcs: Vec<super::Bc>,
    ic: Option<(Coef, Option<Coef>)>,
    opts: super::TimeOpts,
    neq: usize,
    faces: usize,
}

fn model_parts(m: &PdeModel) -> Result<Parts> {
    let d = m.0.borrow();
    let mesh = d.tets.clone().ok_or_else(|| Error::msg("the model has no mesh yet").hint("generateMesh(model)"))?;
    if d.coefs.is_empty() {
        return Err(Error::msg("the model has no coefficients yet").hint("specifyCoefficients(model, \"m\", 0, \"d\", 0, \"c\", 1, \"a\", 0, \"f\", 1)"));
    }
    Ok(Parts {
        mesh,
        coefs: d.coefs.clone(),
        bcs: d.bcs.clone(),
        ic: d.ic.clone(),
        opts: super::TimeOpts { rtol: d.rtol, atol: d.atol, max_steps: d.max_steps },
        neq: d.neq(),
        faces: d.solid.as_ref().map_or(0, |s| s.faces()),
    })
}

/// Nodal gradients of every component (component-major).
fn grads_of(mesh: &TetMesh, u: &[f64], neq: usize) -> [Vec<f64>; 3] {
    let np = mesh.p.len();
    let mut out: [Vec<f64>; 3] = Default::default();
    for c in 0..neq {
        let g = fem3::gradients(mesh, &u[c * np..(c + 1) * np]);
        for k in 0..3 {
            out[k].extend(g.iter().map(|x| x[k]));
        }
    }
    out
}

/// solvepde for a 3-D model.
pub fn solvepde(it: &mut Interpreter, m: &PdeModel, a: &[Value]) -> Result<Vec<Value>> {
    let pr = model_parts(m)?;
    let (mesh, neq) = (&pr.mesh, pr.neq);
    let pb = fem3::Problem3 { mesh, n: neq, coefs: &pr.coefs, bcs: &pr.bcs, faces: pr.faces };
    let np = mesh.p.len();
    let Some(tl) = a.get(1) else {
        let u = fem::solve_static_from(it, &pb, None, 1e-10, 50)?;
        let [gx, gy, gz] = grads_of(mesh, &u, neq);
        return one(struct_val(StructArray::scalar(vec![
            ("NodalSolution".into(), mat(np, neq, u)),
            ("XGradients".into(), mat(np, neq, gx)),
            ("YGradients".into(), mat(np, neq, gy)),
            ("ZGradients".into(), mat(np, neq, gz)),
            ("Mesh".into(), mesh_value(mesh)),
        ])));
    };
    let tlist = tl.to_matrix()?.data;
    if tlist.len() < 2 {
        return Err(Error::msg("solvepde: tlist needs at least two times"));
    }
    let (u0, v0) = initial(it, mesh, pr.ic.as_ref(), neq)?;
    let sols = fem::solve_transient(it, &pb, &tlist, &u0, v0.as_deref(), &pr.opts)?;
    let nt = sols.len();
    let (mut un, mut gx, mut gy, mut gz) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for u in &sols {
        let [x, y, z] = grads_of(mesh, u, neq);
        un.extend_from_slice(u);
        gx.extend(x);
        gy.extend(y);
        gz.extend(z);
    }
    let arr = |d: Vec<f64>| if neq == 1 { mat(np, nt, d) } else { Value::Num(Matrix::nd(&[np, neq, nt], d)) };
    one(struct_val(StructArray::scalar(vec![
        ("NodalSolution".into(), arr(un)),
        ("XGradients".into(), arr(gx)),
        ("YGradients".into(), arr(gy)),
        ("ZGradients".into(), arr(gz)),
        ("SolutionTimes".into(), mat(1, nt, tlist.to_vec())),
        ("Mesh".into(), mesh_value(mesh)),
    ])))
}

/// solvepdeeig for a 3-D model (λ d u, or λ² m u when m ≠ 0).
pub fn solvepdeeig(it: &mut Interpreter, m: &PdeModel, lo: f64, hi: f64) -> Result<Vec<Value>> {
    let pr = model_parts(m)?;
    let (mesh, neq) = (&pr.mesh, pr.neq);
    let pb = fem3::Problem3 { mesh, n: neq, coefs: &pr.coefs, bcs: &pr.bcs, faces: pr.faces };
    let (k, mm, split, squared) = fem::matrices_for_eigen(it, &pb)?;
    let (vals, vecs) = if squared {
        if hi <= 0.0 {
            return Err(Error::msg("solvepdeeig with m ≠ 0 finds λ ≥ 0 (λ² m u): give hi > 0"));
        }
        let (mu, v) = eig_range(&k, &mm, lo.max(0.0).powi(2), hi * hi)?;
        (mu.into_iter().map(|x| x.max(0.0).sqrt()).collect(), v)
    } else {
        eig_range(&k, &mm, lo, hi)?
    };
    let np = mesh.p.len();
    let dim = np * neq;
    let ne = vals.len();
    let mut v = vec![0.0; dim * ne];
    for (j, x) in vecs.iter().enumerate() {
        for (i, &n) in split.free.iter().enumerate() {
            v[j * dim + n] = x[i];
        }
    }
    one(struct_val(StructArray::scalar(vec![
        ("Eigenvalues".into(), col(vals)),
        ("Eigenvectors".into(), if neq == 1 { mat(np, ne, v) } else { Value::Num(Matrix::nd(&[np, neq, ne], v)) }),
        ("Mesh".into(), mesh_value(mesh)),
    ])))
}

/// adaptmesh's settings.
pub struct Adapt {
    pub ngen: usize,
    pub maxt: f64,
    pub par: f64,
    pub toler: f64,
    pub worst: bool,
    pub toln: f64,
    pub maxiter: usize,
    pub init: Option<Matrix>,
}

/// adaptmesh for a 3-D model: solve on linear tetrahedra, mark by the residual indicator,
/// bisect, repeat; then solve once more on the final mesh (quadratic again if it was).
pub fn adaptmesh(it: &mut Interpreter, m: &PdeModel, o: Adapt) -> Result<Vec<Value>> {
    let (s, mesh0, coefs, bcs, neq, faces) = {
        let d = m.0.borrow();
        let mesh = d.tets.clone().ok_or_else(|| Error::msg("the model has no mesh yet").hint("generateMesh(model)"))?;
        if d.coefs.is_empty() {
            return Err(Error::msg("the model has no coefficients yet"));
        }
        if d.coefs.iter().any(|c| !c.m.is_zero() || !c.d.is_zero()) {
            return Err(Error::msg("adaptmesh is for static problems (m = d = 0)"));
        }
        let s = d.solid.clone().expect("a 3-D model");
        let faces = s.faces();
        (s, mesh, d.coefs.clone(), d.bcs.clone(), d.neq(), faces)
    };
    let quadratic = mesh0.order() == 2;
    let mut mesh = mesh0.linear();
    let np0 = mesh.p.len();
    let mut guess: Option<Vec<f64>> = match &o.init {
        None => None,
        Some(v) if v.numel() == 1 || v.numel() == neq => Some((0..neq).flat_map(|k| std::iter::repeat_n(v.data[k.min(v.numel() - 1)], np0)).collect()),
        Some(v) if v.numel() == np0 * neq => Some(v.data.to_vec()),
        Some(v) => return Err(Error::msg(format!("adaptmesh: Init has {} values; give 1, {neq} or one per node ({})", v.numel(), np0 * neq))),
    };
    // new nodes are edge midpoints: they start from the mean of the edge's ends
    let carry = |u: &[f64], np_old: usize, parents: &[(usize, usize)]| -> Vec<f64> {
        let np = np_old + parents.len();
        let mut out = vec![0.0; np * neq];
        for c in 0..neq {
            out[c * np..c * np + np_old].copy_from_slice(&u[c * np_old..(c + 1) * np_old]);
            for (k, &(a, b)) in parents.iter().enumerate() {
                out[c * np + np_old + k] = (out[c * np + a] + out[c * np + b]) / 2.0;
            }
        }
        out
    };
    let mut gen = 0;
    let (eta, u_last) = loop {
        let pb = fem3::Problem3 { mesh: &mesh, n: neq, coefs: &coefs, bcs: &bcs, faces };
        let u = fem::solve_static_from(it, &pb, guess.take(), o.toln, o.maxiter)?;
        let eta = fem3::indicators(it, &pb, &u)?;
        if gen >= o.ngen || mesh.t.len() as f64 >= o.maxt {
            break (eta, u);
        }
        let total = eta.iter().map(|e| e * e).sum::<f64>().sqrt();
        let size = u.iter().fold(0.0f64, |a, &b| a.max(b.abs()));
        if total <= o.toler * size {
            break (eta, u);
        }
        let cut = if o.worst {
            o.par * eta.iter().copied().fold(0.0, f64::max)
        } else {
            o.par * (eta.iter().map(|e| e * e).sum::<f64>() / eta.len().max(1) as f64).sqrt()
        };
        let marked: Vec<bool> = eta.iter().map(|&e| e >= cut && e > 0.0).collect();
        if !marked.iter().any(|&b| b) {
            break (eta, u);
        }
        let (finer, parents) = mesh.refine_marked(&s, &marked)?;
        guess = Some(carry(&u, mesh.p.len(), &parents));
        mesh = finer;
        gen += 1;
        crate::interrupt::check()?;
    };
    let u = if quadratic {
        let lin_np = mesh.p.len();
        mesh = mesh.quadratic(|q, f| s.snap(q, f));
        // midside values start as the means of their corners
        let np = mesh.p.len();
        let mut start = vec![0.0; np * neq];
        let mut ends: Vec<(usize, usize)> = vec![(0, 0); np - lin_np];
        for (e, mids) in mesh.mid.iter().enumerate() {
            for (k, &(i, j)) in solid::TET_EDGES.iter().enumerate() {
                ends[mids[k] - lin_np] = (mesh.t[e][i], mesh.t[e][j]);
            }
        }
        for c in 0..neq {
            start[c * np..c * np + lin_np].copy_from_slice(&u_last[c * lin_np..(c + 1) * lin_np]);
            for (k, &(a, b)) in ends.iter().enumerate() {
                start[c * np + lin_np + k] = (start[c * np + a] + start[c * np + b]) / 2.0;
            }
        }
        let pb = fem3::Problem3 { mesh: &mesh, n: neq, coefs: &coefs, bcs: &bcs, faces };
        fem::solve_static_from(it, &pb, Some(start), o.toln, o.maxiter)?
    } else {
        u_last
    };
    let [gx, gy, gz] = grads_of(&mesh, &u, neq);
    let np = mesh.p.len();
    let mv = mesh_value(&mesh);
    m.0.borrow_mut().tets = Some(mesh);
    one(struct_val(StructArray::scalar(vec![
        ("NodalSolution".into(), mat(np, neq, u)),
        ("XGradients".into(), mat(np, neq, gx)),
        ("YGradients".into(), mat(np, neq, gy)),
        ("ZGradients".into(), mat(np, neq, gz)),
        ("ErrorIndicator".into(), col(eta)),
        ("Mesh".into(), mv),
    ])))
}

/// interpolateSolution / evaluateGradient on 3-D results (None: the results are 2-D).
/// (results, xq, yq, zq[, iU][, iT]) or (results, [xq; yq; zq], …).
pub fn query(a: &[Value], fname: &str, gradient: bool) -> Option<Result<Vec<Value>>> {
    let res = a.first()?;
    let mesh = match mesh_of(res)? {
        Ok(m) => m,
        Err(e) => return Some(Err(e)),
    };
    Some((|| {
        let Value::Struct(s) = res else { unreachable!() };
        let sol = s.get(0, "NodalSolution").or_else(|| s.get(0, "Eigenvectors")).ok_or_else(|| Error::msg(format!("{fname}: the results have no NodalSolution")))?.to_matrix()?;
        let several = s.get(0, "SolutionTimes").is_some() || s.get(0, "Eigenvalues").is_some();
        let d = sol.dims();
        let (np, neq, nsol) = match d.len() {
            0..=2 if several => (sol.rows, 1, sol.cols),
            0..=2 => (sol.rows, sol.cols, 1),
            _ => (d[0], d[1], d[2..].iter().product()),
        };
        if np != mesh.p.len() {
            return Err(Error::msg(format!("{fname}: the solution has {np} rows for {} nodes", mesh.p.len())));
        }
        let p1 = a.get(1).ok_or_else(|| Error::msg(format!("{fname} needs query points")))?.to_matrix()?;
        // three rows of points, unless xq, yq, zq follow as separate arguments of the same size
        let separate = a.len() >= 4 && a[2].to_matrix().is_ok_and(|m| m.data.len() == p1.data.len()) && a[3].to_matrix().is_ok_and(|m| m.data.len() == p1.data.len()) && !(p1.rows == 3 && p1.data.len() > 3);
        let (pts, rest): (Vec<P3>, usize) = if !separate && p1.rows == 3 {
            ((0..p1.cols).map(|c| [p1.get(0, c), p1.get(1, c), p1.get(2, c)]).collect(), 2)
        } else {
            let p2 = a.get(2).ok_or_else(|| Error::msg(format!("{fname}(results, xq, yq, zq)")))?.to_matrix()?;
            let p3 = a.get(3).ok_or_else(|| Error::msg(format!("{fname}(results, xq, yq, zq): 3-D results need zq")))?.to_matrix()?;
            if p1.data.len() != p2.data.len() || p1.data.len() != p3.data.len() {
                return Err(Error::msg(format!("{fname}: xq, yq and zq need the same number of values")));
            }
            ((0..p1.data.len()).map(|k| [p1.data[k], p2.data[k], p3.data[k]]).collect(), 4)
        };
        let idx = |v: Option<&Value>, max: usize, what: &str, hint: String| -> Result<Vec<usize>> {
            match v {
                Some(v) => v.to_matrix()?.data.iter().map(|&k| if k >= 1.0 && k.fract() == 0.0 && (k as usize) <= max { Ok(k as usize - 1) } else { Err(Error::msg(format!("{fname}: {what} {k} is beyond the {max} there are"))) }).collect(),
                None if max == 1 => Ok(vec![0]),
                None => Err(Error::msg(format!("{fname}: the results have {max} {what}s; give their indices")).hint(hint)),
            }
        };
        let (us, ts) = if neq > 1 {
            let us = idx(a.get(rest), neq, "equation", format!("{fname}(results, xq, yq, zq, iU{})", if nsol > 1 { ", iT" } else { "" }))?;
            (us, idx(a.get(rest + 1), nsol, "solution", format!("{fname}(results, xq, yq, zq, iU, 1:{nsol})"))?)
        } else {
            (vec![0], idx(a.get(rest), nsol, "solution", format!("{fname}(results, xq, yq, zq, 1:{nsol})"))?)
        };
        let nq = pts.len();
        let loc = fem3::Locator3::new(&mesh);
        let mut vals = Vec::new();
        let mut gs: [Vec<f64>; 3] = Default::default();
        for &t in &ts {
            for &u in &us {
                let off = (t * neq + u) * np;
                let (v, g) = fem3::interpolate(&mesh, &loc, &sol.data[off..off + np], &pts);
                vals.extend(v);
                for k in 0..3 {
                    gs[k].extend(g.iter().map(|x| x[k]));
                }
            }
        }
        let shape = |d: Vec<f64>| if neq > 1 && nsol > 1 { Value::Num(Matrix::nd(&[nq, us.len(), ts.len()], d)) } else { mat(nq, us.len() * ts.len(), d) };
        if gradient {
            let [x, y, z] = gs;
            Ok(vec![shape(x), shape(y), shape(z)])
        } else {
            Ok(vec![shape(vals)])
        }
    })())
}

/// The 3-D model of a builtin's first argument, if it has a solid geometry.
pub fn solid_model(a: &[Value], fname: &str) -> Option<Result<PdeModel>> {
    let m = model_of(a.first(), fname).ok()?;
    if m.0.borrow().solid.is_some() {
        Some(Ok(m))
    } else {
        None
    }
}


/// The boundary of a 3-D mesh as triangles, for surface plots of tetrahedral results.
#[derive(Clone, Debug, PartialEq)]
pub struct Surface3 {
    /// all mesh nodes (the columns of Mesh.Nodes), so NodalSolution rows index them
    pub nodes: Vec<P3>,
    /// boundary triangles by node (0-based), outward by the right-hand rule; a quadratic
    /// mesh's 6-node triangles are split into four through their midside nodes
    pub tris: Vec<[usize; 3]>,
    /// the geometry face of each triangle (1-based), or 0 when only a mesh was given
    pub face: Vec<usize>,
}

/// The faces of a 3-D model's geometry, for `pdegplot`: from its mesh when it has one; before
/// `generateMesh`, an imported surface as it is, or a coarse mesh made only for drawing (the
/// model keeps no mesh). None when the value is not a 3-D model.
pub fn geometry_surface(v: &Value) -> Option<Result<Surface3>> {
    let (s, meshed) = {
        let m = object_ref::<PdeModel>(v)?;
        let d = m.0.borrow();
        (d.solid.clone()?, d.tets.is_some())
    };
    if meshed {
        return boundary_surface(v);
    }
    Some((|| {
        if let Solid::Surface(ts) = &s {
            return Ok(Surface3 { nodes: ts.p.clone(), tris: ts.t.clone(), face: ts.face.clone() });
        }
        let (lo, hi) = s.extent();
        let size = (0..3).map(|k| hi[k] - lo[k]).fold(0.0, f64::max);
        let m = solid::generate(&s, size / 12.0)?;
        Ok(Surface3 { nodes: m.p, tris: m.tri.iter().map(|(t, _)| *t).collect(), face: m.tri.iter().map(|(_, f)| *f).collect() })
    })())
}

/// The boundary surface of a 3-D model (after generateMesh), of solvepde/solvepdeeig
/// results, or of a mesh struct (Nodes 3×Np, Elements 4×Ne or 10×Ne). None when the value
/// is none of these in 3-D.
pub fn boundary_surface(v: &Value) -> Option<Result<Surface3>> {
    let (mesh, known_faces) = if let Some(m) = object_ref::<PdeModel>(v) {
        let d = m.0.borrow();
        d.solid.as_ref()?;
        match &d.tets {
            Some(t) => (t.clone(), true),
            None => return Some(Err(Error::msg("the model has no mesh yet").hint("generateMesh(model)"))),
        }
    } else {
        match mesh_of(v)? {
            Ok(m) => (m, false),
            Err(e) => return Some(Err(e)),
        }
    };
    Some((|| {
        let mut mesh = mesh;
        if !known_faces {
            // the boundary of the elements, and its midside nodes from the elements' own
            let lin = solid::finish_with(mesh.p.clone(), mesh.t.clone(), 0.0, |_| 0)?;
            let mut at = std::collections::HashMap::new();
            for (e, m) in mesh.mid.iter().enumerate() {
                for (k, &(i, j)) in solid::TET_EDGES.iter().enumerate() {
                    let (a, b) = (mesh.t[e][i], mesh.t[e][j]);
                    at.insert((a.min(b), a.max(b)), m[k]);
                }
            }
            let tri_mid = if mesh.mid.is_empty() { vec![] } else { lin.tri.iter().map(|(t, _)| [(0, 1), (1, 2), (2, 0)].map(|(i, j)| at[&(t[i].min(t[j]), t[i].max(t[j]))])).collect() };
            mesh.t = lin.t;
            mesh.tri = lin.tri;
            mesh.tri_mid = tri_mid;
        }
        let mut tris = Vec::new();
        let mut face = Vec::new();
        for (k, (t, f)) in mesh.tri.iter().enumerate() {
            match mesh.tri_mid.get(k) {
                Some(&[m01, m12, m20]) => {
                    tris.extend([[t[0], m01, m20], [m01, t[1], m12], [m20, m12, t[2]], [m01, m12, m20]]);
                    face.extend([*f; 4]);
                }
                None => {
                    tris.push(*t);
                    face.push(*f);
                }
            }
        }
        Ok(Surface3 { nodes: mesh.p, tris, face })
    })())
}
