//! `pdeReduce`: a linear model (2-D, 3-D, systems) reduced to its lowest modes, against the full transient
//! solution (heat with a value and a flux input; a membrane driven by a source) and its steady
//! state, the static correction and the feedthrough it gives, and its errors.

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
    num(it, n)[0]
}

/// The unit square (edges 1 bottom, 2 right, 3 top, 4 left) with heat conduction d u' = Δu.
const HEAT: &str = r#"
    gd = [3 4 0 1 1 0 0 0 1 1]';
    function m = heat(h)
        m = createpde(); geometryFromEdges(m, decsg([3 4 0 1 1 0 0 0 1 1]'));
        generateMesh(m, "Hmax", h, "GeometricOrder", "linear");
        specifyCoefficients(m, "m", 0, "d", 1, "c", 1, "a", 0, "f", 0);
    end
    % the reduced model's outputs for constant inputs w at times t (A is diagonal)
    function y = response(sys, w, t)
        [A, B, C, D] = ssdata(sys); lam = -diag(A);
        y = zeros(size(C, 1), numel(t));
        for k = 1:numel(t), y(:, k) = C*((B*w) .* (1 - exp(-lam*t(k))) ./ lam) + D*w; end
    end
"#;

#[test]
fn heat_with_a_value_and_a_flux_input_follows_the_full_model() {
    // the left edge held at 1, 2 W/m² into the right edge, top and bottom insulated: outputs
    // u(0.5, 0.5) and the mean over the right edge; steady state u = 1 + 2x
    let it = run(&format!(
        r#"{HEAT}
        full = heat(0.1);
        applyBoundaryCondition(full, "dirichlet", "Edge", 4, "u", 1);
        applyBoundaryCondition(full, "neumann", "Edge", 2, "g", 2);
        setInitialConditions(full, 0);
        full.SolverOptions.RelativeTolerance = 1e-6; full.SolverOptions.AbsoluteTolerance = 1e-8;
        t = [0.1 0.3 1 3];
        res = solvepde(full, [0 t]);
        mid = interpolateSolution(res, 0.5, 0.5, 2:5); mid = mid(:)';
        w = [1; 2];
        sys = pdeReduce(heat(0.1), "ValueInputs", 4, "FluxInputs", 2, "OutputPoints", [0.5; 0.5], "OutputEdges", 2);
        [A, B, C, D] = ssdata(sys);
        nx = size(A, 1); offdiag = norm(A - diag(diag(A)));
        y = response(sys, w, t);
        err = max(abs(y(1, :) - mid));
        steady = C*(B*w ./ -diag(A)) + D*w;
        % more modes: closer at an early time
        y5 = response(pdeReduce(heat(0.1), "ValueInputs", 4, "FluxInputs", 2, "OutputPoints", [0.5; 0.5], "Modes", 5), w, 0.1);
        y40 = response(pdeReduce(heat(0.1), "ValueInputs", 4, "FluxInputs", 2, "OutputPoints", [0.5; 0.5], "Modes", 40), w, 0.1);
        e5 = abs(y5 - mid(1)); e40 = abs(y40 - mid(1));
        % without the static correction there is no feedthrough
        [~, ~, ~, D0] = ssdata(pdeReduce(heat(0.1), "ValueInputs", 4, "FluxInputs", 2, "OutputPoints", [0.5; 0.5], "StaticCorrection", false));
    "#
    ));
    assert_eq!(scalar(&it, "nx"), 20.0);
    assert_eq!(scalar(&it, "offdiag"), 0.0);
    // the steady state of the PDE: 1 + 2·0.5 = 2 in the middle, 3 on the right edge
    let s = num(&it, "steady");
    assert!((s[0] - 2.0).abs() < 1e-5 && (s[1] - 3.0).abs() < 1e-5, "{s:?}");
    // 20 modes: the early times carry the truncation error (0.1 % of the steady state)
    assert!(scalar(&it, "err") < 3e-3, "err {}", scalar(&it, "err"));
    assert!(scalar(&it, "e40") < scalar(&it, "e5"), "{} {}", scalar(&it, "e40"), scalar(&it, "e5"));
    assert!(num(&it, "D0").iter().all(|&v| v == 0.0));
}

#[test]
fn a_membrane_driven_by_a_source_has_position_and_velocity_states() {
    // u'' = Δu + w on the unit square, u = 0 on the boundary, from rest; w = 1 on the face
    let it = run(&format!(
        r#"{HEAT}
        function m = membrane()
            m = createpde(); geometryFromEdges(m, decsg([3 4 0 1 1 0 0 0 1 1]'));
            generateMesh(m, "Hmax", 0.1, "GeometricOrder", "linear");
            specifyCoefficients(m, "m", 1, "d", 0, "c", 1, "a", 0, "f", 0);
            applyBoundaryCondition(m, "dirichlet", "Edge", 1:4, "u", 0);
        end
        full = membrane(); specifyCoefficients(full, "m", 1, "d", 0, "c", 1, "a", 0, "f", 1);
        setInitialConditions(full, 0, 0);
        full.SolverOptions.RelativeTolerance = 1e-7; full.SolverOptions.AbsoluteTolerance = 1e-9;
        t = [0.2 0.5 1];
        res = solvepde(full, [0 t]);
        mid = interpolateSolution(res, 0.5, 0.5, 2:4); mid = mid(:)';
        sys = pdeReduce(membrane(), "SourceInputs", 1, "OutputPoints", [0.5; 0.5], "Modes", 30);
        [A, B, C, D] = ssdata(sys); r = size(A, 1)/2;
        lam = -diag(A(r+1:end, 1:r)); b = B(r+1:end); c = C(1:r);
        % undamped modes from rest under a constant load: (b/λ)(1 − cos √λ t)
        y = arrayfun(@(tk) c*(b ./ lam .* (1 - cos(sqrt(lam)*tk))) + D, t);
        err = max(abs(y - mid)); scale = max(abs(mid));
        nx = size(A, 1);
    "#
    ));
    assert_eq!(scalar(&it, "nx"), 60.0);
    let (err, scale) = (scalar(&it, "err"), scalar(&it, "scale"));
    assert!(err < 2e-2 * scale, "err {err} of {scale}");
}

#[test]
fn what_it_cannot_reduce_is_an_error() {
    for (setup, call, want) in [
        (r#"specifyCoefficients(m, "m", 0, "d", 1, "c", 1, "a", 0, "f", 1);"#, r#""FluxInputs", 2, "OutputPoints", [0.5; 0.5]"#, "own f must be 0"),
        (r#"applyBoundaryCondition(m, "neumann", "Edge", 3, "g", 1);"#, r#""FluxInputs", 2, "OutputPoints", [0.5; 0.5]"#, "nonzero value"),
        ("", r#""FluxInputs", 2, "OutputPoints", [0.5; 0.5], "Modes", 300"#, "at most 200"),
        ("", r#""FluxInputs", 2, "OutputPoints", [0.5; 0.5]"#, "no steady state"),
        ("", r#""FluxInputs", 9, "OutputPoints", [0.5; 0.5]"#, "edge 9 does not exist"),
        ("", r#""FluxInputs", 2, "OutputPoints", [2; 0.5]"#, "outside the mesh"),
        ("", r#""OutputPoints", [0.5; 0.5]"#, "at least one input"),
        (r#"specifyCoefficients(m, "m", 0, "d", 0, "c", 1, "a", 0, "f", 0);"#, r#""FluxInputs", 2, "OutputPoints", [0.5; 0.5]"#, "time-dependent"),
        (r#"applyBoundaryCondition(m, "dirichlet", "Edge", 4, "u", 0);"#, r#""ValueInputs", 4, "OutputPoints", [0.5; 0.5]"#, "Dirichlet condition of the model"),
    ] {
        let mut it = Interpreter::new();
        it.eval(&format!(
            r#"{HEAT}
            m = heat(0.25);
            {setup}"#
        ))
        .unwrap();
        let e = it.eval(&format!("pdeReduce(m, {call})")).unwrap_err().to_string();
        assert!(e.contains(want), "{setup} {call}: {e}");
    }
}

#[test]
fn a_system_of_two_equations_follows_the_full_model() {
    // two temperatures exchanging heat: u1' = Δu1 − (u1 − u2) + w, u2' = Δu2 + (u1 − u2), both 0 on
    // the boundary; the source w = 1 heats equation 1 only; outputs u1 and u2 in the middle
    let it = run(&format!(
        r#"{HEAT}
        function m = pair(f1)
            m = createpde(2); geometryFromEdges(m, decsg([3 4 0 1 1 0 0 0 1 1]'));
            generateMesh(m, "Hmax", 0.1, "GeometricOrder", "linear");
            specifyCoefficients(m, "m", 0, "d", 1, "c", 1, "a", [1; -1; -1; 1], "f", [f1; 0]);
            applyBoundaryCondition(m, "dirichlet", "Edge", 1:4, "u", [0 0]);
        end
        full = pair(1); setInitialConditions(full, [0; 0]);
        full.SolverOptions.RelativeTolerance = 1e-6; full.SolverOptions.AbsoluteTolerance = 1e-9;
        t = [0.02 0.05 0.1 0.3];
        res = solvepde(full, [0 t]);
        ref = squeeze(interpolateSolution(res, 0.5, 0.5, [1 2], 2:5));     % 2 × 4
        sys = pdeReduce(pair(0), "SourceInputs", 1, "OutputPoints", [0.5 0.5; 0.5 0.5], "OutputEquations", [1 2], "Modes", 30);
        [A, B, C, D] = ssdata(sys); lam = -diag(A);
        y = zeros(2, numel(t));
        for k = 1:numel(t), y(:, k) = C*(B .* (1 - exp(-lam*t(k))) ./ lam) + D; end
        err = max(abs(y(:) - ref(:))); scale = max(abs(ref(:)));
        steady = C*(B ./ lam) + D;
        % the steady state of the full model
        st = solvepde(pair(1)); ust = interpolateSolution(st, 0.5, 0.5, [1 2]);
        serr = max(abs(steady - ust(:)));
        nx = size(A, 1); nin = size(B, 2); nout = size(C, 1);
    "#
    ));
    assert_eq!((scalar(&it, "nx"), scalar(&it, "nin"), scalar(&it, "nout")), (30.0, 1.0, 2.0));
    let (err, scale) = (scalar(&it, "err"), scalar(&it, "scale"));
    eprintln!("system: err {err:.2e} of {scale:.3e}, steady err {:.2e}", scalar(&it, "serr"));
    assert!(err < 1e-3 * scale, "err {err} scale {scale}");
    assert!(scalar(&it, "serr") < 1e-6 * scale);
    // equation 2 is only heated through the exchange: it lags equation 1
    let y = num(&it, "y");
    assert!(y[1] < y[0] && y[1] > 0.0, "{y:?}");
}

#[test]
fn a_3d_block_follows_the_full_model() {
    // a unit cube, its bottom (face 1) held at 0, a flux w = 1 into the top (face 2): outputs
    // u at the centre and the mean over the top face; steady state u = z
    let it = run(
        r#"
        function m = cube()
            m = createpde(); m.Geometry = multicuboid(1, 1, 1);
            generateMesh(m, "Hmax", 0.3, "GeometricOrder", "linear");
            specifyCoefficients(m, "m", 0, "d", 1, "c", 1, "a", 0, "f", 0);
            applyBoundaryCondition(m, "dirichlet", "Face", 1, "u", 0);
        end
        full = cube(); applyBoundaryCondition(full, "neumann", "Face", 2, "g", 1);
        setInitialConditions(full, 0);
        full.SolverOptions.RelativeTolerance = 1e-6; full.SolverOptions.AbsoluteTolerance = 1e-9;
        t = [0.05 0.2 0.5 2];
        res = solvepde(full, [0 t]);
        ref = interpolateSolution(res, 0, 0, 0.5, 2:5); ref = ref(:)';
        sys = pdeReduce(cube(), "FluxInputs", 2, "OutputPoints", [0; 0; 0.5], "OutputFaces", 2);
        [A, B, C, D] = ssdata(sys); lam = -diag(A);
        y = zeros(2, numel(t));
        for k = 1:numel(t), y(:, k) = C*(B .* (1 - exp(-lam*t(k))) ./ lam) + D; end
        err = max(abs(y(1, :) - ref));
        steady = C*(B ./ lam) + D;
        nx = size(A, 1);
    "#,
    );
    assert_eq!(scalar(&it, "nx"), 20.0);
    let s = num(&it, "steady");
    // linear elements reproduce u = z exactly
    assert!((s[0] - 0.5).abs() < 1e-6 && (s[1] - 1.0).abs() < 1e-6, "{s:?}");
    let err = scalar(&it, "err");
    eprintln!("3-D: err {err:.2e}");
    assert!(err < 1e-4, "err {err}");
}

#[test]
fn errors_of_systems_and_3d() {
    for (src, want) in [
        (
            "m = createpde(2); geometryFromEdges(m, decsg([3 4 0 1 1 0 0 0 1 1]')); generateMesh(m, \"Hmax\", 0.3); specifyCoefficients(m, \"m\", 0, \"d\", 1, \"c\", 1, \"a\", 0, \"f\", [0; 0]); pdeReduce(m, \"FluxInputs\", 1, \"OutputPoints\", [0.5; 0.5], \"InputEquations\", 3)",
            "equation 3 does not exist",
        ),
        (
            "m = createpde(2); geometryFromEdges(m, decsg([3 4 0 1 1 0 0 0 1 1]')); generateMesh(m, \"Hmax\", 0.3); specifyCoefficients(m, \"m\", 0, \"d\", 1, \"c\", 1, \"a\", 0, \"f\", [0; 0]); pdeReduce(m, \"FluxInputs\", {1, 2}, \"OutputPoints\", [0.5; 0.5], \"InputEquations\", [1 2 1])",
            "InputEquations has 3 entries for 2",
        ),
        (
            "m = createpde(); m.Geometry = multicuboid(1, 1, 1); generateMesh(m, \"Hmax\", 0.5); specifyCoefficients(m, \"m\", 0, \"d\", 1, \"c\", 1, \"a\", 0, \"f\", 0); pdeReduce(m, \"FluxInputs\", 2, \"OutputEdges\", 1)",
            "no edges",
        ),
        (
            "m = createpde(); m.Geometry = multicuboid(1, 1, 1); generateMesh(m, \"Hmax\", 0.5); specifyCoefficients(m, \"m\", 0, \"d\", 1, \"c\", 1, \"a\", 0, \"f\", 0); pdeReduce(m, \"FluxInputs\", 7, \"OutputCells\", 1)",
            "face 7 does not exist",
        ),
        (
            "m = createpde(); m.Geometry = multicuboid(1, 1, 1); generateMesh(m, \"Hmax\", 0.5); specifyCoefficients(m, \"m\", 0, \"d\", 1, \"c\", 1, \"a\", 0, \"f\", 0); pdeReduce(m, \"FluxInputs\", 2, \"OutputPoints\", [0.5; 0.5])",
            "[x; y; z]",
        ),
    ] {
        let mut it = Interpreter::new();
        let e = it.eval(src).unwrap_err().to_string();
        assert!(e.contains(want), "{src}\n{e}");
    }
}

#[test]
fn the_rust_entry_and_the_block_picture() {
    use numera_core::pde::reduce::{picture, reduce_value, Input, Output, Spec};
    let mut it = run(&format!(
        r#"{HEAT}
        model = heat(0.2);
        sys = pdeReduce(model, "ValueInputs", 4, "FluxInputs", 2, "OutputPoints", [0.5; 0.5], "OutputEdges", 2, "Modes", 8);
        [A, B, C, D] = ssdata(sys);
        cube = createpde(); cube.Geometry = multicuboid(1, 1, 1); generateMesh(cube, "Hmax", 0.5);
        specifyCoefficients(cube, "m", 0, "d", 1, "c", 1, "a", 0, "f", 0);
    "#
    ));
    let spec = Spec { inputs: vec![Input::Value(vec![4], 0), Input::Flux(vec![2], 0)], outputs: vec![Output::Point(vec![0.5, 0.5], 0), Output::BoundaryMean(vec![2], 0)], modes: 8, static_correction: true };
    let model = it.get_var("model").unwrap().clone();
    let r = reduce_value(&mut it, &model, &spec).unwrap();
    for (name, m) in [("A", &r.a), ("B", &r.b), ("C", &r.c), ("D", &r.d)] {
        let want = num(&it, name);
        assert_eq!(m.data.len(), want.len(), "{name}");
        assert!(m.data.iter().zip(&want).all(|(a, b)| (a - b).abs() <= 1e-12 * (1.0 + b.abs())), "{name}");
    }
    let svg = picture(&model, &spec).unwrap();
    assert!(svg.starts_with("<svg") && svg.ends_with("</svg>"));
    assert!(svg.contains(r##"stroke="#e4572e""##) && svg.contains(r##"stroke="#2e86de""##), "the two inputs' edges");
    assert!(svg.contains("<circle") && svg.contains(">y1<") && svg.contains(">y2<") && svg.contains(">2<"));
    assert!(svg.len() < 40_000, "{} bytes", svg.len());
    // 3-D: boundary faces shaded for a flux input on the top
    let cube = it.get_var("cube").unwrap().clone();
    let spec3 = Spec { inputs: vec![Input::Flux(vec![2], 0)], outputs: vec![Output::Point(vec![0.0, 0.0, 0.5], 0)], modes: 5, static_correction: false };
    let svg3 = picture(&cube, &spec3).unwrap();
    assert!(svg3.contains(r##"fill="#e4572e""##) && svg3.contains(">y1<"));
    assert!(picture(it.get_var("A").unwrap(), &spec3).is_err());
}

#[test]
fn an_inline_model_is_the_same_as_the_script() {
    use numera_core::matrix::Matrix;
    use numera_core::pde::reduce::{inline_model, reduce_value, Inline, Input, Output, Spec};
    // a square with a round hole (S1 − S2), held at 0 on the hole's four arcs
    let mut it = run(
        r#"
        gd = [3 4 0 1 1 0 0 0 1 1; 1 0.5 0.5 0.2 0 0 0 0 0 0]';
        m = createpde(); geometryFromEdges(m, decsg(gd, "S1-S2"));
        generateMesh(m, "Hmax", 0.15);
        specifyCoefficients(m, "m", 0, "d", 2, "c", 1.5, "a", 0, "f", 0);
        applyBoundaryCondition(m, "dirichlet", "Edge", 5:8, "u", 0);
        ne = m.Geometry.NumEdges;
    "#,
    );
    assert_eq!(scalar(&it, "ne"), 8.0);
    let gd = it.get_var("gd").unwrap().to_matrix().unwrap();
    let spec = Inline { geometry: Matrix::new(gd.rows, gd.cols, gd.data.to_vec()), formula: Some("S1-S2".into()), hmax: Some(0.15), m: 0.0, d: 2.0, c: 1.5, a: 0.0, fixed: vec![5, 6, 7, 8] };
    let inline = inline_model(&mut it, &spec).unwrap();
    let script = it.get_var("m").unwrap().clone();
    let red = Spec { inputs: vec![Input::Flux(vec![2], 0)], outputs: vec![Output::Point(vec![0.9, 0.5], 0)], modes: 6, static_correction: true };
    let (a, b) = (reduce_value(&mut it, &inline, &red).unwrap(), reduce_value(&mut it, &script, &red).unwrap());
    for (x, y) in [(&a.a, &b.a), (&a.b, &b.b), (&a.c, &b.c), (&a.d, &b.d)] {
        assert!(x.data.iter().zip(y.data.iter()).all(|(p, q)| (p - q).abs() <= 1e-12 * (1.0 + q.abs())));
    }
    // errors name the step
    let bad = Inline { formula: Some("S1-S9".into()), ..spec };
    assert!(inline_model(&mut it, &bad).unwrap_err().message.contains("S9"));
}
