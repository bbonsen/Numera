//! Systems of PDEs (createpde(N)) with finite elements: coefficient forms, coupled static,
//! transient and eigenvalue problems, EquationIndex and mixed boundary conditions, all
//! checked against exact solutions.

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

const SQUARE: &str = r#"
    gd = [3; 4; 0; 1; 1; 0; 0; 0; 1; 1];
    dl = decsg(gd, "R1", char("R1")');
"#;

/// u₁ = x² + y², u₂ = xy solve a system coupled through c; quadratic elements reproduce
/// them exactly with every form of c that describes the same coupling.
#[test]
fn coupled_c_forms_reproduce_a_quadratic_solution() {
    let it = run(&format!(
        r#"{SQUARE}
        ex = @(loc, st) [loc.x.^2 + loc.y.^2; loc.x.*loc.y];
        % (for N = 2 four values mean the 2N form, as in MATLAB: c11, c22 per equation)
        forms = {{[1; 1; 2; 2], [1; 0.5; 2], [1 0 0 1, 0.5 0 0 0.5, 0.5 0 0 0.5, 2 0 0 2]', [1 0 0 1, 0.5 0.3 0.3 0.5, 0.5 0.3 0.3 0.5, 2 0 0 2]'}};
        fs = {{[-4; 0], [-4; -2], [-4; -2], [-4.6; -2]}};
        errs = zeros(1, 4);
        for k = 1:4
            model = createpde(2);
            geometryFromEdges(model, dl);
            generateMesh(model, "Hmax", 0.3);
            applyBoundaryCondition(model, "dirichlet", "Edge", 1:4, "u", ex);
            specifyCoefficients(model, "m", 0, "d", 0, "c", forms{{k}}, "a", 0, "f", fs{{k}});
            r = solvepde(model);
            p = r.Mesh.Nodes;
            u = r.NodalSolution;
            errs(k) = max(max(abs(u - [p(1,:)'.^2 + p(2,:)'.^2, p(1,:)'.*p(2,:)'])));
        end
        sz = size(u); gsz = size(r.XGradients);
        uq = interpolateSolution(r, [0.3 0.6], [0.2 0.7], 2);
        uq12 = interpolateSolution(r, [0.3 0.6], [0.2 0.7], [1 2]);
        [gx, gy] = evaluateGradient(r, 0.4, 0.5, 1);
        ns = model.PDESystemSize;
    "#
    ));
    for e in num(&it, "errs") {
        assert!(e < 1e-10, "{:?}", num(&it, "errs"));
    }
    assert_eq!(num(&it, "sz")[1], 2.0);
    assert_eq!(num(&it, "gsz")[1], 2.0);
    let uq = num(&it, "uq");
    assert!((uq[0] - 0.06).abs() < 1e-10 && (uq[1] - 0.42).abs() < 1e-10, "{uq:?}");
    assert_eq!(num(&it, "uq12").len(), 4);
    assert!((scalar(&it, "gx") - 0.8).abs() < 1e-9 && (scalar(&it, "gy") - 1.0).abs() < 1e-9);
    assert_eq!(scalar(&it, "ns"), 2.0);
}

/// −Δu₁ + u₁ − u₂ = f₁, −Δu₂ − u₁ + 2u₂ = f₂ with u₁ = sin πx sin πy, u₂ = sin 2πx sin πy:
/// the error of quadratic elements falls like h³ (function f, symmetric a).
#[test]
fn coupled_reaction_converges_at_third_order() {
    let it = run(&format!(
        r#"{SQUARE}
        f = @(loc, st) [(2*pi^2 + 1)*sin(pi*loc.x).*sin(pi*loc.y) - sin(2*pi*loc.x).*sin(pi*loc.y);
                        (5*pi^2 + 2)*sin(2*pi*loc.x).*sin(pi*loc.y) - sin(pi*loc.x).*sin(pi*loc.y)];
        [X, Y] = meshgrid(linspace(0.01, 0.99, 30));
        e = zeros(1, 2);
        for k = 1:2
            model = createpde(2);
            geometryFromEdges(model, dl);
            generateMesh(model, "Hmax", 0.2, "Refine", k - 1);
            applyBoundaryCondition(model, "dirichlet", "Edge", 1:4, "u", [0; 0]);
            specifyCoefficients(model, "m", 0, "d", 0, "c", 1, "a", [1; -1; 2], "f", f);
            r = solvepde(model);
            u1 = interpolateSolution(r, X(:), Y(:), 1); u2 = interpolateSolution(r, X(:), Y(:), 2);
            e(k) = sqrt(mean((u1 - sin(pi*X(:)).*sin(pi*Y(:))).^2 + (u2 - sin(2*pi*X(:)).*sin(pi*Y(:))).^2));
        end
        rate = log2(e(1)/e(2));
    "#
    ));
    let e = num(&it, "e");
    assert!(e[1] < 5e-4 && scalar(&it, "rate") > 2.6, "{e:?} rate {}", scalar(&it, "rate"));
}

/// u' − Δu + a·u = 0 with a = [0 1; −1 0] rotates the mode sin πx sin πy:
/// u = e^(−2π²t)·(cos t, sin t)·φ.
#[test]
fn transient_system_rotates_and_decays() {
    let it = run(&format!(
        r#"{SQUARE}
        model = createpde(2);
        geometryFromEdges(model, dl);
        generateMesh(model, "Hmax", 0.1);
        applyBoundaryCondition(model, "dirichlet", "Edge", 1:4, "u", 0);
        specifyCoefficients(model, "m", 0, "d", 1, "c", 1, "a", [0; -1; 1; 0], "f", [0; 0]);
        setInitialConditions(model, @(loc) [sin(pi*loc.x).*sin(pi*loc.y); 0*loc.x]);
        model.SolverOptions.RelativeTolerance = 1e-5; model.SolverOptions.AbsoluteTolerance = 1e-8;
        T = 0.05; r = solvepde(model, [0 T/2 T]);
        sz = size(r.NodalSolution);
        uc = interpolateSolution(r, 0.5, 0.5, [1 2], 3);
        exact = exp(-2*pi^2*T)*[cos(T); sin(T)];
        err = max(abs(uc(:) - exact));
        u3 = interpolateSolution(r, [0.5 0.25], [0.5 0.25], [1 2], 1:3); s3 = size(u3);
        setInitialConditions(model, r);
    "#
    ));
    assert_eq!(num(&it, "sz"), vec![num(&it, "sz")[0], 2.0, 3.0]);
    assert!(scalar(&it, "err") < 2e-3 * 0.37, "{}", scalar(&it, "err"));
    assert_eq!(num(&it, "s3"), vec![2.0, 2.0, 3.0]);
}

/// EquationIndex and "mixed": u₁ = x² + y² fixed on every edge; u₂ = xy fixed except on
/// x = 1, where n·∇u₂ = y (a mixed condition there).
#[test]
fn equation_index_and_mixed_conditions() {
    let it = run(&format!(
        r#"{SQUARE}
        model = createpde(2);
        geometryFromEdges(model, dl);
        generateMesh(model, "Hmax", 0.3);
        E = model.Geometry.EdgeMatrix;
        right = find(E(1,:) == 1 & E(2,:) == 1); others = setdiff(1:4, right);
        applyBoundaryCondition(model, "dirichlet", "Edge", others, "u", @(loc, st) [loc.x.^2 + loc.y.^2; loc.x.*loc.y]);
        applyBoundaryCondition(model, "mixed", "Edge", right, "u", @(loc, st) 1 + loc.y.^2, "EquationIndex", 1, "g", @(loc, st) loc.y);
        specifyCoefficients(model, "m", 0, "d", 0, "c", 1, "a", 0, "f", [-4; 0]);
        r = solvepde(model);
        p = r.Mesh.Nodes;
        err = max(max(abs(r.NodalSolution - [p(1,:)'.^2 + p(2,:)'.^2, p(1,:)'.*p(2,:)'])));
        % the same with separate conditions per equation
        model2 = createpde(2);
        geometryFromEdges(model2, dl);
        generateMesh(model2, "Hmax", 0.3);
        applyBoundaryCondition(model2, "dirichlet", "Edge", 1:4, "u", @(loc, st) loc.x.^2 + loc.y.^2, "EquationIndex", 1);
        applyBoundaryCondition(model2, "dirichlet", "Edge", others, "u", @(loc, st) loc.x.*loc.y, "EquationIndex", 2);
        applyBoundaryCondition(model2, "neumann", "Edge", right, "g", @(loc, st) loc.y, "EquationIndex", 2);
        specifyCoefficients(model2, "m", 0, "d", 0, "c", 1, "a", 0, "f", [-4; 0]);
        r2 = solvepde(model2);
        err2 = max(max(abs(r2.NodalSolution - r.NodalSolution)));
    "#
    ));
    assert!(scalar(&it, "err") < 1e-10, "{}", scalar(&it, "err"));
    assert!(scalar(&it, "err2") < 1e-10, "{}", scalar(&it, "err2"));
}

/// Two uncoupled eigenproblems −Δu₁ = λu₁ and −2Δu₂ = λu₂ on the unit square: the
/// eigenvalues are π²(j² + k²) and 2π²(j² + k²) merged.
#[test]
fn system_eigenvalues() {
    let it = run(&format!(
        r#"{SQUARE}
        model = createpde(2);
        geometryFromEdges(model, dl);
        generateMesh(model, "Hmax", 0.08);
        applyBoundaryCondition(model, "dirichlet", "Edge", 1:4, "u", [0; 0]);
        specifyCoefficients(model, "m", 0, "d", 1, "c", [1; 2], "a", 0, "f", [0; 0]);
        r = solvepdeeig(model, [0 90]);
        lam = r.Eigenvalues' / pi^2;
        sz = size(r.Eigenvectors);
    "#
    ));
    let lam = num(&it, "lam");
    let want = [2.0, 4.0, 5.0, 5.0, 8.0];
    assert_eq!(lam.len(), want.len(), "{lam:?}");
    for (a, b) in lam.iter().zip(want) {
        assert!((a - b).abs() < 2e-3 * b, "{lam:?}");
    }
    let sz = num(&it, "sz");
    assert_eq!(&sz[1..], &[2.0, 5.0]);
}

#[test]
fn system_errors() {
    let mut it = Interpreter::new();
    it.eval(&format!("{SQUARE} model = createpde(2); geometryFromEdges(model, dl); generateMesh(model, \"Hmax\", 0.5);")).unwrap();
    for (code, want) in [
        ("specifyCoefficients(model, \"m\", 0, \"d\", 0, \"c\", [1 2 3 4 5], \"a\", 0, \"f\", [1; 1]); solvepde(model)", "c has 5 entries"),
        ("applyBoundaryCondition(model, \"dirichlet\", \"Edge\", 1, \"u\", 0, \"EquationIndex\", 3)", "EquationIndex 3"),
        ("applyBoundaryCondition(model, \"mixed\", \"Edge\", 1, \"u\", 0)", "EquationIndex"),
    ] {
        let e = it.eval(code).unwrap_err().to_string();
        assert!(e.contains(want), "{code}: {e}");
    }
}
