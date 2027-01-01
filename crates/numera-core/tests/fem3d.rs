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
    it.get_var(n).unwrap_or_else(|| panic!("no variable {n}")).to_matrix().unwrap().data.into_vec()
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
        ("generateMesh(model, \"GeometricOrder\", \"cubic\")", "linear\" or \"quadratic"),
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

/// The surfaces of the mesher's unit tests, written as STL files for importGeometry.
mod stl {
    pub type P3 = [f64; 3];
    pub fn l_prism() -> Vec<[P3; 3]> {
        let ring: [(f64, f64); 8] = [(0.0, 0.0), (1.0, 0.0), (2.0, 0.0), (2.0, 1.0), (1.0, 1.0), (1.0, 2.0), (0.0, 2.0), (0.0, 1.0)];
        let squares = [[(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)], [(1.0, 0.0), (2.0, 0.0), (2.0, 1.0), (1.0, 1.0)], [(0.0, 1.0), (1.0, 1.0), (1.0, 2.0), (0.0, 2.0)]];
        let mut t = vec![];
        for z in [0.0, 1.0] {
            for q in &squares {
                let v = q.map(|(x, y)| [x, y, z]);
                t.push([v[0], v[1], v[2]]);
                t.push([v[0], v[2], v[3]]);
            }
        }
        for k in 0..8 {
            let (a, b) = (ring[k], ring[(k + 1) % 8]);
            let (p0, p1, p2, p3) = ([a.0, a.1, 0.0], [b.0, b.1, 0.0], [b.0, b.1, 1.0], [a.0, a.1, 1.0]);
            t.push([p0, p1, p2]);
            t.push([p0, p2, p3]);
        }
        t
    }
    pub fn icosphere(levels: usize) -> Vec<[P3; 3]> {
        let g = (1.0 + 5f64.sqrt()) / 2.0;
        let mut v: Vec<P3> = vec![[-1.0, g, 0.0], [1.0, g, 0.0], [-1.0, -g, 0.0], [1.0, -g, 0.0], [0.0, -1.0, g], [0.0, 1.0, g], [0.0, -1.0, -g], [0.0, 1.0, -g], [g, 0.0, -1.0], [g, 0.0, 1.0], [-g, 0.0, -1.0], [-g, 0.0, 1.0]];
        let mut f: Vec<[usize; 3]> = vec![[0, 11, 5], [0, 5, 1], [0, 1, 7], [0, 7, 10], [0, 10, 11], [1, 5, 9], [5, 11, 4], [11, 10, 2], [10, 7, 6], [7, 1, 8], [3, 9, 4], [3, 4, 2], [3, 2, 6], [3, 6, 8], [3, 8, 9], [4, 9, 5], [2, 4, 11], [6, 2, 10], [8, 6, 7], [9, 8, 1]];
        for _ in 0..levels {
            let mut mid = std::collections::HashMap::new();
            let mut nf = vec![];
            for tri in &f {
                let mut m = [0usize; 3];
                for k in 0..3 {
                    let (a, b) = (tri[k].min(tri[(k + 1) % 3]), tri[k].max(tri[(k + 1) % 3]));
                    m[k] = *mid.entry((a, b)).or_insert_with(|| {
                        v.push([0, 1, 2].map(|c| (v[a][c] + v[b][c]) / 2.0));
                        v.len() - 1
                    });
                }
                nf.extend([[tri[0], m[0], m[2]], [tri[1], m[1], m[0]], [tri[2], m[2], m[1]], [m[0], m[1], m[2]]]);
            }
            f = nf;
        }
        let v: Vec<P3> = v.iter().map(|q| { let l = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2]).sqrt(); q.map(|x| x / l) }).collect();
        f.iter().map(|t| t.map(|i| v[i])).collect()
    }
    /// A torus about the z axis (tube radius r around the circle of radius big).
    pub fn torus(big: f64, r: f64, nu: usize, nv: usize) -> Vec<[P3; 3]> {
        let at = |i: usize, j: usize| {
            let (u, v) = (std::f64::consts::TAU * (i % nu) as f64 / nu as f64, std::f64::consts::TAU * (j % nv) as f64 / nv as f64);
            [(big + r * v.cos()) * u.cos(), (big + r * v.cos()) * u.sin(), r * v.sin()]
        };
        let mut t = vec![];
        for i in 0..nu {
            for j in 0..nv {
                let (a, b, c, d) = (at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1));
                t.push([a, b, c]);
                t.push([a, c, d]);
            }
        }
        t
    }
    /// The 12 triangles of the box [x0, x0 + a]×[y0, y0 + b]×[z0, z0 + c], bottom and top first.
    pub fn cuboid(o: P3, a: f64, b: f64, c: f64) -> Vec<[P3; 3]> {
        let v = |i: usize| [o[0] + if i & 1 != 0 { a } else { 0.0 }, o[1] + if i & 2 != 0 { b } else { 0.0 }, o[2] + if i & 4 != 0 { c } else { 0.0 }];
        let quads = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]];
        quads.iter().flat_map(|q| [[v(q[0]), v(q[1]), v(q[2])], [v(q[0]), v(q[2]), v(q[3])]]).collect()
    }
    /// Writes a binary STL into a fresh temporary file and returns its path.
    pub fn file(name: &str, tris: &[[P3; 3]]) -> String {
        let dir = std::env::temp_dir().join(format!("numera-fem3d-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(format!("{name}.stl"));
        std::fs::write(&path, numera_core::pde::surface::write_stl(tris)).unwrap();
        path.to_string_lossy().replace('\\', "/")
    }
}

/// An imported non-convex L-shaped prism: u = z between the bottom (face 1, u = 0) and the
/// top (face 2, u = 1) with insulated walls, and a linear u with Dirichlet faces all round,
/// both exact on the Delaunay mesh.
#[test]
fn imported_l_prism_reproduces_linear_solutions() {
    let f = stl::file("lprism", &stl::l_prism());
    let it = run(&format!(r#"
        model = createpde();
        gm = importGeometry(model, "{f}");
        nf = gm.NumFaces; ne = gm.NumEdges; nv = gm.NumVertices;
        generateMesh(model, "Hmax", 0.3);
        applyBoundaryCondition(model, "dirichlet", "Face", 1, "u", 0);
        applyBoundaryCondition(model, "dirichlet", "Face", 2, "u", 1);
        specifyCoefficients(model, "m", 0, "d", 0, "c", 1, "a", 0, "f", 0);
        r = solvepde(model); p = r.Mesh.Nodes;
        e1 = max(abs(r.NodalSolution - p(3, :)'));
        ex = @(x, y, z) 2 - x + 3*y - 0.5*z;
        applyBoundaryCondition(model, "dirichlet", "Face", 1:8, "u", @(loc, st) ex(loc.x, loc.y, loc.z));
        r = solvepde(model);
        e2 = max(abs(r.NodalSolution - ex(p(1,:), p(2,:), p(3,:))'));
        out = interpolateSolution(r, 1.5, 1.5, 0.5);
        m2 = createpde(); m2.Geometry = importGeometry("{f}"); n2 = m2.Geometry.NumFaces;
    "#));
    assert_eq!((scalar(&it, "nf"), scalar(&it, "ne"), scalar(&it, "nv"), scalar(&it, "n2")), (8.0, 18.0, 12.0, 8.0));
    assert!(scalar(&it, "e1") < 1e-10, "{}", scalar(&it, "e1"));
    assert!(scalar(&it, "e2") < 1e-10, "{}", scalar(&it, "e2"));
    assert!(scalar(&it, "out").is_nan(), "the notch is outside");
}

/// Two parts of an STL that touch across a face (a 1×1×1 box on a 1×1×2 one, the shared face in
/// both) are two cells: with conductivities 1 and 4, u = 0 at the bottom and 1 at the top, u is
/// linear in each layer (u(2) = 2/2.25), exact on the mesh; the same with the shared face once,
/// and with the shared face triangulated differently by the two parts.
#[test]
fn imported_parts_that_touch_are_cells() {
    let mut both = stl::cuboid([0.0, 0.0, 0.0], 1.0, 1.0, 2.0);
    both.extend(stl::cuboid([0.0, 0.0, 2.0], 1.0, 1.0, 1.0));
    // once: the upper box without its bottom (its first two triangles)
    let mut once = stl::cuboid([0.0, 0.0, 0.0], 1.0, 1.0, 2.0);
    once.extend(stl::cuboid([0.0, 0.0, 2.0], 1.0, 1.0, 1.0).into_iter().skip(2));
    // the upper box triangulated the other way (mirrored in x): its bottom's diagonal crosses the lower box's top
    let mut crossing = stl::cuboid([0.0, 0.0, 0.0], 1.0, 1.0, 2.0);
    crossing.extend(stl::cuboid([0.0, 0.0, 2.0], 1.0, 1.0, 1.0).into_iter().map(|t| t.map(|p| [1.0 - p[0], p[1], p[2]])));
    for (name, tris) in [("touch2", both), ("touch1", once), ("touchx", crossing)] {
        let f = stl::file(name, &tris);
        let it = run(&format!(r#"
            model = createpde(); gm = importGeometry(model, "{f}");
            nc = gm.NumCells; nf = gm.NumFaces;
            generateMesh(model, "Hmax", 0.35);
            specifyCoefficients(model, "m", 0, "d", 0, "c", 1, "a", 0, "f", 0, "Cell", 1);
            specifyCoefficients(model, "m", 0, "d", 0, "c", 4, "a", 0, "f", 0, "Cell", 2);
            applyBoundaryCondition(model, "dirichlet", "Face", 1, "u", 0);
            applyBoundaryCondition(model, "dirichlet", "Face", 7, "u", 1);
            r = solvepde(model); p = r.Mesh.Nodes; z = p(3, :)';
            ex = (z <= 2) .* z / 2.25 + (z > 2) .* (2/2.25 + (z - 2) / 9);
            err = max(abs(r.NodalSolution - ex));
        "#));
        assert_eq!((scalar(&it, "nc"), scalar(&it, "nf")), (2.0, 7.0), "{name}");
        assert!(scalar(&it, "err") < 1e-10, "{name}: {}", scalar(&it, "err"));
    }
}

/// −Δu = 1 in an imported ball (an icosphere STL, one face), u = 0 on the surface:
/// u = (1 − r²)/6 up to the faceting (about 1e-3 here, which is all quadratic elements
/// show) and O(h²) for linear ones.
#[test]
fn imported_ball_poisson() {
    let f = stl::file("ball", &stl::icosphere(3));
    let it = run(&format!(r#"
        e = zeros(1, 2); hs = [0.4 0.2];
        for k = 1:2
            model = createpde(); importGeometry(model, "{f}");
            generateMesh(model, "Hmax", hs(k), "GeometricOrder", "linear");
            applyBoundaryCondition(model, "dirichlet", "Face", 1, "u", 0);
            specifyCoefficients(model, "m", 0, "d", 0, "c", 1, "a", 0, "f", 1);
            r = solvepde(model); p = r.Mesh.Nodes;
            e(k) = max(abs(r.NodalSolution - ((1 - sum(p.^2, 1))/6)'));
        end
    "#));
    let e = num(&it, "e");
    assert!(e[1] < 0.006 && e[1] < 0.6 * e[0], "{e:?}");
}

#[test]
fn import_errors() {
    let open: Vec<[[f64; 3]; 3]> = stl::l_prism()[..27].to_vec();
    let f = stl::file("open", &open);
    let mut it = Interpreter::new();
    let e = it.eval(&format!("importGeometry(\"{f}\")")).unwrap_err().to_string();
    assert!(e.contains("not closed"), "{e}");
    let e = it.eval("importGeometry(\"nothing-here.stl\")").unwrap_err().to_string();
    assert!(e.contains("cannot read"), "{e}");
    let e = it.eval("importGeometry(\"part.step\")").unwrap_err().to_string();
    assert!(e.contains("STL"), "{e}");
}

/// Quadratic tetrahedra reproduce quadratic solutions: a harmonic one with Dirichlet faces,
/// and x² + y² + z² for an anisotropic c = diag(1, 2, 3) (f = −12) with a Neumann face.
#[test]
fn quadratic_tetrahedra_are_exact_for_quadratics() {
    let it = run(r#"
        model = createpde(); model.Geometry = multicuboid(1, 0.8, 0.6);
        mesh = generateMesh(model, "Hmax", 0.3);
        rows = size(mesh.Elements, 1);
        ex = @(x, y, z) x.^2 + y.^2 - 2*z.^2 + x.*y - 3*y.*z + 1;
        applyBoundaryCondition(model, "dirichlet", "Face", 1:6, "u", @(loc, st) ex(loc.x, loc.y, loc.z));
        specifyCoefficients(model, "m", 0, "d", 0, "c", 1, "a", 0, "f", 0);
        r = solvepde(model); p = r.Mesh.Nodes;
        e1 = max(abs(r.NodalSolution - ex(p(1,:), p(2,:), p(3,:))'));
        q = [0.11 -0.2 0.37; 0.05 0.3 -0.1; 0.2 0.5 0.01];
        e2 = max(abs(interpolateSolution(r, q) - ex(q(1,:), q(2,:), q(3,:))'));
        [gx, gy, gz] = evaluateGradient(r, q(1,:), q(2,:), q(3,:));
        e3 = max(abs([gx - (2*q(1,:) + q(2,:))', gy - (2*q(2,:) + q(1,:) - 3*q(3,:))', gz - (-4*q(3,:) - 3*q(2,:))']), [], "all");
        % anisotropic: −∇·(diag(1,2,3)∇u) = −12 for u = x² + y² + z²; the top (face 2, z = 0.6)
        % is a Neumann face with n·(c∇u) = 3·2z = 3.6
        ex2 = @(x, y, z) x.^2 + y.^2 + z.^2;
        applyBoundaryCondition(model, "dirichlet", "Face", [1 3:6], "u", @(loc, st) ex2(loc.x, loc.y, loc.z));
        applyBoundaryCondition(model, "neumann", "Face", 2, "g", 3.6);
        specifyCoefficients(model, "m", 0, "d", 0, "c", [1; 2; 3], "a", 0, "f", -12);
        r = solvepde(model);
        e4 = max(abs(r.NodalSolution - ex2(p(1,:), p(2,:), p(3,:))'));
    "#);
    assert_eq!(scalar(&it, "rows"), 10.0);
    for k in ["e1", "e2", "e3", "e4"] {
        assert!(scalar(&it, k) < 1e-9, "{k} {}", scalar(&it, k));
    }
}

/// Two coupled equations, −Δu₁ + u₂ = f₁ and −2Δu₂ + u₁ = f₂, with u₁ = x², u₂ = yz (exact
/// for quadratic elements); u₂ has an insulated face through EquationIndex.
#[test]
fn a_system_of_two_equations() {
    let it = run(r#"
        model = createpde(2); model.Geometry = multicuboid(1, 1, 1);
        generateMesh(model, "Hmax", 0.35);
        ex = @(loc) [loc.x.^2; loc.y.*loc.z];
        applyBoundaryCondition(model, "dirichlet", "Face", 1:6, "u", @(loc, st) ex(loc));
        % face 6 is x = −1/2: n·(2∇u₂) = 0 there
        applyBoundaryCondition(model, "neumann", "Face", 6, "g", [0; 0], "q", zeros(2), "EquationIndex", 2);
        specifyCoefficients(model, "m", 0, "d", 0, "c", [1; 2], "a", [0; 1; 1; 0], "f", @(loc, st) [-2 + loc.y.*loc.z; loc.x.^2]);
        r = solvepde(model); p = r.Mesh.Nodes;
        sz = size(r.NodalSolution);
        e = max(abs(r.NodalSolution - ex(struct("x", p(1,:), "y", p(2,:), "z", p(3,:)))'), [], "all");
        u2 = interpolateSolution(r, 0.1, 0.2, 0.3, 2);
        both = interpolateSolution(r, [0.1 0.2], [0.2 0.1], [0.3 0.4], 1:2);
        eb = max(abs(both - [0.01 0.06; 0.04 0.04]), [], "all");
    "#);
    assert_eq!(num(&it, "sz")[1], 2.0);
    assert!(scalar(&it, "e") < 1e-9, "{}", scalar(&it, "e"));
    assert!((scalar(&it, "u2") - 0.06).abs() < 1e-9);
    assert!(scalar(&it, "eb") < 1e-9, "{}", scalar(&it, "eb"));
}

/// The wave equation (m = 1) in the unit block from its first mode: u = cos(√3·π·t)·u₀,
/// and the natural frequency from solvepdeeig with m.
#[test]
fn waves_and_natural_frequencies_with_m() {
    let it = run(r#"
        model = createpde(); model.Geometry = multicuboid(1, 1, 1);
        generateMesh(model, "Hmax", 0.25);
        applyBoundaryCondition(model, "dirichlet", "Face", 1:6, "u", 0);
        specifyCoefficients(model, "m", 1, "d", 0, "c", 1, "a", 0, "f", 0);
        setInitialConditions(model, @(loc) cos(pi*loc.x).*cos(pi*loc.y).*sin(pi*loc.z), 0);
        T = 0.3; r = solvepde(model, [0 T]);
        uc = interpolateSolution(r, 0, 0, 0.5, 2);
        err = abs(uc - cos(sqrt(3)*pi*T));
        e = solvepdeeig(model, [0 7]);
        w = e.Eigenvalues(1) / (sqrt(3)*pi);
        ne = numel(e.Eigenvalues);
    "#);
    assert!(scalar(&it, "err") < 0.01, "{}", scalar(&it, "err"));
    assert!((scalar(&it, "w") - 1.0).abs() < 0.005, "{}", scalar(&it, "w"));
    assert_eq!(scalar(&it, "ne"), 1.0);
}

/// Quadratic elements on the ball (isoparametric: midside nodes on the sphere) converge at
/// about third order to u = (1 − r²)/6; the cube's eigenvalues converge at fourth order.
#[test]
fn quadratic_ball_and_cube_eigenvalues() {
    let it = run(r#"
        e = zeros(1, 2);
        for k = 1:2
            model = createpde(); model.Geometry = multisphere(1);
            generateMesh(model, "Hmax", 0.8 / k);
            applyBoundaryCondition(model, "dirichlet", "Face", 1, "u", 0);
            specifyCoefficients(model, "m", 0, "d", 0, "c", 1, "a", 0, "f", 1);
            r = solvepde(model); p = r.Mesh.Nodes;
            e(k) = max(abs(r.NodalSolution - ((1 - sum(p.^2, 1))/6)'));
        end
        model = createpde(); model.Geometry = multicuboid(1, 1, 1);
        applyBoundaryCondition(model, "dirichlet", "Face", 1:6, "u", 0);
        specifyCoefficients(model, "m", 0, "d", 1, "c", 1, "a", 0, "f", 0);
        generateMesh(model, "Hmax", 0.5);
        l1 = solvepdeeig(model, [0 40]).Eigenvalues(1) / pi^2;
        generateMesh(model, "Hmax", 0.25);
        lam = solvepdeeig(model, [0 70]).Eigenvalues' / pi^2;
        rate = log2((l1 - 3) / (lam(1) - 3));
    "#);
    // P2 eigenvalues converge at O(h⁴)
    assert!(scalar(&it, "rate") > 3.3, "{}", scalar(&it, "rate"));
    let e = num(&it, "e");
    // Hmax 0.8 → 0.4 gives 4 → 6 cells across (h ratio 1.5): about third order
    assert!(e[1] < 1e-3 && (e[0] / e[1]).ln() / 1.5f64.ln() > 2.2, "{e:?}");
    let lam = num(&it, "lam");
    assert_eq!(lam.len(), 4, "{lam:?}");
    for (a, b) in lam.iter().zip([3.0, 6.0, 6.0, 6.0]) {
        assert!(*a > b && *a < 1.04 * b, "{lam:?}");
    }
}

/// The boundary surface handed to plots: triangles over Mesh.Nodes with their faces.
#[test]
fn boundary_surface_for_plots() {
    use numera_core::pde::boundary_surface;
    let area = |s: &numera_core::pde::Surface3, f: usize| -> f64 {
        s.tris
            .iter()
            .zip(&s.face)
            .filter(|(_, &g)| f == 0 || g == f)
            .map(|(t, _)| {
                let (a, b, c) = (s.nodes[t[0]], s.nodes[t[1]], s.nodes[t[2]]);
                let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
                let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
                let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
                (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt() / 2.0
            })
            .sum()
    };
    for order in ["linear", "quadratic"] {
        let it = run(&format!(r#"
            model = createpde(); model.Geometry = multicuboid(2, 1, 0.5);
            generateMesh(model, "Hmax", 0.3, "GeometricOrder", "{order}");
            applyBoundaryCondition(model, "dirichlet", "Face", 1:6, "u", 0);
            specifyCoefficients(model, "m", 0, "d", 0, "c", 1, "a", 0, "f", 1);
            r = solvepde(model);
        "#));
        let s = boundary_surface(it.get_var("model").unwrap()).unwrap().unwrap();
        assert!((area(&s, 0) - 7.0).abs() < 1e-12, "{order} {}", area(&s, 0));
        assert!((area(&s, 2) - 2.0).abs() < 1e-12);
        let r = boundary_surface(it.get_var("r").unwrap()).unwrap().unwrap();
        assert_eq!(r.tris.len(), s.tris.len());
        assert!((area(&r, 0) - 7.0).abs() < 1e-12);
        assert!(r.face.iter().all(|&f| f == 0));
    }
    let it = run("x = 1; m2 = createpde();");
    assert!(boundary_surface(it.get_var("x").unwrap()).is_none());
    assert!(boundary_surface(it.get_var("m2").unwrap()).is_none());
}

/// Accuracy on imported geometry: quadratic tetrahedra reproduce a quadratic u exactly
/// (whatever the faceting), and a smooth u = sin x·eʸ·cos z (−Δu = u, Dirichlet values from
/// u) converges at the nodes at about second order with linear and third order with
/// quadratic elements. Returns [exactness errors…; linear h, h/2; quadratic h, h/2].
fn imported_accuracy(files: &[String], hq: &[f64], conv: &str, hs: [f64; 2]) -> (Vec<f64>, Vec<f64>) {
    let list = files.iter().map(|f| format!("\"{f}\"")).collect::<Vec<_>>().join(", ");
    let hq = hq.iter().map(|h| h.to_string()).collect::<Vec<_>>().join(" ");
    let it = run(&format!(r#"
        q = @(x, y, z) x.^2 - 2*y.^2 + z.^2 + 3*x.*y - y.*z + 2*x - 1;
        files = {{{list}}}; hq = [{hq}]; eq = zeros(1, numel(files));
        for k = 1:numel(files)
            model = createpde(); importGeometry(model, files{{k}});
            generateMesh(model, "Hmax", hq(k));
            applyBoundaryCondition(model, "dirichlet", "Face", 1:model.Geometry.NumFaces, "u", @(loc, st) q(loc.x, loc.y, loc.z));
            specifyCoefficients(model, "m", 0, "d", 0, "c", 1, "a", 0, "f", 0);
            r = solvepde(model); p = r.Mesh.Nodes;
            eq(k) = max(abs(r.NodalSolution - q(p(1,:), p(2,:), p(3,:))'));
        end
        ex = @(x, y, z) sin(x).*exp(y).*cos(z);
        e = zeros(2, 2); hs = [{} {}]; orders = ["linear", "quadratic"];
        for o = 1:2
            for k = 1:2
                model = createpde(); importGeometry(model, "{conv}");
                generateMesh(model, "Hmax", hs(k), "GeometricOrder", orders(o));
                applyBoundaryCondition(model, "dirichlet", "Face", 1:model.Geometry.NumFaces, "u", @(loc, st) ex(loc.x, loc.y, loc.z));
                specifyCoefficients(model, "m", 0, "d", 0, "c", 1, "a", 0, "f", @(loc, st) ex(loc.x, loc.y, loc.z));
                r = solvepde(model); p = r.Mesh.Nodes;
                e(o, k) = max(abs(r.NodalSolution - ex(p(1,:), p(2,:), p(3,:))'));
            end
        end
        e = e';
    "#, hs[0], hs[1]));
    (num(&it, "eq"), num(&it, "e"))
}

#[test]
fn imported_geometry_accuracy() {
    let files = [stl::file("lprism2", &stl::l_prism()), stl::file("ball2", &stl::icosphere(3))];
    let (eq, e) = imported_accuracy(&files, &[0.4, 0.4], &files[1], [0.4, 0.2]);
    for x in &eq {
        assert!(*x < 1e-9, "{eq:?}");
    }
    convergence("ball", &e);
}

/// Quadratic elements beat linear ones by an order of magnitude and gain at least 2.5×
/// when Hmax halves; linear ones improve too (slowly: near the surface the spacing is
/// the STL's own, whatever Hmax).
fn convergence(what: &str, e: &[f64]) {
    assert!(e[1] < e[0] && e[2] < e[0] / 10.0 && e[3] < e[2] / 2.5, "{what}: linear h, h/2, quadratic h, h/2 = {e:?}");
}

/// The torus: genus 1, curved, read back from STL in single precision. Its dense,
/// coplanar facet samples (and cocircular quad corners) need the exact predicates.
#[test]
fn imported_torus_accuracy() {
    let f = stl::file("torus", &stl::torus(1.0, 0.35, 64, 24));
    let (eq, e) = imported_accuracy(std::slice::from_ref(&f), &[0.3], &f, [0.3, 0.15]);
    assert!(eq[0] < 1e-9, "{eq:?}");
    convergence("torus", &e);
}

/// Stacked blocks with a conductivity per cell: u = 0 at the bottom, 1 at the top, insulated
/// sides. The exact u is linear in each layer (flux 1/Σ(hₖ/cₖ)), which linear and quadratic
/// tetrahedra both reproduce; nested blocks count their cells and faces.
#[test]
fn multicuboid_stacks_with_coefficients_per_cell() {
    let it = run(r#"
        gm = multicuboid(1, 0.8, [0.5 0.3 0.2], "ZOffset", [0 0.5 0.8]);
        nc = gm.NumCells; nf = gm.NumFaces; ned = gm.NumEdges; nv = gm.NumVertices;
        cs = [1 4 2];
        q = 1 / sum([0.5 0.3 0.2] ./ cs);
        ex = @(z) q * (min(z, 0.5)/1 + max(min(z, 0.8) - 0.5, 0)/4 + max(z - 0.8, 0)/2);
        e = zeros(1, 2); orders = ["linear", "quadratic"];
        for k = 1:2
            model = createpde(); model.Geometry = gm;
            generateMesh(model, "Hmax", 0.25, "GeometricOrder", orders(k));
            applyBoundaryCondition(model, "dirichlet", "Face", 1, "u", 0);
            applyBoundaryCondition(model, "dirichlet", "Face", 12, "u", 1);   % top of cell 3
            for c = 1:3
                specifyCoefficients(model, "m", 0, "d", 0, "c", cs(c), "a", 0, "f", 0, "Cell", c);
            end
            r = solvepde(model); p = r.Mesh.Nodes;
            e(k) = max(abs(r.NodalSolution - ex(p(3, :))'));
        end
        uq = interpolateSolution(r, [0.1 0.2 -0.3], [0 0.1 0.2], [0.25 0.65 0.9]);
        eq = max(abs(uq' - ex([0.25 0.65 0.9])));
        gn = multicuboid([2 1], [2 1], [2 1], "ZOffset", [0 0.5]);
        nested = [gn.NumCells gn.NumFaces];
    "#);
    assert_eq!((scalar(&it, "nc"), scalar(&it, "nf"), scalar(&it, "ned"), scalar(&it, "nv")), (3.0, 16.0, 28.0, 16.0));
    assert!(scalar(&it, "eq") < 1e-10, "eq = {}", scalar(&it, "eq"));
    let e = num(&it, "e");
    assert!(e[0] < 1e-10 && e[1] < 1e-10, "{e:?}");
    assert_eq!(num(&it, "nested"), vec![2.0, 12.0]);
    let mut it = Interpreter::new();
    it.eval("model = createpde(); model.Geometry = multicuboid(1, 1, [1 1], \"ZOffset\", [0 1]); generateMesh(model, \"Hmax\", 0.5);").unwrap();
    let e = it.eval("specifyCoefficients(model, \"m\", 0, \"d\", 0, \"c\", 1, \"a\", 0, \"f\", 0, \"Cell\", 3)").unwrap_err().to_string();
    assert!(e.contains("cell 3 does not exist"), "{e}");
    let e = it.eval("specifyCoefficients(model, \"m\", 0, \"d\", 0, \"c\", 1, \"a\", 0, \"f\", 0, \"Face\", 1)").unwrap_err().to_string();
    assert!(e.contains("cells"), "{e}");
    it.eval("specifyCoefficients(model, \"m\", 0, \"d\", 0, \"c\", 1, \"a\", 0, \"f\", 0, \"Cell\", 1); applyBoundaryCondition(model, \"dirichlet\", \"Face\", 1, \"u\", 0);").unwrap();
    let e = it.eval("solvepde(model)").unwrap_err().to_string();
    assert!(e.contains("no coefficients for cell 2"), "{e}");
    let e = it.eval("multicuboid(1, 1, [1 1], \"ZOffset\", [0 3])").unwrap_err().to_string();
    assert!(e.contains("one piece"), "{e}");
    let e = it.eval("multicuboid([1 2], 1, [1 1 1])").unwrap_err().to_string();
    assert!(e.contains("W has 2 values for 3 cells"), "{e}");
}

/// An STL with a cube nested in a box makes two cells. A heat source in the inclusion only
/// (f = 1 there, u = 0 outside) gives the same temperatures as the same problem on nested
/// multicuboid cells, to discretisation accuracy, and differs from f = 1 everywhere.
#[test]
fn imported_inclusion_is_a_cell() {
    let shifted = |t: Vec<[stl::P3; 3]>, d: [f64; 3]| -> Vec<[stl::P3; 3]> { t.into_iter().map(|tri| tri.map(|p| [p[0] + d[0], p[1] + d[1], p[2] + d[2]])).collect() };
    let cube = |a: f64| -> Vec<[stl::P3; 3]> {
        let v = |i: usize| [if i & 1 != 0 { a } else { 0.0 }, if i & 2 != 0 { a } else { 0.0 }, if i & 4 != 0 { a } else { 0.0 }];
        let quads = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]];
        quads.iter().flat_map(|q| [[v(q[0]), v(q[1]), v(q[2])], [v(q[0]), v(q[2]), v(q[3])]]).collect()
    };
    let mut tris = shifted(cube(2.0), [-1.0, -1.0, 0.0]);
    tris.extend(shifted(cube(1.0), [-0.5, -0.5, 0.5]));
    let f = stl::file("inclusion", &tris);
    let it = run(&format!(r#"
        u = zeros(2, 3);
        for k = 1:2
            model = createpde();
            if k == 1
                gm = importGeometry(model, "{f}"); nc = gm.NumCells; nf = gm.NumFaces;
            else
                model.Geometry = multicuboid([2 1], [2 1], [2 1], "ZOffset", [0 0.5]);
            end
            generateMesh(model, "Hmax", 0.2);
            applyBoundaryCondition(model, "dirichlet", "Face", 1:6, "u", 0);
            specifyCoefficients(model, "m", 0, "d", 0, "c", 1, "a", 0, "f", 0, "Cell", 1);
            specifyCoefficients(model, "m", 0, "d", 0, "c", 1, "a", 0, "f", 1, "Cell", 2);
            r = solvepde(model);
            u(k, :) = interpolateSolution(r, [0 0.7 0], [0 0 0], [1 1 0.3])';
        end
        specifyCoefficients(model, "m", 0, "d", 0, "c", 1, "a", 0, "f", 1);
        r = solvepde(model); uall = interpolateSolution(r, 0, 0, 1);
    "#));
    assert_eq!((scalar(&it, "nc"), scalar(&it, "nf")), (2.0, 12.0));
    let u = num(&it, "u");
    // u is 2×3, column-major
    for j in 0..3 {
        let (a, b) = (u[2 * j], u[2 * j + 1]);
        assert!((a - b).abs() < 0.03 * b.abs().max(0.02), "point {j}: {a} vs {b}");
    }
    assert!(scalar(&it, "uall") > 1.5 * u[1], "{} {}", scalar(&it, "uall"), u[1]);
}

/// adaptmesh in 3-D. A sharp Gaussian bump (exact u, f = −Δu): the refined mesh beats a
/// uniform mesh with more tetrahedra. Layers with c = 1 and 4 and f = 1: the piecewise
/// quadratic u is exact on the final quadratic mesh, so the refined cells kept their
/// coefficients. model.Mesh becomes the refined mesh.
#[test]
fn adaptive_refinement_in_3d() {
    let it = run(r#"
        a = 60; c0 = [-0.2 -0.2 0.3];
        ex = @(x, y, z) exp(-a*((x-c0(1)).^2 + (y-c0(2)).^2 + (z-c0(3)).^2));
        fr = @(x, y, z) (6*a - 4*a^2*((x-c0(1)).^2 + (y-c0(2)).^2 + (z-c0(3)).^2)) .* ex(x, y, z);
        model = createpde(); model.Geometry = multicuboid(1, 1, 1);
        applyBoundaryCondition(model, "dirichlet", "Face", 1:6, "u", @(l, s) ex(l.x, l.y, l.z));
        specifyCoefficients(model, "m", 0, "d", 0, "c", 1, "a", 0, "f", @(l, s) fr(l.x, l.y, l.z));
        generateMesh(model, "Hmax", 0.25, "GeometricOrder", "linear");
        r = adaptmesh(model, "Ngen", 8, "Tripick", "pdeadgsc", "Par", 1);
        p = r.Mesh.Nodes; nt = size(r.Mesh.Elements, 2); neta = numel(r.ErrorIndicator);
        same = isequal(model.Mesh.Nodes, p);
        ea = max(abs(r.NodalSolution - ex(p(1,:), p(2,:), p(3,:))'));
        generateMesh(model, "Hmax", 0.1, "GeometricOrder", "linear");
        r2 = solvepde(model); p2 = r2.Mesh.Nodes; nt2 = size(r2.Mesh.Elements, 2);
        eu = max(abs(r2.NodalSolution - ex(p2(1,:), p2(2,:), p2(3,:))'));
        K = 0.35;
        lay = @(z) (z <= 0.5) .* (K*z - z.^2/2) + (z > 0.5) .* (K*0.5 - 0.125 + (K*(z - 0.5) - (z.^2 - 0.25)/2)/4);
        m2 = createpde(); m2.Geometry = multicuboid(1, 1, [0.5 0.5], "ZOffset", [0 0.5]);
        generateMesh(m2, "Hmax", 0.3);
        applyBoundaryCondition(m2, "dirichlet", "Face", [1 7], "u", 0);
        specifyCoefficients(m2, "m", 0, "d", 0, "c", 1, "a", 0, "f", 1, "Cell", 1);
        specifyCoefficients(m2, "m", 0, "d", 0, "c", 4, "a", 0, "f", 1, "Cell", 2);
        n0 = size(m2.Mesh.Elements, 2);
        r3 = adaptmesh(m2, "Ngen", 3, "Tripick", "pdeadgsc", "Par", 1);
        n3 = size(r3.Mesh.Elements); q = r3.Mesh.Nodes;
        e3 = max(abs(r3.NodalSolution - lay(q(3,:))'));
    "#);
    let (nt, nt2) = (scalar(&it, "nt"), scalar(&it, "nt2"));
    assert_eq!(scalar(&it, "neta"), nt);
    assert_eq!(scalar(&it, "same"), 1.0);
    assert!(nt < nt2, "{nt} {nt2}");
    assert!(scalar(&it, "ea") < 0.7 * scalar(&it, "eu"), "adaptive {} on {nt}, uniform {} on {nt2}", scalar(&it, "ea"), scalar(&it, "eu"));
    let n3 = num(&it, "n3");
    assert_eq!(n3[0], 10.0, "quadratic again");
    assert!(n3[1] > scalar(&it, "n0"));
    assert!(scalar(&it, "e3") < 1e-10, "{}", scalar(&it, "e3"));
}
