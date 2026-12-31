use numera_core::{Interpreter, Value};

fn run(src: &str) -> Interpreter {
    let mut it = Interpreter::new();
    if let Err(e) = it.eval(src) {
        panic!("{src}\n{e}");
    }
    it
}
fn num(it: &Interpreter, n: &str) -> Vec<f64> {
    it.get_var(n).unwrap().to_matrix().unwrap().data.into_vec()
}
fn close(a: &[f64], b: &[f64]) {
    assert_eq!(a.len(), b.len(), "{a:?} vs {b:?}");
    for (x, y) in a.iter().zip(b) {
        assert!((x - y).abs() < 1e-9, "{a:?} vs {b:?}");
    }
}

#[test]
fn arithmetic_and_precedence() {
    let it = run("a = 1 + 2 * 3; b = -2^2; c = 2^-1; d = (1:3)'; f = 10 - 2 - 3;");
    close(&num(&it, "a"), &[7.0]);
    close(&num(&it, "b"), &[-4.0]);
    close(&num(&it, "c"), &[0.5]);
    close(&num(&it, "d"), &[1.0, 2.0, 3.0]);
    close(&num(&it, "f"), &[5.0]);
}

#[test]
fn matrices_and_linear_algebra() {
    let it = run("A = [4 -2; 1 1]; b = [2; 3]; x = A \\ b; I = A * inv(A); d = det(A); B = A';");
    close(&num(&it, "x"), &[4.0 / 3.0, 5.0 / 3.0]);
    close(&num(&it, "I"), &[1.0, 0.0, 0.0, 1.0]);
    close(&num(&it, "d"), &[6.0]);
    close(&num(&it, "B"), &[4.0, -2.0, 1.0, 1.0]); // column-major of [4 1; -2 1]
}

#[test]
fn indexing() {
    let it = run(
        "A = [1 2 3; 4 5 6; 7 8 9]; r = A(2, :); c = A(:, end); e = A(end); l = A(A > 6)'; \
         v = []; v(3) = 5; A(1, 1) = 100; w = 1:5; w([1 2]) = [];",
    );
    close(&num(&it, "r"), &[4.0, 5.0, 6.0]);
    close(&num(&it, "c"), &[3.0, 6.0, 9.0]);
    close(&num(&it, "e"), &[9.0]);
    close(&num(&it, "l"), &[7.0, 8.0, 9.0]);
    close(&num(&it, "v"), &[0.0, 0.0, 5.0]);
    assert_eq!(num(&it, "A")[0], 100.0);
    close(&num(&it, "w"), &[3.0, 4.0, 5.0]);
    let it = run("v = 1:6; m = v(v > 3); s = size(m);");
    close(&num(&it, "s"), &[1.0, 3.0]);
}

#[test]
fn control_flow_and_functions() {
    let it = run(
        "function y = fact(n)\n  if n <= 1\n    y = 1;\n  else\n    y = n * fact(n - 1);\n  end\nend\n\
         s = 0; for k = 1:10, if mod(k, 2) == 0, continue; end, s = s + k; end\n\
         i = 0; while true, i = i + 1; if i >= 4, break, end, end\n\
         f5 = fact(5);\n\
         function [mn, mx] = range2(v)\n  mn = min(v); mx = max(v);\nend\n\
         [lo, hi] = range2([3 9 1]);",
    );
    close(&num(&it, "s"), &[25.0]);
    close(&num(&it, "i"), &[4.0]);
    close(&num(&it, "f5"), &[120.0]);
    close(&num(&it, "lo"), &[1.0]);
    close(&num(&it, "hi"), &[9.0]);
}

#[test]
fn anonymous_functions_and_ode() {
    let it = run("k = 3; f = @(x) k * x.^2; y = f([1 2]); g = @sin; z = g(0); \
                  [t, x] = ode45(@(t, x) -x, [0 1], 1); xe = x(end);");
    close(&num(&it, "y"), &[3.0, 12.0]);
    close(&num(&it, "z"), &[0.0]);
    assert!((num(&it, "xe")[0] - (-1.0f64).exp()).abs() < 1e-3);
}

#[test]
fn strings_and_printf() {
    let mut it = Interpreter::new();
    let out = it.eval("name = \"world\"; fprintf(\"hello %s, %5.2f|%d\\n\", name, pi, 42)").unwrap();
    assert_eq!(out, "hello world,  3.14|42\n");
    let out = it.eval("fprintf(\"%d \", [1 2 3])").unwrap();
    assert_eq!(out, "1 2 3 ");
    let out = it.eval("s = 'it''s'; disp(s)").unwrap();
    assert_eq!(out, "it's\n");
}

