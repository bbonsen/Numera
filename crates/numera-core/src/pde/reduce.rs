//! `pdeReduce`: a linear, time-dependent 2-D model reduced to a small state-space system for
//! the simulator (its `state_space` block) and the control functions.
//!
//! The model d·u' − ∇·(c∇u) + a·u = f (or m·u'' + d·u' + … = …) with constant coefficients is
//! discretized as D·u' + K·u = B·w, w the inputs:
//!
//! - a source on faces (f = w there), a heat flux on edges (n·(c∇u) = w), and a value on edges
//!   (u = w). A value is imposed as a stiff Robin condition n·(c∇u) = q·(w − u), q = 10⁶·c/h, so
//!   that it is a load like the others (no derivative of w): the error is about 10⁻⁶ and the
//!   stiff boundary modes are cut off with the other high ones;
//! - the model's own Dirichlet conditions (u = 0) and Robin terms q stay; its own loads (f, g,
//!   Dirichlet values) must be 0 (make them inputs).
//!
//! Outputs are y = C·u: u at points, the mean of u over edges or over faces.
//!
//! Reduction: the r lowest modes K·φ = λ·D·φ (D-orthonormal), states the modal coordinates:
//! x' = −Λ·x + Φᵀ·B·w (diagonal A), y = C·Φ·x + Dₛ·w. The static correction Dₛ = C·(K⁻¹ − Φ·Λ⁻¹·Φᵀ)·B
//! makes the steady state exact; it is a direct feedthrough (entries below 10⁻¹² of the scale
//! are set to 0). With m ≠ 0 the states are x and x' (2r): x'' + Φᵀ·Dd·Φ·x' + Λ·x = Φᵀ·B·w.

use super::*;
use crate::control::Lti;
use crate::sparse::SparseMatrix;
use faer::linalg::solvers::Solve;

pub(super) fn register(it: &mut Interpreter) {
    it.register(
        "pdeReduce",
        "sys = pdeReduce(model, …) — a time-dependent linear 2-D model reduced to a state-space system (ss) of its lowest modes,\n  for the simulator's state_space block ([A, B, C, D] = ssdata(sys)) and the control functions. Inputs, in this order:\n  \"ValueInputs\", edges (u = w on them), \"FluxInputs\", edges (n·(c∇u) = w), \"SourceInputs\", faces (f = w there); give a cell\n  {e1, e2, …} for several inputs, each a set of edges or faces. Outputs, in this order: \"OutputPoints\", [x; y] (one per column),\n  \"OutputEdges\" and \"OutputFaces\" (the mean of u over each set). \"Modes\", r (20; at most 200 states), \"StaticCorrection\", true:\n  the steady state is then exact, through a direct feedthrough D (a feedback loop around it needs a unit delay or a\n  controller without feedthrough); false gives D = 0 except where a value input drives an output directly.\n  d u' − ∇·(c∇u) + a u = f gives r states (A diagonal); m ≠ 0 gives 2r (positions and velocities).\n  The coefficients must be constant and the model's own loads (f, g, Dirichlet values) 0.",
        |it, a, _| reduce(it, &a),
    );
}

/// The sets of edges or faces of an option: a vector is one set, a cell several.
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

fn scalar_of(c: &Coef) -> f64 {
    match c {
        Coef::Const(v) => v.iter().fold(0.0, |m: f64, x| m.max(x.abs())),
        Coef::Func(_) => 0.0,
    }
}

