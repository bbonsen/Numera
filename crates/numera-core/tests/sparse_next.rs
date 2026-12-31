//! Sparse additions of roadmap phase 8 "Next": generalized and function-handle eigs,
//! minres, lsqr and threshold ichol/ilu, checked against full decompositions.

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
fn close(a: &[f64], b: &[f64], tol: f64) {
    assert_eq!(a.len(), b.len(), "{a:?} vs {b:?}");
    for (x, y) in a.iter().zip(b) {
        assert!((x - y).abs() <= tol * y.abs().max(1.0), "{a:?} vs {b:?}");
    }
}

/// The references are the exact eigenvalues and a small dense eig(A, B): a dense 600×600 and a
/// 500×500 non-symmetric eig(A, B) took over 95% of this test's 60 s in a debug build (faer's
/// QZ is slow unoptimized; eigs itself takes 0.06 s in release). The dense eig(A, B) cannot drop
/// its eigenvectors to go faster: faer 0.24's eigenvalues-only QZ (gevd_real with no vectors)
/// returns zeros.
#[test]
fn generalized_eigs_for_stiffness_and_mass() {
    // 1-D linear elements on (0, 1): K x = λ M x has eigenvalues near (kπ)²
    let it = run(r#"
        n = 600; h = 1/(n+1); e = ones(n,1);
        K = spdiags([-e 2*e -e], -1:1, n, n)/h;
        M = spdiags([e 4*e e], -1:1, n, n)*h/6;
        % exact for linear elements: λj = (6/h²)(1 − cos jπh)/(2 + cos jπh) (no dense eig needed)
        c = cos((1:n)' * pi * h); ef = sort(6/h^2 * (1 - c) ./ (2 + c));
        d = eigs(K, M, 4, "smallestabs");
        [V, D] = eigs(K, M, 3, "smallestabs"); res = norm(K*V - M*V*D);
        dl = eigs(K, M, 2);
        ds = eigs(K, M, 3, 100);
        small = eigs(K(1:50,1:50), M(1:50,1:50), 3, "smallestabs");
        sf = sort(eig(full(K(1:50,1:50)), full(M(1:50,1:50))));
        % nonsymmetric A with B: compare with eig
        rng(4); N = sprandn(200, 200, 0.02) + spdiags((1:200)', 0, 200, 200); B = spdiags(1 + rand(200,1), 0, 200, 200);
        % reference: B is diagonal, so eig(B\N) (dense QZ in a debug build takes the slow unblocked
        % path, 17 s here; the QZ itself is checked on the 50×50 pencil above)
        dn = eigs(N, B, 3, 10.5); en = eig(full(B)\full(N)); [~, k] = sort(abs(en - 10.5)); en3 = en(k(1:3));
    "#);
    let ef = num(&it, "ef");
    let n = ef.len();
    close(&num(&it, "d"), &ef[..4], 1e-9);
    assert!(scalar(&it, "res") < 1e-6, "{}", scalar(&it, "res"));
    close(&num(&it, "dl"), &[ef[n - 1], ef[n - 2]], 1e-9);
    let mut near = ef.clone();
    near.sort_by(|a, b| (a - 100.0).abs().total_cmp(&(b - 100.0).abs()));
    close(&num(&it, "ds"), &near[..3], 1e-9);
    close(&num(&it, "small"), &num(&it, "sf")[..3], 1e-9);
    let mut dn = num(&it, "dn");
    let mut en = num(&it, "en3");
    dn.sort_by(f64::total_cmp);
    en.sort_by(f64::total_cmp);
    close(&dn, &en, 1e-8);
}

#[test]
fn function_handle_eigs() {
    let it = run(r#"
        n = 800; e = ones(n,1);
        A = spdiags([-e 2*e -e], -1:1, n, n);
        ev = sort(eig(full(A)));
        dl = eigs(@(x) A*x, n, 3, "largestabs", "IsFunctionSymmetric", true);
        ds = eigs(@(x) A\x, n, 3, "smallestabs", "IsFunctionSymmetric", true);
        dg = eigs(@(x) A*x, n, 3);                         % treated as nonsymmetric
        % a nonsymmetric operator, with complex eigenvalues
        rng(3); C = sprandn(300, 300, 0.02) + spdiags((1:300)'/30, 0, 300, 300);
        dc = eigs(@(x) C*x, 300, 4, "largestreal"); ec = eig(full(C)); [~, k] = sort(real(ec), "descend"); ec = ec(k(1:4));
        dcr = real(dc); dci = abs(imag(dc)); ecr = real(ec); eci = abs(imag(ec));
        dsi = eigs(@(x) C\x, 300, 3, 0); es = eig(full(C)); [~, k] = sort(abs(es)); es = es(k(1:3));
        dsir = sort(real(dsi)); esr = sort(real(es));
    "#);
    let ev = num(&it, "ev");
    let n = ev.len();
    close(&num(&it, "dl"), &[ev[n - 1], ev[n - 2], ev[n - 3]], 1e-9);
    close(&num(&it, "ds"), &ev[..3], 1e-9);
    close(&num(&it, "dg"), &[ev[n - 1], ev[n - 2], ev[n - 3]], 1e-7);
    close(&num(&it, "dcr"), &num(&it, "ecr"), 1e-8);
    close(&num(&it, "dci"), &num(&it, "eci"), 1e-8);
    close(&num(&it, "dsir"), &num(&it, "esr"), 1e-8);
}

#[test]
fn minres_solves_symmetric_indefinite_systems() {
    let it = run(r#"
        % a saddle point system [K B'; B 0] (indefinite)
        n = 30; e = ones(n,1); T = spdiags([-e 2*e -e], -1:1, n, n);
        K = kron(speye(n), T) + kron(T, speye(n)); m = 40;
        rng(1); B = sprandn(m, n^2, 0.02) + [speye(m) sparse(m, n^2 - m)];
        A = [K B'; B sparse(m, m)]; b = ones(n^2 + m, 1);
        [x, flag, relres, iter, resvec] = minres(A, b, 1e-10, 2000);
        err = norm(x - A\b)/norm(A\b); truerel = norm(b - A*x)/norm(b);
        % with a positive definite preconditioner and a function handle
        P = blkdiag(K, speye(m));
        [x2, flag2, relres2, iter2] = minres(@(v) A*v, b, 1e-10, 2000, P);
        err2 = norm(x2 - A\b)/norm(A\b);
        % few iterations: flag 1
        [~, flag3] = minres(A, b, 1e-12, 5);
        nres = numel(resvec);
    "#);
    assert_eq!(scalar(&it, "flag"), 0.0);
    assert!(scalar(&it, "relres") <= 1e-10 && scalar(&it, "truerel") <= 1e-10);
    assert!(scalar(&it, "err") < 1e-7, "{}", scalar(&it, "err"));
    assert_eq!(scalar(&it, "nres"), scalar(&it, "iter") + 1.0);
    assert_eq!(scalar(&it, "flag2"), 0.0);
    assert!(scalar(&it, "err2") < 1e-7, "{}", scalar(&it, "err2"));
    assert!(scalar(&it, "iter2") < scalar(&it, "iter"), "{} vs {}", scalar(&it, "iter2"), scalar(&it, "iter"));
    assert_eq!(scalar(&it, "flag3"), 1.0);
}

#[test]
fn lsqr_matches_least_squares_solutions() {
    let it = run(r#"
        rng(7); A = sprandn(400, 60, 0.1) + [speye(60); sparse(340, 60)]; b = randn(400, 1);
        xs = full(A)\b;
        [x, flag, relres, iter, resvec, lsvec] = lsqr(A, b, 1e-12, 500);
        err = norm(x - xs)/norm(xs); rel = norm(b - A*x)/norm(b);
        % a consistent square system, a function handle and a diagonal right preconditioner
        S = sprandn(200, 200, 0.05) + 10*speye(200); xt = (1:200)'; bs = S*xt;
        afun = @(v, t) strcmp(t, "notransp")*(S*v) + strcmp(t, "transp")*(S'*v);
        x2 = lsqr(@(v, t) afun(v, t), bs, 1e-12, 500, spdiags(full(diag(S)), 0, 200, 200));
        err2 = norm(x2 - xt)/norm(xt);
        x3 = lsqr(full(A), b, 1e-12, 500); err3 = norm(x3 - xs)/norm(xs);
        nl = numel(lsvec); nr = numel(resvec);
    "#);
    assert_eq!(scalar(&it, "flag"), 0.0);
    assert!(scalar(&it, "err") < 1e-8, "{}", scalar(&it, "err"));
    assert!((scalar(&it, "relres") - scalar(&it, "rel")).abs() < 1e-12);
    assert_eq!(scalar(&it, "nl") + 1.0, scalar(&it, "nr"));
    assert!(scalar(&it, "err2") < 1e-9, "{}", scalar(&it, "err2"));
    assert!(scalar(&it, "err3") < 1e-8, "{}", scalar(&it, "err3"));
}

#[test]
fn threshold_incomplete_factorizations() {
    let it = run(r#"
        A = gallery("poisson", 30); n = size(A, 1); b = A*ones(n, 1);
        L0 = ichol(A);
        L1 = ichol(A, struct("type", "ict", "droptol", 1e-2));
        L2 = ichol(A, struct("type", "ict", "droptol", 1e-4));
        Lf = ichol(A, struct("type", "ict", "droptol", 0));
        fullerr = norm(full(Lf*Lf' - A), 1);
        e0 = norm(full(L0*L0' - A), 1); e1 = norm(full(L1*L1' - A), 1); e2 = norm(full(L2*L2' - A), 1);
        nz = [nnz(L0) nnz(L1) nnz(L2)];
        [~, f0, ~, it0] = pcg(A, b, 1e-10, 500, L0, L0');
        [~, f1, ~, it1] = pcg(A, b, 1e-10, 500, L1, L1');
        [~, f2, ~, it2] = pcg(A, b, 1e-10, 500, L2, L2');
        Ld = ichol(A, struct("type", "ict", "droptol", 1e-3, "diagcomp", 0.1));
        % ILU with threshold on a nonsymmetric convection-diffusion matrix
        C = A + spdiags(0.5*ones(n,1)*[-1 1], [-1 1], n, n);
        [L, U] = ilu(C, struct("type", "crout", "droptol", 1e-3));
        [Lz, Uz] = ilu(C, struct("type", "ilutp", "droptol", 0));
        lufull = norm(full(Lz*Uz - C), 1);
        iluerr = norm(full(L*U - C), 1);
        [~, g0, ~, gi0] = gmres(C, C*ones(n,1), [], 1e-10, 300);
        [~, g1, ~, gi1] = gmres(C, C*ones(n,1), [], 1e-10, 300, L, U);
        unitl = all(diag(L) == 1);
        [L3, U3, P3] = ilu(C, struct("type", "ilutp", "droptol", 1e-2)); pid = isequal(full(P3), eye(n));
    "#);
    assert!(scalar(&it, "fullerr") < 1e-10);
    let (e0, e1, e2) = (scalar(&it, "e0"), scalar(&it, "e1"), scalar(&it, "e2"));
    assert!(e2 < e1 && e1 < e0, "{e0} {e1} {e2}");
    let nz = num(&it, "nz");
    assert!(nz[0] < nz[1] && nz[1] < nz[2], "{nz:?}");
    for f in ["f0", "f1", "f2", "g0", "g1"] {
        assert_eq!(scalar(&it, f), 0.0, "{f}");
    }
    assert!(scalar(&it, "it2") < scalar(&it, "it1") && scalar(&it, "it1") < scalar(&it, "it0"));
    assert!(scalar(&it, "lufull") < 1e-10, "{}", scalar(&it, "lufull"));
    assert!(scalar(&it, "iluerr") < 0.1, "{}", scalar(&it, "iluerr"));
    let gi0 = num(&it, "gi0");
    let gi1 = num(&it, "gi1");
    assert!(gi1[1] * 5.0 < gi0[1], "{gi0:?} {gi1:?}");
    assert_eq!(scalar(&it, "unitl"), 1.0);
    assert_eq!(scalar(&it, "pid"), 1.0);
}

/// The largest eigenvalues of a large tridiagonal [1 2 1] lie close together (gaps of about
/// 3(π/n)² against a spread of 4). faer's symmetric Krylov–Schur never finished from n ≈ 1000
/// (its re-orthogonalization could loop forever); restarted Lanczos alone needs about n steps.
/// Each case here must be exact and quick (the limit is for a debug build; a release build
/// takes about 0.02 s, and 0.8 s for n = 100000).
#[test]
fn eigs_on_clustered_ends_is_exact_and_quick() {
    for n in [2000usize] {
        let t0 = std::time::Instant::now();
        let it = run(&format!(
            "n = {n}; e = ones(n, 1); A = spdiags([e 2*e e], -1:1, n, n);
             d = eigs(A, 3)'; dr = eigs(A, 3, \"largestreal\")'; ds = eigs(A, 3, \"smallestreal\")';
             [V, D] = eigs(A, 3); res = norm(A*V - V*D);"
        ));
        let secs = t0.elapsed().as_secs_f64();
        let top: Vec<f64> = (1..=3).map(|j| 2.0 + 2.0 * (j as f64 * std::f64::consts::PI / (n + 1) as f64).cos()).collect();
        let bottom: Vec<f64> = (1..=3).map(|j| 2.0 - 2.0 * (j as f64 * std::f64::consts::PI / (n + 1) as f64).cos()).collect();
        close(&num(&it, "d"), &top, 1e-12);
            let ds = num(&it, "ds");
        for (x, y) in ds.iter().zip(&bottom) {
            assert!((x - y).abs() < 1e-12, "{ds:?} vs {bottom:?}");
        }
        assert!(scalar(&it, "res") < 1e-10, "residual {}", scalar(&it, "res"));
        assert!(secs < 30.0, "n = {n}: {secs:.1} s");
    }
    // repeated eigenvalues (the 2-D grid Laplacian) still come out with their multiplicity
    let it = run(
        "A = delsq(numgrid(\"S\", 35)); d = eigs(A, 6)'; f = sort(eig(full(A)), \"descend\")'; f = f(1:6);
         s = eigs(A, 5, \"smallestreal\")'; g = sort(eig(full(A)))'; g = g(1:5);",
    );
    close(&num(&it, "d"), &num(&it, "f"), 1e-10);
    close(&num(&it, "s"), &num(&it, "g"), 1e-10);
}

/// The non-symmetric tridiagonal [r 2 2−r] (r = 0.998: similar to a symmetric one, with an
/// eigenvector condition of about 1e2) has the same clustered ends; Krylov–Schur alone gave up
/// on it from n ≈ 5000 (flag 1 after 3.6 s in a release build; now 0.1 s). With r = 0.8 the problem itself is beyond
/// double precision for large n (a condition of 1.2^(n/2): dense eig is wrong from n ≈ 400).
#[test]
fn nonsymmetric_eigs_on_clustered_ends() {
    let n = 5000usize;
    let r = 0.998f64;
    let t0 = std::time::Instant::now();
    let it = run(&format!(
        "n = {n}; r = {r}; e = ones(n, 1); A = spdiags([r*e 2*e (2-r)*e], -1:1, n, n);
         [V, D, flag] = eigs(A, 3); d = real(diag(D))'; di = imag(diag(D))';
         [~, Ds, flags] = eigs(A, 3, \"smallestreal\"); ds = real(diag(Ds))';
         res = norm(reshape(A*V - V*D, [], 1));"
    ));
    let secs = t0.elapsed().as_secs_f64();
    let c = 2.0 * (r * (2.0 - r)).sqrt();
    let top: Vec<f64> = (1..=3).map(|j| 2.0 + c * (j as f64 * std::f64::consts::PI / (n + 1) as f64).cos()).collect();
    let bottom: Vec<f64> = (1..=3).map(|j| 2.0 - c * (j as f64 * std::f64::consts::PI / (n + 1) as f64).cos()).collect();
    for f in ["flag", "flags"] {
        assert_eq!(scalar(&it, f), 0.0, "{f}");
    }
    close(&num(&it, "d"), &top, 1e-12);
    let ds = num(&it, "ds");
    for (x, y) in ds.iter().zip(&bottom) {
        assert!((x - y).abs() < 1e-12, "{ds:?} vs {bottom:?}");
    }
    assert!(num(&it, "di").iter().all(|x| *x == 0.0));
    assert!(scalar(&it, "res") < 1e-9, "residual {}", scalar(&it, "res"));
    assert!(secs < 150.0, "{secs:.1} s");
    // complex pairs at the end (λ = (a+b)/2 ± i·√(1 − ((a−b)/2)²)) still come from Krylov–Schur
    let it = run(
        "C = kron(speye(150), sparse([0 1; -1 0])) + spdiags(linspace(0, 1, 300)', 0, 300, 300);
         d = eigs(C, 4, \"largestreal\"); f = eig(full(C)); [~, i] = sort(real(f), \"descend\");
         err = max(abs(sort(d) - sort(f(i(1:4)))));",
    );
    assert!(scalar(&it, "err") < 1e-10, "{}", scalar(&it, "err"));
}

/// The modified incomplete factorizations keep the row sums (michol, milu "row") or the column
/// sums (milu "col") of A exactly, with and without threshold dropping, and MIC(0) needs fewer
/// pcg iterations than IC(0) on the Poisson matrix.
#[test]
fn modified_incomplete_factorizations_keep_row_or_column_sums() {
    let it = run(r#"
        A = delsq(numgrid("S", 40)); n = size(A, 1); e = ones(n, 1); b = A*e + 1;
        L0 = ichol(A); Lm = ichol(A, struct("michol", "on"));
        Lt = ichol(A, struct("type", "ict", "droptol", 1e-2, "michol", "on"));
        mic = norm(Lm*Lm'*e - A*e, inf); mict = norm(Lt*Lt'*e - A*e, inf); ic = norm(L0*L0'*e - A*e, inf);
        [~, f0, ~, i0] = pcg(A, b, 1e-8, 2000, L0, L0'); [~, f1, ~, i1] = pcg(A, b, 1e-8, 2000, Lm, Lm');
        B = A + spdiags(0.3*(1:n)'/n, 1, n, n);
        [L, U] = ilu(B, struct("milu", "row")); r0 = norm(L*U*e - B*e, inf);
        [L, U] = ilu(B, struct("milu", "col")); c0 = norm(e'*(L*U) - e'*B, inf);
        shape = all(abs(diag(L) - 1) < 1e-14) && nnz(triu(L, 1)) == 0 && nnz(tril(U, -1)) == 0;
        o = struct("type", "crout", "droptol", 1e-2, "milu", "row"); [L, U] = ilu(B, o); rt = norm(L*U*e - B*e, inf);
        o.milu = "col"; [L, U] = ilu(B, o); ct = norm(e'*(L*U) - e'*B, inf);
        [L, U] = ilu(B); [L2, U2] = ilu(B, struct("milu", "off")); same = isequal(L, L2) && isequal(U, U2);
    "#);
    for v in ["mic", "mict", "r0", "c0", "rt", "ct"] {
        assert!(scalar(&it, v) < 1e-12, "{v} = {}", scalar(&it, v));
    }
    assert!(scalar(&it, "ic") > 0.1, "IC(0) itself does not keep the row sums");
    assert_eq!(scalar(&it, "shape"), 1.0);
    assert_eq!(scalar(&it, "same"), 1.0);
    assert_eq!((scalar(&it, "f0"), scalar(&it, "f1")), (0.0, 0.0));
    assert!(scalar(&it, "i1") < scalar(&it, "i0"), "MIC {} vs IC {}", scalar(&it, "i1"), scalar(&it, "i0"));
}

/// "ilutp" pivots rows: P*A = L*U exactly with droptol 0 (L unit lower with |L| ≤ 1 for
/// thresh 1, U upper, P a permutation), L*U = A with two outputs, a zero diagonal that stops
/// "crout" is no obstacle, and the threshold version preconditions gmres well.
#[test]
fn ilutp_pivots_rows() {
    let it = run(r#"
        n = 6; A = sparse([2:n 1], 1:n, 1:n, n, n);
        [L, U, P] = ilu(A, struct("type", "ilutp", "droptol", 0)); e0 = full(norm(L*U - P*A, 1));
        rng(3); n = 300; B = sprandn(n, n, 0.02) + 0.01*speye(n);
        [L, U, P] = ilu(B, struct("type", "ilutp", "droptol", 0));
        e1 = full(norm(L*U - P*B, 1) / norm(B, 1));
        shape = full(max(abs(diag(L) - 1))) == 0 && nnz(triu(L, 1)) == 0 && nnz(tril(U, -1)) == 0;
        perm = isequal(sort(P*(1:n)'), (1:n)') && nnz(P) == n;
        lmax = full(max(max(abs(L))));
        [L2, U2] = ilu(B, struct("type", "ilutp", "droptol", 0)); e2 = full(norm(L2*U2 - B, 1) / norm(B, 1));
        [L, U] = ilu(B, struct("type", "ilutp", "droptol", 1e-3));
        [~, fl, ~, its] = gmres(B, B*ones(n, 1), [], 1e-10, 300, L, U); its = its(end);
        [~, ~, P0] = ilu(B, struct("type", "ilutp", "droptol", 1e-3, "thresh", 0)); p0 = isequal(P0, speye(n));
    "#);
    assert_eq!(scalar(&it, "e0"), 0.0);
    assert!(scalar(&it, "e1") < 1e-13, "{}", scalar(&it, "e1"));
    assert!(scalar(&it, "e2") < 1e-13, "{}", scalar(&it, "e2"));
    assert_eq!((scalar(&it, "shape"), scalar(&it, "perm"), scalar(&it, "p0")), (1.0, 1.0, 1.0));
    assert!(scalar(&it, "lmax") <= 1.0 + 1e-14);
    assert_eq!(scalar(&it, "fl"), 0.0);
    assert!(scalar(&it, "its") <= 20.0, "{}", scalar(&it, "its"));
    let mut it = Interpreter::new();
    it.eval("A = sparse([2:6 1], 1:6, 1:6, 6, 6);").unwrap();
    let e = it.eval("ilu(A, struct(\"type\", \"crout\"))").unwrap_err().to_string();
    assert!(e.contains("zero pivot"), "{e}");
    let e = it.eval("ilu(A, struct(\"type\", \"ilutp\", \"thresh\", 2))").unwrap_err().to_string();
    assert!(e.contains("thresh"), "{e}");
    let e = it.eval("ilu(A, struct(\"type\", \"ilutp\", \"milu\", \"row\"))").unwrap_err().to_string();
    assert!(e.contains("milu"), "{e}");
}