#[test]
fn display_format() {
    let mut it = Interpreter::new();
    assert_eq!(it.eval("x = 5").unwrap(), "x = 5\n");
    assert_eq!(it.eval("[1 2; 3 4]").unwrap(), "ans =\n\n   1   2\n   3   4\n\n");
    assert_eq!(it.eval("y = 1;").unwrap(), "");
}

#[test]
fn friendly_errors() {
    let mut it = Interpreter::new();
    let e = it.eval("x = [1 2 3] * [4 5 6]").unwrap_err();
    assert!(e.hint.unwrap().contains(".*"));
    let e = it.eval("y = sinn(1)").unwrap_err();
    assert!(e.hint.unwrap().contains("sin"));
    let e = it.eval("a = 1;\nb = a(3)").unwrap_err();
    assert_eq!(e.line, Some(2));
}

#[test]
fn plots_produce_svg() {
    let mut it = Interpreter::new();
    it.eval("x = linspace(0, 6, 50); plot(x, [sin(x); cos(x)], \"title\", \"waves\", \"legend\", \"sin, cos\")").unwrap();
    let figs = it.take_figures();
    assert_eq!(figs.len(), 1);
    assert_eq!(figs[0].series.len(), 2);
    assert!(figs[0].to_svg().contains("waves"));
}

#[test]
fn logical_values() {
    let it = run("m = [1 5 3] > 2; c = class(m); n = sum(m);");
    assert_eq!(it.get_var("c"), Some(&Value::Char("logical".into())));
    close(&num(&it, "n"), &[2.0]);
}

#[test]
fn linear_algebra_backend() {
    let it = run(
        "A = [2 -1 0; -1 2 -1; 0 -1 2];\n\
         ev = eig(A);\n\
         [V, D] = eig(A); recon = norm(V*D*V' - A);\n\
         s = svd([3 0; 0 4]);\n\
         r = rank([1 2; 2 4]);\n\
         c = cond([1 0; 0 1e-3]);\n\
         n2 = norm([3 0; 0 4]); nf = norm([3 0; 0 4], \"fro\");\n\
         R = chol(A); cr = norm(R'*R - A);\n\
         [Q, RR] = qr(A); qrr = norm(Q*RR - A);\n\
         [L, U, P] = lu(A); lur = norm(P*A - L*U);\n\
         p = pinv([1 2; 2 4]) * [1; 2];\n\
         x = [1 0; 1 1; 1 2] \\ [1; 3; 5];\n\
         E = expm([0 1; -1 0] * pi);\n\
         rt = roots([1 -3 2]);\n\
         cp = poly([1 2; 3 4]);\n\
         osc = eig([0 1; -4 0], \"parts\");\n\
         g = sort(eig([2 1; 0 3]));",
    );
    let r2 = 2f64.sqrt();
    close(&num(&it, "ev"), &[2.0 - r2, 2.0, 2.0 + r2]);
    assert!(num(&it, "recon")[0] < 1e-12);
    close(&num(&it, "s"), &[4.0, 3.0]);
    close(&num(&it, "r"), &[1.0]);
    assert!((num(&it, "c")[0] - 1000.0).abs() < 1e-6);
    close(&num(&it, "n2"), &[4.0]);
    close(&num(&it, "nf"), &[5.0]);
    assert!(num(&it, "cr")[0] < 1e-12 && num(&it, "qrr")[0] < 1e-12 && num(&it, "lur")[0] < 1e-12);
    close(&num(&it, "p"), &[0.2, 0.4]);
    close(&num(&it, "x"), &[1.0, 2.0]);
    let e = num(&it, "E"); // rotation by pi = -I
    assert!((e[0] + 1.0).abs() < 1e-9 && e[1].abs() < 1e-9 && e[2].abs() < 1e-9 && (e[3] + 1.0).abs() < 1e-9);
    let mut rt = num(&it, "rt");
    rt.sort_by(f64::total_cmp);
    close(&rt, &[1.0, 2.0]);
    close(&num(&it, "cp"), &[1.0, -5.0, -2.0]);
    let osc = num(&it, "osc"); // ±2i, column-major [re; re; im; im]
    assert!(osc[0].abs() < 1e-12 && osc[1].abs() < 1e-12 && (osc[2].abs() - 2.0).abs() < 1e-12);
    close(&num(&it, "g"), &[2.0, 3.0]);
}

