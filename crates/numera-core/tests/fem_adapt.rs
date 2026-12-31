//! Adaptive meshes (adaptmesh) on the L-shaped domain with its corner singularity, and
//! eigenvalues of m·u'' − ∇·(c∇u) = 0 (λ² m u) in solvepdeeig.

use numera_core::Interpreter;

fn run(src: &str) -> Interpreter {
    let mut it = Interpreter::new();
    if let Err(e) = it.eval(src) {
        panic!("{src}\n{e}");
    }
    it
}
fn num(it: &Interpreter, n: &str) -> Vec<f64> {
    it.get_var(n).unwrap_or_else(|| panic!("no variable {n}")).to_matrix().unwrap().data.into_vec()
}
fn scalar(it: &Interpreter, n: &str) -> f64 {
    let v = num(it, n);
    assert_eq!(v.len(), 1, "{n} = {v:?}");
    v[0]
}

/// Laplace's equation on the L-shape with u = r^(2/3) sin(2θ/3): the gradient is singular
/// at the reentrant corner. adaptmesh refines there and reaches a much smaller error than
/// uniform refinement with fewer nodes.
#[test]
fn adaptmesh_resolves_the_corner_singularity() {
    let it = run(r#"
        gd = [2; 6; -1; 0; 0; 1; 1; -1; -1; -1; 0; 0; 1; 1];
        dl = decsg(gd, "L", 'L');
        ex = @(x, y) hypot(x, y).^(2/3) .* sin(2/3*mod(atan2(y, x), 2*pi));
        model = createpde(); geometryFromEdges(model, dl);
        applyBoundaryCondition(model, "dirichlet", "Edge", 1:model.Geometry.NumEdges, "u", @(loc, st) ex(loc.x, loc.y));
        specifyCoefficients(model, "m", 0, "d", 0, "c", 1, "a", 0, "f", 0);
        generateMesh(model, "Hmax", 0.5, "GeometricOrder", "linear", "Refine", 3);
        ru = solvepde(model); pu = ru.Mesh.Nodes;
        eu = max(abs(ru.NodalSolution - ex(pu(1,:), pu(2,:))')); nu = size(pu, 2);
        generateMesh(model, "Hmax", 0.5, "GeometricOrder", "linear");
        r = adaptmesh(model, "Ngen", 15);
        p = r.Mesh.Nodes; ea = max(abs(r.NodalSolution - ex(p(1,:), p(2,:))')); na = size(p, 2);
        % the smallest triangles are at the corner
        t = r.Mesh.Elements; c = (p(:, t(1,:)) + p(:, t(2,:)) + p(:, t(3,:)))/3;
        ar = abs((p(1,t(2,:)) - p(1,t(1,:))).*(p(2,t(3,:)) - p(2,t(1,:))) - (p(1,t(3,:)) - p(1,t(1,:))).*(p(2,t(2,:)) - p(2,t(1,:))))/2;
        [~, k] = min(ar); dist = hypot(c(1,k), c(2,k));
        same = isequal(model.Mesh.Nodes, p); nind = numel(r.ErrorIndicator); nt = size(t, 2);
        % quadratic meshes stay quadratic; "pdeadgsc" and Maxt
        generateMesh(model, "Hmax", 0.5);
        r2 = adaptmesh(model, "Tripick", "pdeadgsc", "Maxt", 400);
        rows2 = size(r2.Mesh.Elements, 1); nt2 = size(r2.Mesh.Elements, 2);
        p2 = r2.Mesh.Nodes; e2 = max(abs(r2.NodalSolution - ex(p2(1,:), p2(2,:))'));
    "#);
    let (ea, eu) = (scalar(&it, "ea"), scalar(&it, "eu"));
    assert!(ea * 4.0 < eu && scalar(&it, "na") < scalar(&it, "nu"), "adaptive {ea} with {} nodes, uniform {eu} with {}", scalar(&it, "na"), scalar(&it, "nu"));
    assert!(scalar(&it, "dist") < 0.01, "{}", scalar(&it, "dist"));
    assert_eq!(scalar(&it, "same"), 1.0);
    assert_eq!(scalar(&it, "nind"), scalar(&it, "nt"));
    assert_eq!(scalar(&it, "rows2"), 6.0);
    assert!(scalar(&it, "nt2") < 1000.0 && scalar(&it, "e2") < 0.01, "{} {}", scalar(&it, "nt2"), scalar(&it, "e2"));
}

/// m·u'' = Δu on the unit square with u = 0 on the edges: natural frequencies
/// λ = π·√(j² + k²) from −Δu = λ²·u.
#[test]
fn eigenvalues_with_the_m_term() {
    let it = run(r#"
        gd = [3; 4; 0; 1; 1; 0; 0; 0; 1; 1];
        model = createpde(); geometryFromEdges(model, decsg(gd, "R1", char("R1")'));
        generateMesh(model, "Hmax", 0.08);
        applyBoundaryCondition(model, "dirichlet", "Edge", 1:4, "u", 0);
        specifyCoefficients(model, "m", 1, "d", 0, "c", 1, "a", 0, "f", 0);
        r = solvepdeeig(model, [-1 9]);
        lam = (r.Eigenvalues / pi)'.^2;
        specifyCoefficients(model, "m", 1, "d", 1, "c", 1, "a", 0, "f", 0);
        try, solvepdeeig(model, [0 10]); msg = ""; catch e, msg = e.message; end
        both = contains(msg, "not both");
    "#);
    let lam = num(&it, "lam");
    let want = [2.0, 5.0, 5.0, 8.0];
    assert_eq!(lam.len(), want.len(), "{lam:?}");
    for (a, b) in lam.iter().zip(want) {
        assert!((a - b).abs() < 1e-3 * b, "{lam:?}");
    }
    assert_eq!(scalar(&it, "both"), 1.0);
}

/// A nonlinear problem with the corner singularity: −∇·((1 + u²)∇u) = f on the L-shape with
/// u = r^(2/3) sin(2θ/3), so f = −2u|∇u|² = −(8/9)·sin(2θ/3) (bounded). adaptmesh carries
/// each solution to the refined mesh as the next initial guess.
#[test]
fn adaptmesh_on_a_nonlinear_problem() {
    let it = run(r#"
        gd = [2; 6; -1; 0; 0; 1; 1; -1; -1; -1; 0; 0; 1; 1];
        dl = decsg(gd, "L", 'L');
        th = @(x, y) mod(atan2(y, x), 2*pi);
        ex = @(x, y) hypot(x, y).^(2/3) .* sin(2/3*th(x, y));
        model = createpde(); geometryFromEdges(model, dl);
        applyBoundaryCondition(model, "dirichlet", "Edge", 1:model.Geometry.NumEdges, "u", @(loc, st) ex(loc.x, loc.y));
        specifyCoefficients(model, "m", 0, "d", 0, "c", @(loc, st) 1 + st.u.^2, "a", 0, "f", @(loc, st) -8/9*sin(2/3*th(loc.x, loc.y)));
        generateMesh(model, "Hmax", 0.5, "GeometricOrder", "linear", "Refine", 3);
        ru = solvepde(model); pu = ru.Mesh.Nodes;
        eu = max(abs(ru.NodalSolution - ex(pu(1,:), pu(2,:))')); nu = size(pu, 2);
        generateMesh(model, "Hmax", 0.5, "GeometricOrder", "linear");
        r = adaptmesh(model, "Ngen", 15, "Nonlin", "on", "Toln", 1e-9, "Init", 0.5);
        p = r.Mesh.Nodes; ea = max(abs(r.NodalSolution - ex(p(1,:), p(2,:))')); na = size(p, 2);
        generateMesh(model, "Hmax", 0.5);
        r2 = adaptmesh(model, "Ngen", 6);
        p2 = r2.Mesh.Nodes; e2 = max(abs(r2.NodalSolution - ex(p2(1,:), p2(2,:))'));
    "#);
    let (ea, eu) = (scalar(&it, "ea"), scalar(&it, "eu"));
    assert!(ea * 4.0 < eu && scalar(&it, "na") < scalar(&it, "nu"), "adaptive {ea} ({} nodes), uniform {eu} ({})", scalar(&it, "na"), scalar(&it, "nu"));
    assert!(scalar(&it, "e2") < 0.01, "{}", scalar(&it, "e2"));
}
