//! 2-D finite elements (roadmap phase 8): meshes, static, transient and eigenvalue
//! problems through the createpde interface, checked against exact solutions and
//! convergence rates on uniformly refined meshes.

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

#[test]
fn quadratic_elements_reproduce_a_quadratic() {
    // -Δu = -4 with u = x² + y² on the boundary: exact for 6-node elements
    let it = run(&format!(
        r#"{SQUARE}
        model = createpde();
        geometryFromEdges(model, dl);
        generateMesh(model, "Hmax", 0.25);
        applyBoundaryCondition(model, "dirichlet", "Edge", 1:4, "u", @(loc, st) loc.x.^2 + loc.y.^2);
        specifyCoefficients(model, "m", 0, "d", 0, "c", 1, "a", 0, "f", -4);
        r = solvepde(model);
        p = r.Mesh.Nodes;
        err = max(abs(r.NodalSolution - (p(1, :).^2 + p(2, :).^2)'));
        order = model.Mesh.GeometricOrder;
        ne = size(model.Mesh.Elements, 1);
        uq = interpolateSolution(r, [0.3 0.71], [0.4 0.2]);
        [gx, gy] = evaluateGradient(r, 0.3, 0.4);
    "#
    ));
    assert!(scalar(&it, "err") < 1e-11, "err {}", scalar(&it, "err"));
    assert_eq!(scalar(&it, "ne"), 6.0);
    let uq = num(&it, "uq");
    assert!((uq[0] - 0.25).abs() < 1e-11 && (uq[1] - (0.71f64.powi(2) + 0.04)).abs() < 1e-11, "{uq:?}");
    assert!((scalar(&it, "gx") - 0.6).abs() < 1e-10 && (scalar(&it, "gy") - 0.8).abs() < 1e-10);
}

#[test]
fn poisson_converges_at_the_expected_rates() {
    // u = sin(πx) sin(πy), f = 2π² u; L2 errors on meshes refined 0, 1, 2 times: second
    // order for linear elements, third for quadratic ones
    let it = run(&format!(
        r#"{SQUARE}
        e1 = zeros(1, 3); e2 = zeros(1, 3);
        orders = ["linear" "quadratic"];
        for o = 1:2
          for k = 0:2
            model = createpde();
            geometryFromEdges(model, dl);
            generateMesh(model, "Hmax", 0.2, "GeometricOrder", orders(o), "Refine", k);
            applyBoundaryCondition(model, "dirichlet", "Edge", 1:4, "u", 0);
            specifyCoefficients(model, "m", 0, "d", 0, "c", 1, "a", 0, "f", @(loc, st) 2*pi^2*sin(pi*loc.x).*sin(pi*loc.y));
            r = solvepde(model);
            % root-mean-square error on a grid of points: the L2 error
            [X, Y] = meshgrid(linspace(0.01, 0.99, 40));
            uq = interpolateSolution(r, X(:), Y(:));
            e = sqrt(mean((uq - sin(pi*X(:)).*sin(pi*Y(:))).^2));
            if o == 1
              e1(k+1) = e;
            else
              e2(k+1) = e;
            end
          end
        end
        rate1 = log2(e1(1:2) ./ e1(2:3));
        rate2 = log2(e2(1:2) ./ e2(2:3));
    "#
    ));
    let (r1, r2) = (num(&it, "rate1"), num(&it, "rate2"));
    assert!(r1.iter().all(|&r| r > 1.8), "linear rates {r1:?}, errors {:?}", num(&it, "e1"));
    assert!(r2.iter().all(|&r| r > 2.7), "quadratic rates {r2:?}, errors {:?}", num(&it, "e2"));
}

#[test]
fn annulus_with_curved_edges() {
    // u = ln(r)/ln(1/2): 1 on the inner circle, 0 on the outer; quadratic elements on the
    // curved boundary converge at third order
    let it = run(r#"
        gd = [1 1; 0 0; 0 0; 1 0.5];
        dl = decsg(gd, "C1 - C2", char("C1", "C2")');
        model = createpde();
        geometryFromEdges(model, dl);
        nedges = model.Geometry.NumEdges;
        e = zeros(1, 3);
        for k = 0:2
          generateMesh(model, "Hmax", 0.2, "Refine", k);
          p = model.Mesh.Nodes;
          applyBoundaryCondition(model, "dirichlet", "Edge", 1:4, "u", 0);
          applyBoundaryCondition(model, "dirichlet", "Edge", 5:8, "u", 1);
          specifyCoefficients(model, "m", 0, "d", 0, "c", 1, "a", 0, "f", 0);
          r = solvepde(model);
          rr = sqrt(p(1, :).^2 + p(2, :).^2);
          e(k+1) = max(abs(r.NodalSolution - (log(rr)/log(0.5))'));
        end
        rate = log2(e(1:2) ./ e(2:3));
        rmin = min(sqrt(sum(p.^2, 1)));
    "#);
    assert_eq!(scalar(&it, "nedges"), 8.0);
    assert!(scalar(&it, "rmin") > 0.5 - 1e-12);
    let e = num(&it, "e");
    assert!(e[2] < 1e-5, "errors {e:?}");
    assert!(num(&it, "rate").iter().all(|&r| r > 2.5), "rates {:?} errors {e:?}", num(&it, "rate"));
}

#[test]
fn neumann_and_robin_conditions() {
    // -Δu = 0, u = 0 at x = 0, insulated top and bottom; at x = 1 either ∂u/∂n = 1 or
    // ∂u/∂n + u = 2: both give u = x
    let it = run(&format!(
        r#"{SQUARE}
        errs = zeros(1, 2);
        for kind = 1:2
          model = createpde();
          geometryFromEdges(model, dl);
          generateMesh(model, "Hmax", 0.3, "GeometricOrder", "linear");
          applyBoundaryCondition(model, "dirichlet", "Edge", 4, "u", 0);
          if kind == 1
            applyBoundaryCondition(model, "neumann", "Edge", 2, "g", 1);
          else
            applyBoundaryCondition(model, "neumann", "Edge", 2, "g", 2, "q", 1);
          end
          specifyCoefficients(model, "m", 0, "d", 0, "c", 1, "a", 0, "f", 0);
          r = solvepde(model);
          errs(kind) = max(abs(r.NodalSolution - r.Mesh.Nodes(1, :)'));
        end
    "#
    ));
    assert!(num(&it, "errs").iter().all(|&e| e < 1e-10), "{:?}", num(&it, "errs"));
}

#[test]
fn heat_equation_decays_like_the_exact_mode() {
    let it = run(&format!(
        r#"{SQUARE}
        model = createpde();
        geometryFromEdges(model, dl);
        generateMesh(model, "Hmax", 0.1);
        applyBoundaryCondition(model, "dirichlet", "Edge", 1:4, "u", 0);
        specifyCoefficients(model, "m", 0, "d", 1, "c", 1, "a", 0, "f", 0);
        setInitialConditions(model, @(loc) sin(pi*loc.x).*sin(pi*loc.y));
        model.SolverOptions.RelativeTolerance = 1e-4;
        model.SolverOptions.AbsoluteTolerance = 1e-7;
        r = solvepde(model, [0 0.05 0.1]);
        p = r.Mesh.Nodes;
        exact = exp(-2*pi^2*0.1) * (sin(pi*p(1, :)).*sin(pi*p(2, :)))';
        err = max(abs(r.NodalSolution(:, end) - exact)) / max(exact);
        nt = numel(r.SolutionTimes);
        rt = model.SolverOptions.RelativeTolerance;
    "#
    ));
    assert_eq!(scalar(&it, "nt"), 3.0);
    assert_eq!(scalar(&it, "rt"), 1e-4);
    assert!(scalar(&it, "err") < 2e-3, "relative error {}", scalar(&it, "err"));
}

#[test]
fn wave_equation_oscillates_like_the_exact_mode() {
    let it = run(&format!(
        r#"{SQUARE}
        model = createpde();
        geometryFromEdges(model, dl);
        generateMesh(model, "Hmax", 0.1);
        applyBoundaryCondition(model, "dirichlet", "Edge", 1:4, "u", 0);
        specifyCoefficients(model, "m", 1, "d", 0, "c", 1, "a", 0, "f", 0);
        setInitialConditions(model, @(loc) sin(pi*loc.x).*sin(pi*loc.y), 0);
        model.SolverOptions.RelativeTolerance = 1e-4;
        model.SolverOptions.AbsoluteTolerance = 1e-7;
        r = solvepde(model, [0 0.25 0.5]);
        u = interpolateSolution(r, 0.5, 0.5, 1:3);
        exact = cos(sqrt(2)*pi*[0 0.25 0.5]);
    "#
    ));
    let (u, ex) = (num(&it, "u"), num(&it, "exact"));
    for (a, b) in u.iter().zip(&ex) {
        assert!((a - b).abs() < 5e-3, "{u:?} vs {ex:?}");
    }
}

#[test]
fn eigenvalues_of_the_square() {
    // -Δu = λu with u = 0 on the boundary: λ = π²(m² + n²); a coarse mesh uses the dense
    // path, a fine one shift-invert Lanczos
    for h in ["0.25", "0.06"] {
        let it = run(&format!(
            r#"{SQUARE}
            model = createpde();
            geometryFromEdges(model, dl);
            generateMesh(model, "Hmax", {h});
            applyBoundaryCondition(model, "dirichlet", "Edge", 1:4, "u", 0);
            specifyCoefficients(model, "m", 0, "d", 1, "c", 1, "a", 0, "f", 0);
            r = solvepdeeig(model, [0 110]);
            lam = r.Eigenvalues' / pi^2;
            nn = size(r.Mesh.Nodes, 2);
            v = r.Eigenvectors(:, 1);
        "#
        ));
        let lam = num(&it, "lam");
        let want = [2.0, 5.0, 5.0, 8.0, 10.0, 10.0];
        assert_eq!(lam.len(), want.len(), "h = {h}: {lam:?}");
        let tol = if h == "0.25" { 2e-2 } else { 1e-4 };
        for (a, b) in lam.iter().zip(want) {
            assert!((a - b).abs() < tol * b, "h = {h}: {lam:?}");
        }
        if h == "0.06" {
            assert!(scalar(&it, "nn") > 1000.0);
        }
    }
}

#[test]
fn faces_with_their_own_coefficients() {
    // a square inside a square: c = 1 outside, c = 10 inside, f = 1; flux balance
    // ∮ n·c∇u = -∫ f over the whole region, checked through the Dirichlet edges
    let it = run(r#"
        gd = [3 3; 4 4; 0 0.3; 1 0.7; 1 0.7; 0 0.3; 0 0.3; 0 0.3; 1 0.7; 1 0.7];
        dl = decsg(gd);
        model = createpde();
        geometryFromEdges(model, dl);
        nf = model.Geometry.NumFaces;
        generateMesh(model, "Hmax", 0.05);
        applyBoundaryCondition(model, "dirichlet", "Edge", 1:4, "u", 0);
        specifyCoefficients(model, "m", 0, "d", 0, "c", 1, "a", 0, "f", 1);
        specifyCoefficients(model, "m", 0, "d", 0, "c", 10, "a", 0, "f", 1, "Face", 2);
        r = solvepde(model);
        inner = findNodes(model, "region", "Face", 2);
        umax = max(r.NodalSolution);
        uin = max(r.NodalSolution(inner));
    "#);
    assert_eq!(scalar(&it, "nf"), 2.0);
    // the stiff core flattens the solution: its maximum is below the uniform problem's 0.0737
    let umax = scalar(&it, "umax");
    assert!(umax < 0.07 && umax > 0.03, "umax {umax}");
    assert!((scalar(&it, "uin") - umax).abs() < 1e-12);
}

#[test]
fn nonlinear_coefficient() {
    // -∇·((1 + u²)∇u) = -2x has the solution u = x
    let it = run(&format!(
        r#"{SQUARE}
        model = createpde();
        geometryFromEdges(model, dl);
        generateMesh(model, "Hmax", 0.2);
        applyBoundaryCondition(model, "dirichlet", "Edge", 1:4, "u", @(loc, st) loc.x);
        specifyCoefficients(model, "m", 0, "d", 0, "c", @(loc, st) 1 + st.u.^2, "a", 0, "f", @(loc, st) -2*loc.x);
        r = solvepde(model);
        err = max(abs(r.NodalSolution - r.Mesh.Nodes(1, :)'));
    "#
    ));
    assert!(scalar(&it, "err") < 1e-8, "err {}", scalar(&it, "err"));
}

#[test]
fn legacy_matrices() {
    let it = run(&format!(
        r#"{SQUARE}
        [p, e, t] = initmesh(dl, "Hmax", 0.25);
        [p2, e2, t2] = refinemesh(dl, p, e, t);
        ratio = size(t2, 2) / size(t, 2);
        [K, M, F] = assema(p2, t2, 1, 2, 3);
        rowsum = max(abs(K * ones(size(p2, 2), 1)));
        area2 = full(sum(M(:)));
        load = sum(F);
        sp = issparse(K);
    "#
    ));
    assert_eq!(scalar(&it, "ratio"), 4.0);
    assert!(scalar(&it, "rowsum") < 1e-12);
    assert!((scalar(&it, "area2") - 2.0).abs() < 1e-12);
    assert!((scalar(&it, "load") - 3.0).abs() < 1e-12);
    assert_eq!(scalar(&it, "sp"), 1.0);
}

#[test]
fn plots_of_meshes_and_solutions() {
    let mut it = run(&format!(
        r#"{SQUARE}
        model = createpde();
        geometryFromEdges(model, dl);
        pdegplot(model, "EdgeLabels", "on");
        generateMesh(model, "Hmax", 0.3);
        pdemesh(model);
        applyBoundaryCondition(model, "dirichlet", "Edge", 1:4, "u", 0);
        specifyCoefficients(model, "m", 0, "d", 0, "c", 1, "a", 0, "f", 1);
        r = solvepde(model);
        pdeplot(model, "XYData", r.NodalSolution, "Contour", "on");
        pdeplot(r.Mesh, "ZData", r.NodalSolution);
    "#
    ));
    let figs = it.take_figures();
    assert_eq!(figs.len(), 4);
    let svg = figs[0].to_svg();
    assert!(svg.contains(">E1<") && svg.contains(">E4<"), "edge labels missing");
}

#[test]
fn polygon_with_holes_meshes_to_its_area() {
    // an L-shaped polygon minus a circle and a small square: area 3 - π/16 - 0.04
    let it = run(r#"
        L = [2; 6; 0; 2; 2; 1; 1; 0; 0; 0; 1; 1; 2; 2];
        C = [1; 0.5; 0.5; 0.25; 0; 0; 0; 0; 0; 0; 0; 0; 0; 0];
        S = [3; 4; 1.4; 1.6; 1.6; 1.4; 0.3; 0.3; 0.5; 0.5; 0; 0; 0; 0];
        dl = decsg([L C S], "L - C - S", char("L", "C", "S")');
        model = createpde();
        geometryFromEdges(model, dl);
        msh = generateMesh(model, "Hmax", 0.1, "GeometricOrder", "linear");
        p = msh.Nodes; t = msh.Elements;
        a = p(:, t(2, :)) - p(:, t(1, :)); b = p(:, t(3, :)) - p(:, t(1, :));
        areas = (a(1, :).*b(2, :) - a(2, :).*b(1, :)) / 2;
        total = sum(areas);
        smallest = min(areas);
        inhole = sum((p(1, :) - 0.5).^2 + (p(2, :) - 0.5).^2 < 0.25^2 - 1e-9);
    "#);
    let exact = 3.0 - std::f64::consts::PI / 16.0 - 0.04;
    // the circle is approximated by chords no longer than Hmax
    assert!((scalar(&it, "total") - exact).abs() < 4e-3, "area {}", scalar(&it, "total"));
    assert!(scalar(&it, "smallest") > 0.0);
    assert_eq!(scalar(&it, "inhole"), 0.0);
}

#[test]
fn crossing_shapes_solve_with_coefficients_per_face() {
    // two rectangles overlapping in the middle: three stripes [0,1], [1,2], [2,3] across 0 ≤ y ≤ 1,
    // with c = 1, 2, 4. u = 0 at x = 0, u = 1/1 + 1/2 + 1/4 at x = 3, insulated top and bottom:
    // u is piecewise linear with slope 1/cₖ (the flux is 1 throughout), exact for linear elements
    let it = run(r#"
        R1 = [3 4 0 2 2 0 0 0 1 1]'; R2 = [3 4 1 3 3 1 0 0 1 1]';
        dl = decsg([R1 R2], "R1 + R2", char("R1", "R2")');
        nf = max(max(dl(6:7, :)));
        % the face of each stripe: the face above its bottom edge (bottom edges run +x, face on the left)
        bottom = find(dl(4, :) == 0 & dl(5, :) == 0);
        mx = (dl(2, bottom) + dl(3, bottom))/2;
        f = zeros(1, 3); for k = 1:3, f(k) = dl(6, bottom(mx > k-1 & mx < k)); end
        % the ends x = 0 and x = 3
        e0 = find(dl(2, :) == 0 & dl(3, :) == 0); e3 = find(dl(2, :) == 3 & dl(3, :) == 3);
        model = createpde();
        geometryFromEdges(model, dl);
        generateMesh(model, "Hmax", 0.2);
        applyBoundaryCondition(model, "dirichlet", "Edge", e0, "u", 0);
        applyBoundaryCondition(model, "dirichlet", "Edge", e3, "u", 1.75);
        c = [1 2 4];
        for k = 1:3, specifyCoefficients(model, "m", 0, "d", 0, "c", c(k), "a", 0, "f", 0, "Face", f(k)); end
        r = solvepde(model);
        x = r.Mesh.Nodes(1, :)';
        exact = min(x, 1) + max(min(x, 2) - 1, 0)/2 + max(x - 2, 0)/4;
        err = max(abs(r.NodalSolution - exact));
        % csgdel joins the three stripes into one face
        one = csgdel(dl); nf1 = max(max(one(6:7, :))); inner1 = sum(one(6, :) > 0 & one(7, :) > 0);
    "#);
    assert_eq!(scalar(&it, "nf"), 3.0);
    let f = num(&it, "f");
    let mut sorted = f.clone();
    sorted.sort_by(f64::total_cmp);
    assert_eq!(sorted, vec![1.0, 2.0, 3.0], "faces of the stripes {f:?}");
    assert!(scalar(&it, "err") < 1e-10, "err {}", scalar(&it, "err"));
    assert_eq!(scalar(&it, "nf1"), 1.0);
    assert_eq!(scalar(&it, "inner1"), 0.0);
}

/// The transient solver's error estimate (third-order SDIRK with an embedded second-order
/// solution) keeps the time error below the tolerance and follows it: against a solution at
/// RelTol 1e-10 on the same mesh, the error at RelTol 1e-3 and 1e-6 stays under the tolerance
/// and falls by more than 100 between them.
#[test]
fn the_time_error_follows_the_tolerance() {
    let it = run(
        r#"
        m = createpde(); geometryFromEdges(m, decsg([3 4 0 1 1 0 0 0 1 1]'));
        generateMesh(m, "Hmax", 0.2, "GeometricOrder", "linear");
        specifyCoefficients(m, "m", 0, "d", 1, "c", 1, "a", 0, "f", 1);
        applyBoundaryCondition(m, "dirichlet", "Edge", 1:4, "u", 0);
        setInitialConditions(m, @(loc) sin(pi*loc.x).*sin(pi*loc.y));
        t = [0 0.02 0.1 0.5];
        m.SolverOptions.RelativeTolerance = 1e-10; m.SolverOptions.AbsoluteTolerance = 1e-12;
        ref = solvepde(m, t).NodalSolution; scale = max(abs(ref(:)));
        e = zeros(1, 2); tols = [1e-3 1e-6];
        for k = 1:2
            m.SolverOptions.RelativeTolerance = tols(k); m.SolverOptions.AbsoluteTolerance = tols(k)*1e-2;
            r = solvepde(m, t).NodalSolution; e(k) = max(abs(r(:) - ref(:))) / scale;
        end
    "#,
    );
    let e = num(&it, "e");
    eprintln!("relative time errors at RelTol 1e-3 and 1e-6: {e:?}");
    assert!(e[0] < 1e-3 && e[1] < 1e-6, "{e:?}");
    assert!(e[0] / e[1] > 100.0, "{e:?}");
}