#[test]
fn complex_eigenvalues_are_complex_values() {
    let mut it = Interpreter::new();
    assert_eq!(it.eval("e = eig([0 1; -1 0])").unwrap(), "e =\n\n   0 + 1i\n   0 - 1i\n\n");
    assert_eq!(it.eval("p = eig([0 1; -1 0], \"parts\")").unwrap(), "p =\n\n    0    1\n    0   -1\n\n");
    let e = it.eval("x = [1 2; 2 4] \\ [1; 2]").unwrap_err();
    assert!(e.message.contains("singular"));
}

#[test]
fn linear_algebra_empty_and_scalar() {
    let it = run(
        "d0 = det([]); i0 = size(inv([])); e0 = size(eig([])); s0 = size(svd([])); r0 = rank([]); n0 = norm([]);\n\
         p0 = size(pinv(zeros(0, 3))); c0 = size(chol([]));\n\
         d1 = det(5); i1 = inv(4); e1 = eig(3); s1 = svd(-2); r1 = chol(4); x1 = expm(1); b1 = 4 \\ 2;\n\
         [L1, U1, P1] = lu(5); k1 = cond(7);",
    );
    close(&num(&it, "d0"), &[1.0]);
    for v in ["i0", "e0", "s0", "c0"] {
        assert!(num(&it, v).contains(&0.0), "{v} should be empty");
    }
    close(&num(&it, "p0"), &[3.0, 0.0]);
    close(&num(&it, "r0"), &[0.0]);
    close(&num(&it, "n0"), &[0.0]);
    close(&num(&it, "d1"), &[5.0]);
    close(&num(&it, "i1"), &[0.25]);
    close(&num(&it, "e1"), &[3.0]);
    close(&num(&it, "s1"), &[2.0]);
    close(&num(&it, "r1"), &[2.0]);
    close(&num(&it, "x1"), &[std::f64::consts::E]);
    close(&num(&it, "b1"), &[0.5]);
    close(&num(&it, "L1"), &[1.0]);
    close(&num(&it, "U1"), &[5.0]);
    close(&num(&it, "P1"), &[1.0]);
    close(&num(&it, "k1"), &[1.0]);
}

#[test]
fn linear_algebra_errors_are_clear() {
    let mut it = Interpreter::new();
    for f in ["det", "inv", "chol", "lu", "eig", "expm"] {
        let e = it.eval(&format!("{f}([1 2 3; 4 5 6])")).unwrap_err();
        assert!(e.message.contains("square"), "{f}: {}", e.message);
    }
    let e = it.eval("chol([1 2; 2 1])").unwrap_err();
    assert!(e.message.contains("positive definite"), "{}", e.message);
    let e = it.eval("chol([1 2; 3 4])").unwrap_err();
    assert!(e.message.contains("symmetric"), "{}", e.message);
    // Rank-deficient least squares: no Inf/NaN, a clear error pointing at pinv.
    for a in ["[1 1; 1 1; 1 1]", "[1 2; 2 4; 3 6]"] {
        let e = it.eval(&format!("x = {a} \\ [1; 2; 3]")).unwrap_err();
        assert!(e.message.contains("rank deficient"), "{}", e.message);
        assert!(e.hint.unwrap().contains("pinv"));
    }
    let e = it.eval("x = [1 2 3; 4 5 6] \\ [1; 2]").unwrap_err();
    assert!(e.hint.unwrap().contains("pinv"));
    assert_eq!(it.eval("r = roots([1 0 1])").unwrap(), "r =\n\n   0 + 1i\n   0 - 1i\n\n");
}

