//! Sparse matrices of roadmap phase 8: construction, arithmetic that keeps the sparse
//! form, sparse direct solves, iterative solvers and partial eigen/singular values,
//! checked against full-matrix answers and a Poisson problem with a known solution.

use numera_core::{Interpreter, Value};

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
fn sparse(it: &Interpreter, n: &str) -> bool {
    matches!(it.get_var(n), Some(Value::Sparse(_)))
}
fn close(a: &[f64], b: &[f64], tol: f64) {
    assert_eq!(a.len(), b.len(), "{a:?} vs {b:?}");
    for (x, y) in a.iter().zip(b) {
        assert!((x - y).abs() <= tol * y.abs().max(1.0), "{a:?} vs {b:?}");
    }
}

#[test]
fn construction_and_queries() {
    let it = run(r#"
        S = sparse([1 2 3 1], [1 2 3 1], [4 5 6 1], 4, 4);
        F = full(S);
        n = nnz(S); sp = issparse(S); spf = issparse(F);
        I = speye(3); E = spdiags([1 2 3; 4 5 6; 7 8 9], [-1 0 1], 3, 3);
        Ef = full(E);
        [i, j, v] = find(S);
        k = find(S);
        B = spdiags(E, 0);   % the main diagonal: column 2 of the B that built E
        Z = sparse(2, 3); nz = nnz(Z); [zr, zc] = size(Z);
        G = numgrid("S", 5); D = delsq(G); dn = size(D, 1);
        P = gallery("poisson", 3); Pd = full(P(1:2, 1:4));
    "#);
    assert!(sparse(&it, "S") && sparse(&it, "I") && sparse(&it, "E") && sparse(&it, "D") && sparse(&it, "P"));
    assert!(!sparse(&it, "F"));
    // duplicates are summed: (1,1) = 4 + 1
    close(&num(&it, "F"), &[5., 0., 0., 0., 0., 5., 0., 0., 0., 0., 6., 0., 0., 0., 0., 0.], 0.0);
    assert_eq!(scalar(&it, "n"), 3.0);
    assert_eq!((scalar(&it, "sp"), scalar(&it, "spf")), (1.0, 0.0));
    close(&num(&it, "i"), &[1., 2., 3.], 0.0);
    close(&num(&it, "j"), &[1., 2., 3.], 0.0);
    close(&num(&it, "v"), &[5., 5., 6.], 0.0);
    close(&num(&it, "k"), &[1., 6., 11.], 0.0);
    close(&num(&it, "B"), &[2., 5., 8.], 0.0);
    assert_eq!((scalar(&it, "nz"), scalar(&it, "zr"), scalar(&it, "zc")), (0.0, 2.0, 3.0));
    assert_eq!(scalar(&it, "dn"), 9.0);
    close(&num(&it, "Pd"), &[4., -1., -1., 4., 0., -1., -1., 0.], 0.0);
}

#[test]
fn spdiags_follows_matlab_layout() {
    // m >= n: S(i, j) = B(j, k) on diagonal d(k)
    let it = run("B = [1 2 3; 4 5 6; 7 8 9]; S = full(spdiags(B, [-1 0 1], 3, 3));");
    let s = num(&it, "S");
    let b = [[1., 2., 3.], [4., 5., 6.], [7., 8., 9.]];
    for i in 0..3 {
        for j in 0..3 {
            let d = j as i64 - i as i64;
            let expect = match d {
                -1 => b[j][0],
                0 => b[j][1],
                1 => b[j][2],
                _ => 0.0,
            };
            assert_eq!(s[j * 3 + i], expect, "S({}, {})", i + 1, j + 1);
        }
    }
}

#[test]
fn arithmetic_keeps_sparse_form_and_matches_full() {
    let it = run(r#"
        rng(1);
        A = sprandn(30, 30, 0.1) + 5*speye(30); B = sprand(30, 30, 0.1);
        Af = full(A); Bf = full(B); x = randn(30, 2);
        S1 = A + B; S2 = A - 2*B; S3 = A * B; S4 = A .* B; S5 = A'; S6 = -A; S7 = A / 4; S8 = A .^ 2;
        S9 = kron(speye(2), A); S10 = A(3:7, [2 9 9]); S11 = tril(A); S12 = abs(A);
        d1 = full(S1) - (Af + Bf); d2 = full(S2) - (Af - 2*Bf); d3 = full(S3) - Af*Bf;
        d4 = full(S4) - Af.*Bf; d5 = full(S5) - Af'; d6 = full(S6) + Af; d7 = full(S7) - Af/4;
        d8 = full(S8) - Af.^2; d9 = full(S9) - kron(eye(2), Af); d10 = full(S10) - Af(3:7, [2 9 9]);
        d11 = full(S11) - tril(Af); d12 = full(S12) - abs(Af);
        y = A * x; yd = y - Af * x; z = x' * A; zd = z - x' * Af;
        sf = A + Af; sfd = sf - 2*Af;
        cmp = A > 0; ns = sum(A); nsd = full(ns) - sum(Af);
        e = A(4, 4) - Af(4, 4);
    "#);
    for s in ["S1", "S2", "S3", "S4", "S5", "S6", "S7", "S8", "S9", "S10", "S11", "S12", "ns"] {
        assert!(sparse(&it, s), "{s} should be sparse");
    }
    // sparse * full and sparse + full give full matrices, as in MATLAB
    for s in ["y", "z", "sf", "cmp"] {
        assert!(!sparse(&it, s), "{s} should be full");
    }
    for d in ["d1", "d2", "d3", "d4", "d5", "d6", "d7", "d8", "d9", "d10", "d11", "d12", "yd", "zd", "sfd", "nsd", "e"] {
        assert!(num(&it, d).iter().all(|v| v.abs() < 1e-12), "{d}");
    }
}

#[test]
fn indexed_assignment_and_deletion() {
    let it = run(r#"
        S = speye(4);
        S(2, 3) = 7; S(1, 1) = 0; S(5, 5) = 2;
        F = full(S); n = nnz(S);
        S(:, 2) = []; [r, c] = size(S);
        T = sparse(3, 3); T(:) = 1; tn = nnz(T);
    "#);
    assert!(sparse(&it, "S"));
    let f = num(&it, "F");
    assert_eq!(f.len(), 25);
    assert_eq!(f[0], 0.0);
    assert_eq!(f[2 * 5 + 1], 7.0);
    assert_eq!(f[4 * 5 + 4], 2.0);
    assert_eq!(scalar(&it, "n"), 5.0);
    assert_eq!((scalar(&it, "r"), scalar(&it, "c")), (5.0, 4.0));
    assert_eq!(scalar(&it, "tn"), 9.0);
}

/// −∇²u = 2π² sin(πx) sin(πy) on the unit square, u = 0 on the boundary: u = sin(πx) sin(πy),
/// with an O(h²) discretization error.
#[test]
fn poisson_direct_and_iterative_solvers() {
    let it = run(r#"
        n = 40; h = 1/(n+1); e = ones(n, 1);
        T = spdiags([-e 2*e -e], -1:1, n, n) / h^2;
        A = kron(speye(n), T) + kron(T, speye(n));
        [X, Y] = meshgrid((1:n)*h);
        exact = sin(pi*X(:)) .* sin(pi*Y(:));
        f = 2*pi^2*exact;
        u = A \ f;
        err = max(abs(u - exact));
        b = ones(n^2, 1); ud = A \ b;
        L = ichol(A);
        [x1, fl1, rr1, it1] = pcg(A, b, 1e-10, 500, L, L');
        [x2, fl2, rr2, it2] = pcg(A, b, 1e-10, 500);
        [x3, fl3] = gmres(A, b, 30, 1e-10, 50);
        [Li, Ui] = ilu(A);
        [x4, fl4] = bicgstab(A, b, 1e-10, 300, Li, Ui);
        [x5, fl5] = gmres(@(v) A*v, b, [], 1e-10, 400, @(r) r ./ full(diag(A)));
        e1 = norm(x1 - ud)/norm(ud); e2 = norm(x2 - ud)/norm(ud); e3 = norm(x3 - ud)/norm(ud);
        e4 = norm(x4 - ud)/norm(ud); e5 = norm(x5 - ud)/norm(ud);
    "#);
    let h: f64 = 1.0 / 41.0;
    let err = scalar(&it, "err");
    assert!(err < 2.0 * h * h && err > 0.05 * h * h, "Poisson error {err} vs h² {}", h * h);
    for (fl, e) in [("fl1", "e1"), ("fl2", "e2"), ("fl3", "e3"), ("fl4", "e4"), ("fl5", "e5")] {
        assert_eq!(scalar(&it, fl), 0.0, "{fl}");
        assert!(scalar(&it, e) < 1e-7, "{e} = {}", scalar(&it, e));
    }
    assert!(scalar(&it, "it1") < scalar(&it, "it2"), "ichol should cut the CG iterations");
}

#[test]
fn nonsymmetric_and_least_squares_solves() {
    let it = run(r#"
        rng(3);
        A = sprandn(50, 50, 0.08) + 10*speye(50); b = randn(50, 1);
        x = A \ b; r = norm(A*x - b);
        C = [A; sprandn(10, 50, 0.2)]; c = randn(60, 1);
        y = C \ c; yf = full(C) \ c; dy = norm(y - yf);
        B = randn(2, 50); z = B / A; dz = norm(z*A - B);
    "#);
    assert!(scalar(&it, "r") < 1e-10);
    assert!(scalar(&it, "dy") < 1e-9);
    assert!(scalar(&it, "dz") < 1e-10);
}

#[test]
fn iterative_solver_flags_and_shapes() {
    let mut it = Interpreter::new();
    let out = it.eval(r#"
        n = 100; e = ones(n,1); A = spdiags([-e 2*e -e], -1:1, n, n); b = A * ones(n,1);
        [x, flag, relres, iter, resvec] = pcg(A, b, 1e-12, 5);
        x0 = pcg(A, b, 1e-12, 5);
    "#)
    .unwrap();
    assert_eq!(scalar(&it, "flag"), 1.0);
    assert!(scalar(&it, "relres") > 1e-12);
    assert_eq!(scalar(&it, "iter"), 5.0);
    assert_eq!(num(&it, "resvec").len(), 6);
    // without the flag output, a warning says that it did not converge
    assert!(out.contains("pcg stopped"), "{out}");
}

#[test]
fn eigs_and_svds_match_full_decompositions() {
    let it = run(r#"
        n = 20; e = ones(n,1);
        T = spdiags([-e 2*e -e], -1:1, n, n);
        A = kron(speye(n), T) + kron(T, speye(n));       % 400×400, symmetric, with repeated eigenvalues
        ev = sort(eig(full(A)));
        dl = eigs(A, 5);                                 % largest magnitude
        ds = eigs(A, 4, "smallestabs");
        dsig = eigs(A, 3, 1.0);                          % nearest 1
        dsa = eigs(A, 3, "smallestreal");
        [V, D] = eigs(A, 3, "smallestabs"); res = norm(A*V - V*D);
        s = svds(A, 4); sf = svd(full(A));
        rng(2); N = sprandn(200, 200, 0.03) + spdiags((1:200)', 0, 200, 200);
        dn = eigs(N, 3); en = eig(full(N)); [~, k] = sort(abs(en), "descend"); en3 = en(k(1:3));
        R = sprandn(150, 80, 0.05); sr = svds(R, 3); srf = svd(full(R));
    "#);
    let ev = num(&it, "ev");
    let n = ev.len();
    close(&num(&it, "dl"), &[ev[n - 1], ev[n - 2], ev[n - 3], ev[n - 4], ev[n - 5]], 1e-9);
    close(&num(&it, "ds"), &ev[..4], 1e-9);
    close(&num(&it, "dsa"), &ev[..3], 1e-8);
    let mut near: Vec<f64> = ev.clone();
    near.sort_by(|a, b| (a - 1.0).abs().total_cmp(&(b - 1.0).abs()));
    close(&num(&it, "dsig"), &near[..3], 1e-9);
    assert!(scalar(&it, "res") < 1e-9);
    close(&num(&it, "s"), &num(&it, "sf")[..4], 1e-9);
    let (dn, en) = (num(&it, "dn"), num(&it, "en3"));
    let mag = |v: &[f64]| v.iter().map(|x| x.abs()).collect::<Vec<_>>();
    close(&mag(&dn[..3]), &mag(&en[..3]), 1e-8);
    close(&num(&it, "sr"), &num(&it, "srf")[..3], 1e-9);
}

#[test]
fn display_and_errors() {
    let mut it = Interpreter::new();
    let out = it.eval("S = sparse([1 2], [1 2], [3 4])").unwrap();
    assert!(out.contains("(1,1)") && out.contains("(2,2)"), "{out}");
    assert!(it.eval("x = sparse(2, 2) \\ [1; 2];").is_err());
    assert!(it.eval("ichol(sparse([1 2; 2 1]))").is_err());
    // generalized problems are supported since the "Next" round
    it.eval("d = eigs(speye(3), 2*speye(3));").unwrap();
    assert!(it.get_var("d").unwrap().to_matrix().unwrap().data.iter().all(|&x| (x - 0.5).abs() < 1e-12));
}
