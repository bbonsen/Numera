//! `pdeReduce`: a linear, time-dependent model (2-D or 3-D, one equation or a system) reduced to a
//! small state-space system for the simulator (its `state_space` and `pde2d` blocks) and the
//! control functions.
//!
//! The model d·u' − ∇·(c∇u) + a·u = f (or m·u'' + d·u' + … = …) with constant coefficients is
//! discretized as D·u' + K·u = B·w, w the inputs:
//!
//! - a source on regions (f = w there: faces in 2-D, cells in 3-D), a flux on boundaries
//!   (n·(c∇u) = w: edges in 2-D, faces in 3-D), and a value on boundaries (u = w). A value is
//!   imposed as a stiff Robin condition n·(c∇u) = q·(w − u), q = 10⁶·c/h, so that it is a load
//!   like the others (no derivative of w): the error is about 10⁻⁶ and the stiff boundary modes
//!   are cut off with the other high ones. Each input acts on one equation of a system;
//! - the model's own Dirichlet conditions (u = 0) and Robin terms q stay; its own loads (f, g,
//!   Dirichlet values) must be 0 (make them inputs).
//!
//! Outputs are y = C·u: one equation's u at a point, or its mean over boundaries or regions.
//!
//! Reduction: the r lowest modes K·φ = λ·D·φ (D-orthonormal), states the modal coordinates:
//! x' = −Λ·x + Φᵀ·B·w (diagonal A), y = C·Φ·x + Dₛ·w. The static correction Dₛ = C·(K⁻¹ − Φ·Λ⁻¹·Φᵀ)·B
//! makes the steady state exact; it is a direct feedthrough (entries below 10⁻¹² of the scale
//! are set to 0). With m ≠ 0 the states are x and x' (2r): x'' + Φᵀ·Dd·Φ·x' + Λ·x = Φᵀ·B·w.
//!
//! [`reduce_model`] with a [`Spec`] is the entry for Rust callers (the simulator's `pde2d` block).

use super::*;
use crate::control::Lti;
use crate::pde::fem3;
use crate::pde::solid::TetMesh;
use crate::sparse::SparseMatrix;
use faer::linalg::solvers::Solve;

/// An input of the reduced model: boundary or region ids (1-based, as applyBoundaryCondition and
/// specifyCoefficients number them) and the equation it acts on (0-based).
#[derive(Clone, Debug, PartialEq)]
pub enum Input {
    /// u = w on these boundaries (edges in 2-D, faces in 3-D)
    Value(Vec<usize>, usize),
    /// n·(c∇u) = w on these boundaries
    Flux(Vec<usize>, usize),
    /// f = w on these regions (faces in 2-D, cells in 3-D)
    Source(Vec<usize>, usize),
}

/// An output of the reduced model, of one equation (0-based).
#[derive(Clone, Debug, PartialEq)]
pub enum Output {
    /// u at a point ([x, y] or [x, y, z])
    Point(Vec<f64>, usize),
    /// the mean of u over these boundaries
    BoundaryMean(Vec<usize>, usize),
    /// the mean of u over these regions
    RegionMean(Vec<usize>, usize),
}

/// What to reduce: inputs and outputs in order, the number of modes, the static correction.
#[derive(Clone, Debug, PartialEq)]
pub struct Spec {
    pub inputs: Vec<Input>,
    pub outputs: Vec<Output>,
    pub modes: usize,
    pub static_correction: bool,
}

/// The reduced system x' = A x + B w, y = C x + D w.
#[derive(Clone, Debug)]
pub struct Reduced {
    pub a: Matrix,
    pub b: Matrix,
    pub c: Matrix,
    pub d: Matrix,
}

/// The most states a reduced model may have (the simulator's generated C writes A·x out).
pub const MAX_STATES: usize = 200;

pub(super) fn register(it: &mut Interpreter) {
    it.register(
        "pdeReduce",
        "sys = pdeReduce(model, …) — a time-dependent linear model (2-D or 3-D, one equation or a system) reduced to a state-space\n  system (ss) of its lowest modes, for the simulator ([A, B, C, D] = ssdata(sys) in a state_space block) and the control\n  functions. Inputs, in this order: \"ValueInputs\", ids (u = w there) and \"FluxInputs\", ids (n·(c∇u) = w) on boundaries (edges\n  in 2-D, faces in 3-D); \"SourceInputs\", ids (f = w) on regions (faces in 2-D, cells in 3-D); a cell {ids1, ids2, …} gives\n  several inputs. Outputs, in this order: \"OutputPoints\", [x; y] or [x; y; z] (one per column); means over boundaries,\n  \"OutputEdges\" (2-D) or \"OutputFaces\" (3-D); means over regions, \"OutputFaces\" (2-D) or \"OutputCells\" (3-D).\n  For a system, \"InputEquations\" and \"OutputEquations\" give each input's and output's equation (1 by default; one number for all).\n  \"Modes\", r (20; at most 200 states), \"StaticCorrection\", true: the steady state is then exact, through a direct\n  feedthrough D (a feedback loop around it needs a unit delay or a controller without feedthrough); false gives D = 0.\n  d u' − ∇·(c∇u) + a u = f gives r states (A diagonal); m ≠ 0 gives 2r (positions and velocities).\n  The coefficients must be constant and the model's own loads (f, g, Dirichlet values) 0.",
        |it, a, _| {
            let m = model_of(a.first(), "pdeReduce")?;
            let spec = spec_of(&m, &a[1..])?;
            let r = reduce_model(it, &m, &spec)?;
            let sys = Lti::ss(r.a, r.b, r.c, r.d, 0.0)?;
            Ok(vec![Value::Sys(Rc::new(sys))])
        },
    );
}

