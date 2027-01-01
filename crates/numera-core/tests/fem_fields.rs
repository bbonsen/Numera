//! Structural and electrostatic problems set up with the general PDE form and `elasticityC`:
//! plane stress and strain, 3-D elasticity and electrostatics, each checked against a known
//! formula (uniaxial tension exactly, Kirsch's hole, torsion of a shaft, a coaxial cable).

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
fn close(a: f64, b: f64, rel: f64) -> bool {
    (a - b).abs() <= rel * b.abs()
}

/// A rectangle pulled in x by σ, held only against rigid motion: linear elements reproduce
/// the uniaxial solution exactly, including the lateral contraction — ν in plane stress,
/// ν(1 + ν) with (1 − ν²) along x in plane strain. This pins down elasticityC's block layout.
#[test]
fn uniaxial_tension_in_plane_stress_and_strain() {
    for (kind, ux_f, uy_f) in [("plane-stress", 1.0, -0.3), ("plane-strain", 1.0 - 0.09, -0.3 * 1.3)] {
        let it = run(&format!(
            r#"
            E = 70e9; nu = 0.3; s = 2e6;
            model = createpde(2); geometryFromEdges(model, decsg([3 4 0 2 2 0 0 0 1 1]'));
            generateMesh(model, "Hmax", 0.25, "GeometricOrder", "linear");
            specifyCoefficients(model, "m", 0, "d", 0, "c", elasticityC(E, nu, "{kind}"), "a", 0, "f", [0; 0]);
            applyBoundaryCondition(model, "dirichlet", "Edge", 4, "u", 0, "EquationIndex", 1);   % x = 0
            applyBoundaryCondition(model, "dirichlet", "Edge", 1, "u", 0, "EquationIndex", 2);   % y = 0
            applyBoundaryCondition(model, "neumann", "Edge", 2, "g", [s; 0]);                    % x = 2
            r = solvepde(model); p = model.Mesh.Nodes; U = r.NodalSolution;
            ex = max(abs(U(:, 1) - {ux_f}*s/E*p(1, :)')) / (2*s/E);
            ey = max(abs(U(:, 2) - ({uy_f})*s/E*p(2, :)')) / (2*s/E);
            "#
        ));
        let (ex, ey) = (scalar(&it, "ex"), scalar(&it, "ey"));
        assert!(ex < 1e-9 && ey < 1e-9, "{kind}: {ex} {ey}");
    }
}

/// Kirsch: a round hole in a plate under tension σ raises σ_xx at the side of the hole to
/// 3σ, and along the axis through it σ_xx = σ(1 + a²/(2y²) + 3a⁴/(2y⁴)). A quarter of a
/// plate 20 holes wide (Heywood's finite-width value is 3.03), quadratic elements.
#[test]
fn kirsch_hole_in_plane_stress() {
    let it = run(
        r#"
        L = 10; E = 200e9; nu = 0.3; sigma = 1e6;
        dl = decsg([3 4 0 L L 0 0 0 L L; 1 0 0 1 0 0 0 0 0 0]', "R1-C1", ["R1"; "C1"]');
        model = createpde(2); geometryFromEdges(model, dl);
        generateMesh(model, "Hmax", 0.5);
        specifyCoefficients(model, "m", 0, "d", 0, "c", elasticityC(E, nu, "plane-stress"), "a", 0, "f", [0; 0]);
        applyBoundaryCondition(model, "dirichlet", "Edge", find(dl(2, :) == 0 & dl(3, :) == 0), "u", 0, "EquationIndex", 1);
        applyBoundaryCondition(model, "dirichlet", "Edge", find(dl(4, :) == 0 & dl(5, :) == 0), "u", 0, "EquationIndex", 2);
        applyBoundaryCondition(model, "neumann", "Edge", find(dl(2, :) == L & dl(3, :) == L), "g", [sigma; 0]);
        r = solvepde(model);
        y = [1 2 3];
        [ux, uy] = evaluateGradient(r, 0*y, y, 1); [vx, vy] = evaluateGradient(r, 0*y, y, 2);
        fem = (E/(1 - nu^2) * (ux + nu*vy) / sigma)';
        kirsch = 1 + 1./(2*y.^2) + 3./(2*y.^4);
        "#,
    );
    let (fem, kirsch) = (num(&it, "fem"), num(&it, "kirsch"));
    eprintln!("σ_xx/σ at y = 1, 2, 3: {fem:?} (Kirsch {kirsch:?})");
    assert!(close(fem[0], 3.03, 0.04), "{fem:?}");
    assert!(close(fem[1], kirsch[1], 0.02) && close(fem[2], kirsch[2], 0.03), "{fem:?}");
}

/// 3-D: a block with the exact uniaxial displacement on all faces is reproduced by linear
/// tetrahedra (and the interior stress is uniform σ); a shaft twisted by a torque T turns by
/// θ = TL/(GJ), J = πR⁴/2, within 2% with quadratic tetrahedra as coarse as the radius.
#[test]
fn uniaxial_block_and_twisted_shaft() {
    let it = run(
        r#"
        E = 200e9; nu = 0.3; s = 1e6;
        model = createpde(3); model.Geometry = multicuboid(1, 1, 1);
        generateMesh(model, "Hmax", 0.35, "GeometricOrder", "linear");
        specifyCoefficients(model, "m", 0, "d", 0, "c", elasticityC(E, nu), "a", 0, "f", [0; 0; 0]);
        exact = @(loc, st) s/E * [loc.x; -nu*loc.y; -nu*loc.z];
        applyBoundaryCondition(model, "dirichlet", "Face", 1:6, "u", exact);
        r = solvepde(model); p = model.Mesh.Nodes; U = r.NodalSolution;
        e1 = max(max(abs(U - (s/E * [p(1, :); -nu*p(2, :); -nu*p(3, :)])'))) / (s/E);

        R = 0.02; H = 0.1; T = 100;
        model = createpde(3); model.Geometry = multicylinder(R, H);
        generateMesh(model, "Hmax", R);
        specifyCoefficients(model, "m", 0, "d", 0, "c", elasticityC(E, nu), "a", 0, "f", [0; 0; 0]);
        applyBoundaryCondition(model, "dirichlet", "Face", 1, "u", [0; 0; 0]);
        J = pi*R^4/2;
        applyBoundaryCondition(model, "neumann", "Face", 2, "g", @(loc, st) [-loc.y; loc.x; 0*loc.x] * (T/J));
        r = solvepde(model);
        theta = interpolateSolution(r, 0.999*R, 0, 0.999*H, 2) / (0.999*R);
        G = E/(2*(1 + nu)); exact_theta = T*H/(G*J);
        "#,
    );
    let e1 = scalar(&it, "e1");
    assert!(e1 < 1e-9, "uniaxial block: {e1}");
    let (th, ex) = (scalar(&it, "theta"), scalar(&it, "exact_theta"));
    eprintln!("twist {th:.6e}, TL/(GJ) = {ex:.6e}");
    assert!(close(th, ex, 0.02), "{th} {ex}");
}

/// Electrostatics −∇·(ε∇V) = 0 in a coaxial cable: V = V₀·ln(b/r)/ln(b/a), E = V₀/(r·ln(b/a)),
/// and the capacitance per length from the charge on a circle, C = 2πε/ln(b/a).
#[test]
fn coaxial_cable() {
    let it = run(
        r#"
        a = 1e-3; b = 4e-3; V0 = 100; ep = 2.3 * 8.854e-12;
        dl = decsg([1 0 0 b; 1 0 0 a]', "C1-C2", ["C1"; "C2"]');
        model = createpde(); geometryFromEdges(model, dl);
        generateMesh(model, "Hmax", 3e-4);
        specifyCoefficients(model, "m", 0, "d", 0, "c", ep, "a", 0, "f", 0);
        applyBoundaryCondition(model, "dirichlet", "Edge", find(abs(dl(10, :) - a) < 1e-12), "u", V0);
        applyBoundaryCondition(model, "dirichlet", "Edge", find(abs(dl(10, :) - b) < 1e-12), "u", 0);
        r = solvepde(model);
        rr = [1.5e-3 2e-3 3e-3];
        eV = max(abs(interpolateSolution(r, rr, 0*rr)' - V0*log(b./rr)/log(b/a))) / V0;
        [gx, gy] = evaluateGradient(r, rr, 0*rr);
        eE = max(abs(-gx' ./ (V0./(rr*log(b/a))) - 1));
        th = linspace(0, 2*pi, 121); th(end) = []; rc = 2.5e-3;
        [gx, gy] = evaluateGradient(r, rc*cos(th), rc*sin(th));
        C = -ep * mean(gx'.*cos(th) + gy'.*sin(th)) * 2*pi*rc / V0;
        C_exact = 2*pi*ep/log(b/a);
        "#,
    );
    let (ev, ee) = (scalar(&it, "eV"), scalar(&it, "eE"));
    let (c, ce) = (scalar(&it, "C"), scalar(&it, "C_exact"));
    eprintln!("V error {ev:.2e}, E error {ee:.2e}, C {c:.6e} (exact {ce:.6e})");
    assert!(ev < 1e-4 && ee < 5e-3, "{ev} {ee}");
    assert!(close(c, ce, 5e-3), "{c} {ce}");
}

/// elasticityC: sizes, symmetry (c_ij,kl = c_ji,lk makes K symmetric) and errors.
#[test]
fn elasticity_coefficients() {
    let it = run(
        r#"
        c3 = elasticityC(1, 0.25); c2 = elasticityC(1, 0.25, "plane-stress"); c2e = elasticityC(1, 0.25, "plane-strain");
        n = [numel(c3) numel(c2) numel(c2e)];
        B = reshape(c3, 3, 3, 3, 3);     % (k, l, i, j)
        asym = max(max(max(max(abs(B - permute(B, [2 1 4 3]))))));
        lead = [c2(1) c2e(1) c3(1)];     % E/(1 − ν²), E(1 − ν)/((1 + ν)(1 − 2ν)) twice
        "#,
    );
    assert_eq!(num(&it, "n"), vec![81.0, 16.0, 16.0]);
    assert_eq!(scalar(&it, "asym"), 0.0);
    let lead = num(&it, "lead");
    let (e, nu) = (1.0f64, 0.25f64);
    assert!(close(lead[0], e / (1.0 - nu * nu), 1e-14) && close(lead[1], e * (1.0 - nu) / ((1.0 + nu) * (1.0 - 2.0 * nu)), 1e-14) && close(lead[2], lead[1], 1e-14), "{lead:?}");
    let mut it = Interpreter::new();
    for (src, needle) in [("elasticityC(1, 0.5)", "not a material"), ("elasticityC(1, 0.3, \"plane\")", "plane-stress"), ("elasticityC(1)", "Poisson")] {
        let e = it.eval(src).expect_err(src);
        assert!(e.message.contains(needle), "{src}: {}", e.message);
    }
}
