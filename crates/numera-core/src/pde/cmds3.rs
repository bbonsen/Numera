//! The 3-D side of the PDE model: `multicuboid`, `multicylinder`, `multisphere`, and the
//! branches of `generateMesh`, `applyBoundaryCondition`, `solvepde`, `solvepdeeig`,
//! `interpolateSolution` and `evaluateGradient` for models whose geometry is a solid.

use super::super::fem::Coef;
use super::super::fem3;
use super::super::solid::{self, Solid, TetMesh, P3};
use super::{col, eig_range, mat, model_of, one, ModelData, PdeModel};
use crate::containers::{struct_val, StructArray};
use crate::error::{Error, Result};
use crate::handles::{object_ref, object_val, Object};
use crate::interp::Interpreter;
use crate::value::Value;

/// A 3-D geometry (`multicuboid` and friends): one cell.
#[derive(Clone, Debug)]
pub struct Geometry3(pub Solid);

impl Object for Geometry3 {
    fn class(&self) -> &'static str {
        "DiscreteGeometry"
    }
    fn display(&self, name: &str) -> String {
        let (e, v) = self.0.edges_vertices();
        format!("{name} =\n  DiscreteGeometry ({}) with properties:\n\n       NumCells: 1\n       NumFaces: {}\n       NumEdges: {e}\n    NumVertices: {v}\n", self.0.name(), self.0.faces())
    }
    fn describe(&self) -> String {
        format!("3-D geometry ({})", self.0.name())
    }
    fn property(&self, name: &str) -> Option<Value> {
        let (e, v) = self.0.edges_vertices();
        Some(match name {
            "NumCells" => Value::scalar(1.0),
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

pub fn register(it: &mut Interpreter) {
    it.register(
        "multicuboid",
        "gm = multicuboid(W, D, H) — a block W wide (x), D deep (y) and H high (z), centred on the z axis with 0 ≤ z ≤ H.\n  model.Geometry = gm; faces: 1 bottom, 2 top, 3 front (y = −D/2), 4 right (x = W/2), 5 back (y = D/2), 6 left.\n  One cell (arrays of blocks are not supported yet).",
        |_, a, _| {
            if a.len() > 3 {
                return Err(Error::msg("multicuboid(W, D, H) makes one block; several cells are not supported yet"));
            }
            one(object_val(Geometry3(Solid::Block { w: positive(&a, 0, "W", "multicuboid")?, d: positive(&a, 1, "D", "multicuboid")?, h: positive(&a, 2, "H", "multicuboid")? })))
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
    if d.neq() > 1 {
        return Some(Err(Error::msg("3-D models are for scalar equations (createpde() or createpde(1)) so far")));
    }
    d.solid = Some(g.0);
    d.tets = None;
    d.geom = None;
    d.mesh = None;
    Some(Ok(()))
}

pub fn geometry_value(s: &Solid) -> Value {
    object_val(Geometry3(s.clone()))
}

/// `model.Mesh` of a 3-D model: Nodes 3×Np, Elements 4×Ne.
pub fn mesh_value(m: &TetMesh) -> Value {
    let nodes: Vec<f64> = m.p.iter().flat_map(|p| *p).collect();
    let elems: Vec<f64> = m.t.iter().flat_map(|t| t.map(|v| (v + 1) as f64)).collect();
    struct_val(StructArray::scalar(vec![
        ("Nodes".into(), mat(3, m.p.len(), nodes)),
        ("Elements".into(), mat(4, m.t.len(), elems)),
        ("MaxElementSize".into(), Value::scalar(m.hmax)),
        ("GeometricOrder".into(), Value::Char("linear".into())),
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
        if el.rows != 4 {
            return Err(Error::msg("3-D meshes have 4 nodes per element"));
        }
        let p: Vec<P3> = (0..nodes.cols).map(|c| [nodes.get(0, c), nodes.get(1, c), nodes.get(2, c)]).collect();
        let mut t = Vec::with_capacity(el.cols);
        for c in 0..el.cols {
            let mut tet = [0usize; 4];
            for (k, x) in tet.iter_mut().enumerate() {
                let v = el.get(k, c);
                if v < 1.0 || v as usize > p.len() {
                    return Err(Error::msg("the mesh's Elements refer to missing nodes"));
                }
                *x = v as usize - 1;
            }
            t.push(tet);
        }
        Ok(TetMesh { p, t, tri: vec![], hmax: 0.0 })
    })())
}

/// generateMesh for a 3-D model.
pub fn generate(d: &mut ModelData, hmax: Option<f64>, order: Option<&str>) -> Result<Value> {
    let s = d.solid.clone().expect("a 3-D model");
    if matches!(order, Some(o) if o.eq_ignore_ascii_case("quadratic")) {
        return Err(Error::msg("generateMesh: 3-D meshes are linear tetrahedra so far").hint("generateMesh(model, \"GeometricOrder\", \"linear\")"));
    }
    let (lo, hi) = s.extent();
    let size = (0..3).map(|k| hi[k] - lo[k]).fold(0.0, f64::max);
    let m = solid::generate(&s, hmax.unwrap_or(size / 8.0))?;
    let v = mesh_value(&m);
    d.tets = Some(m);
    Ok(v)
}

/// u0 at the nodes: a number, one value per node, or a function @(location).
fn initial(it: &mut Interpreter, m: &TetMesh, ic: Option<&(Coef, Option<Coef>)>) -> Result<Vec<f64>> {
    let np = m.p.len();
    let Some((u0, ut)) = ic else { return Ok(vec![0.0; np]) };
    if ut.is_some() {
        return Err(Error::msg("3-D models: an initial ∂u/∂t is for m ≠ 0, which is not supported yet"));
    }
    match u0 {
        Coef::Const(v) if v.len() == 1 => Ok(vec![v[0]; np]),
        Coef::Const(v) if v.len() == np => Ok(v.clone()),
        Coef::Const(v) => Err(Error::msg(format!("the initial u has {} values for {np} nodes", v.len()))),
        Coef::Func(f) => {
            let row = |k: usize| mat(1, np, m.p.iter().map(|p| p[k]).collect());
            let loc = struct_val(StructArray::scalar(vec![("x".into(), row(0)), ("y".into(), row(1)), ("z".into(), row(2)), ("subdomain".into(), mat(1, np, vec![1.0; np]))]));
            let r = it.call_function(f, vec![loc], 1)?.into_iter().next().ok_or_else(|| Error::msg("the initial u function returned nothing"))?.to_matrix()?;
            match r.data.len() {
                1 => Ok(vec![r.data[0]; np]),
                n if n == np => Ok(r.data),
                n => Err(Error::msg(format!("the initial u function returned {n} values for {np} nodes"))),
            }
        }
    }
}

/// A 3-D model's mesh, coefficients, conditions, initial values and time options.
type Parts = (TetMesh, Vec<super::CoefSet>, Vec<super::Bc>, Option<(Coef, Option<Coef>)>, fem3::TimeOpts);

fn model_parts(m: &PdeModel) -> Result<Parts> {
    let d = m.0.borrow();
    let mesh = d.tets.clone().ok_or_else(|| Error::msg("the model has no mesh yet").hint("generateMesh(model, \"GeometricOrder\", \"linear\")"))?;
    if d.coefs.is_empty() {
        return Err(Error::msg("the model has no coefficients yet").hint("specifyCoefficients(model, \"m\", 0, \"d\", 0, \"c\", 1, \"a\", 0, \"f\", 1)"));
    }
    Ok((mesh, d.coefs.clone(), d.bcs.clone(), d.ic.clone(), fem3::TimeOpts { rtol: d.rtol, atol: d.atol, max_steps: d.max_steps }))
}

/// solvepde for a 3-D model.
pub fn solvepde(it: &mut Interpreter, m: &PdeModel, a: &[Value]) -> Result<Vec<Value>> {
    let (mesh, coefs, bcs, ic, opts) = model_parts(m)?;
    let np = mesh.p.len();
    let grad_values = |u: &[f64]| {
        let g = fem3::gradients(&mesh, u);
        ([0, 1, 2].map(|k| g.iter().map(|x| x[k]).collect::<Vec<f64>>()), ())
    };
    let Some(tl) = a.get(1) else {
        let u = fem3::solve_static(it, &mesh, &coefs, &bcs)?;
        let ([gx, gy, gz], _) = grad_values(&u);
        return one(struct_val(StructArray::scalar(vec![
            ("NodalSolution".into(), col(u)),
            ("XGradients".into(), col(gx)),
            ("YGradients".into(), col(gy)),
            ("ZGradients".into(), col(gz)),
            ("Mesh".into(), mesh_value(&mesh)),
        ])));
    };
    let tlist = tl.to_matrix()?.data;
    if tlist.len() < 2 {
        return Err(Error::msg("solvepde: tlist needs at least two times"));
    }
    let u0 = initial(it, &mesh, ic.as_ref())?;
    let sols = fem3::solve_transient(it, &mesh, &coefs, &bcs, &tlist, &u0, &opts)?;
    let nt = sols.len();
    let (mut un, mut gx, mut gy, mut gz) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for u in &sols {
        let ([x, y, z], _) = grad_values(u);
        un.extend_from_slice(u);
        gx.extend(x);
        gy.extend(y);
        gz.extend(z);
    }
    one(struct_val(StructArray::scalar(vec![
        ("NodalSolution".into(), mat(np, nt, un)),
        ("XGradients".into(), mat(np, nt, gx)),
        ("YGradients".into(), mat(np, nt, gy)),
        ("ZGradients".into(), mat(np, nt, gz)),
        ("SolutionTimes".into(), mat(1, nt, tlist)),
        ("Mesh".into(), mesh_value(&mesh)),
    ])))
}

/// solvepdeeig for a 3-D model.
pub fn solvepdeeig(it: &mut Interpreter, m: &PdeModel, lo: f64, hi: f64) -> Result<Vec<Value>> {
    let (mesh, coefs, bcs, _, _) = model_parts(m)?;
    let (k, d, free) = fem3::eigen_matrices(it, &mesh, &coefs, &bcs)?;
    let (vals, vecs) = eig_range(&k, &d, lo, hi)?;
    let np = mesh.p.len();
    let mut v = vec![0.0; np * vals.len()];
    for (j, x) in vecs.iter().enumerate() {
        for (i, &n) in free.iter().enumerate() {
            v[j * np + n] = x[i];
        }
    }
    let ne = vals.len();
    one(struct_val(StructArray::scalar(vec![("Eigenvalues".into(), col(vals)), ("Eigenvectors".into(), mat(np, ne, v)), ("Mesh".into(), mesh_value(&mesh))])))
}

/// interpolateSolution / evaluateGradient on 3-D results (None: the results are 2-D).
pub fn query(a: &[Value], fname: &str, gradient: bool) -> Option<Result<Vec<Value>>> {
    let res = a.first()?;
    let mesh = match mesh_of(res)? {
        Ok(m) => m,
        Err(e) => return Some(Err(e)),
    };
    Some((|| {
        let Value::Struct(s) = res else { unreachable!() };
        let sol = s.get(0, "NodalSolution").or_else(|| s.get(0, "Eigenvectors")).ok_or_else(|| Error::msg(format!("{fname}: the results have no NodalSolution")))?.to_matrix()?;
        let np = mesh.p.len();
        let nsol = sol.data.len() / np.max(1);
        let p1 = a.get(1).ok_or_else(|| Error::msg(format!("{fname} needs query points")))?.to_matrix()?;
        let (pts, rest): (Vec<P3>, usize) = if p1.rows == 3 && (a.len() == 2 || a.get(2).is_some_and(|v| v.size() == (1, 1) || v.size().0 == 1 && p1.cols > 1)) && a.len() <= 3 {
            ((0..p1.cols).map(|c| [p1.get(0, c), p1.get(1, c), p1.get(2, c)]).collect(), 2)
        } else {
            let p2 = a.get(2).ok_or_else(|| Error::msg(format!("{fname}(results, xq, yq, zq)")))?.to_matrix()?;
            let p3 = a.get(3).ok_or_else(|| Error::msg(format!("{fname}(results, xq, yq, zq): 3-D results need zq")))?.to_matrix()?;
            if p1.data.len() != p2.data.len() || p1.data.len() != p3.data.len() {
                return Err(Error::msg(format!("{fname}: xq, yq and zq need the same number of values")));
            }
            ((0..p1.data.len()).map(|k| [p1.data[k], p2.data[k], p3.data[k]]).collect(), 4)
        };
        let ts: Vec<usize> = match a.get(rest) {
            Some(v) => v
                .to_matrix()?
                .data
                .iter()
                .map(|&k| if k >= 1.0 && k.fract() == 0.0 && (k as usize) <= nsol { Ok(k as usize - 1) } else { Err(Error::msg(format!("{fname}: solution {k} is beyond the {nsol} there are"))) })
                .collect::<Result<_>>()?,
            None if nsol == 1 => vec![0],
            None => return Err(Error::msg(format!("{fname}: the results have {nsol} solutions; give their indices")).hint(format!("{fname}(results, xq, yq, zq, 1:{nsol})"))),
        };
        let nq = pts.len();
        let mut vals = Vec::with_capacity(nq * ts.len());
        let mut gs: [Vec<f64>; 3] = Default::default();
        for &t in &ts {
            let (v, g) = fem3::interpolate(&mesh, &sol.data[t * np..(t + 1) * np], &pts);
            vals.extend(v);
            for k in 0..3 {
                gs[k].extend(g.iter().map(|x| x[k]));
            }
        }
        let shape = |d: Vec<f64>| mat(nq, ts.len(), d);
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