/// The sets of ids of an option: a vector is one set, a cell several.
fn sets(v: Option<&Value>, what: &str, count: usize) -> Result<Vec<Vec<usize>>> {
    let ids = |v: &Value| -> Result<Vec<usize>> {
        let d = v.to_matrix()?.data;
        d.iter()
            .map(|&x| {
                if x >= 1.0 && x.fract() == 0.0 && (x as usize) <= count {
                    Ok(x as usize)
                } else {
                    Err(Error::msg(format!("pdeReduce: {what} {x} does not exist (the geometry has {count})")))
                }
            })
            .collect()
    };
    match v {
        None => Ok(vec![]),
        Some(Value::Cell(c)) => c.data.iter().map(ids).collect(),
        Some(v) => Ok(vec![ids(v)?]),
    }
}

/// pdeReduce's options as a [`Spec`].
fn spec_of(m: &PdeModel, opts: &[Value]) -> Result<Spec> {
    let (three, nb, nr, neq) = {
        let d = m.0.borrow();
        match &d.solid {
            Some(s) => (true, s.faces(), s.cells(), d.neq()),
            None => {
                let g = d.geom.as_ref().ok_or_else(|| Error::msg("the model has no geometry yet"))?;
                (false, g.edges.len(), g.faces, d.neq())
            }
        }
    };
    let o = name_values(opts, &["ValueInputs", "FluxInputs", "SourceInputs", "OutputPoints", "OutputEdges", "OutputFaces", "OutputCells", "Modes", "StaticCorrection", "InputEquations", "OutputEquations"])?;
    let (bname, rname) = if three { ("face", "cell") } else { ("edge", "face") };
    let value_in = sets(o.get("ValueInputs"), bname, nb)?;
    let flux_in = sets(o.get("FluxInputs"), bname, nb)?;
    let source_in = sets(o.get("SourceInputs"), rname, nr)?;
    let (bound_out, region_out) = if three {
        if o.has("OutputEdges") {
            return Err(Error::msg("pdeReduce: a 3-D model has no edges to average over").hint("\"OutputFaces\" (boundary faces) or \"OutputCells\""));
        }
        (sets(o.get("OutputFaces"), "face", nb)?, sets(o.get("OutputCells"), "cell", nr)?)
    } else {
        if o.has("OutputCells") {
            return Err(Error::msg("pdeReduce: a 2-D model has no cells").hint("\"OutputFaces\" averages over faces (regions)"));
        }
        (sets(o.get("OutputEdges"), "edge", nb)?, sets(o.get("OutputFaces"), "face", nr)?)
    };
    let dim = if three { 3 } else { 2 };
    let points: Vec<Vec<f64>> = match o.get("OutputPoints") {
        None => vec![],
        Some(v) => {
            let p = v.to_matrix()?;
            if p.rows != dim {
                return Err(Error::msg(format!("pdeReduce: OutputPoints is [x; y{}], one point per column", if three { "; z" } else { "" })));
            }
            (0..p.cols).map(|j| (0..dim).map(|i| p.get(i, j)).collect()).collect()
        }
    };
    let ninputs = value_in.len() + flux_in.len() + source_in.len();
    let noutputs = points.len() + bound_out.len() + region_out.len();
    let equations = |name: &str, count: usize| -> Result<Vec<usize>> {
        let Some(v) = o.get(name) else { return Ok(vec![0; count]) };
        let d = v.to_matrix()?.data;
        let d = if d.len() == 1 { vec![d[0]; count] } else { d.to_vec() };
        if d.len() != count {
            return Err(Error::msg(format!("pdeReduce: {name} has {} entries for {count}", d.len())));
        }
        d.iter()
            .map(|&e| {
                if e >= 1.0 && e.fract() == 0.0 && (e as usize) <= neq {
                    Ok(e as usize - 1)
                } else {
                    Err(Error::msg(format!("pdeReduce: equation {e} does not exist (the model has {neq})")))
                }
            })
            .collect()
    };
    let mut ie = equations("InputEquations", ninputs)?.into_iter();
    let mut oe = equations("OutputEquations", noutputs)?.into_iter();
    let mut inputs = Vec::new();
    inputs.extend(value_in.into_iter().map(|s| Input::Value(s, ie.next().unwrap_or(0))));
    inputs.extend(flux_in.into_iter().map(|s| Input::Flux(s, ie.next().unwrap_or(0))));
    inputs.extend(source_in.into_iter().map(|s| Input::Source(s, ie.next().unwrap_or(0))));
    let mut outputs = Vec::new();
    outputs.extend(points.into_iter().map(|p| Output::Point(p, oe.next().unwrap_or(0))));
    outputs.extend(bound_out.into_iter().map(|s| Output::BoundaryMean(s, oe.next().unwrap_or(0))));
    outputs.extend(region_out.into_iter().map(|s| Output::RegionMean(s, oe.next().unwrap_or(0))));
    let modes = match o.get("Modes") {
        Some(v) => {
            let r = v.as_scalar()?;
            if !(r >= 1.0 && r.fract() == 0.0) {
                return Err(Error::msg("pdeReduce: Modes is a positive whole number"));
            }
            r as usize
        }
        None => 20,
    };
    let static_correction = o.get("StaticCorrection").is_none_or(|v| on(Some(v)));
    Ok(Spec { inputs, outputs, modes, static_correction })
}

