//! The language interface of the 2-D finite-element solver: a `createpde` model (a handle
//! object, as in MATLAB), geometry, meshes, coefficients, boundary and initial conditions,
//! the solvers, queries on the results, the legacy `[p, e, t]` functions and the plots.

use super::fem::{self, Bc, BcKind, Coef, CoefSet, Locator, Problem, TimeOpts};
use super::geom::{self, Geometry};
use super::mesh::{self, Mesh, Seg};
use crate::containers::{struct_val, StructArray};
use crate::error::{Error, Result};
use crate::handles::{object_ref, object_val, Object};
use crate::interp::Interpreter;
use crate::matrix::Matrix;
use crate::options::name_values;
use crate::plot::{Figure, Layer, PlotKind, Polygons, Series, Style, Surface};
use crate::value::Value;
use std::cell::RefCell;
use std::rc::Rc;

/// The data of a PDE model; the model value shares it (a handle, as in MATLAB).
#[derive(Debug, Default)]
pub struct ModelData {
    pub geom: Option<Geometry>,
    pub mesh: Option<Mesh>,
    pub coefs: Vec<CoefSet>,
    pub bcs: Vec<Bc>,
    pub ic: Option<(Coef, Option<Coef>)>,
    pub rtol: f64,
    pub atol: f64,
    pub max_steps: usize,
    /// the number of equations (PDESystemSize)
    pub n: usize,
    /// a 3-D geometry and its tetrahedral mesh (then geom and mesh are None)
    pub solid: Option<super::solid::Solid>,
    pub tets: Option<super::solid::TetMesh>,
}

#[path = "cmds3.rs"]
mod three;
#[path = "reduce.rs"]
pub(super) mod reduce;
pub use three::{boundary_surface, geometry_surface, Surface3};

impl ModelData {
    fn neq(&self) -> usize {
        self.n.max(1)
    }
}

#[derive(Clone, Debug)]
pub struct PdeModel(pub Rc<RefCell<ModelData>>);

