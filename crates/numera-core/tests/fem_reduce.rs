//! `pdeReduce`: a linear 2-D model reduced to its lowest modes, against the full transient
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