fn scalar_of(c: &Coef) -> f64 {
    match c {
        Coef::Const(v) => v.iter().fold(0.0, |m: f64, x| m.max(x.abs())),
        Coef::Func(_) => 0.0,
    }
}

/// The discretization of a model, 2-D or 3-D.
enum Disc {
    Two { mesh: Mesh, ef: Vec<(usize, usize)> },
    Three { mesh: TetMesh, faces: usize },
}

impl Disc {
    fn assemble(&self, it: &mut Interpreter, coefs: &[CoefSet], bcs: &[Bc], n: usize) -> Result<fem::System> {
        match self {
            Disc::Two { mesh, ef } => fem::assemble(it, mesh, coefs, bcs, ef, None, 0.0, n),
            Disc::Three { mesh, faces } => fem::Disc::assemble(&fem3::Problem3 { mesh, n, coefs, bcs, faces: *faces }, it, None, 0.0),
        }
    }
    fn dirichlet(&self, it: &mut Interpreter, coefs: &[CoefSet], bcs: &[Bc], n: usize) -> Result<Vec<Option<f64>>> {
        match self {
            Disc::Two { mesh, ef } => fem::dirichlet(it, mesh, bcs, ef, None, 0.0, n),
            Disc::Three { mesh, faces } => fem::Disc::dirichlet(&fem3::Problem3 { mesh, n, coefs, bcs, faces: *faces }, it, None, 0.0),
        }
    }
    fn nodes(&self) -> usize {
        match self {
            Disc::Two { mesh, .. } => mesh.p.len(),
            Disc::Three { mesh, .. } => mesh.p.len(),
        }
    }
    /// The shortest boundary piece (2-D) or element edge (3-D): the h of the stiff Robin term.
    fn hmin(&self) -> f64 {
        match self {
            Disc::Two { mesh, .. } => mesh.segs.iter().map(|s| (mesh.p[s.a].0 - mesh.p[s.b].0).hypot(mesh.p[s.a].1 - mesh.p[s.b].1)).fold(f64::INFINITY, f64::min),
            Disc::Three { mesh, .. } => {
                let mut h = f64::INFINITY;
                for t in &mesh.t {
                    for (i, j) in [(0, 1), (0, 2), (0, 3), (1, 2), (1, 3), (2, 3)] {
                        let (a, b) = (mesh.p[t[i]], mesh.p[t[j]]);
                        h = h.min(((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt());
                    }
                }
                h
            }
        }
    }
    /// The basis functions at a point, as (node, weight).
    fn point_weights(&self, p: &[f64]) -> Result<Vec<(usize, f64)>> {
        let outside = || Error::msg(format!("pdeReduce: the output point {p:?} is outside the mesh"));
        match self {
            Disc::Two { mesh, .. } => {
                let (e, xi, eta) = Locator::new(mesh).find(p[0], p[1]).ok_or_else(outside)?;
                let (phi, _) = fem::basis(mesh.order, xi, eta);
                Ok(mesh.element(e).into_iter().zip(phi).collect())
            }
            Disc::Three { mesh, .. } => {
                let (e, l) = fem3::Locator3::new(mesh).find([p[0], p[1], p[2]]).ok_or_else(outside)?;
                let (phi, _) = fem3::basis(mesh.order(), l);
                Ok(mesh.element(e).into_iter().zip(phi).collect())
            }
        }
    }
}

/// The reduced system of a model (see the module's description).
pub fn reduce_model(it: &mut Interpreter, m: &PdeModel, spec: &Spec) -> Result<Reduced> {
    let (disc, coefs, bcs, neq) = {
        let d = m.0.borrow();
        if d.coefs.is_empty() {
            return Err(Error::msg("the model has no coefficients yet"));
        }
        let disc = if d.solid.is_some() {
            let mesh = d.tets.clone().ok_or_else(|| Error::msg("the model has no mesh yet").hint("generateMesh(model)"))?;
            Disc::Three { mesh, faces: d.solid.as_ref().map_or(0, |s| s.faces()) }
        } else {
            let g = d.geom.clone().ok_or_else(|| Error::msg("the model has no geometry yet"))?;
            let mesh = d.mesh.clone().ok_or_else(|| Error::msg("the model has no mesh yet").hint("generateMesh(model)"))?;
            Disc::Two { ef: edge_faces(&g), mesh }
        };
        (disc, d.coefs.clone(), d.bcs.clone(), d.neq())
    };
    let bword = if matches!(disc, Disc::Three { .. }) { "faces" } else { "edges" };
    if fem::has_func(&coefs, &bcs) {
        return Err(Error::msg("pdeReduce needs constant coefficients and boundary conditions (a linear, time-invariant model)"));
    }
    if coefs.iter().any(|s| !s.f.is_zero()) {
        return Err(Error::msg("pdeReduce: the model's own f must be 0").hint("make the source an input: \"SourceInputs\", ids"));
    }
    for b in &bcs {
        let own_load = match &b.kind {
            BcKind::Dirichlet { r, .. } => !r.is_zero(),
            BcKind::Neumann { g, .. } => !g.is_zero(),
        };
        if own_load {
            return Err(Error::msg(format!("pdeReduce: the model's own boundary condition on {bword} {:?} has a nonzero value", b.edges.iter().map(|x| x + 1).collect::<Vec<_>>())).hint("make it an input: \"ValueInputs\" or \"FluxInputs\""));
        }
    }
    let ninputs = spec.inputs.len();
    let noutputs = spec.outputs.len();
    if ninputs == 0 || noutputs == 0 {
        return Err(Error::msg("pdeReduce needs at least one input and one output").hint("\"FluxInputs\", 1, \"OutputPoints\", [0.5; 0.5]"));
    }
    if spec.modes == 0 {
        return Err(Error::msg("pdeReduce: Modes is a positive whole number"));
    }
    if spec.modes > MAX_STATES {
        return Err(Error::msg(format!("pdeReduce: {} modes is too many for the simulator (at most {MAX_STATES} states)", spec.modes)).hint("use fewer Modes"));
    }
    let in_eq = |i: &Input| match i {
        Input::Value(_, e) | Input::Flux(_, e) | Input::Source(_, e) => *e,
    };
    let out_eq = |o: &Output| match o {
        Output::Point(_, e) | Output::BoundaryMean(_, e) | Output::RegionMean(_, e) => *e,
    };
    if let Some(e) = spec.inputs.iter().map(in_eq).chain(spec.outputs.iter().map(out_eq)).find(|&e| e >= neq) {
        return Err(Error::msg(format!("pdeReduce: equation {} does not exist (the model has {neq})", e + 1)));
    }
    // the model without loads; a value input as a stiff Robin condition on its equation
    let zero_f: Vec<CoefSet> = coefs.iter().map(|s| CoefSet { f: Coef::zero(), ..s.clone() }).collect();
    let cmax = zero_f.iter().map(|s| scalar_of(&s.c)).fold(0.0, f64::max).max(1e-300);
    let q = 1e6 * cmax / disc.hmin().max(1e-300);
    // (the ids of the model's conditions are 0-based)
    let robin = |ids: &[usize], g: f64, q: f64, eq: usize| Bc { edges: ids.iter().map(|e| e - 1).collect(), kind: BcKind::Neumann { g: Coef::Const(vec![g]), q: Coef::Const(vec![q]) }, comps: Some(vec![eq]) };
    let mut base_bcs = bcs.clone();
    for inp in &spec.inputs {
        if let Input::Value(ids, eq) = inp {
            if let Some(b) = bcs.iter().find(|b| matches!(b.kind, BcKind::Dirichlet { .. }) && b.comps(neq).contains(eq) && b.edges.iter().any(|x| ids.contains(&(x + 1)))) {
                return Err(Error::msg(format!("pdeReduce: {bword} {:?} have a Dirichlet condition of the model and are a value input", b.edges.iter().map(|x| x + 1).collect::<Vec<_>>())));
            }
            base_bcs.push(robin(ids, 0.0, q, *eq));
        }
    }
    let sys = disc.assemble(it, &zero_f, &base_bcs, neq)?;
    let second = sys.m.is_some();
    let mass = match (&sys.m, &sys.d) {
        (Some(mm), _) => mm.clone(),
        (None, Some(d)) => d.clone(),
        (None, None) => return Err(Error::msg("pdeReduce needs a time-dependent model: d ≠ 0 (or m ≠ 0)")),
    };
    // a load vector: the model assembled with one load switched on
    let mut load = |bcs: Vec<Bc>, regions: Option<(&[usize], usize)>| -> Result<Vec<f64>> {
        let mut cs = zero_f.clone();
        if let Some((r, eq)) = regions {
            let mut s = zero_f[0].clone();
            s.faces = Some(r.to_vec());
            let mut f = vec![0.0; neq];
            f[eq] = 1.0;
            s.f = Coef::Const(f);
            cs.push(s);
        }
        Ok(disc.assemble(it, &cs, &bcs, neq)?.f)
    };
    let mut bfull: Vec<Vec<f64>> = Vec::new();
    for inp in &spec.inputs {
        bfull.push(match inp {
            Input::Value(ids, eq) => load(vec![robin(ids, q, 0.0, *eq)], None)?,
            Input::Flux(ids, eq) => load(vec![robin(ids, 1.0, 0.0, *eq)], None)?,
            Input::Source(ids, eq) => load(vec![], Some((ids, *eq)))?,
        });
    }
    // output rows over all unknowns (component-major)
    let np = disc.nodes();
    let dofs = np * neq;
    let mean_of = |w: Vec<f64>, eq: usize| -> Vec<f64> {
        let s: f64 = w[eq * np..(eq + 1) * np].iter().sum();
        let mut row = vec![0.0; dofs];
        for i in eq * np..(eq + 1) * np {
            row[i] = w[i] / s;
        }
        row
    };
    let mut cfull: Vec<Vec<f64>> = Vec::new();
    for out in &spec.outputs {
        cfull.push(match out {
            Output::Point(p, eq) => {
                let mut row = vec![0.0; dofs];
                for (nd, w) in disc.point_weights(p)? {
                    row[eq * np + nd] += w;
                }
                row
            }
            Output::BoundaryMean(ids, eq) => mean_of(load(vec![robin(ids, 1.0, 0.0, *eq)], None)?, *eq),
            Output::RegionMean(ids, eq) => mean_of(load(vec![], Some((ids, *eq)))?, *eq),
        });
    }
    // the free unknowns (the model's own Dirichlet values are 0)
    let dir = disc.dirichlet(it, &coefs, &bcs, neq)?;
    let split = fem::split(&dir);
    let zeros = vec![0.0; dofs];
    let (k, _) = fem::reduce(&sys.k, &split, &zeros);
    let (mm, _) = fem::reduce(&mass, &split, &zeros);
    let damp = if second { sys.d.as_ref().map(|d| fem::reduce(d, &split, &zeros).0) } else { None };
    let n = split.free.len();
    let restrict = |v: &[f64]| -> Vec<f64> { split.free.iter().map(|&i| v[i]).collect() };
    let b: Vec<Vec<f64>> = bfull.iter().map(|v| restrict(v)).collect();
    let c: Vec<Vec<f64>> = cfull.iter().map(|v| restrict(v)).collect();
    let r = spec.modes.min(n);
    let states = if second { 2 * r } else { r };
    if states > MAX_STATES {
        return Err(Error::msg(format!("pdeReduce: {states} states is too many for the simulator (at most {MAX_STATES})")).hint("use fewer Modes"));
    }
    let (lam, phi) = lowest_modes(&k, &mm, r)?;
    let tiny = lam.iter().fold(0.0, |m: f64, v| m.max(v.abs())) * 1e-12;
    // modal input and output matrices
    let dot = |x: &[f64], y: &[f64]| x.iter().zip(y).map(|(a, b)| a * b).sum::<f64>();
    let pb: Vec<Vec<f64>> = phi.iter().map(|ph| b.iter().map(|bj| dot(ph, bj)).collect()).collect(); // r × m
    let cp: Vec<Vec<f64>> = c.iter().map(|ci| phi.iter().map(|ph| dot(ci, ph)).collect()).collect(); // p × r
    // the static correction
    let mut dmat = vec![vec![0.0; ninputs]; noutputs];
    if spec.static_correction {
        if lam.iter().any(|&l| l.abs() <= tiny.max(1e-300)) {
            return Err(Error::msg("pdeReduce: the model has no steady state (no Dirichlet or Robin condition), so no static correction").hint("\"StaticCorrection\", false"));
        }
        let lu = k.to_faer().sp_lu().map_err(|_| Error::msg("pdeReduce: the stiffness matrix is singular"))?;
        let mut scale: f64 = 0.0;
        for (j, bj) in b.iter().enumerate() {
            let mut x = faer::Mat::<f64>::from_fn(n, 1, |i, _| bj[i]);
            lu.solve_in_place(x.as_mut());
            for (i, ci) in c.iter().enumerate() {
                let full: f64 = (0..n).map(|t| ci[t] * x[(t, 0)]).sum();
                let modal: f64 = (0..r).map(|t| cp[i][t] * pb[t][j] / lam[t]).sum();
                dmat[i][j] = full - modal;
                scale = scale.max(full.abs());
            }
        }
        for row in &mut dmat {
            for v in row.iter_mut() {
                if v.abs() <= 1e-12 * scale {
                    *v = 0.0;
                }
            }
        }
    }
    let (amat, bmat, cmat) = if !second {
        let mut am = Matrix::zeros(r, r);
        for (t, l) in lam.iter().enumerate() {
            am.set(t, t, -l);
        }
        (am, from_fn(r, ninputs, |t, j| pb[t][j]), from_fn(noutputs, r, |i, t| cp[i][t]))
    } else {
        // x'' + Ξ x' + Λ x = Φᵀ B w, states [x; x']
        let xi: Vec<Vec<f64>> = match &damp {
            Some(dd) => phi
                .iter()
                .map(|pa| {
                    let mut y = vec![0.0; n];
                    dd.mul_vec(pa, &mut y);
                    phi.iter().map(|pb| dot(pb, &y)).collect()
                })
                .collect(),
            None => vec![vec![0.0; r]; r],
        };
        let am = from_fn(2 * r, 2 * r, |i, j| {
            if i < r {
                if j == i + r { 1.0 } else { 0.0 }
            } else if j < r {
                if j == i - r { -lam[j] } else { 0.0 }
            } else {
                -xi[j - r][i - r]
            }
        });
        let bm = from_fn(2 * r, ninputs, |i, j| if i < r { 0.0 } else { pb[i - r][j] });
        let cm = from_fn(noutputs, 2 * r, |i, t| if t < r { cp[i][t] } else { 0.0 });
        (am, bm, cm)
    };
    Ok(Reduced { a: amat, b: bmat, c: cmat, d: from_fn(noutputs, ninputs, |i, j| dmat[i][j]) })
}

/// [`reduce_model`] for a model given as a value (`model = createpde()` and so on).
pub fn reduce_value(it: &mut Interpreter, model: &Value, spec: &Spec) -> Result<Reduced> {
    let m = model_of(Some(model), "pdeReduce")?;
    reduce_model(it, &m, spec)
}

/// A model written in a model file itself (for the simulator's `pde2d` block without `init`
/// code): a `decsg` geometry, a mesh size, constant coefficients and edges held at u = 0.
#[derive(Clone, Debug, PartialEq)]
pub struct Inline {
    /// decsg's geometry description: one shape per column ([1 xc yc r]' circle, [3 4 x1..x4 y1..y4]'
    /// rectangle, …)
    pub geometry: Matrix,
    /// a set formula over the shapes, named S1, S2, … in column order (None: all shapes, as decsg(gd))
    pub formula: Option<String>,
    /// the largest element size (None: generateMesh's default)
    pub hmax: Option<f64>,
    pub m: f64,
    pub d: f64,
    pub c: f64,
    pub a: f64,
    /// edges (1-based) held at u = 0
    pub fixed: Vec<usize>,
}

/// The model of an [`Inline`] description, as `createpde`, `geometryFromEdges(model, decsg(…))`,
/// `generateMesh`, `specifyCoefficients` (f = 0) and `applyBoundaryCondition` would make it; for
/// [`reduce_value`] and [`picture`].
pub fn inline_model(it: &mut Interpreter, spec: &Inline) -> Result<Value> {
    let text = |s: &str| Value::Char(s.to_string());
    let num = |x: f64| Value::Num(Matrix::scalar(x));
    let model = it.call_named("createpde", vec![], 1)?.remove(0);
    let mut dargs = vec![Value::Num(spec.geometry.clone())];
    if let Some(f) = &spec.formula {
        dargs.push(text(f));
    }
    let dl = it.call_named("decsg", dargs, 1)?.remove(0);
    it.call_named("geometryFromEdges", vec![model.clone(), dl], 0)?;
    let mut margs = vec![model.clone()];
    if let Some(h) = spec.hmax {
        margs.extend([text("Hmax"), num(h)]);
    }
    it.call_named("generateMesh", margs, 0)?;
    it.call_named("specifyCoefficients", vec![model.clone(), text("m"), num(spec.m), text("d"), num(spec.d), text("c"), num(spec.c), text("a"), num(spec.a), text("f"), num(0.0)], 0)?;
    if !spec.fixed.is_empty() {
        let edges = Matrix::row_vec(spec.fixed.iter().map(|&e| e as f64).collect());
        it.call_named("applyBoundaryCondition", vec![model.clone(), text("dirichlet"), text("Edge"), Value::Num(edges), text("u"), num(0.0)], 0)?;
    }
    Ok(model)
}

/// A small picture of a model for a block icon (SVG, 160×110): the mesh in faint lines, the
/// inputs coloured and numbered where they act (boundaries as thick lines, regions shaded), the
/// outputs as numbered dots (points) or dashed lines (boundary means). 3-D models are drawn in an
/// oblique view of their boundary. Lines and text use `currentColor`, so the picture follows the
/// page's colour; the input colours are fixed.
pub fn picture(model: &Value, spec: &Spec) -> Result<String> {
    const W: f64 = 160.0;
    const H: f64 = 110.0;
    const PAD: f64 = 10.0;
    const COLOURS: [&str; 6] = ["#e4572e", "#2e86de", "#17a589", "#f39c12", "#8e44ad", "#c0392b"];
    let m = model_of(Some(model), "pdeReduce")?;
    let d = m.0.borrow();
    // corner triangles (2-D) or boundary triangles (3-D) in the plane, with their face or cell
    // (regions: 2-D faces; boundaries: edges as segments or 3-D faces as triangles)
    let three = d.solid.is_some();
    let project = |q: [f64; 3]| -> (f64, f64) { if three { (q[0] + 0.45 * q[1], q[2] + 0.3 * q[1]) } else { (q[0], q[1]) } };
    let mut tris: Vec<([(f64, f64); 3], usize)> = Vec::new();
    let mut segs: Vec<([(f64, f64); 2], usize)> = Vec::new();
    if three {
        let mesh = d.tets.as_ref().ok_or_else(|| Error::msg("the model has no mesh yet").hint("generateMesh(model)"))?;
        for (t, face) in &mesh.tri {
            tris.push((t.map(|v| project(mesh.p[v])), *face));
        }
    } else {
        let mesh = d.mesh.as_ref().ok_or_else(|| Error::msg("the model has no mesh yet").hint("generateMesh(model)"))?;
        for (k, t) in mesh.t.iter().enumerate() {
            tris.push((t.map(|v| mesh.p[v]), mesh.tface[k]));
        }
        for sg in &mesh.segs {
            segs.push(([mesh.p[sg.a], mesh.p[sg.b]], sg.edge + 1));
        }
    }
    let pts = tris.iter().flat_map(|(t, _)| t.iter().copied());
    let (mut lo, mut hi) = ((f64::INFINITY, f64::INFINITY), (f64::NEG_INFINITY, f64::NEG_INFINITY));
    for (x, y) in pts {
        lo = (lo.0.min(x), lo.1.min(y));
        hi = (hi.0.max(x), hi.1.max(y));
    }
    let sc = ((W - 2.0 * PAD) / (hi.0 - lo.0).max(1e-300)).min((H - 2.0 * PAD) / (hi.1 - lo.1).max(1e-300));
    let (ox, oy) = ((W - sc * (hi.0 - lo.0)) / 2.0, (H - sc * (hi.1 - lo.1)) / 2.0);
    let to = |(x, y): (f64, f64)| (ox + sc * (x - lo.0), H - oy - sc * (y - lo.1));
    let poly = |t: &[(f64, f64); 3]| t.iter().map(|&q| { let (x, y) = to(q); format!("{x:.1},{y:.1}") }).collect::<Vec<_>>().join(" ");
    let mut svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{W}" height="{H}" viewBox="0 0 {W} {H}">"#);
    // shaded inputs (regions in 2-D, faces in 3-D)
    for (k, inp) in spec.inputs.iter().enumerate() {
        let col = COLOURS[k % COLOURS.len()];
        let (ids, region) = match inp {
            Input::Source(ids, _) => (ids, true),
            Input::Value(ids, _) | Input::Flux(ids, _) => (ids, false),
        };
        if region != three {
            // 2-D sources shade faces; 3-D boundary inputs shade boundary faces
            for (t, _) in tris.iter().filter(|(_, f)| ids.contains(f)) {
                svg += &format!(r#"<polygon points="{}" fill="{col}" fill-opacity="0.35"/>"#, poly(t));
            }
        }
    }
    // the mesh
    let mut path = String::new();
    for (t, _) in &tris {
        let q = t.map(to);
        path += &format!("M{:.1} {:.1}L{:.1} {:.1}L{:.1} {:.1}Z", q[0].0, q[0].1, q[1].0, q[1].1, q[2].0, q[2].1);
    }
    svg += &format!(r#"<path d="{path}" fill="none" stroke="currentColor" stroke-opacity="0.25" stroke-width="0.5"/>"#);
    let label = |svg: &mut String, (x, y): (f64, f64), text: &str, col: &str| {
        let (x, y) = (x.clamp(6.0, W - 6.0), y.clamp(9.0, H - 3.0));
        *svg += &format!(r#"<text x="{x:.1}" y="{y:.1}" font-size="9" font-family="sans-serif" text-anchor="middle" fill="{col}" font-weight="600">{text}</text>"#);
    };
    let centre = |ts: Vec<&[(f64, f64); 3]>| -> Option<(f64, f64)> {
        if ts.is_empty() {
            return None;
        }
        let n = ts.len() as f64 * 3.0;
        Some(to((ts.iter().flat_map(|t| t.iter()).map(|q| q.0).sum::<f64>() / n, ts.iter().flat_map(|t| t.iter()).map(|q| q.1).sum::<f64>() / n)))
    };
    // boundary inputs in 2-D: thick coloured edges; labels for all inputs
    for (k, inp) in spec.inputs.iter().enumerate() {
        let col = COLOURS[k % COLOURS.len()];
        let at = match inp {
            Input::Value(ids, _) | Input::Flux(ids, _) if !three => {
                let mine: Vec<_> = segs.iter().filter(|(_, e)| ids.contains(e)).collect();
                for (s, _) in &mine {
                    let (a, b) = (to(s[0]), to(s[1]));
                    svg += &format!(r#"<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="{col}" stroke-width="2.5" stroke-linecap="round"/>"#, a.0, a.1, b.0, b.1);
                }
                mine.get(mine.len() / 2).map(|(s, _)| to(((s[0].0 + s[1].0) / 2.0, (s[0].1 + s[1].1) / 2.0)))
            }
            Input::Value(ids, _) | Input::Flux(ids, _) | Input::Source(ids, _) => centre(tris.iter().filter(|(_, f)| ids.contains(f)).map(|(t, _)| t).collect()),
        };
        if let Some(q) = at {
            label(&mut svg, (q.0, q.1 - 3.0), &format!("{}", k + 1), col);
        }
    }
    // outputs
    for (k, out) in spec.outputs.iter().enumerate() {
        let at = match out {
            Output::Point(p, _) => {
                let q = to(project([p[0], p[1], p.get(2).copied().unwrap_or(0.0)]));
                svg += &format!(r#"<circle cx="{:.1}" cy="{:.1}" r="2.5" fill="currentColor"/>"#, q.0, q.1);
                Some(q)
            }
            Output::BoundaryMean(ids, _) if !three => {
                let mine: Vec<_> = segs.iter().filter(|(_, e)| ids.contains(e)).collect();
                for (s, _) in &mine {
                    let (a, b) = (to(s[0]), to(s[1]));
                    svg += &format!(r#"<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="currentColor" stroke-width="1.2" stroke-dasharray="2 2"/>"#, a.0, a.1, b.0, b.1);
                }
                mine.get(mine.len() / 2).map(|(s, _)| to(((s[0].0 + s[1].0) / 2.0, (s[0].1 + s[1].1) / 2.0)))
            }
            Output::BoundaryMean(ids, _) | Output::RegionMean(ids, _) => centre(tris.iter().filter(|(_, f)| ids.contains(f)).map(|(t, _)| t).collect()),
        };
        if let Some(q) = at {
            label(&mut svg, (q.0 + 7.0, q.1 + 8.0), &format!("y{}", k + 1), "currentColor");
        }
    }
    svg += "</svg>";
    Ok(svg)
}

/// The r lowest eigenpairs of K φ = λ M φ (K, M symmetric, M positive definite), M-orthonormal.
fn lowest_modes(k: &SparseMatrix, m: &SparseMatrix, r: usize) -> Result<(Vec<f64>, Vec<Vec<f64>>)> {
    let n = k.rows;
    if n <= 400 {
        let (vals, v) = crate::sparse::geneig::dense_sym_gen(k.dense(), Some(m.dense()))?;
        let mut idx: Vec<usize> = (0..n).collect();
        idx.sort_by(|&a, &b| vals[a].total_cmp(&vals[b]));
        idx.truncate(r);
        return Ok((idx.iter().map(|&i| vals[i]).collect(), idx.iter().map(|&i| v.data[i * n..(i + 1) * n].to_vec()).collect()));
    }
    // shift-invert Lanczos about a shift just below 0 (K may be singular)
    let dk: f64 = (0..n).map(|i| k.get(i, i)).sum::<f64>();
    let dm: f64 = (0..n).map(|i| m.get(i, i)).sum::<f64>();
    let sigma = -1e-6 * dk / dm.max(1e-300);
    let shifted = k.add(m, 1.0, -sigma);
    let lu = shifted.to_faer().sp_lu().map_err(|_| Error::msg("pdeReduce: K − σM is singular"))?;
    let mut op = |x: &[f64]| -> Result<Vec<f64>> {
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
    let got = crate::sparse::geneig::lanczos(&mut pb, r, &crate::sparse::geneig::Settings { tol: 1e-10, maxit: 300, p: 0 })?;
    if got.len() < r {
        return Err(Error::msg("pdeReduce: the eigenvalue iteration did not converge").hint("use fewer Modes or a coarser mesh"));
    }
    let mut pairs: Vec<(f64, Vec<f64>)> = got.into_iter().map(|(t, v)| (sigma + 1.0 / t, v)).collect();
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
    Ok(pairs.into_iter().unzip())
}

fn from_fn(rows: usize, cols: usize, f: impl Fn(usize, usize) -> f64) -> Matrix {
    let mut m = Matrix::zeros(rows, cols);
    for j in 0..cols {
        for i in 0..rows {
            m.set(i, j, f(i, j));
        }
    }
    m
}