impl Object for PdeModel {
    fn class(&self) -> &'static str {
        "pde.PDEModel"
    }
    fn display(&self, name: &str) -> String {
        let d = self.0.borrow();
        let geo = match (&d.geom, &d.solid) {
            (Some(g), _) => format!("{} edges, {} face{}", g.edges.len(), g.faces, if g.faces == 1 { "" } else { "s" }),
            (None, Some(s)) => format!("3-D {}, {} face{}", s.name(), s.faces(), if s.faces() == 1 { "" } else { "s" }),
            (None, None) => "[] (geometryFromEdges(model, decsg(…)))".into(),
        };
        let mesh = match (&d.mesh, &d.tets) {
            (Some(m), _) => format!("{} nodes, {} triangles, {}", m.p.len(), m.t.len(), if m.order == 2 { "quadratic" } else { "linear" }),
            (None, Some(m)) => format!("{} nodes, {} tetrahedra, {}", m.p.len(), m.t.len(), if m.order() == 2 { "quadratic" } else { "linear" }),
            (None, None) => "[] (generateMesh(model))".into(),
        };
        format!(
            "{name} =\n  PDEModel with properties:\n\n    PDESystemSize: {}\n         Geometry: {geo}\n             Mesh: {mesh}\n     Coefficients: {}\n       Boundaries: {} condition{}\n          Initial: {}\n    SolverOptions: RelativeTolerance {}, AbsoluteTolerance {}\n",
            d.neq(),
            if d.coefs.is_empty() { "not set (specifyCoefficients)".to_string() } else { format!("{} set{}", d.coefs.len(), if d.coefs.len() == 1 { "" } else { "s" }) },
            d.bcs.len(),
            if d.bcs.len() == 1 { "" } else { "s" },
            if d.ic.is_some() { "set" } else { "not set" },
            crate::value::fmt_num(d.rtol),
            crate::value::fmt_num(d.atol),
        )
    }
    fn describe(&self) -> String {
        let d = self.0.borrow();
        match &d.mesh {
            Some(m) => format!("PDE model, {} nodes", m.p.len()),
            None => "PDE model".into(),
        }
    }
    fn property(&self, name: &str) -> Option<Value> {
        let d = self.0.borrow();
        Some(match name {
            "Mesh" if d.tets.is_some() => three::mesh_value(d.tets.as_ref().expect("checked")),
            "Mesh" => d.mesh.as_ref().map_or_else(|| Value::Num(Matrix::empty()), mesh_value),
            "Geometry" if d.solid.is_some() => three::geometry_value(d.solid.as_ref().expect("checked")),
            "Geometry" => match &d.geom {
                Some(g) => struct_val(StructArray::scalar(vec![
                    ("NumFaces".into(), Value::scalar(g.faces as f64)),
                    ("NumEdges".into(), Value::scalar(g.edges.len() as f64)),
                    ("EdgeMatrix".into(), {
                        let (r, c, data) = g.to_dl();
                        Value::Num(Matrix::new(r, c, data))
                    }),
                ])),
                None => Value::Num(Matrix::empty()),
            },
            "PDESystemSize" => Value::scalar(d.neq() as f64),
            "IsTimeDependent" => Value::boolean(d.coefs.iter().any(|c| !c.m.is_zero() || !c.d.is_zero())),
            "SolverOptions" => solver_options(&d),
            _ => return None,
        })
    }
    fn set_property(&self, name: &str, v: &Value) -> Option<Result<()>> {
        if name == "Geometry" {
            return Some(three::set_geometry(&mut self.0.borrow_mut(), v).unwrap_or_else(|| {
                Err(Error::msg("model.Geometry takes a 3-D geometry (multicuboid, multicylinder, multisphere)").hint("2-D: geometryFromEdges(model, decsg(…))"))
            }));
        }
        if name != "SolverOptions" {
            return None;
        }
        let r = (|| -> Result<()> {
            let Value::Struct(s) = v else { return Err(Error::msg("SolverOptions is a struct")) };
            let mut d = self.0.borrow_mut();
            for (k, f) in s.fields.iter().enumerate() {
                let x = &s.elems[0][k];
                match f.as_str() {
                    "RelativeTolerance" => d.rtol = x.as_scalar()?,
                    "AbsoluteTolerance" => d.atol = x.as_scalar()?,
                    "MaxSteps" => d.max_steps = x.as_scalar()? as usize,
                    other => return Err(Error::msg(format!("SolverOptions has no field {other}")).hint("RelativeTolerance, AbsoluteTolerance, MaxSteps")),
                }
            }
            Ok(())
        })();
        Some(r)
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

fn solver_options(d: &ModelData) -> Value {
    struct_val(StructArray::scalar(vec![
        ("RelativeTolerance".into(), Value::scalar(d.rtol)),
        ("AbsoluteTolerance".into(), Value::scalar(d.atol)),
        ("MaxSteps".into(), Value::scalar(d.max_steps as f64)),
    ]))
}

fn model_of(v: Option<&Value>, fname: &str) -> Result<PdeModel> {
    v.and_then(object_ref::<PdeModel>).ok_or_else(|| Error::msg(format!("{fname} needs a PDE model as its first argument")).hint("model = createpde()"))
}

fn one(v: Value) -> Result<Vec<Value>> {
    Ok(vec![v])
}

fn none() -> Result<Vec<Value>> {
    Ok(vec![])
}

fn coef_of(v: &Value, name: &str) -> Result<Coef> {
    match v {
        Value::Func(f) => Ok(Coef::Func(f.clone())),
        other => {
            let m = other.to_matrix().map_err(|_| Error::msg(format!("the coefficient {name} must be a number, a column of numbers or a function handle @(location, state)")))?;
            if m.data.is_empty() {
                return Ok(Coef::zero());
            }
            Ok(Coef::Const(m.data.to_vec()))
        }
    }
}

fn mat(rows: usize, cols: usize, data: Vec<f64>) -> Value {
    Value::Num(Matrix::new(rows, cols, data))
}

fn col(v: Vec<f64>) -> Value {
    Value::Num(Matrix::col_vec(v))
}

/// `model.Mesh`: Nodes (2×Np), Elements (3×Ne or 6×Ne), MaxElementSize, GeometricOrder.
fn mesh_value(m: &Mesh) -> Value {
    let nodes: Vec<f64> = m.p.iter().flat_map(|p| [p.0, p.1]).collect();
    let nb = if m.order == 2 { 6 } else { 3 };
    let elems: Vec<f64> = (0..m.t.len()).flat_map(|e| m.element(e).into_iter().map(|v| (v + 1) as f64)).collect();
    struct_val(StructArray::scalar(vec![
        ("Nodes".into(), mat(2, m.p.len(), nodes)),
        ("Elements".into(), mat(nb, m.t.len(), elems)),
        ("MaxElementSize".into(), Value::scalar(m.hmax)),
        ("GeometricOrder".into(), Value::Char(if m.order == 2 { "quadratic" } else { "linear" }.into())),
    ]))
}

/// A mesh from a value: a model, a mesh struct (Nodes, Elements), a results struct (with
/// a Mesh field).
fn mesh_from(v: &Value) -> Result<Mesh> {
    if let Some(m) = object_ref::<PdeModel>(v) {
        return m.0.borrow().mesh.clone().ok_or_else(|| Error::msg("the model has no mesh yet").hint("generateMesh(model)"));
    }
    if let Value::Struct(s) = v {
        if let Some(inner) = s.get(0, "Mesh") {
            return mesh_from(inner);
        }
        if let (Some(nodes), Some(elems)) = (s.get(0, "Nodes"), s.get(0, "Elements")) {
            return mesh_of_arrays(&nodes.to_matrix()?, &elems.to_matrix()?);
        }
    }
    Err(Error::msg("expected a PDE model, a mesh (model.Mesh) or results from solvepde"))
}

/// A mesh from nodes (2×Np) and elements (3, 4, 6 or 7 rows: corners, [midside], [face]).
fn mesh_of_arrays(nodes: &Matrix, elems: &Matrix) -> Result<Mesh> {
    if nodes.rows != 2 {
        return Err(Error::msg(format!("mesh nodes must be 2×Np, got {}×{}", nodes.rows, nodes.cols)));
    }
    let np = nodes.cols;
    let p: Vec<(f64, f64)> = (0..np).map(|k| (nodes.get(0, k), nodes.get(1, k))).collect();
    let order = match elems.rows {
        3 | 4 => 1,
        6 | 7 => 2,
        r => return Err(Error::msg(format!("mesh elements must have 3 (linear) or 6 (quadratic) rows, got {r}"))),
    };
    let idx = |r: usize, c: usize| -> Result<usize> {
        let v = elems.get(r, c);
        if v < 1.0 || v > np as f64 || v.fract() != 0.0 {
            return Err(Error::msg(format!("mesh element {} names node {v}, which is not one of the {np} nodes", c + 1)));
        }
        Ok(v as usize - 1)
    };
    let mut t = Vec::with_capacity(elems.cols);
    let mut mid = Vec::new();
    let mut tface = Vec::with_capacity(elems.cols);
    for c in 0..elems.cols {
        let mut tri = [idx(0, c)?, idx(1, c)?, idx(2, c)?];
        let mut m3 = if order == 2 { [idx(3, c)?, idx(4, c)?, idx(5, c)?] } else { [0; 3] };
        let (a, b, cc) = (p[tri[0]], p[tri[1]], p[tri[2]]);
        if (b.0 - a.0) * (cc.1 - a.1) - (b.1 - a.1) * (cc.0 - a.0) < 0.0 {
            // clockwise: swap corners 2 and 3 (and the midside nodes to match)
            tri.swap(1, 2);
            m3 = [m3[2], m3[1], m3[0]];
        }
        t.push(tri);
        if order == 2 {
            mid.push(m3);
        }
        let face_row = if order == 2 { 6 } else { 3 };
        tface.push(if elems.rows > face_row { elems.get(face_row, c).max(1.0) as usize } else { 1 });
    }
    Ok(Mesh { p, nv: np, t, tface, segs: vec![], mid, seg_mid: vec![], order, hmax: f64::NAN })
}

fn edge_faces(g: &Geometry) -> Vec<(usize, usize)> {
    g.edges.iter().map(|e| (e.left, e.right)).collect()
}

fn ids(v: &Value, what: &str, max: usize) -> Result<Vec<usize>> {
    let m = v.to_matrix()?;
    m.data
        .iter()
        .map(|&x| {
            if x < 1.0 || x.fract() != 0.0 || x as usize > max {
                Err(Error::msg(format!("{what} {x} does not exist: the geometry has {max}")))
            } else {
                Ok(x as usize)
            }
        })
        .collect()
}

pub fn register(it: &mut Interpreter) {
    three::register(it);
    reduce::register(it);
    it.register(
        "createpde",
        "model = createpde() — a PDE model for one equation  m u'' + d u' − ∇·(c∇u) + a u = f  on a 2-D region (or a 3-D solid:\n  model.Geometry = multicuboid(…), multicylinder(…), multisphere(…) or importGeometry(model, \"part.stl\"), with tetrahedra);\n  createpde(N) for a system of N equations (u has N components; m, d, a N×N, c N×N blocks of 2×2, f N×1).\n  Then geometryFromEdges(model, decsg(…)), generateMesh(model, \"Hmax\", h), applyBoundaryCondition, specifyCoefficients,\n  setInitialConditions and solvepde / solvepdeeig. The model is a handle: functions change it in place.\n  model.Mesh, model.Geometry, model.SolverOptions (RelativeTolerance, AbsoluteTolerance, MaxSteps; settable).",
        |_, a, _| {
            let mut neq = 1;
            if let Some(n) = a.first() {
                if let Some(t) = n.text() {
                    return Err(Error::msg(format!("createpde(\"{t}\") is not supported; use createpde(N) for a general PDE system")));
                }
                let v = n.as_scalar()?;
                if v < 1.0 || v.fract() != 0.0 || v > 64.0 {
                    return Err(Error::msg("createpde(N): N is the number of equations, a whole number from 1"));
                }
                neq = v as usize;
            }
            one(object_val(PdeModel(Rc::new(RefCell::new(ModelData { rtol: 1e-3, atol: 1e-6, max_steps: 100_000, n: neq, ..Default::default() })))))
        },
    );
    it.register(
        "decsg",
        "dl = decsg(gd, sf, ns) — decomposed geometry from shapes: gd has one column per shape, [1 xc yc r]' circle,\n  [2 n x1..xn y1..yn]' polygon, [3 4 x1..x4 y1..y4]' rectangle, [4 xc yc a b phi]' ellipse (pad with zeros);\n  sf a set formula over the names in ns (char(\"R1\", \"C1\")'): + union, − difference, * intersection, parentheses.\n  decsg(gd): all shapes, keeping the borders between nested shapes as edges between faces.\n  Boundaries that cross or touch are cut where they meet: every minimal region is a face, and the borders between faces\n  stay as edges (csgdel removes them). Circles and ellipses give four arcs (cut further where other shapes meet them).",
        |_, a, _| {
            let gd = a.first().ok_or_else(|| Error::msg("decsg needs a geometry description matrix"))?.to_matrix()?;
            let shapes = geom::shapes_of(gd.rows, gd.cols, &gd.data)?;
            let sf = a.get(1).and_then(|v| v.text().map(str::to_string));
            let names: Vec<String> = match a.get(2) {
                None => (1..=shapes.len()).map(|k| format!("S{k}")).collect(),
                Some(Value::Char(s)) if shapes.len() == 1 => vec![s.trim().to_string()],
                // a one-row name-space matrix: one-letter names
                Some(Value::Char(s)) => s.chars().map(|c| c.to_string()).collect(),
                Some(Value::CharMat(m)) => {
                    // one name per column (MATLAB's char(…)')
                    (0..m.cols).map(|c| (0..m.rows).map(|r| char::from_u32(m.get(r, c) as u32).unwrap_or(' ')).collect::<String>().trim().to_string()).collect()
                }
                Some(v) => match crate::strings::elems(v) {
                    Some((_, _, t)) => t.into_iter().map(|s| s.trim().to_string()).collect(),
                    None => return Err(Error::msg("decsg: ns is a char matrix with one name per column, or a string array")),
                },
            };
            if sf.is_some() && names.len() != shapes.len() {
                return Err(Error::msg(format!("decsg: {} names for {} shapes", names.len(), shapes.len())));
            }
            let g = geom::decsg(&shapes, sf.as_deref(), &names)?;
            let (r, c, data) = g.to_dl();
            one(mat(r, c, data))
        },
    );
    it.register(
        "csgdel",
        "dl1 = csgdel(dl) — the borders between faces of a decomposed geometry removed: faces that touch merge into one.\n  csgdel(dl, bt, bl) removes only the borders bl (edge numbers, columns of dl); bt (decsg's Boolean table) is not used.",
        |_, a, _| {
            let dl = a.first().ok_or_else(|| Error::msg("csgdel needs a decomposed geometry matrix"))?.to_matrix()?;
            let g = Geometry::from_dl(dl.rows, dl.cols, &dl.data)?;
            let bl: Option<Vec<usize>> = match a.get(2) {
                Some(v) => Some(v.to_matrix()?.data.iter().map(|&x| if x >= 1.0 && x.fract() == 0.0 { x as usize } else { 0 }).collect()),
                None => None,
            };
            let g = geom::csgdel(&g, bl.as_deref())?;
            let (r, c, data) = g.to_dl();
            one(mat(r, c, data))
        },
    );
    it.register(
        "geometryFromEdges",
        "geometryFromEdges(model, dl) — the model's geometry from a decomposed geometry matrix (from decsg). Edges are numbered by\n  column; faces as in rows 6–7. pdegplot(model, \"EdgeLabels\", \"on\") shows the numbers.",
        |_, a, nargout| {
            let m = model_of(a.first(), "geometryFromEdges")?;
            let dl = a.get(1).ok_or_else(|| Error::msg("geometryFromEdges needs a decomposed geometry matrix"))?.to_matrix()?;
            let g = Geometry::from_dl(dl.rows, dl.cols, &dl.data)?;
            let mut d = m.0.borrow_mut();
            d.geom = Some(g);
            d.mesh = None;
            d.solid = None;
            d.tets = None;
            drop(d);
            if nargout > 0 {
                return one(m.property("Geometry").unwrap_or_else(crate::containers::empty));
            }
            none()
        },
    );
    it.register(
        "generateMesh",
        "generateMesh(model) / generateMesh(model, \"Hmax\", h, \"GeometricOrder\", \"quadratic\") — a triangular mesh of the geometry\n  (Delaunay with Ruppert refinement: edges no longer than Hmax, angles of at least 20° away from sharp corners).\n  GeometricOrder \"linear\" (3-node) or \"quadratic\" (6-node, the default as in MATLAB). Returns model.Mesh.\n  \"Refine\", k splits every triangle into four k times (exactly halving the size, for convergence studies).\n  3-D models get tetrahedra (4-node or 10-node with midside nodes on curved faces; Elements 4×Ne or 10×Ne).",
        |_, a, nargout| {
            let m = model_of(a.first(), "generateMesh")?;
            let o = name_values(&a[1..], &["Hmax", "Hmin", "Hgrad", "GeometricOrder", "Refine"])?;
            if m.0.borrow().solid.is_some() {
                let hmax = o.get("Hmax").map(|v| v.as_scalar()).transpose()?;
                let order = o.text("GeometricOrder")?;
                let v = three::generate(&mut m.0.borrow_mut(), hmax, order.as_deref())?;
                return if nargout > 0 { one(v) } else { none() };
            }
            let g = m.0.borrow().geom.clone().ok_or_else(|| Error::msg("the model has no geometry yet").hint("geometryFromEdges(model, decsg(gd, sf, ns))"))?;
            let (x0, x1, y0, y1) = g.extent();
            let hmax = match o.get("Hmax") {
                Some(v) => v.as_scalar()?,
                None => (x1 - x0).max(y1 - y0) / 10.0,
            };
            let order = match o.text("GeometricOrder")?.as_deref().map(str::to_ascii_lowercase).as_deref() {
                None | Some("quadratic") => 2,
                Some("linear") => 1,
                Some(other) => return Err(Error::msg(format!("GeometricOrder is \"linear\" or \"quadratic\", got \"{other}\""))),
            };
            let mut mesh = mesh::generate(&g, hmax)?;
            if let Some(k) = o.get("Refine") {
                for _ in 0..k.as_scalar()? as usize {
                    mesh = mesh::refine_uniform(&mesh, &g);
                }
            }
            if order == 2 {
                mesh::make_quadratic(&mut mesh, &g);
            }
            let v = mesh_value(&mesh);
            m.0.borrow_mut().mesh = Some(mesh);
            if nargout > 0 {
                return one(v);
            }
            none()
        },
    );
    it.register(
        "applyBoundaryCondition",
        "applyBoundaryCondition(model, \"dirichlet\", \"Edge\", ids, \"u\", u) — u on those edges (or \"r\", r, \"h\", h: h·u = r).\n  applyBoundaryCondition(model, \"neumann\", \"Edge\", ids, \"g\", g, \"q\", q) — n·(c∇u) + q·u = g (Robin when q ≠ 0).\n  Values are numbers or functions @(location, state) of location.x, .y, .nx, .ny and state.u, state.time.\n  Edges without a condition are insulated (g = q = 0). A later condition on an edge replaces an earlier one.\n  Systems: u, r, g are N×1 (or one value for all), h and q N×N (or 1, N, N(N+1)/2 values); \"EquationIndex\", k applies\n  the condition to those equations only (u then has one value per index), and \"mixed\" combines a Dirichlet part\n  (\"u\" with \"EquationIndex\") with a Neumann part (\"g\", \"q\") on the other equations.",
        |_, a, _| {
            let m = model_of(a.first(), "applyBoundaryCondition")?;
            let kind = a.get(1).and_then(|v| v.text()).map(str::to_ascii_lowercase).ok_or_else(|| Error::msg("applyBoundaryCondition: give \"dirichlet\" or \"neumann\""))?;
            let o = name_values(&a[2..], &["Edge", "Face", "u", "r", "h", "g", "q", "EquationIndex", "Vectorized"])?;
            let solid_faces = m.0.borrow().solid.as_ref().map(|s| s.faces());
            let edges = if let Some(nf) = solid_faces {
                // 3-D: conditions on faces (stored like edges)
                if o.has("Edge") {
                    return Err(Error::msg("3-D models take boundary conditions on faces: \"Face\", ids"));
                }
                ids(o.get("Face").ok_or_else(|| Error::msg("applyBoundaryCondition needs \"Face\", ids for a 3-D model"))?, "face", nf)?
            } else {
                if o.has("Face") {
                    return Err(Error::msg("applyBoundaryCondition on faces is for 3-D geometries; give \"Edge\", ids"));
                }
                let nedges = m.0.borrow().geom.as_ref().map(|g| g.edges.len()).ok_or_else(|| Error::msg("the model has no geometry yet").hint("geometryFromEdges(model, …)"))?;
                ids(o.get("Edge").ok_or_else(|| Error::msg("applyBoundaryCondition needs \"Edge\", ids"))?, "edge", nedges)?
            };
            let edges: Vec<usize> = edges.into_iter().map(|e| e - 1).collect();
            let get = |n: &str, dflt: f64| -> Result<Coef> { o.get(n).map_or(Ok(Coef::Const(vec![dflt])), |v| coef_of(v, n)) };
            let neq = m.0.borrow().neq();
            let eqs = match o.get("EquationIndex") {
                Some(v) => {
                    let mut e = Vec::new();
                    for &x in &v.to_matrix()?.data {
                        if x < 1.0 || x.fract() != 0.0 || x as usize > neq {
                            return Err(Error::msg(format!("EquationIndex {x} does not exist: the model has {neq} equation{}", if neq == 1 { "" } else { "s" })));
                        }
                        e.push(x as usize - 1);
                    }
                    Some(e)
                }
                None => None,
            };
            let mut new = Vec::new();
            match kind.as_str() {
                "dirichlet" => {
                    if o.has("g") || o.has("q") {
                        return Err(Error::msg("a Dirichlet condition takes \"u\" (or \"r\" and \"h\"), not g or q").hint("for both kinds on one edge use \"mixed\""));
                    }
                    let r = if o.has("u") { get("u", 0.0)? } else { get("r", 0.0)? };
                    new.push(Bc { edges, kind: BcKind::Dirichlet { r, h: get("h", 1.0)? }, comps: eqs });
                }
                "neumann" => {
                    if o.has("u") || o.has("r") || o.has("h") {
                        return Err(Error::msg("a Neumann condition takes \"g\" and \"q\", not u, r or h").hint("for both kinds on one edge use \"mixed\""));
                    }
                    new.push(Bc { edges, kind: BcKind::Neumann { g: get("g", 0.0)?, q: get("q", 0.0)? }, comps: eqs });
                }
                "mixed" => {
                    let fixed = eqs.ok_or_else(|| Error::msg("a \"mixed\" condition needs \"EquationIndex\" for its Dirichlet part"))?;
                    if !(o.has("u") || o.has("r")) {
                        return Err(Error::msg("a \"mixed\" condition needs \"u\" (or \"r\", \"h\") for the equations in EquationIndex"));
                    }
                    let rest: Vec<usize> = (0..neq).filter(|c| !fixed.contains(c)).collect();
                    let r = if o.has("u") { get("u", 0.0)? } else { get("r", 0.0)? };
                    if !rest.is_empty() {
                        new.push(Bc { edges: edges.clone(), kind: BcKind::Neumann { g: get("g", 0.0)?, q: get("q", 0.0)? }, comps: Some(rest) });
                    }
                    new.push(Bc { edges, kind: BcKind::Dirichlet { r, h: get("h", 1.0)? }, comps: Some(fixed) });
                }
                other => return Err(Error::msg(format!("unknown boundary condition type \"{other}\"")).hint("\"dirichlet\", \"neumann\" or \"mixed\"")),
            };
            m.0.borrow_mut().bcs.extend(new);
            none()
        },
    );
    it.register(
        "specifyCoefficients",
        "specifyCoefficients(model, \"m\", m, \"d\", d, \"c\", c, \"a\", a, \"f\", f) — the equation  m u'' + d u' − ∇·(c∇u) + a u = f.\n  All five are needed; each a number or a function @(location, state) returning one value per point (location.x, .y,\n  .subdomain; state.u, .ux, .uy, .time). c may be 2 values (c11, c22), 3 (c11, c12, c22) or 4 (c11, c21, c12, c22).\n  \"Face\", ids sets them for some faces only (subdomains with different materials); \"Cell\", ids for cells of a 3-D geometry.\n  Systems (createpde(N)): f is N×1; m, d, a are 1, N (diagonal), N(N+1)/2 (symmetric) or N² (full, column-major) values;\n  c is 1, N, 2N, 3N, 4N (blocks on the diagonal), N(N+1)/2, N² (isotropic coupling) or 4N² values (all 2×2 blocks,\n  [c11 c21 c12 c22] of block (i, j), blocks column-major). Functions get state.u, .ux, .uy as N×M and return a column per point.",
        |_, a, _| {
            let m = model_of(a.first(), "specifyCoefficients")?;
            let o = name_values(&a[1..], &["m", "d", "c", "a", "f", "Face", "Cell"])?;
            let ncells = m.0.borrow().solid.as_ref().map(|s| s.cells());
            let cells = match (o.get("Cell"), ncells) {
                (Some(v), Some(nc)) => Some(ids(v, "cell", nc)?),
                (Some(_), None) => return Err(Error::msg("specifyCoefficients: \"Cell\" is for 3-D geometries").hint("use \"Face\" for the subdomains of a 2-D geometry")),
                (None, _) => None,
            };
            if ncells.is_some() && o.has("Face") {
                return Err(Error::msg("specifyCoefficients: the subdomains of a 3-D geometry are cells").hint("use \"Cell\", ids"));
            }
            for n in ["m", "d", "c", "a", "f"] {
                if !o.has(n) {
                    return Err(Error::msg(format!("specifyCoefficients needs all of m, d, c, a, f; \"{n}\" is missing")).hint("give 0 for the terms you do not need"));
                }
            }
            let faces = match o.get("Face") {
                Some(v) => {
                    let nf = m.0.borrow().geom.as_ref().map_or(usize::MAX, |g| g.faces);
                    Some(ids(v, "face", nf)?)
                }
                None => None,
            };
            let get = |n: &str| coef_of(o.get(n).expect("checked"), n);
            let faces = faces.or(cells);
            let set = CoefSet { faces, m: get("m")?, d: get("d")?, c: get("c")?, a: get("a")?, f: get("f")? };
            m.0.borrow_mut().coefs.push(set);
            none()
        },
    );
    it.register(
        "setInitialConditions",
        "setInitialConditions(model, u0) — u at the first time: a number or a function @(location) of location.x, location.y.\n  setInitialConditions(model, u0, ut0) also gives ∂u/∂t, for equations with m ≠ 0. setInitialConditions(model, results)\n  starts from the last solution in results. Systems: u0 is N×1 (constant per equation) or a function returning N×M.",
        |_, a, _| {
            let m = model_of(a.first(), "setInitialConditions")?;
            let u0 = a.get(1).ok_or_else(|| Error::msg("setInitialConditions needs u0"))?;
            let ic = if let Value::Struct(s) = u0 {
                let sol = s.get(0, "NodalSolution").ok_or_else(|| Error::msg("setInitialConditions: results need a NodalSolution"))?.to_matrix()?;
                let neq = m.0.borrow().neq();
                // the last time (or the whole static solution)
                let per = if s.get(0, "SolutionTimes").is_some() { sol.rows * neq } else { sol.data.len() };
                let last = sol.data[sol.data.len() - per..].to_vec();
                (Coef::Const(last), None)
            } else {
                (coef_of(u0, "u0")?, a.get(2).map(|v| coef_of(v, "ut0")).transpose()?)
            };
            m.0.borrow_mut().ic = Some(ic);
            none()
        },
    );
    it.register(
        "solvepde",
        "results = solvepde(model) — the static solution; results.NodalSolution (one value per node of model.Mesh), XGradients,\n  YGradients, Mesh. Coefficients that depend on state.u are handled by fixed-point iteration.\n  results = solvepde(model, tlist) — the solution at the times in tlist (one column each; SolutionTimes), for d ≠ 0 (parabolic)\n  or m ≠ 0 (hyperbolic), from setInitialConditions. L-stable third-order SDIRK with step-size control (model.SolverOptions).",
        |it, a, _| {
            if let Some(m) = three::solid_model(&a, "solvepde") {
                return three::solvepde(it, &m?, &a);
            }
            let m = model_of(a.first(), "solvepde")?;
            let (g, mesh, coefs, bcs, ic, opts, neq) = {
                let d = m.0.borrow();
                let g = d.geom.clone().ok_or_else(|| Error::msg("the model has no geometry yet"))?;
                let mesh = d.mesh.clone().ok_or_else(|| Error::msg("the model has no mesh yet").hint("generateMesh(model)"))?;
                if d.coefs.is_empty() {
                    return Err(Error::msg("the model has no coefficients yet").hint("specifyCoefficients(model, \"m\", 0, \"d\", 0, \"c\", 1, \"a\", 0, \"f\", 1)"));
                }
                (g, mesh, d.coefs.clone(), d.bcs.clone(), d.ic.clone(), TimeOpts { rtol: d.rtol, atol: d.atol, max_steps: d.max_steps }, d.neq())
            };
            let ef = edge_faces(&g);
            let pb = Problem { mesh: &mesh, n: neq, coefs: &coefs, bcs: &bcs, edge_faces: &ef };
            let np = mesh.p.len();
            let Some(tl) = a.get(1) else {
                let u = fem::solve_static(it, &pb)?;
                let (gx, gy) = gradients(&mesh, &u, neq);
                return one(struct_val(StructArray::scalar(vec![
                    ("NodalSolution".into(), mat(np, neq, u)),
                    ("XGradients".into(), mat(np, neq, gx)),
                    ("YGradients".into(), mat(np, neq, gy)),
                    ("Mesh".into(), mesh_value(&mesh)),
                ])));
            };
            let tlist = tl.to_matrix()?.data;
            if tlist.len() < 2 {
                return Err(Error::msg("solvepde: tlist needs at least two times"));
            }
            let (u0, v0) = initial(it, &mesh, ic.as_ref(), neq)?;
            let sols = fem::solve_transient(it, &pb, &tlist, &u0, v0.as_deref(), &opts)?;
            let nt = sols.len();
            let mut un = Vec::with_capacity(np * neq * nt);
            let mut gxs = Vec::with_capacity(np * neq * nt);
            let mut gys = Vec::with_capacity(np * neq * nt);
            for u in &sols {
                let (gx, gy) = gradients(&mesh, u, neq);
                un.extend_from_slice(u);
                gxs.extend(gx);
                gys.extend(gy);
            }
            let arr = |d: Vec<f64>| if neq == 1 { mat(np, nt, d) } else { Value::Num(Matrix::nd(&[np, neq, nt], d)) };
            one(struct_val(StructArray::scalar(vec![
                ("NodalSolution".into(), arr(un)),
                ("XGradients".into(), arr(gxs)),
                ("YGradients".into(), arr(gys)),
                ("SolutionTimes".into(), mat(1, nt, tlist.to_vec())),
                ("Mesh".into(), mesh_value(&mesh)),
            ])))
        },
    );
    it.register(
        "adaptmesh",
        "results = adaptmesh(model) — solve a static problem while refining the mesh where a residual error indicator is large\n  (interior residual h·‖f − a·u‖ plus jumps of the normal flux n·c∇u across edges, on linear elements; marked triangles\n  are split by longest-edge bisection, which keeps the mesh conforming and its angles). 3-D models refine their tetrahedra\n  the same way (flux jumps across faces; \"Maxt\" then counts tetrahedra). model.Mesh becomes the final mesh\n  (made quadratic again if it was) and results are those of solvepde on it, with results.ErrorIndicator per triangle.\n  Options: \"Ngen\", k (most refinement rounds, 10), \"Maxt\", n (stop beyond n triangles, 50000), \"Tripick\" \"pdeadworst\"\n  (refine η ≥ Par·max η, the default) or \"pdeadgsc\" (η ≥ Par·rms η), \"Par\", p (0.5), \"Toler\", t (stop once\n  √Σηₖ² ≤ t·max|u|; 0 by default).\n  Nonlinear problems (coefficients that depend on u) are found by themselves; each solution starts the next round on the refined\n  mesh. \"Toln\" (1e-10) and \"MaxIter\" (50) control that fixed-point iteration, \"Init\" its first guess (a value or one per node).",
        |it, a, _| {
            let m = model_of(a.first(), "adaptmesh")?;
            let o = name_values(&a[1..], &["Ngen", "Maxt", "Tripick", "Par", "Toler", "Nonlin", "Toln", "MaxIter", "Init"])?;
            // nonlinear problems (coefficients depending on u) are found by themselves; "Nonlin" is accepted
            let toln = o.get("Toln").map(|v| v.as_scalar()).transpose()?.unwrap_or(1e-10);
            let maxiter = o.get("MaxIter").map(|v| v.as_scalar()).transpose()?.unwrap_or(50.0).clamp(1.0, 10_000.0) as usize;
            let init_v = o.get("Init").map(|v| v.to_matrix()).transpose()?;
            let ngen = o.get("Ngen").map(|v| v.as_scalar()).transpose()?.unwrap_or(10.0).clamp(0.0, 1000.0) as usize;
            let maxt = o.get("Maxt").map(|v| v.as_scalar()).transpose()?.unwrap_or(50_000.0).max(1.0);
            let par = o.get("Par").map(|v| v.as_scalar()).transpose()?.unwrap_or(0.5);
            let toler = o.get("Toler").map(|v| v.as_scalar()).transpose()?.unwrap_or(0.0);
            let worst = match o.text("Tripick")?.as_deref().map(str::to_ascii_lowercase).as_deref() {
                None | Some("pdeadworst") => true,
                Some("pdeadgsc") => false,
                Some(other) => return Err(Error::msg(format!("adaptmesh: Tripick is \"pdeadworst\" or \"pdeadgsc\", got \"{other}\""))),
            };
            if m.0.borrow().solid.is_some() {
                return three::adaptmesh(it, &m, three::Adapt { ngen, maxt, par, toler, worst, toln, maxiter, init: init_v });
            }
            let (g, mesh0, coefs, bcs, neq) = {
                let d = m.0.borrow();
                let g = d.geom.clone().ok_or_else(|| Error::msg("the model has no geometry yet"))?;
                let mesh = d.mesh.clone().ok_or_else(|| Error::msg("the model has no mesh yet").hint("generateMesh(model)"))?;
                if d.coefs.is_empty() {
                    return Err(Error::msg("the model has no coefficients yet"));
                }
                if d.coefs.iter().any(|c| !c.m.is_zero() || !c.d.is_zero()) {
                    return Err(Error::msg("adaptmesh is for static problems (m = d = 0)"));
                }
                (g, mesh, d.coefs.clone(), d.bcs.clone(), d.neq())
            };
            let ef = edge_faces(&g);
            let quadratic = mesh0.order == 2;
            let mut mesh = mesh::linear(&mesh0);
            let mut eta;
            let mut u_last: Vec<f64>;
            let mut gen = 0;
            // the initial guess: "Init" (a constant per equation or one value per node), then each
            // solution carried to the refined mesh (new vertices are edge midpoints: their mean)
            let np0 = mesh.p.len();
            let mut guess: Option<Vec<f64>> = match &init_v {
                None => None,
                Some(m) if m.numel() == 1 || m.numel() == neq => Some((0..neq).flat_map(|k| std::iter::repeat_n(m.data[k.min(m.numel() - 1)], np0)).collect()),
                Some(m) if m.numel() == np0 * neq => Some(m.data.to_vec()),
                Some(m) => return Err(Error::msg(format!("adaptmesh: Init has {} values; give 1, {neq} or one per node ({})", m.numel(), np0 * neq))),
            };
            loop {
                let pb = Problem { mesh: &mesh, n: neq, coefs: &coefs, bcs: &bcs, edge_faces: &ef };
                let u = fem::solve_static_from(it, &pb, guess.take(), toln, maxiter)?;
                eta = fem::indicators(it, &pb, &u)?;
                u_last = u.clone();
                if gen >= ngen || mesh.t.len() as f64 >= maxt {
                    break;
                }
                let total = eta.iter().map(|e| e * e).sum::<f64>().sqrt();
                let size = u.iter().fold(0.0f64, |a, &b| a.max(b.abs()));
                if total <= toler * size {
                    break;
                }
                let cut = if worst {
                    par * eta.iter().copied().fold(0.0, f64::max)
                } else {
                    par * (eta.iter().map(|e| e * e).sum::<f64>() / eta.len().max(1) as f64).sqrt()
                };
                let marked: Vec<bool> = eta.iter().map(|&e| e >= cut && e > 0.0).collect();
                if !marked.iter().any(|&b| b) {
                    break;
                }
                let finer = mesh::refine_marked(&mesh, &g, &marked);
                guess = Some(carry(&mesh, &finer, &u, neq));
                mesh = finer;
                gen += 1;
                crate::interrupt::check()?;
            }
            if quadratic {
                mesh::make_quadratic(&mut mesh, &g);
            }
            let pb = Problem { mesh: &mesh, n: neq, coefs: &coefs, bcs: &bcs, edge_faces: &ef };
            let u = if quadratic {
                // start from the linear solution, with midside values the means of their corners
                let lin = mesh::linear(&mesh);
                fem::solve_static_from(it, &pb, Some(carry(&lin, &mesh, &u_last, neq)), toln, maxiter)?
            } else {
                u_last.clone()
            };
            let (gx, gy) = gradients(&mesh, &u, neq);
            let np = mesh.p.len();
            let mv = mesh_value(&mesh);
            m.0.borrow_mut().mesh = Some(mesh);
            one(struct_val(StructArray::scalar(vec![
                ("NodalSolution".into(), mat(np, neq, u)),
                ("XGradients".into(), mat(np, neq, gx)),
                ("YGradients".into(), mat(np, neq, gy)),
                ("ErrorIndicator".into(), col(eta)),
                ("Mesh".into(), mv),
            ])))
        },
    );
    it.register(
        "solvepdeeig",
        "results = solvepdeeig(model, [lo hi]) — the eigenvalues λ in [lo, hi] of  −∇·(c∇u) + a u = λ d u, or of = λ² m u when m ≠ 0\n  (d = 0; the λ ≥ 0 are returned: natural frequencies of m u'' − ∇·(c∇u) + a u = 0) (with the model's\n  boundary conditions; Dirichlet ones are taken as u = 0). results.Eigenvalues (ascending), results.Eigenvectors\n  (one column per eigenvalue, d-normalized), results.Mesh. Shift-invert Lanczos for large meshes.",
        |it, a, _| {
            let m = model_of(a.first(), "solvepdeeig")?;
            let range = a.get(1).ok_or_else(|| Error::msg("solvepdeeig needs a range [lo hi]"))?.to_matrix()?;
            if range.data.len() != 2 || range.data[0] >= range.data[1] || range.data[0].is_nan() || range.data[1].is_nan() {
                return Err(Error::msg("solvepdeeig: the range is [lo hi] with lo < hi (lo may be -Inf)"));
            }
            let (lo, hi) = (range.data[0], range.data[1]);
            if let Some(m3) = three::solid_model(&a, "solvepdeeig") {
                return three::solvepdeeig(it, &m3?, lo, hi);
            }
            let (g, mesh, coefs, bcs, neq) = {
                let d = m.0.borrow();
                (
                    d.geom.clone().ok_or_else(|| Error::msg("the model has no geometry yet"))?,
                    d.mesh.clone().ok_or_else(|| Error::msg("the model has no mesh yet").hint("generateMesh(model)"))?,
                    d.coefs.clone(),
                    d.bcs.clone(),
                    d.neq(),
                )
            };
            if coefs.is_empty() {
                return Err(Error::msg("the model has no coefficients yet").hint("specifyCoefficients(model, \"m\", 0, \"d\", 1, \"c\", 1, \"a\", 0, \"f\", 0)"));
            }
            let ef = edge_faces(&g);
            let pb = Problem { mesh: &mesh, n: neq, coefs: &coefs, bcs: &bcs, edge_faces: &ef };
            let (k, mm, split, squared) = fem::matrices_for_eigen(it, &pb)?;
            let (vals, vecs) = if squared {
                // λ² = μ: the λ ≥ 0 in [lo, hi]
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
                ("Mesh".into(), mesh_value(&mesh)),
            ])))
        },
    );
    it.register(
        "interpolateSolution",
        "uq = interpolateSolution(results, xq, yq) — the solution at points (xq, yq) (NaN outside the mesh), as a column;\n  interpolateSolution(results, [xq; yq]); interpolateSolution(results, xq, yq, iT) at the times with indices iT (one column each),\n  or for eigenvector numbers iT of solvepdeeig results. Systems: interpolateSolution(results, xq, yq, iU) for equations iU,\n  and (results, xq, yq, iU, iT) with times (or eigenvectors): an M×numel(iU)×numel(iT) array.",
        |_, a, _| {
            if let Some(r) = three::query(&a, "interpolateSolution", false) {
                return r;
            }
            let q = query_args(&a, "interpolateSolution")?;
            let mesh = mesh_from(q.res)?;
            let loc = Locator::new(&mesh);
            let mut out = Vec::with_capacity(q.xs.len() * q.slices.len());
            for &off in &q.slices {
                let u = &q.data[off..off + q.np];
                out.extend(q.xs.iter().zip(&q.ys).map(|(&x, &y)| loc.value(u, x, y)));
            }
            one(q.shape(out))
        },
    );
    it.register(
        "evaluateGradient",
        "[gx, gy] = evaluateGradient(results, xq, yq) — the gradient of the solution at points (NaN outside the mesh);\n  evaluateGradient(results, xq, yq, iT) at the times with indices iT; systems as in interpolateSolution (iU, iT).",
        |_, a, _| {
            if let Some(r) = three::query(&a, "evaluateGradient", true) {
                return r;
            }
            let q = query_args(&a, "evaluateGradient")?;
            let mesh = mesh_from(q.res)?;
            let loc = Locator::new(&mesh);
            let (mut gx, mut gy) = (Vec::new(), Vec::new());
            for &off in &q.slices {
                let u = &q.data[off..off + q.np];
                for (&x, &y) in q.xs.iter().zip(&q.ys) {
                    let g = loc.gradient(u, x, y);
                    gx.push(g.0);
                    gy.push(g.1);
                }
            }
            Ok(vec![q.shape(gx), q.shape(gy)])
        },
    );
    it.register(
        "elasticityC",
        "c = elasticityC(E, nu) — the c coefficient of linear elasticity in 3-D for createpde(3): 81 values, σ = λ·tr(ε)·I + 2μ·ε\n  with μ = E/(2(1 + ν)), λ = Eν/((1 + ν)(1 − 2ν)); equation i is −∇·σᵢ = f (the displacement u, v, w as the three unknowns),\n  so \"neumann\" g is the traction σ·n on a face.\n  c = elasticityC(E, nu, \"plane-stress\") / \"plane-strain\" — the same for createpde(2) in 2-D: 16 values (plane stress: a thin\n  plate, σ_zz = 0; plane strain: a long body, ε_zz = 0).\n  specifyCoefficients(model, \"m\", 0, \"d\", 0, \"c\", elasticityC(E, nu), \"a\", 0, \"f\", [0; 0; -rho*g]).",
        |_, a, _| {
            let num = |k: usize, what: &str| -> Result<f64> {
                let v = a.get(k).ok_or_else(|| Error::msg(format!("elasticityC needs {what}")).hint("c = elasticityC(E, nu) or elasticityC(E, nu, \"plane-stress\")"))?.to_matrix()?;
                if v.numel() != 1 || !v.data[0].is_finite() {
                    return Err(Error::msg(format!("elasticityC: {what} must be one finite number")));
                }
                Ok(v.data[0])
            };
            let (e, nu) = (num(0, "Young's modulus E")?, num(1, "Poisson's ratio nu")?);
            if e <= 0.0 || nu <= -1.0 || nu >= 0.5 {
                return Err(Error::msg(format!("elasticityC: E = {e}, nu = {nu} is not a material")).hint("E > 0 and −1 < ν < 0.5"));
            }
            let mu = e / (2.0 * (1.0 + nu));
            let (d, lambda) = match a.get(2) {
                None => (3, e * nu / ((1.0 + nu) * (1.0 - 2.0 * nu))),
                Some(v) => match v.text().map(str::to_ascii_lowercase).as_deref() {
                    Some("plane-stress" | "planestress") => (2, e * nu / (1.0 - nu * nu)),
                    Some("plane-strain" | "planestrain") => (2, e * nu / ((1.0 + nu) * (1.0 - 2.0 * nu))),
                    Some("3-d" | "3d") => (3, e * nu / ((1.0 + nu) * (1.0 - 2.0 * nu))),
                    _ => return Err(Error::msg("elasticityC: the third argument is \"plane-stress\" or \"plane-strain\" (2-D)")),
                },
            };
            // block (i, j) at d²·(j·d + i), by columns: the coefficient of ∂ₗuⱼ in the k-th flux of equation i
            let dl = |p: usize, q: usize| if p == q { 1.0 } else { 0.0 };
            let mut c = vec![0.0; d * d * d * d];
            for j in 0..d {
                for i in 0..d {
                    for l in 0..d {
                        for k in 0..d {
                            c[d * d * (j * d + i) + k + d * l] = lambda * dl(i, k) * dl(j, l) + mu * (dl(i, j) * dl(k, l) + dl(i, l) * dl(j, k));
                        }
                    }
                }
            }
            one(Value::Num(Matrix::col_vec(c)))
        },
    );
    it.register(
        "findNodes",
        "n = findNodes(mesh, \"region\", \"Edge\", ids) / findNodes(model, \"region\", \"Face\", ids) — node numbers on edges or in faces\n  (give the model, or model.Mesh for \"nearest\"/\"box\"); findNodes(mesh, \"nearest\", [x; y]); findNodes(mesh, \"box\", [x0 x1], [y0 y1]).",
        |_, a, _| {
            let first = a.first().ok_or_else(|| Error::msg("findNodes needs a mesh"))?;
            let how = a.get(1).and_then(|v| v.text()).map(str::to_ascii_lowercase).ok_or_else(|| Error::msg("findNodes: give \"region\", \"nearest\" or \"box\""))?;
            let mesh = mesh_from(first)?;
            let found: Vec<usize> = match how.as_str() {
                "region" => {
                    let model = object_ref::<PdeModel>(first).ok_or_else(|| Error::msg("findNodes(…, \"region\", …) needs the model (it knows the edges and faces)"))?;
                    let what = a.get(2).and_then(|v| v.text()).map(str::to_ascii_lowercase).unwrap_or_default();
                    let list = a.get(3).ok_or_else(|| Error::msg("findNodes: give the edge or face numbers"))?;
                    let g = model.0.borrow().geom.clone().ok_or_else(|| Error::msg("the model has no geometry"))?;
                    let mut nodes = std::collections::BTreeSet::new();
                    match what.as_str() {
                        "edge" => {
                            let es = ids(list, "edge", g.edges.len())?;
                            for k in 0..mesh.segs.len() {
                                if es.contains(&(mesh.segs[k].edge + 1)) {
                                    nodes.extend(mesh.seg_nodes(k));
                                }
                            }
                        }
                        "face" => {
                            let fs = ids(list, "face", g.faces)?;
                            for e in 0..mesh.t.len() {
                                if fs.contains(&mesh.tface[e]) {
                                    nodes.extend(mesh.element(e));
                                }
                            }
                        }
                        _ => return Err(Error::msg("findNodes(…, \"region\", \"Edge\" or \"Face\", ids)")),
                    }
                    nodes.into_iter().collect()
                }
                "nearest" => {
                    let q = a.get(2).ok_or_else(|| Error::msg("findNodes(mesh, \"nearest\", [x; y])"))?.to_matrix()?;
                    let pts: Vec<(f64, f64)> = if q.rows == 2 { (0..q.cols).map(|c| (q.get(0, c), q.get(1, c))).collect() } else { vec![(q.data[0], *q.data.get(1).unwrap_or(&0.0))] };
                    pts.iter()
                        .map(|&(x, y)| (0..mesh.p.len()).min_by(|&i, &j| ((mesh.p[i].0 - x).hypot(mesh.p[i].1 - y)).total_cmp(&(mesh.p[j].0 - x).hypot(mesh.p[j].1 - y))).unwrap_or(0))
                        .collect()
                }
                "box" => {
                    let xr = a.get(2).ok_or_else(|| Error::msg("findNodes(mesh, \"box\", [x0 x1], [y0 y1])"))?.to_matrix()?;
                    let yr = a.get(3).ok_or_else(|| Error::msg("findNodes(mesh, \"box\", [x0 x1], [y0 y1])"))?.to_matrix()?;
                    if xr.data.len() != 2 || yr.data.len() != 2 {
                        return Err(Error::msg("findNodes: the box is [x0 x1], [y0 y1]"));
                    }
                    (0..mesh.p.len()).filter(|&i| (xr.data[0]..=xr.data[1]).contains(&mesh.p[i].0) && (yr.data[0]..=yr.data[1]).contains(&mesh.p[i].1)).collect()
                }
                other => return Err(Error::msg(format!("findNodes: unknown kind \"{other}\"")).hint("\"region\", \"nearest\" or \"box\"")),
            };
            one(mat(1, found.len(), found.into_iter().map(|n| (n + 1) as f64).collect()))
        },
    );
    register_legacy(it);
    register_plots(it);
}