fn reduce(it: &mut Interpreter, a: &[Value]) -> Result<Vec<Value>> {
    let m = model_of(a.first(), "pdeReduce")?;
    let o = name_values(&a[1..], &["ValueInputs", "FluxInputs", "SourceInputs", "OutputPoints", "OutputEdges", "OutputFaces", "Modes", "StaticCorrection"])?;
    let (g, mesh, coefs, bcs, neq) = {
        let d = m.0.borrow();
        if d.solid.is_some() {
            return Err(Error::msg("pdeReduce works on 2-D models"));
        }
        let g = d.geom.clone().ok_or_else(|| Error::msg("the model has no geometry yet"))?;
        let mesh = d.mesh.clone().ok_or_else(|| Error::msg("the model has no mesh yet").hint("generateMesh(model)"))?;
        if d.coefs.is_empty() {
            return Err(Error::msg("the model has no coefficients yet"));
        }
        (g, mesh, d.coefs.clone(), d.bcs.clone(), d.neq())
    };
    if neq != 1 {
        return Err(Error::msg("pdeReduce: systems of equations are not supported yet (one equation)"));
    }
    if fem::has_func(&coefs, &bcs) {
        return Err(Error::msg("pdeReduce needs constant coefficients and boundary conditions (a linear, time-invariant model)"));
    }
    if coefs.iter().any(|s| !s.f.is_zero()) {
        return Err(Error::msg("pdeReduce: the model's own f must be 0").hint("make the source an input: \"SourceInputs\", faces"));
    }
    for b in &bcs {
        let own_load = match &b.kind {
            BcKind::Dirichlet { r, .. } => !r.is_zero(),
            BcKind::Neumann { g, .. } => !g.is_zero(),
        };
        if own_load {
            return Err(Error::msg(format!("pdeReduce: the model's own boundary condition on edges {:?} has a nonzero value", b.edges.iter().map(|x| x + 1).collect::<Vec<_>>())).hint("make it an input: \"ValueInputs\" or \"FluxInputs\""));
        }
    }
    let nedges = g.edges.len();
    let value_in = sets(o.get("ValueInputs"), "edge", nedges)?;
    let flux_in = sets(o.get("FluxInputs"), "edge", nedges)?;
    let source_in = sets(o.get("SourceInputs"), "face", g.faces)?;
    let edge_out = sets(o.get("OutputEdges"), "edge", nedges)?;
    let face_out = sets(o.get("OutputFaces"), "face", g.faces)?;
    let points: Vec<(f64, f64)> = match o.get("OutputPoints") {
        None => vec![],
        Some(v) => {
            let p = v.to_matrix()?;
            if p.rows != 2 {
                return Err(Error::msg("pdeReduce: OutputPoints is [x; y], one point per column"));
            }
            (0..p.cols).map(|j| (p.get(0, j), p.get(1, j))).collect()
        }
    };
    let ninputs = value_in.len() + flux_in.len() + source_in.len();
    let noutputs = points.len() + edge_out.len() + face_out.len();
    if ninputs == 0 || noutputs == 0 {
        return Err(Error::msg("pdeReduce needs at least one input and one output").hint("\"FluxInputs\", 1, \"OutputPoints\", [0.5; 0.5]"));
    }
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
    if modes > 200 {
        return Err(Error::msg(format!("pdeReduce: {modes} modes is too many for the simulator (at most 200 states)")).hint("use fewer Modes"));
    }
    let correction = o.get("StaticCorrection").is_none_or(|v| on(Some(v)));
    let ef = edge_faces(&g);
    // the model without loads; a value input as a stiff Robin condition
    let zero_f: Vec<CoefSet> = coefs.iter().map(|s| CoefSet { f: Coef::zero(), ..s.clone() }).collect();
    let cmax = zero_f.iter().map(|s| scalar_of(&s.c)).fold(0.0, f64::max).max(1e-300);
    let hmin = mesh.segs.iter().map(|s| (mesh.p[s.a].0 - mesh.p[s.b].0).hypot(mesh.p[s.a].1 - mesh.p[s.b].1)).fold(f64::INFINITY, f64::min);
    let q = 1e6 * cmax / hmin.max(1e-300);
    // (edges of the model's conditions are 0-based)
    let robin = |edges: &[usize], g: f64, q: f64| Bc { edges: edges.iter().map(|e| e - 1).collect(), kind: BcKind::Neumann { g: Coef::Const(vec![g]), q: Coef::Const(vec![q]) }, comps: None };
    let mut base_bcs = bcs.clone();
    for e in &value_in {
        if let Some(b) = bcs.iter().find(|b| matches!(b.kind, BcKind::Dirichlet { .. }) && b.edges.iter().any(|x| e.contains(&(x + 1)))) {
            return Err(Error::msg(format!("pdeReduce: edges {:?} have a Dirichlet condition of the model and are a value input", b.edges.iter().map(|x| x + 1).collect::<Vec<_>>())));
        }
        base_bcs.push(robin(e, 0.0, q));
    }
    let sys = fem::assemble(it, &mesh, &zero_f, &base_bcs, &ef, None, 0.0, 1)?;
    let second = sys.m.is_some();
    let mass = match (&sys.m, &sys.d) {
        (Some(mm), _) => mm.clone(),
        (None, Some(d)) => d.clone(),
        (None, None) => return Err(Error::msg("pdeReduce needs a time-dependent model: d ≠ 0 (or m ≠ 0)")),
    };
    // a load vector: the model's matrices assembled with one load switched on
    let mut load = |bcs: Vec<Bc>, faces: Option<&[usize]>| -> Result<Vec<f64>> {
        let mut cs: Vec<CoefSet> = zero_f.iter().map(|s| CoefSet { f: Coef::zero(), ..s.clone() }).collect();
        if let Some(f) = faces {
            let mut s = zero_f[0].clone();
            s.faces = Some(f.to_vec());
            s.f = Coef::Const(vec![1.0]);
            cs.push(s);
        }
        Ok(fem::assemble(it, &mesh, &cs, &bcs, &ef, None, 0.0, 1)?.f)
    };
    let mut bfull: Vec<Vec<f64>> = Vec::new();
    for e in &value_in {
        bfull.push(load(vec![robin(e, q, 0.0)], None)?);
    }
    for e in &flux_in {
        bfull.push(load(vec![robin(e, 1.0, 0.0)], None)?);
    }
    for f in &source_in {
        bfull.push(load(vec![], Some(f))?);
    }
    // output rows over all nodes
    let np = mesh.p.len();
    let mut cfull: Vec<Vec<f64>> = Vec::new();
    let loc = Locator::new(&mesh);
    for &(x, y) in &points {
        let (e, xi, eta) = loc.find(x, y).ok_or_else(|| Error::msg(format!("pdeReduce: the output point ({x}, {y}) is outside the mesh")))?;
        let (phi, _) = fem::basis(mesh.order, xi, eta);
        let mut row = vec![0.0; np];
        for (k, &nd) in mesh.element(e).iter().enumerate() {
            row[nd] += phi[k];
        }
        cfull.push(row);
    }
    let mean = |w: Vec<f64>| -> Vec<f64> {
        let s: f64 = w.iter().sum();
        w.iter().map(|v| v / s).collect()
    };
    for e in &edge_out {
        let w = load(vec![robin(e, 1.0, 0.0)], None)?;
        cfull.push(mean(w));
    }
    for f in &face_out {
        let w = load(vec![], Some(f))?;
        cfull.push(mean(w));
    }
    // the free unknowns (the model's own Dirichlet nodes are 0)
    let dir = fem::dirichlet(it, &mesh, &bcs, &ef, None, 0.0, 1)?;
    let split = fem::split(&dir);
    let zeros = vec![0.0; np];
    let (k, _) = fem::reduce(&sys.k, &split, &zeros);
    let (mm, _) = fem::reduce(&mass, &split, &zeros);
    let damp = if second { sys.d.as_ref().map(|d| fem::reduce(d, &split, &zeros).0) } else { None };
    let n = split.free.len();
    let restrict = |v: &[f64]| -> Vec<f64> { split.free.iter().map(|&i| v[i]).collect() };
    let b: Vec<Vec<f64>> = bfull.iter().map(|v| restrict(v)).collect();
    let c: Vec<Vec<f64>> = cfull.iter().map(|v| restrict(v)).collect();
    let r = modes.min(n);
    let states = if second { 2 * r } else { r };
    if states > 200 {
        return Err(Error::msg(format!("pdeReduce: {states} states is too many for the simulator (at most 200)")).hint("use fewer Modes"));
    }
    let (lam, phi) = lowest_modes(&k, &mm, r)?;
    let tiny = lam.iter().fold(0.0, |m: f64, v| m.max(v.abs())) * 1e-12;
    // modal input and output matrices
    let dot = |x: &[f64], y: &[f64]| x.iter().zip(y).map(|(a, b)| a * b).sum::<f64>();
    let pb: Vec<Vec<f64>> = phi.iter().map(|ph| b.iter().map(|bj| dot(ph, bj)).collect()).collect(); // r × m
    let cp: Vec<Vec<f64>> = c.iter().map(|ci| phi.iter().map(|ph| dot(ci, ph)).collect()).collect(); // p × r
    // the static correction
    let mut dmat = vec![vec![0.0; ninputs]; noutputs];
    if correction {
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
    let dm = from_fn(noutputs, ninputs, |i, j| dmat[i][j]);
    let sys = Lti::ss(amat, bmat, cmat, dm, 0.0)?;
    Ok(vec![Value::Sys(Rc::new(sys))])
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