#[test]
fn linear_algebra_factorizations_and_polynomials() {
    let it = run(
        "A = [1 2 0; 3 1 4; 0 5 2];\n\
         [L, U] = lu(A); lur = norm(L*U - A); up = norm([U(2,1) U(3,1) U(3,2)]);\n\
         [L3, U3, P3] = lu(A); same = norm(P3'*L3 - L);\n\
         x = pinv([1 1; 1 1; 1 1]) * [1; 2; 3];\n\
         d = [0.5 -1 2]; E = expm(diag(d)); Ed = diag(E)'; off = norm(E - diag(diag(E)));\n\
         rz = roots([1 -1 0 0]);\n\
         rl = roots([0 0 2 -4]);\n\
         p = [1 -6 11 -6]; back = poly(roots(p));\n\
         p2 = [1 -2 -5 6]; back2 = poly(roots(p2));\n\
         k = roots([3]);",
    );
    assert!(num(&it, "lur")[0] < 1e-12, "[L, U] = lu(A) must give A = L*U");
    assert!(num(&it, "same")[0] < 1e-12);
    // The two-output L is a row permutation of a unit lower-triangular matrix: U stays upper triangular.
    assert_eq!(num(&it, "up")[0], 0.0);
    close(&num(&it, "x"), &[1.0, 1.0]);
    close(&num(&it, "Ed"), &[0.5f64.exp(), (-1.0f64).exp(), 2.0f64.exp()]);
    assert!(num(&it, "off")[0] < 1e-12);
    let mut rz = num(&it, "rz");
    rz.sort_by(f64::total_cmp);
    close(&rz, &[0.0, 0.0, 1.0]);
    close(&num(&it, "rl"), &[2.0]);
    close(&num(&it, "back"), &[1.0, -6.0, 11.0, -6.0]);
    close(&num(&it, "back2"), &[1.0, -2.0, -5.0, 6.0]);
    assert!(num(&it, "k").is_empty());
}

#[test]
fn run_executes_a_script_in_the_workspace() {
    let path = std::env::temp_dir().join(format!("numera_run_{}.nm", std::process::id()));
    std::fs::write(&path, "y = x * 2;\nfprintf(\"y is %d\\n\", y);\n").unwrap();
    let mut it = Interpreter::new();
    let out = it.eval(&format!("x = 21;\nrun('{}')\nz = y + 1;", path.display())).unwrap();
    assert_eq!(out, "y is 42\n");
    close(&num(&it, "z"), &[43.0]);
    let e = it.eval("run(\"/definitely/not/here.nm\")").unwrap_err();
    assert!(e.message.contains("cannot read"));
    let _ = std::fs::remove_file(path);
}

