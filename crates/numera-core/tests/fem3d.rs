//! 3-D finite elements: multicuboid, multicylinder and multisphere geometries, linear
//! tetrahedra, static/transient/eigenvalue problems, each against an exact solution.

use numera_core::Interpreter;

fn run(src: &str) -> Interpreter {
    let mut it = Interpreter::new();
    if let Err(e) = it.eval(src) {
        panic!("{src}\n{e}");
    }
    it
}
fn num(it: &Interpreter, n: &str) -> Vec<f64> {
    it.get_var(n).unwrap_or_else(|| panic!("no variable {n}")).to_matrix().unwrap().data
}
fn scalar(it: &Interpreter, n: &str) -> f64 {
    let v = num(it, n);
    assert_eq!(v.len(), 1, "{n} = {v:?}");
    v[0]
}

/// A linear u is reproduced exactly, with Dirichlet faces and a Neumann face (n·∇u = 3 on
/// the top); queries and gradients are exact too.
#[test]
fn linear_solution_in_a_block() {
    let it = run(r#"
        model = createpde();
        model.Geometry = multicuboid(2, 1, 1.5);
        generateMesh(model, "Hmax", 0.4, "GeometricOrder", "linear");
        ex = @(x, y, z) 1 + 2*x - y + 3*z;
        applyBoundaryCondition(model, "dirichlet", "Face", [1 3:6], "u", @(loc, st) ex(loc.x, loc.y, loc.z));
        applyBoundaryCondition(model, "neumann", "Face", 2, "g", 3);
        specifyCoefficients(model, "m", 0, "d", 0, "c", 1, "a", 0, "f", 0);
        r = solvepde(model);
        p = r.Mesh.Nodes;
        err = max(abs(r.NodalSolution - ex(p(1,:), p(2,:), p(3,:))'));
        uq = interpolateSolution(r, [0.3 -0.7], [0.1 0.2], [0.5 1.4]);
        eq = max(abs(uq - ex([0.3 -0.7], [0.1 0.2], [0.5 1.4])'));
        [gx, gy, gz] = evaluateGradient(r, 0.1, -0.2, 0.7);
        eg = abs(gx - 2) + abs(gy + 1) + abs(gz - 3) + max(abs(r.ZGradients - 3));
        out = interpolateSolution(r, 5, 0, 0);
        nf = model.Geometry.NumFaces; rows = size(r.Mesh.Nodes, 1); er = size(r.Mesh.Elements, 1);
    "#);
    for k in ["err", "eq", "eg"] {
        assert!(scalar(&it, k) < 1e-10, "{k} {}", scalar(&it, k));
    }
    assert!(scalar(&it, "out").is_nan());
    assert_eq!((scalar(&it, "nf"), scalar(&it, "rows"), scalar(&it, "er")), (6.0, 3.0, 4.0));
}

/// u = cos(πx) cos(πy) sin(πz) in the unit block (zero on all faces, f = 3π²u), with
/// second-order convergence at the nodes; a cylinder with u = (1 − r²)/4 and
/// insulated ends; a ball with u = (1 − r²)/6.
#[test]
fn poisson_in_block_cylinder_and_ball_converges() {
    let it = run(r#"
        e = zeros(3, 2);
        for k = 1:2
            h = 0.25 / k;
            model = createpde(); model.Geometry = multicuboid(1, 1, 1);
            generateMesh(model, "Hmax", h, "GeometricOrder", "linear");
            applyBoundaryCondition(model, "dirichlet", "Face", 1:6, "u", 0);
            specifyCoefficients(model, "m", 0, "d", 0, "c", 1, "a", 0, "f", @(loc, st) 3*pi^2*cos(pi*loc.x).*cos(pi*loc.y).*sin(pi*loc.z));
            r = solvepde(model); p = r.Mesh.Nodes;
            e(1, k) = max(abs(r.NodalSolution - (cos(pi*p(1,:)).*cos(pi*p(2,:)).*sin(pi*p(3,:)))'));

            model = createpde(); model.Geometry = multicylinder(1, 0.6);
            generateMesh(model, "Hmax", h*2, "GeometricOrder", "linear");
            applyBoundaryCondition(model, "dirichlet", "Face", 3, "u", 0);
            specifyCoefficients(model, "m", 0, "d", 0, "c", 1, "a", 0, "f", 1);
            r = solvepde(model); p = r.Mesh.Nodes;
            e(2, k) = max(abs(r.NodalSolution - ((1 - p(1,:).^2 - p(2,:).^2)/4)'));

            model = createpde(); model.Geometry = multisphere(1);
            generateMesh(model, "Hmax", h*2, "GeometricOrder", "linear");
            applyBoundaryCondition(model, "dirichlet", "Face", 1, "u", 0);
            specifyCoefficients(model, "m", 0, "d", 0, "c", 1, "a", 0, "f", 1);
            r = solvepde(model); p = r.Mesh.Nodes;
            e(3, k) = max(abs(r.NodalSolution - ((1 - sum(p.^2, 1))/6)'));
        end
        rates = log2(e(:, 1) ./ e(:, 2));
    "#);
    let e = num(&it, "e");
    let rates = num(&it, "rates");
    // e is 3×2, column-major
    assert!(e[3] < 0.03 && e[4] < 0.004 && e[5] < 0.012, "errors {e:?}");
    // the block is at second order already; the faceted curved boundaries approach it
    // (1.6 one level finer) and are still above 1.3 on these coarse meshes
    assert!(rates[0] > 1.8, "{rates:?}");
    assert!(rates[1] > 1.3 && rates[2] > 1.3, "{rates:?}");
}

/// u' = Δu in the unit block from cos(πx) cos(πy) sin(πz): u = e^(−3π²t)·u0.
#[test]
fn heat_equation_in_a_block() {
    let it = run(r#"
        model = createpde(); model.Geometry = multicuboid(1, 1, 1);
        generateMesh(model, "Hmax", 0.125, "GeometricOrder", "linear");
        applyBoundaryCondition(model, "dirichlet", "Face", 1:6, "u", 0);
        specifyCoefficients(model, "m", 0, "d", 1, "c", 1, "a", 0, "f", 0);
        setInitialConditions(model, @(loc) cos(pi*loc.x).*cos(pi*loc.y).*sin(pi*loc.z));
        T = 0.03; r = solvepde(model, [0 T/2 T]);
        uc = interpolateSolution(r, 0, 0, 0.5, 3);
        rel = abs(uc - exp(-3*pi^2*T)) / exp(-3*pi^2*T);
        sz = size(r.NodalSolution);
    "#);
    // P1 on h = 1/8 puts the first eigenvalue 4% high (see below), so the decay e^(−λT)
    // is a few per cent fast
    assert!(scalar(&it, "rel") < 0.08, "{}", scalar(&it, "rel"));
    assert_eq!(num(&it, "sz")[1], 3.0);
}

/// −Δu = λu in the unit block with u = 0 on the faces: λ = π²(j² + k² + l²).
#[test]
fn eigenvalues_of_the_cube() {
    let it = run(r#"
        model = createpde(); model.Geometry = multicuboid(1, 1, 1);
        generateMesh(model, "Hmax", 0.1, "GeometricOrder", "linear");
        applyBoundaryCondition(model, "dirichlet", "Face", 1:6, "u", 0);
        specifyCoefficients(model, "m", 0, "d", 1, "c", 1, "a", 0, "f", 0);
        r = solvepdeeig(model, [0 70]);
        lam = r.Eigenvalues' / pi^2;
        sz = size(r.Eigenvectors);
    "#);
    let lam = num(&it, "lam");
    let want = [3.0, 6.0, 6.0, 6.0];
    assert_eq!(lam.len(), 4, "{lam:?}");
    for (a, b) in lam.iter().zip(want) {
        // P1 eigenvalues lie above the exact ones, O(h²) off
        assert!(*a > b && *a < 1.12 * b, "{lam:?}");
    }
}

#[test]
fn errors_and_display() {
    let mut it = Interpreter::new();
    it.eval("model = createpde(); model.Geometry = multisphere(2); g = multicuboid(1, 2, 3);").unwrap();
    let shown = it.get_var("model").unwrap().display("model");
    assert!(shown.contains("3-D sphere"), "{shown}");
    for (code, want) in [
        ("generateMesh(model, \"GeometricOrder\", \"quadratic\")", "linear tetrahedra"),
        ("applyBoundaryCondition(model, \"dirichlet\", \"Edge\", 1, \"u\", 0)", "faces"),
        ("applyBoundaryCondition(model, \"dirichlet\", \"Face\", 2, \"u\", 0)", "face 2"),
        ("multicuboid(1, -2, 3)", "positive"),
        ("m2 = createpde(); m2.Geometry = 5", "3-D geometry"),
    ] {
        let e = it.eval(code).unwrap_err().to_string();
        assert!(e.contains(want), "{code}: {e}");
    }
    it.eval("generateMesh(model, \"Hmax\", 1); nf = g.NumFaces;").unwrap();
    assert_eq!(it.get_var("nf").unwrap().to_matrix().unwrap().data, vec![6.0]);
}