/// A query on results: the solution data, the nodes per slice, the query points, where
/// each requested slice starts and the shape of the answer.
struct Query<'a> {
    res: &'a Value,
    data: Vec<f64>,
    np: usize,
    xs: Vec<f64>,
    ys: Vec<f64>,
    slices: Vec<usize>,
    dims: Vec<usize>,
}

impl Query<'_> {
    fn shape(&self, v: Vec<f64>) -> Value {
        if self.dims.len() <= 2 {
            Value::Num(Matrix::new(self.xs.len(), v.len() / self.xs.len().max(1), v))
        } else {
            Value::Num(Matrix::nd(&self.dims, v))
        }
    }
}

fn query_args<'a>(a: &'a [Value], fname: &str) -> Result<Query<'a>> {
    let res = a.first().ok_or_else(|| Error::msg(format!("{fname} needs results from solvepde")))?;
    let Value::Struct(s) = res else { return Err(Error::msg(format!("{fname} needs results from solvepde or solvepdeeig"))) };
    let sol = s.get(0, "NodalSolution").or_else(|| s.get(0, "Eigenvectors")).ok_or_else(|| Error::msg(format!("{fname}: the results have no NodalSolution")))?.to_matrix()?;
    let several = s.get(0, "SolutionTimes").is_some() || s.get(0, "Eigenvalues").is_some();
    let d = sol.dims();
    // nodes, equations, solutions (times or eigenvectors)
    let (np, neq, nsol) = match d.len() {
        0..=2 if several => (sol.rows, 1, sol.cols),
        0..=2 => (sol.rows, sol.cols, 1),
        _ => (d[0], d[1], d[2..].iter().product()),
    };
    let p1 = a.get(1).ok_or_else(|| Error::msg(format!("{fname} needs query points")))?.to_matrix()?;
    let (xs, ys, rest) = if p1.rows == 2 && a.get(2).is_none_or(|v| v.size() == (1, 1) && p1.cols > 1 || p1.cols == 1 && v.size() == (1, 1)) && (a.len() == 2 || p1.cols > 1) {
        ((0..p1.cols).map(|c| p1.get(0, c)).collect(), (0..p1.cols).map(|c| p1.get(1, c)).collect(), 2)
    } else {
        let p2 = a.get(2).ok_or_else(|| Error::msg(format!("{fname}(results, xq, yq)")))?.to_matrix()?;
        if p1.data.len() != p2.data.len() {
            return Err(Error::msg(format!("{fname}: xq has {} values but yq has {}", p1.data.len(), p2.data.len())));
        }
        (p1.data, p2.data, 3)
    };
    let idx = |v: Option<&Value>, max: usize, what: &str, hint: &str| -> Result<Vec<usize>> {
        match v {
            Some(v) => v.to_matrix()?.data.iter().map(|&k| if k >= 1.0 && k.fract() == 0.0 && (k as usize) <= max { Ok(k as usize - 1) } else { Err(Error::msg(format!("{fname}: {what} {k} is beyond the {max} there are"))) }).collect(),
            None if max == 1 => Ok(vec![0]),
            None => Err(Error::msg(format!("{fname}: the results have {max} {what}s; give their indices")).hint(hint.to_string())),
        }
    };
    let (us, ts) = if neq > 1 {
        let us = idx(a.get(rest), neq, "equation", &format!("{fname}(results, xq, yq, iU{})", if nsol > 1 { ", iT" } else { "" }))?;
        (us, idx(a.get(rest + 1), nsol, "solution", &format!("{fname}(results, xq, yq, iU, 1:{nsol})"))?)
    } else {
        (vec![0], idx(a.get(rest), nsol, "solution", &format!("{fname}(results, xq, yq, 1:{nsol})"))?)
    };
    let mut slices = Vec::new();
    for &t in &ts {
        for &u in &us {
            slices.push((t * neq + u) * np);
        }
    }
    let dims = if neq > 1 && nsol > 1 { vec![xs.len(), us.len(), ts.len()] } else { vec![xs.len(), us.len() * ts.len()] };
    Ok(Query { res, data: sol.data.to_vec(), np, xs: xs.to_vec(), ys: ys.to_vec(), slices, dims })
}