#[test]
fn latex_in_labels_and_show() {
    let mut it = Interpreter::new();
    // backslashes inside $…$ survive double-quoted strings; outside, \n is still a newline
    it.eval(r#"s = "$\theta + \nu$\n";"#).unwrap();
    match it.get_var("s").unwrap() {
        Value::Str(s) => assert_eq!(s, "$\\theta + \\nu$\n"),
        other => panic!("{other:?}"),
    }
    it.eval(r#"x = linspace(0, 1, 5); plot(x, x.^2, "title", "Response $\omega_n^2$", "xlabel", 't [s]', "legend", "$x_{1,2}$")"#).unwrap();
    let svg = it.take_figures()[0].to_svg();
    assert!(svg.contains("ω") && svg.contains(">Response<") && svg.contains(">t [s]<"));
    assert!(svg.contains(">1,2<") || svg.contains(">1<"), "legend kept its comma inside math");
    it.eval("show('A', [1 2; 3 4]); show('E = mc^2')").unwrap();
    let figs = it.take_figures();
    assert_eq!(figs.len(), 2);
    let m = figs[0].to_svg();
    assert!(m.starts_with("<svg") && m.contains("polyline") && m.contains(">A<"));
    it.eval(r#"f = sprintf('G(s) = \frac{1}{%s}', latex([1 2], 's')); g = sprintf('$\theta = %g$\n', 2);"#).unwrap();
    match (it.get_var("f").unwrap(), it.get_var("g").unwrap()) {
        (Value::Char(f), Value::Char(g)) => {
            assert_eq!(f, "G(s) = \\frac{1}{s + 2}");
            assert_eq!(g, "$\\theta = 2$\n");
        }
        other => panic!("{other:?}"),
    }
    it.eval("p = latex([1 -3 2], 's'); q = latex(1.5e-6);").unwrap();
    match (it.get_var("p").unwrap(), it.get_var("q").unwrap()) {
        (Value::Char(p), Value::Str(q)) => {
            assert_eq!(p, "s^{2} - 3 s + 2");
            assert_eq!(q, "1.5 \\times 10^{-6}");
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn generalized_eigenvalues_use_b() {
    let mut it = Interpreter::new();
    it.eval(
        "A = [1 2; 3 4]; B = [2 0; 0 1]; e = sort(eig(A, B)); want = sort(eig(inv(B) * A));\n\
         [V, D] = eig(A, B); r = norm(A*V - B*V*D);\n\
         S = [2 1; 1 3]; M = [4 1; 1 2]; s = eig(S, M); [Vs, Ds] = eig(S, M); rs = norm(S*Vs - M*Vs*Ds); o = norm(Vs'*M*Vs - eye(2));\n\
         R = [0 1; -1 0]; [Vc, Dc] = eig(R, B); rc = norm(abs(R*Vc - B*Vc*Dc)); p = eig(R, B, \"parts\");\n\
         g = sort(eig([1 2; 3 4], [1 0; 0 0])); same = norm(sort(eig(A, eye(2))) - sort(eig(A))); z = size(eig([], []));\n\
         sc = eig(6, 2); ind = sort(eig([1 0; 0 2], [1 0; 0 -1]));",
    )
    .unwrap();
    close(&num(&it, "e"), &num(&it, "want"));
    close(&num(&it, "e"), &[(4.5 - 24.25f64.sqrt()) / 2.0, (4.5 + 24.25f64.sqrt()) / 2.0]);
    for zero in ["r", "rs", "o", "rc", "same"] {
        assert!(num(&it, zero)[0].abs() < 1e-12, "{zero} = {:?}", num(&it, zero));
    }
    // det(S - l*M) = (2 - 4l)(3 - 2l) - (1 - l)^2 = 7l^2 - 14l + 5
    close(&num(&it, "s"), &[(14.0 - 56f64.sqrt()) / 14.0, (14.0 + 56f64.sqrt()) / 14.0]);
    let p = num(&it, "p");
    assert!(p[0].abs() < 1e-12 && (p[2].abs() - 0.5f64.sqrt()).abs() < 1e-12, "{p:?}");
    let g = num(&it, "g");
    assert!((g[0] + 0.5).abs() < 1e-12 && g[1].is_infinite(), "{g:?}");
    close(&num(&it, "sc"), &[3.0]);
    close(&num(&it, "ind"), &[-2.0, 1.0]);
    // every size, with real and complex eigenvalues (faer's own wrapper panics on some)
    it.eval(
        "rng(7); worst = 0; for n = 1:12\n for k = 1:5\n P = randn(n); Q = randn(n); [V, D] = eig(P, Q);\n\
         worst = max([worst, max(max(abs(P*V - Q*V*D))) / (1 + max(max(abs(D))))]);\n end\n end",
    )
    .unwrap();
    assert!(num(&it, "worst")[0] < 1e-10, "{:?}", num(&it, "worst"));
    for bad in ["eig(A, eye(3))", "eig(A, [1 2 3])", "eig(A, \"typo\")", "eig(A, B, 1)", "eig(A, B, \"parts\", 1)"] {
        assert!(it.eval(bad).is_err(), "{bad} should fail");
    }
}

#[test]
fn eye_and_cell_stay_two_dimensional() {
    let mut it = Interpreter::new();
    // cell(2, 2, 3) is a 2×2×3 cell array since round 6 of the language work
    for f in ["eye"] {
        for args in ["2, 2, 3", "[2 2 3]", "2, 2, 1, 4", "2, 2, 0"] {
            let e = it.eval(&format!("{f}({args})")).unwrap_err();
            assert!(e.message.contains("two-dimensional"), "{f}({args}): {}", e.message);
        }
    }
    for f in ["zeros", "ones", "eye", "rand", "randn", "cell"] {
        // trailing sizes of 1 do not add a dimension
        it.eval(&format!("a = size({f}(2, 3, 1)); b = size({f}([2 3])); c = size({f}(2));")).unwrap();
        close(&num(&it, "a"), &[2.0, 3.0]);
        close(&num(&it, "b"), &[2.0, 3.0]);
        close(&num(&it, "c"), &[2.0, 2.0]);
    }
    for f in ["zeros", "ones", "rand", "randn", "NaN", "Inf", "true", "false"] {
        it.eval(&format!("a = size({f}(2, 2, 3)); b = size({f}([2 2 1 4])); c = size({f}(2, 2, 0));")).unwrap();
        close(&num(&it, "a"), &[2.0, 2.0, 3.0]);
        close(&num(&it, "b"), &[2.0, 2.0, 1.0, 4.0]);
        close(&num(&it, "c"), &[2.0, 2.0, 0.0]);
    }
    assert!(it.eval("reshape(1:8, 2, 2, 3)").is_err());
    assert!(it.eval("zeros(-1, 2)").is_err() && it.eval("zeros([1.5 2])").is_err());
}

#[test]
fn max_and_fill_functions_check_their_arguments() {
    let mut it = Interpreter::new();
    for bad in ["max([1 2], [], 0)", "max([1 2], 1, 1)", "max([1 2], [], \"typo\")", "max(1, [], 1, 2)", "min([1 2; 3 4], [1 2 3])", "NaN(2, 2, \"int8\")", "true(-1)"] {
        assert!(it.eval(bad).is_err(), "{bad} should fail");
    }
}

#[test]
fn eps_of_a_number_is_the_gap_to_the_next() {
    let it = run("a = eps(1) == eps; b = eps([1000 -2 0.5]); z = eps(0); n = eps(Inf);");
    close(&num(&it, "a"), &[1.0]);
    assert_eq!(num(&it, "b"), [2f64.powi(-43), 2f64.powi(-51), 2f64.powi(-53)]);
    assert_eq!(num(&it, "z"), [f64::from_bits(1)]);
    assert!(num(&it, "n")[0].is_nan());
}

#[test]
fn arguments_that_used_to_be_ignored_are_used() {
    for (code, want) in [
        ("x = round([1.23456 -2.346], 2);", vec![1.23, -2.35]),
        ("x = round(1234, -2);", vec![1200.0]),
        ("x = var([1 2; 3 5], 0, 2);", vec![0.5, 2.0]),
        ("x = var([1 2 3 4], 1);", vec![1.25]),
        ("x = std([1 2; 3 5], 1, 1);", vec![1.0, 1.5]),
        ("x = cumsum([1 2; 3 4], 2);", vec![1.0, 3.0, 3.0, 7.0]),
        ("x = sort([3 1; 2 4; 1 9]);", vec![1.0, 2.0, 3.0, 1.0, 4.0, 9.0]),
        ("x = sort([3 1; 2 4], 2, \"descend\");", vec![3.0, 4.0, 1.0, 2.0]),
        ("[s, x] = sort([3 1; 2 4], 2);", vec![2.0, 1.0, 1.0, 2.0]),
        ("x = size(ones(2, 3), 3);", vec![1.0]),
        ("x = find([0 1 1 1], 2);", vec![2.0, 3.0]),
        ("x = diag([1 2], 1);", vec![0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 2.0, 0.0]),
        ("x = diag([1 2; 3 4], -1);", vec![3.0]),
    ] {
        close(&num(&run(code), "x"), &want);
    }
    let it = run("a = num2str(pi, 8); b = num2str(pi, \"%.2f\");");
    assert_eq!(it.get_var("a").unwrap().as_str().unwrap(), "3.1415927");
    assert_eq!(it.get_var("b").unwrap().as_str().unwrap(), "3.14");
}

#[test]
fn clear_removes_only_the_named_variables() {
    let it = run("x = 1; y = 2; z = 3; clear x z");
    assert!(it.get_var("x").is_none() && it.get_var("z").is_none());
    close(&num(&it, "y"), &[2.0]);
    assert!(run("x = 1; y = 2; clear").variables().is_empty());
}

#[test]
fn too_many_arguments_is_an_error() {
    let mut it = Interpreter::new();
    let e = it.eval("eps(1, 2)").unwrap_err();
    assert_eq!(e.message, "eps takes one argument, got 2");
    it.eval("s = tf(\"s\"); G = 1 / (s + 1); syms x").unwrap();
    for bad in [
        "pi(2)", "sqrt(4, 2)", "lyap(1, 2, 3)", "sort([2 1], \"down\")", "std([1 2 3], 2)", "size([1 2], 0)", "svd([1 2; 3 4], \"econ\")",
        "isnan(1, 2)", "pole(G, 1)", "[y, t] = step(G, G)", "ss(G, 1)", "ctrb(ss(G), 1)", "latex(x, 1)", "limit(x, x, 0, \"left\", 1)", "year(datetime(\"now\"), 1)",
    ] {
        assert!(it.eval(bad).is_err(), "{bad} should fail");
    }
    // a function of one's own may reuse the name with other arguments
    it.eval("function y = trace(a, b)\n y = a + b;\nend\nt = trace(1, 2);").unwrap();
    close(&num(&it, "t"), &[3.0]);
}