/// Nodal gradients of every component (Np×N each, column-major).
fn gradients(mesh: &Mesh, u: &[f64], neq: usize) -> (Vec<f64>, Vec<f64>) {
    let np = mesh.p.len();
    let (mut gx, mut gy) = (Vec::with_capacity(u.len()), Vec::with_capacity(u.len()));
    for c in 0..neq {
        let (x, y) = fem::nodal_gradients(mesh, &u[c * np..(c + 1) * np]);
        gx.extend(x);
        gy.extend(y);
    }
    (gx, gy)
}

/// Initial values at the nodes (and initial rates), component-major.
fn initial(it: &mut Interpreter, mesh: &Mesh, ic: Option<&(Coef, Option<Coef>)>, neq: usize) -> Result<(Vec<f64>, Option<Vec<f64>>)> {
    let np = mesh.p.len();
    let dim = np * neq;
    let at = |it: &mut Interpreter, c: &Coef, what: &str| -> Result<Vec<f64>> {
        match c {
            Coef::Const(v) if v.len() == 1 => Ok(vec![v[0]; dim]),
            Coef::Const(v) if v.len() == dim => Ok(v.clone()),
            Coef::Const(v) if v.len() == neq => Ok(v.iter().flat_map(|&x| std::iter::repeat_n(x, np)).collect()),
            Coef::Const(v) => Err(Error::msg(format!("the initial {what} has {} values for {np} nodes and {neq} equation{}", v.len(), if neq == 1 { "" } else { "s" }))),
            Coef::Func(f) => {
                let xs: Vec<f64> = mesh.p.iter().map(|p| p.0).collect();
                let ys: Vec<f64> = mesh.p.iter().map(|p| p.1).collect();
                let loc = struct_val(StructArray::scalar(vec![
                    ("x".into(), mat(1, np, xs)),
                    ("y".into(), mat(1, np, ys)),
                    ("subdomain".into(), mat(1, np, vec![1.0; np])),
                ]));
                let r = it.call_function(f, vec![loc], 1)?.into_iter().next().ok_or_else(|| Error::msg(format!("the initial {what} function returned nothing")))?.to_matrix()?;
                match r.data.len() {
                    1 => Ok(vec![r.data[0]; dim]),
                    n if n == dim && (neq == 1 || r.rows == neq) => {
                        // N×Np, a column per node
                        Ok((0..neq).flat_map(|c| (0..np).map(move |j| (c, j))).map(|(c, j)| r.data[j * neq + c]).collect())
                    }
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

/// The eigenpairs with λ in [lo, hi] of K x = λ M x.
fn eig_range(k: &crate::sparse::SparseMatrix, m: &crate::sparse::SparseMatrix, lo: f64, hi: f64) -> Result<(Vec<f64>, Vec<Vec<f64>>)> {
    let n = k.rows;
    if n == 0 {
        return Ok((vec![], vec![]));
    }
    let pick = |vals: Vec<f64>, vecs: Vec<Vec<f64>>| -> (Vec<f64>, Vec<Vec<f64>>) {
        let mut idx: Vec<usize> = (0..vals.len()).filter(|&i| vals[i] >= lo && vals[i] <= hi).collect();
        idx.sort_by(|&a, &b| vals[a].total_cmp(&vals[b]));
        (idx.iter().map(|&i| vals[i]).collect(), idx.iter().map(|&i| vecs[i].clone()).collect())
    };
    if n <= 400 {
        let (vals, v) = crate::sparse::geneig::dense_sym_gen(k.dense(), Some(m.dense()))?;
        let vecs = (0..n).map(|j| v.data[j * n..(j + 1) * n].to_vec()).collect();
        return Ok(pick(vals, vecs));
    }
    let sigma = if lo.is_finite() { lo } else { hi.min(0.0) };
    let reach = if lo.is_finite() { (hi - sigma).max(sigma - lo) } else { hi - sigma };
    let shifted = k.add(m, 1.0, -sigma);
    let lu = shifted.to_faer().sp_lu().map_err(|_| Error::msg(format!("solvepdeeig: K − σM is singular at σ = {sigma}")).hint("move lo slightly"))?;
    let mut want = 12usize;
    loop {
        let mut op = |x: &[f64]| -> Result<Vec<f64>> {
            use faer::linalg::solvers::Solve;
            let mut y = vec![0.0; n];
            m.mul_vec(x, &mut y);
            let mut b = faer::Mat::<f64>::from_fn(n, 1, |i, _| y[i]);
            lu.solve_in_place(b.as_mut());
            Ok((0..n).map(|i| b[(i, 0)]).collect())
        };
        let bm = |x: &[f64]| {
            let mut y = vec![0.0; n];
            m.mul_vec(x, &mut y);
            y
        };
        let key = |t: f64| t.abs();
        let mut pb = crate::sparse::geneig::Problem { n, op: &mut op, b: Some(&bm), key: &key };
        let got = crate::sparse::geneig::lanczos(&mut pb, want.min(n), &crate::sparse::geneig::Settings { tol: 1e-10, maxit: 300, p: 0 })?;
        let vals: Vec<f64> = got.iter().map(|(t, _)| sigma + 1.0 / t).collect();
        let far = vals.iter().map(|v| (v - sigma).abs()).fold(0.0, f64::max);
        if got.len() < want.min(n) {
            return Err(Error::msg("solvepdeeig: the Lanczos iteration did not converge"));
        }
        if far > reach || want >= n {
            let vecs = got.into_iter().map(|(_, x)| x).collect();
            return Ok(pick(vals, vecs));
        }
        want = (want * 2).min(n);
    }
}

/// Nodal values on `fine` from those on `coarse` (by position): a node of both keeps its
/// value, an edge midpoint gets the mean of the edge's ends (exact for linear elements),
/// and anything else (a boundary midpoint moved onto a curve) its nearest coarse node.
fn carry(coarse: &Mesh, fine: &Mesh, u: &[f64], neq: usize) -> Vec<f64> {
    use std::collections::HashMap;
    let (nc, nf) = (coarse.p.len(), fine.p.len());
    let key = |p: (f64, f64)| (p.0.to_bits(), p.1.to_bits());
    let mut at: HashMap<(u64, u64), (usize, usize)> = HashMap::new();
    for t in &coarse.t {
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            at.insert(key(((coarse.p[a].0 + coarse.p[b].0) / 2.0, (coarse.p[a].1 + coarse.p[b].1) / 2.0)), (a, b));
        }
    }
    for (i, &p) in coarse.p.iter().enumerate() {
        at.insert(key(p), (i, i));
    }
    let nearest = |p: (f64, f64)| -> usize {
        (0..nc)
            .min_by(|&a, &b| (coarse.p[a].0 - p.0).hypot(coarse.p[a].1 - p.1).total_cmp(&(coarse.p[b].0 - p.0).hypot(coarse.p[b].1 - p.1)))
            .unwrap_or(0)
    };
    let from: Vec<(usize, usize)> = fine.p.iter().map(|&p| at.get(&key(p)).copied().unwrap_or_else(|| (nearest(p), nearest(p)))).collect();
    let mut out = vec![0.0; nf * neq];
    for k in 0..neq {
        for (i, &(a, b)) in from.iter().enumerate() {
            out[k * nf + i] = (u[k * nc + a] + u[k * nc + b]) / 2.0;
        }
    }
    out
}

// ---------------------------------------------------------------- legacy [p, e, t]

fn pet_value(m: &Mesh) -> (Value, Value, Value) {
    let p: Vec<f64> = m.p[..m.nv].iter().flat_map(|q| [q.0, q.1]).collect();
    let e: Vec<f64> = m.segs.iter().flat_map(|s| [(s.a + 1) as f64, (s.b + 1) as f64, s.sa, s.sb, (s.edge + 1) as f64, 0.0, 0.0]).collect();
    let t: Vec<f64> = m.t.iter().zip(&m.tface).flat_map(|(t, f)| [(t[0] + 1) as f64, (t[1] + 1) as f64, (t[2] + 1) as f64, *f as f64]).collect();
    (mat(2, m.nv, p), mat(7, m.segs.len(), e), mat(4, m.t.len(), t))
}

fn pet_mesh(g: Option<&Geometry>, p: &Matrix, e: &Matrix, t: &Matrix) -> Result<Mesh> {
    let mut m = mesh_of_arrays(p, &Matrix::new(t.rows.min(4), t.cols, (0..t.cols).flat_map(|c| (0..t.rows.min(4)).map(move |r| (r, c))).map(|(r, c)| t.get(r, c)).collect()))?;
    if e.rows >= 5 {
        for c in 0..e.cols {
            let a = e.get(0, c) as usize - 1;
            let b = e.get(1, c) as usize - 1;
            let edge = e.get(4, c) as usize - 1;
            if a >= m.p.len() || b >= m.p.len() {
                return Err(Error::msg("e names a node that is not in p"));
            }
            if let Some(g) = g {
                if edge >= g.edges.len() {
                    return Err(Error::msg(format!("e names edge {} but the geometry has {}", edge + 1, g.edges.len())));
                }
            }
            m.segs.push(Seg { a, b, edge, sa: e.get(2, c), sb: e.get(3, c) });
        }
    }
    Ok(m)
}

fn legacy_coef(v: Option<&Value>, name: &str, dflt: f64) -> Result<Coef> {
    v.map_or(Ok(Coef::Const(vec![dflt])), |v| coef_of(v, name))
}

fn register_legacy(it: &mut Interpreter) {
    it.register(
        "initmesh",
        "[p, e, t] = initmesh(dl) / initmesh(dl, \"Hmax\", h) — a linear triangular mesh of a decomposed geometry (from decsg):\n  p (2×Np) node coordinates, e (7×Nb) boundary pieces [node1; node2; s1; s2; edge; 0; 0], t (4×Nt) triangles [nodes; face].",
        |_, a, _| {
            let dl = a.first().ok_or_else(|| Error::msg("initmesh needs a decomposed geometry matrix"))?.to_matrix()?;
            let g = Geometry::from_dl(dl.rows, dl.cols, &dl.data)?;
            let o = name_values(&a[1..], &["Hmax", "Hmin", "Hgrad", "Jiggle", "JiggleIter", "Box", "Init", "MesherVersion"])?;
            let (x0, x1, y0, y1) = g.extent();
            let h = match o.get("Hmax") {
                Some(v) => v.as_scalar()?,
                None => (x1 - x0).max(y1 - y0) / 10.0,
            };
            let m = mesh::generate(&g, h)?;
            let (p, e, t) = pet_value(&m);
            Ok(vec![p, e, t])
        },
    );
    it.register(
        "refinemesh",
        "[p, e, t] = refinemesh(dl, p, e, t) — split every triangle into four; new boundary nodes lie on the curved edges.",
        |_, a, _| {
            let dl = a.first().ok_or_else(|| Error::msg("refinemesh(dl, p, e, t)"))?.to_matrix()?;
            let g = Geometry::from_dl(dl.rows, dl.cols, &dl.data)?;
            let arg = |i: usize| a.get(i).ok_or_else(|| Error::msg("refinemesh(dl, p, e, t)")).and_then(|v| v.to_matrix());
            let m = pet_mesh(Some(&g), &arg(1)?, &arg(2)?, &arg(3)?)?;
            let r = mesh::refine_uniform(&m, &g);
            let (p, e, t) = pet_value(&r);
            Ok(vec![p, e, t])
        },
    );
    it.register(
        "assema",
        "[K, M, F] = assema(p, t, c, a, f) — the finite-element matrices of −∇·(c∇u) + a u = f on a linear mesh: stiffness K (c),\n  mass M (a) and load F (f). Coefficients are numbers or functions @(location, state). No boundary conditions are applied.",
        |it, a, _| {
            let p = a.first().ok_or_else(|| Error::msg("assema(p, t, c, a, f)"))?.to_matrix()?;
            let t = a.get(1).ok_or_else(|| Error::msg("assema(p, t, c, a, f)"))?.to_matrix()?;
            let mesh = pet_mesh(None, &p, &Matrix::empty(), &t)?;
            let c = legacy_coef(a.get(2), "c", 1.0)?;
            let ac = legacy_coef(a.get(3), "a", 0.0)?;
            let f = legacy_coef(a.get(4), "f", 0.0)?;
            let set = |c: Coef, ac: Coef, f: Coef| vec![CoefSet { faces: None, m: Coef::zero(), d: Coef::zero(), c, a: ac, f }];
            let k = fem::assemble(it, &mesh, &set(c, Coef::zero(), f), &[], &[], None, f64::NAN, 1)?;
            // the a term as its own matrix: assemble with c = 0, d = a
            let mm = fem::assemble(it, &mesh, &[CoefSet { faces: None, m: Coef::zero(), d: ac, c: Coef::zero(), a: Coef::zero(), f: Coef::zero() }], &[], &[], None, f64::NAN, 1)?;
            let np = mesh.p.len();
            let mv = mm.d.unwrap_or_else(|| crate::sparse::SparseMatrix::zeros(np, np));
            Ok(vec![crate::sparse::value(k.k), crate::sparse::value(mv), col(k.f)])
        },
    );
}

// ---------------------------------------------------------------- plots

/// The mesh of a plot call: a model, a mesh or results struct, (p, e, t), or (nodes,
/// elements); returns the mesh and where the options start.
fn plot_mesh(a: &[Value], fname: &str) -> Result<(Mesh, usize)> {
    let first = a.first().ok_or_else(|| Error::msg(format!("{fname} needs a model, a mesh, or p, e, t")))?;
    if matches!(first, Value::Handle(_) | Value::Struct(_)) {
        return Ok((mesh_from(first)?, 1));
    }
    let p = first.to_matrix()?;
    let nums = a.iter().take_while(|v| v.text().is_none()).count();
    match nums {
        2 => Ok((mesh_of_arrays(&p, &a[1].to_matrix()?)?, 2)),
        n if n >= 3 => {
            let t = a[2].to_matrix()?;
            Ok((pet_mesh(None, &p, &a[1].to_matrix()?, &t)?, 3))
        }
        _ => Err(Error::msg(format!("{fname}(p, e, t, …) or {fname}(nodes, elements, …)"))),
    }
}

/// Sub-triangles of the elements for drawing (quadratic elements split into four).
fn draw_tris(m: &Mesh) -> Vec<[usize; 3]> {
    if m.order == 1 {
        return m.t.clone();
    }
    m.t.iter()
        .zip(&m.mid)
        .flat_map(|(t, md)| {
            let [a, b, c] = *t;
            let [ab, bc, ca] = *md;
            [[a, ab, ca], [ab, b, bc], [ca, bc, c], [ab, bc, ca]]
        })
        .collect()
}

fn mesh_lines(m: &Mesh) -> (Vec<f64>, Vec<f64>) {
    let mut seen = std::collections::HashSet::new();
    let (mut x, mut y) = (Vec::new(), Vec::new());
    for t in draw_tris(m) {
        for i in 0..3 {
            let (a, b) = (t[i], t[(i + 1) % 3]);
            if seen.insert((a.min(b), a.max(b))) {
                x.extend([m.p[a].0, m.p[b].0, f64::NAN]);
                y.extend([m.p[a].1, m.p[b].1, f64::NAN]);
            }
        }
    }
    (x, y)
}

fn on(v: Option<&Value>) -> bool {
    match v {
        None => false,
        Some(v) => match v.text() {
            Some(t) => t.eq_ignore_ascii_case("on"),
            None => v.is_true(),
        },
    }
}

fn line_series(x: Vec<f64>, y: Vec<f64>) -> Series {
    Series { x, y, label: None, kind: PlotKind::Line }
}

fn thin(color: &str, width: f64) -> Style {
    Style { color: Some(color.into()), width: Some(width), ..Default::default() }
}

/// Contour lines of nodal values over the triangles, NaN-separated.
fn contour_lines(m: &Mesh, u: &[f64], levels: &[f64]) -> (Vec<f64>, Vec<f64>) {
    let (mut x, mut y) = (Vec::new(), Vec::new());
    for t in draw_tris(m) {
        for &lv in levels {
            let mut pts = Vec::with_capacity(2);
            for i in 0..3 {
                let (a, b) = (t[i], t[(i + 1) % 3]);
                let (ua, ub) = (u[a], u[b]);
                if (ua < lv) != (ub < lv) {
                    let s = (lv - ua) / (ub - ua);
                    pts.push((m.p[a].0 + s * (m.p[b].0 - m.p[a].0), m.p[a].1 + s * (m.p[b].1 - m.p[a].1)));
                }
            }
            if pts.len() == 2 {
                x.extend([pts[0].0, pts[1].0, f64::NAN]);
                y.extend([pts[0].1, pts[1].1, f64::NAN]);
            }
        }
    }
    (x, y)
}

fn nodal_data(v: &Value, m: &Mesh, what: &str) -> Result<Vec<f64>> {
    let d = v.to_matrix()?;
    let np = m.p.len();
    if d.data.len() == np {
        return Ok(d.data.to_vec());
    }
    if d.data.len() == m.nv && m.order == 2 {
        return Err(Error::msg(format!("{what} has a value per corner node but the mesh is quadratic")));
    }
    if d.rows == np && d.cols > 1 {
        return Err(Error::msg(format!("{what} has {} columns; pick one time, e.g. u(:, end)", d.cols)));
    }
    Err(Error::msg(format!("{what} has {} values for {np} nodes", d.data.len())))
}

fn register_plots(it: &mut Interpreter) {
    it.register(
        "pdeplot",
        "pdeplot(model, \"XYData\", u) — the solution coloured over the mesh (u = results.NodalSolution, one value per node);\n  \"ZData\", u for a 3-D surface, \"Contour\", \"on\" for contour lines (\"Levels\", n or a vector), \"Mesh\", \"on\" for the triangles,\n  \"ColorMap\", name, \"Title\", text, \"ColorLimits\", [lo hi] and \"ZLim\", [lo hi] (fixed scales, for the frames of an animation).\n  Also pdeplot(results.Mesh, …) and pdeplot(p, e, t, …).",
        |it, a, _| {
            if let Some(fig) = crate::plot_cmds::solid_plot(&a, "pdeplot") {
                // a 3-D model, results or mesh: drawn by the plots of solids
                it.push_figure(fig?);
                return Ok(vec![]);
            }
            let (m, start) = plot_mesh(&a, "pdeplot")?;
            let o = name_values(&a[start..], &["XYData", "ZData", "Contour", "Mesh", "ColorMap", "ColorBar", "Title", "Levels", "XYStyle", "FaceAlpha", "View", "ColorLimits", "ZLim"])?;
            let mut fig = Figure { axis_equal: true, ..Default::default() };
            // fixed colour (and height) limits, so that the frames of an animation compare
            if let Some(c) = o.get("ColorLimits") {
                let d = c.to_matrix()?.data;
                if d.len() != 2 || d[0].partial_cmp(&d[1]) != Some(std::cmp::Ordering::Less) {
                    return Err(Error::msg("ColorLimits is [low high] with low < high"));
                }
                fig.clim = Some((d[0], d[1]));
            }
            let zlim = match o.get("ZLim") {
                Some(z) => {
                    let d = z.to_matrix()?.data;
                    if d.len() != 2 || d[0].partial_cmp(&d[1]) != Some(std::cmp::Ordering::Less) {
                        return Err(Error::msg("ZLim is [low high] with low < high"));
                    }
                    Some((d[0], d[1]))
                }
                None => None,
            };
            if let Some(t) = o.text("Title")? {
                fig.title = Some(t);
            }
            if let Some(c) = o.get("ColorMap") {
                let name = c.text().ok_or_else(|| Error::msg("ColorMap is a colormap name"))?;
                fig.colormap = crate::plot::Colormap::parse(name).ok_or_else(|| Error::msg(format!("unknown colormap \"{name}\"")))?;
            }
            if let Some(z) = o.get("ZData") {
                // a 3-D surface: the solution on a grid over the mesh (NaN outside)
                let u = nodal_data(z, &m, "ZData")?;
                let loc = Locator::new(&m);
                let (mut x0, mut x1, mut y0, mut y1) = (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY);
                for p in &m.p {
                    (x0, x1, y0, y1) = (x0.min(p.0), x1.max(p.0), y0.min(p.1), y1.max(p.1));
                }
                let n = 61;
                let xs: Vec<f64> = (0..n).map(|i| x0 + (x1 - x0) * i as f64 / (n - 1) as f64).collect();
                let ys: Vec<f64> = (0..n).map(|j| y0 + (y1 - y0) * j as f64 / (n - 1) as f64).collect();
                let mut zs = Vec::with_capacity(n * n);
                for &y in &ys {
                    for &x in &xs {
                        zs.push(loc.value(&u, x, y));
                    }
                }
                let (az, el) = match o.get("View") {
                    Some(v) => {
                        let d = v.to_matrix()?.data;
                        if d.len() != 2 {
                            return Err(Error::msg("View is [az el]"));
                        }
                        (d[0], d[1])
                    }
                    None => (-37.5, 30.0),
                };
                fig.axis_equal = false;
                fig.zlim = zlim;
                fig.layers.push(Layer::Surface(Surface { x: xs, y: ys, z: zs, mesh: false, az, el, ..Default::default() }));
                it.push_figure(fig);
                return Ok(vec![]);
            }
            let tris = draw_tris(&m);
            let mesh_on = on(o.get("Mesh"));
            let style_off = o.text("XYStyle")?.is_some_and(|s| s.eq_ignore_ascii_case("off"));
            if let Some(xy) = o.get("XYData").filter(|_| !style_off) {
                let u = nodal_data(xy, &m, "XYData")?;
                let shapes: Vec<(Vec<f64>, Vec<f64>)> = tris.iter().map(|t| (t.iter().map(|&v| m.p[v].0).collect(), t.iter().map(|&v| m.p[v].1).collect())).collect();
                let values: Vec<f64> = tris.iter().map(|t| t.iter().map(|&v| u[v]).sum::<f64>() / 3.0).collect();
                let alpha = o.get("FaceAlpha").map(Value::as_scalar).transpose()?.unwrap_or(1.0);
                let edge = if mesh_on { Some("#000000".to_string()) } else { Some("none".to_string()) };
                let colorbar = o.get("ColorBar").is_none_or(|v| on(Some(v)));
                fig.layers.push(Layer::Polygons(Polygons { shapes, values: Some(values), face_alpha: alpha, edge, label: None, colorbar }));
                fig.layer_styles.push(Style::default());
            } else if mesh_on || o.get("Contour").is_none() {
                let (x, y) = mesh_lines(&m);
                fig.series.push(line_series(x, y));
                fig.styles.push(thin("#1f5fbf", 0.6));
            }
            if on(o.get("Contour")) {
                let u = nodal_data(o.get("XYData").ok_or_else(|| Error::msg("\"Contour\", \"on\" needs \"XYData\", u"))?, &m, "XYData")?;
                let (lo, hi) = u.iter().filter(|v| v.is_finite()).fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), &v| (a.min(v), b.max(v)));
                let levels: Vec<f64> = match o.get("Levels") {
                    Some(v) => {
                        let d = v.to_matrix()?.data;
                        if d.len() == 1 {
                            let n = d[0].max(1.0) as usize;
                            (1..=n).map(|k| lo + (hi - lo) * k as f64 / (n + 1) as f64).collect()
                        } else {
                            d.to_vec()
                        }
                    }
                    None => (1..=10).map(|k| lo + (hi - lo) * k as f64 / 11.0).collect(),
                };
                let (x, y) = contour_lines(&m, &u, &levels);
                fig.series.push(line_series(x, y));
                fig.styles.push(thin("#000000", 0.8));
            }
            it.push_figure(fig);
            Ok(vec![])
        },
    );
    it.register(
        "pdemesh",
        "pdemesh(model) — draw the mesh; pdemesh(results.Mesh), pdemesh(p, e, t), pdemesh(nodes, elements).\n  \"NodeLabels\", \"on\" / \"ElementLabels\", \"on\" number the nodes / elements.",
        |it, a, _| {
            if let Some(fig) = crate::plot_cmds::solid_plot(&a, "pdemesh") {
                // a 3-D model, results or mesh: drawn by the plots of solids
                it.push_figure(fig?);
                return Ok(vec![]);
            }
            let (m, start) = plot_mesh(&a, "pdemesh")?;
            let o = name_values(&a[start..], &["NodeLabels", "ElementLabels", "Title"])?;
            let mut fig = Figure { axis_equal: true, ..Default::default() };
            let (x, y) = mesh_lines(&m);
            fig.series.push(line_series(x, y));
            fig.styles.push(thin("#1f5fbf", 0.7));
            if on(o.get("NodeLabels")) {
                for (k, p) in m.p.iter().enumerate() {
                    fig.texts.push((p.0, p.1, format!("n{}", k + 1)));
                }
            }
            if on(o.get("ElementLabels")) {
                for (k, t) in m.t.iter().enumerate() {
                    let c = t.iter().fold((0.0, 0.0), |acc, &v| (acc.0 + m.p[v].0 / 3.0, acc.1 + m.p[v].1 / 3.0));
                    fig.texts.push((c.0, c.1, format!("e{}", k + 1)));
                }
            }
            fig.title = o.text("Title")?;
            it.push_figure(fig);
            Ok(vec![])
        },
    );
    it.register(
        "pdegplot",
        "pdegplot(model) / pdegplot(dl) — draw the geometry's edges; \"EdgeLabels\", \"on\" numbers them (E1, E2, …) and\n  \"FaceLabels\", \"on\" the faces (F1, …), as applyBoundaryCondition and specifyCoefficients use them.",
        |it, a, _| {
            if let Some(fig) = crate::plot_cmds::solid_plot(&a, "pdegplot") {
                // a 3-D model: its faces, drawn by the plots of solids
                it.push_figure(fig?);
                return Ok(vec![]);
            }
            let first = a.first().ok_or_else(|| Error::msg("pdegplot needs a model or a decomposed geometry matrix"))?;
            let g = match object_ref::<PdeModel>(first) {
                Some(m) => m.0.borrow().geom.clone().ok_or_else(|| Error::msg("the model has no geometry yet"))?,
                None => {
                    let dl = first.to_matrix()?;
                    Geometry::from_dl(dl.rows, dl.cols, &dl.data)?
                }
            };
            let o = name_values(&a[1..], &["EdgeLabels", "FaceLabels", "Title"])?;
            let mut fig = Figure { axis_equal: true, ..Default::default() };
            let (mut x, mut y) = (Vec::new(), Vec::new());
            for e in &g.edges {
                for p in g.polyline(e) {
                    x.push(p.0);
                    y.push(p.1);
                }
                x.push(f64::NAN);
                y.push(f64::NAN);
            }
            fig.series.push(line_series(x, y));
            fig.styles.push(thin("#111827", 1.4));
            if on(o.get("EdgeLabels")) {
                for (k, e) in g.edges.iter().enumerate() {
                    let p = e.at(0.5);
                    fig.texts.push((p.0, p.1, format!("E{}", k + 1)));
                }
            }
            if on(o.get("FaceLabels")) {
                // a point inside each face: the centre of a coarse mesh triangle of that face
                let (x0, x1, y0, y1) = g.extent();
                if let Ok(m) = mesh::generate(&g, (x1 - x0).max(y1 - y0) / 6.0) {
                    for f in 1..=g.faces {
                        let best = (0..m.t.len()).filter(|&e| m.tface[e] == f).max_by(|&a, &b| m.area(a).total_cmp(&m.area(b)));
                        if let Some(e) = best {
                            let c = m.t[e].iter().fold((0.0, 0.0), |acc, &v| (acc.0 + m.p[v].0 / 3.0, acc.1 + m.p[v].1 / 3.0));
                            fig.texts.push((c.0, c.1, format!("F{f}")));
                        }
                    }
                }
            }
            fig.title = o.text("Title")?;
            it.push_figure(fig);
            Ok(vec![])
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pet_round_trip() {
        let g = geom::decsg(&[geom::Shape::Polygon(vec![(0.0, 0.0), (2.0, 0.0), (2.0, 1.0), (0.0, 1.0)])], None, &[]).unwrap();
        let m = mesh::generate(&g, 0.3).unwrap();
        let (p, e, t) = pet_value(&m);
        let back = pet_mesh(Some(&g), &p.to_matrix().unwrap(), &e.to_matrix().unwrap(), &t.to_matrix().unwrap()).unwrap();
        assert_eq!(back.t.len(), m.t.len());
        assert_eq!(back.segs.len(), m.segs.len());
    }
}
