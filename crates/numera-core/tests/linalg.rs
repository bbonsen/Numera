//! Linear algebra of roadmap phase 1b: known answers, residuals and MATLAB/Octave shapes.

use numera_core::{Interpreter, Value};

fn run(src: &str) -> Interpreter {
    let mut it = Interpreter::new();
    if let Err(e) = it.eval(src) {
        panic!("{src}\n{e}");
    }
    it
}
/// Values in column order; a complex value gives its real parts, then its imaginary parts.
fn num(it: &Interpreter, n: &str) -> Vec<f64> {
    match it.get_var(n).unwrap_or_else(|| panic!("no variable {n}")) {
        Value::Complex(z) => z.re.data.iter().chain(&z.im.data).copied().collect(),
        v => v.to_matrix().unwrap().data.into_vec(),
    }
}
fn size(it: &Interpreter, n: &str) -> (usize, usize) {
    it.get_var(n).unwrap().size()
}
fn is_complex(it: &Interpreter, n: &str) -> bool {
    matches!(it.get_var(n), Some(Value::Complex(_)))
}
fn close(a: &[f64], b: &[f64], tol: f64) {
    assert_eq!(a.len(), b.len(), "{a:?} vs {b:?}");
    for (x, y) in a.iter().zip(b) {
        assert!((x - y).abs() <= tol * y.abs().max(1.0), "{a:?} vs {b:?}");
    }
}
/// Every named variable is (close to) zero: residuals.
fn small(it: &Interpreter, names: &[&str], tol: f64) {
    for n in names {
        let v = num(it, n);
        assert!(v.iter().all(|x| x.abs() <= tol), "{n} = {v:?}");
    }
}
/// `r = res(X)`: largest magnitude of X, complex or real.
const RES: &str = "res = @(X) max(max(abs(X)));\n";

#[test]
fn triangular_parts_and_builders() {
    let it = run("A = [8 1 6; 3 5 7; 4 9 2];\n\
         u = triu(A); l = tril(A); u1 = triu(A, 1); lm1 = tril(A, -1); u_1 = triu(A, -1); l1 = tril(A, 1);\n\
         w = triu([1 2 3 4; 5 6 7 8]); z = tril((1:3)' * [1i 1]);\n\
         b = blkdiag([1 2; 3 4], 5, [6 7]); b0 = blkdiag();\n\
         k = kron([1 2; 3 4], [1 1]); k3 = kron([1 2], [1; 1], 2); kc = kron([1i 1], [1; 2]);");
    close(&num(&it, "u"), &[8.0, 0.0, 0.0, 1.0, 5.0, 0.0, 6.0, 7.0, 2.0], 0.0);
    close(&num(&it, "l"), &[8.0, 3.0, 4.0, 0.0, 5.0, 9.0, 0.0, 0.0, 2.0], 0.0);
    close(&num(&it, "u1"), &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 6.0, 7.0, 0.0], 0.0);
    close(&num(&it, "lm1"), &[0.0, 3.0, 4.0, 0.0, 0.0, 9.0, 0.0, 0.0, 0.0], 0.0);
    close(&num(&it, "u_1"), &[8.0, 3.0, 0.0, 1.0, 5.0, 9.0, 6.0, 7.0, 2.0], 0.0);
    close(&num(&it, "l1"), &[8.0, 3.0, 4.0, 1.0, 5.0, 9.0, 0.0, 7.0, 2.0], 0.0);
    close(&num(&it, "w"), &[1.0, 0.0, 2.0, 6.0, 3.0, 7.0, 4.0, 8.0], 0.0);
    assert!(is_complex(&it, "z"));
    assert_eq!(size(&it, "b"), (4, 5));
    close(&num(&it, "b"), &[1.0, 3.0, 0.0, 0.0, 2.0, 4.0, 0.0, 0.0, 0.0, 0.0, 5.0, 0.0, 0.0, 0.0, 0.0, 6.0, 0.0, 0.0, 0.0, 7.0], 0.0);
    assert_eq!(size(&it, "b0"), (0, 0));
    assert_eq!(size(&it, "k"), (2, 4));
    close(&num(&it, "k"), &[1.0, 3.0, 1.0, 3.0, 2.0, 4.0, 2.0, 4.0], 0.0);
    close(&num(&it, "k3"), &[2.0, 2.0, 4.0, 4.0], 0.0);
    // kron([1i 1], [1; 2]) = [1i 1; 2i 2]
    close(&num(&it, "kc"), &[0.0, 0.0, 1.0, 2.0, 1.0, 2.0, 0.0, 0.0], 0.0);
}

#[test]
fn null_orth_rref_rank() {
    let it = run(&format!(
        "{RES}A = [1 2 3; 4 5 6; 7 8 9];\n\
         Z = null(A); rz = res(A*Z); oz = res(Z'*Z - 1);\n\
         Q = orth(A); oq = res(Q'*Q - eye(2)); pq = res(Q*Q'*A - A);\n\
         R = rref(A); [R2, p] = rref([1 2 1; 2 4 0]);\n\
         Zr = null(A, \"r\"); Zw = null([1 1]); Ze = null(eye(3));\n\
         r = rank(A); t = trace(A); dk = diag([1 2], 1);"
    ));
    assert_eq!(size(&it, "Z"), (3, 1));
    assert_eq!(size(&it, "Q"), (3, 2));
    small(&it, &["rz", "oz", "oq", "pq"], 1e-13);
    close(&num(&it, "R"), &[1.0, 0.0, 0.0, 0.0, 1.0, 0.0, -1.0, 2.0, 0.0], 1e-12);
    close(&num(&it, "R2"), &[1.0, 0.0, 2.0, 0.0, 0.0, 1.0], 1e-12);
    close(&num(&it, "p"), &[1.0, 3.0], 0.0);
    close(&num(&it, "Zr"), &[1.0, -2.0, 1.0], 1e-12);
    assert_eq!(size(&it, "Zw"), (2, 1));
    assert_eq!(size(&it, "Ze"), (3, 0));
    close(&num(&it, "r"), &[2.0], 0.0);
    close(&num(&it, "t"), &[15.0], 0.0);
    assert_eq!(size(&it, "dk"), (3, 3));
}

#[test]
fn schur_real_and_complex() {
    let it = run(&format!(
        "{RES}A = [1 2 3 4; -5 6 1 0; 2 0.5 -1 3; 1 1 1 1];\n\
         [U, T] = schur(A); r1 = res(U*T*U' - A); o1 = res(U'*U - eye(4)); low = res(tril(T, -2));\n\
         T1 = schur(A); same = res(T1 - T);\n\
         [V, S] = schur(A, \"complex\"); r2 = res(V*S*V' - A); low2 = res(tril(S, -1));\n\
         ev = sort(abs(diag(S))); ev0 = sort(abs(eig(A))); de = res(ev - ev0);\n\
         R = [0 -1; 1 0]; Tr = schur(R);\n\
         C = [1 2i; 3 4-1i]; [W, X] = schur(C); r3 = res(W*X*W' - C); low3 = abs(X(2, 1));\n\
         Ts = schur([2 1; 1 2]);"
    ));
    small(&it, &["r1", "o1", "low", "same", "r2", "low2", "de", "r3", "low3"], 1e-12);
    assert!(!is_complex(&it, "T"));
    assert!(is_complex(&it, "S"));
    // a rotation is its own standardized 2×2 block: equal diagonal, b*c < 0
    let tr = num(&it, "Tr");
    assert!((tr[0] - tr[3]).abs() < 1e-15 && tr[1] * tr[2] < 0.0, "{tr:?}");
    // symmetric: real eigenvalues on the diagonal, ascending as in MATLAB's example
    let ts = num(&it, "Ts");
    close(&[ts[0].min(ts[3]), ts[0].max(ts[3]), ts[1]], &[1.0, 3.0, 0.0], 1e-12);
}

#[test]
fn hessenberg_and_qz() {
    let it = run(&format!(
        "{RES}A = [4 1 2 3; 1 3 0 1; 2 0 5 1; 3 1 1 2] + triu(ones(4), 1);\n\
         [P, H] = hess(A); r1 = res(P*H*P' - A); o1 = res(P'*P - eye(4)); low = res(tril(H, -2));\n\
         H1 = hess(A); same = res(H1 - H);\n\
         B = [1 2 0 0; 0 1 3 0; 1 0 1 1; 0 0 1 2];\n\
         [AA, BB, Q, Z] = hess(A, B); r2 = res(Q*A*Z - AA) + res(Q*B*Z - BB); low2 = res(tril(AA, -2)) + res(tril(BB, -1));\n\
         [S, T, Q2, Z2] = qz(A, B); r3 = res(Q2*A*Z2 - S) + res(Q2*B*Z2 - T); low3 = res(tril(S, -1)) + res(tril(T, -1));\n\
         o3 = res(Q2*Q2' - eye(4)) + res(Z2'*Z2 - eye(4));\n\
         lam = sort(abs(diag(S) ./ diag(T))); lam0 = sort(abs(eig(A, B))); dl = res(lam - lam0);\n\
         [Sr, Tr, Qr, Zr] = qz(A, B, \"real\"); r4 = res(Qr*A*Zr - Sr) + res(Qr*B*Zr - Tr); low4 = res(tril(Sr, -2)) + res(tril(Tr, -1));"
    ));
    small(&it, &["r1", "o1", "low", "same", "r2", "low2", "r3", "low3", "o3", "dl", "r4", "low4"], 1e-11);
    assert!(!is_complex(&it, "Sr"));
}

#[test]
fn pivoted_and_full_qr() {
    let it = run(&format!(
        "{RES}A = [1 2; 3 4; 5 6];\n\
         [Q, R] = qr(A); r1 = res(Q*R - A); o1 = res(Q'*Q - eye(3)); low = res(tril(R, -1));\n\
         [Qe, Re] = qr(A, 0); r2 = res(Qe*Re - A); [Qc, Rc] = qr(A, \"econ\");\n\
         [Q3, R3, P] = qr(A); r3 = res(Q3*R3 - A*P);\n\
         [Q4, R4, p] = qr(A, \"vector\"); r4 = res(Q4*R4 - A(:, p));\n\
         [Q5, R5, p5] = qr(A, 0); r5 = res(Q5*R5 - A(:, p5));\n\
         M = [1 1 1; 1 1 1; 1 2 3]; [Qm, Rm, Pm] = qr(M); dr = abs(diag(Rm))';\n\
         Rs = qr(A); C = [1 1i; 2 0]; [Qz, Rz] = qr(C); r6 = res(Qz*Rz - C);"
    ));
    assert_eq!(size(&it, "Q"), (3, 3));
    assert_eq!(size(&it, "R"), (3, 2));
    assert_eq!(size(&it, "Qe"), (3, 2));
    assert_eq!(size(&it, "Re"), (2, 2));
    assert_eq!(size(&it, "Qc"), (3, 2));
    assert_eq!(size(&it, "P"), (2, 2));
    assert_eq!(size(&it, "p"), (1, 2));
    assert_eq!(size(&it, "p5"), (1, 2));
    assert_eq!(size(&it, "Rs"), (3, 2));
    small(&it, &["r1", "o1", "low", "r2", "r3", "r4", "r5", "r6"], 1e-12);
    // the column of largest norm comes first; |diag(R)| does not increase
    close(&num(&it, "p"), &[2.0, 1.0], 0.0);
    let dr = num(&it, "dr");
    assert!(dr[0] >= dr[1] && dr[1] >= dr[2], "{dr:?}");
    // LAPACK's sign convention: R(1,1) = -norm(A(:,1)) for a positive first entry
    close(&num(&it, "R")[..1], &[-(35f64).sqrt()], 1e-12);
}

#[test]
fn ldl_factorization() {
    let it = run(&format!(
        "{RES}A = [4 1 2; 1 -3 0; 2 0 1];\n\
         [L, D, P] = ldl(A); r1 = res(P'*A*P - L*D*L'); up = res(triu(L, 1)); dg = res(diag(L) - 1);\n\
         [L2, D2] = ldl(A); r2 = res(L2*D2*L2' - A);\n\
         [L3, D3, p] = ldl(A, \"vector\"); r3 = res(A(p, p) - L3*D3*L3');\n\
         K = [0 1; 1 0]; [Lk, Dk, Pk] = ldl(K); rk = res(Pk'*K*Pk - Lk*Dk*Lk');\n\
         S = [2 -1 0; -1 2 -1; 0 -1 2]; [Ls, Ds] = ldl(S); rs = res(Ls*Ds*Ls' - S); offd = res(Ds - diag(diag(Ds)));"
    ));
    small(&it, &["r1", "up", "dg", "r2", "r3", "rk", "rs", "offd"], 1e-12);
    // [0 1; 1 0] needs a 2×2 pivot
    close(&num(&it, "Dk"), &[0.0, 1.0, 1.0, 0.0], 0.0);
    // positive definite tridiagonal: D = diag(2, 3/2, 4/3) with no pivoting
    close(&num(&it, "Ds"), &[2.0, 0.0, 0.0, 0.0, 1.5, 0.0, 0.0, 0.0, 4.0 / 3.0], 1e-12);
}

#[test]
fn balancing() {
    let it = run(&format!(
        "{RES}A = [1 100 10000; 0.01 1 100; 0.0001 0.01 1];\n\
         [T, B] = balance(A); r1 = res(T\\A*T - B); B1 = balance(A); same = res(B1 - B);\n\
         e = sort(eig(B)) - sort(eig(A)); de = res(e);\n\
         [s, p, B2] = balance(A); same2 = res(B2 - B);\n\
         lg = log2(diag(T))'; nb = norm(B, 1); na = norm(A, 1);\n\
         C = [1 0 0; 2 3 0; 4 5 6]; [Tc, Bc] = balance(C); rc = res(Tc\\C*Tc - Bc);\n\
         [sn, pn, Bn] = balance(A, \"noperm\");"
    ));
    small(&it, &["r1", "same", "de", "same2", "rc"], 1e-9);
    let lg = num(&it, "lg");
    assert!(lg.iter().all(|x| x.fract() == 0.0), "scales are powers of 2: {lg:?}");
    assert!(num(&it, "nb")[0] < num(&it, "na")[0] / 100.0);
    close(&num(&it, "pn"), &[1.0, 2.0, 3.0], 0.0);
}

#[test]
fn matrix_functions() {
    let it = run(&format!(
        "{RES}A = [4 1 0; 1 3 1; 0 1 2];\n\
         X = sqrtm(A); r1 = res(X*X - A);\n\
         L = logm(A); r2 = res(expm(L) - A);\n\
         N = [-1 0; 0 4]; Xn = sqrtm(N);\n\
         Ln = logm([-1 0; 0 1]);\n\
         J = [2 1 0; 0 2 1; 0 0 2]; Xj = sqrtm(J); r3 = res(Xj*Xj - J); Lj = logm(J); r4 = res(expm(Lj) - J);\n\
         F = funm(A, @exp); r5 = res(F - expm(A));\n\
         C = funm(A, @cos); S = funm(A, @sin); r6 = res(C*C + S*S - eye(3));\n\
         Fj = funm(J, @exp); r7 = res(Fj - expm(J));\n\
         G = funm([1 2; 0 3], @(x) x.^2); r8 = res(G - [1 2; 0 3]^2);\n\
         Fl = funm(A, @log); r9 = res(Fl - L); Fs = funm(A, @sqrt); r10 = res(Fs - X);\n\
         R = [0 -pi/2; pi/2 0]; Er = funm(R, @exp); r11 = res(Er - expm(R));\n\
         Xc = sqrtm([1 1i; 0 -1]); r12 = res(Xc*Xc - [1 1i; 0 -1]);"
    ));
    small(&it, &["r1", "r2", "r3", "r4", "r5", "r6", "r7", "r8", "r9", "r10", "r11", "r12"], 1e-10);
    assert!(!is_complex(&it, "X"));
    assert!(!is_complex(&it, "L"));
    assert!(!is_complex(&it, "Er"));
    // sqrtm([-1 0; 0 4]) = [1i 0; 0 2]
    close(&num(&it, "Xn"), &[0.0, 0.0, 0.0, 2.0, 1.0, 0.0, 0.0, 0.0], 1e-14);
    // logm(diag([-1 1])) = diag([pi*1i 0])
    close(&num(&it, "Ln"), &[0.0, 0.0, 0.0, 0.0, std::f64::consts::PI, 0.0, 0.0, 0.0], 1e-12);
}

#[test]
fn givens_and_subspace() {
    let it = run(&format!(
        "{RES}[G, y] = givens(3, 4); r1 = res(G*[3; 4] - y); o = res(G'*G - eye(2));\n\
         G0 = givens(1, 0); Gc = givens(1i, 1); rc = abs([0 1] * Gc * [1i; 1]);\n\
         th = subspace([1; 0; 0], [1; 1; 0]); th0 = subspace([1 0; 0 1; 0 0], [1; 1; 0]); th90 = subspace([1; 0], [0; 1]);"
    ));
    close(&num(&it, "G"), &[0.6, -0.8, 0.8, 0.6], 1e-15);
    close(&num(&it, "y"), &[5.0, 0.0], 1e-15);
    close(&num(&it, "G0"), &[1.0, 0.0, 0.0, 1.0], 0.0);
    small(&it, &["r1", "o", "rc", "th0"], 1e-14);
    close(&num(&it, "th"), &[std::f64::consts::FRAC_PI_4], 1e-14);
    close(&num(&it, "th90"), &[std::f64::consts::FRAC_PI_2], 1e-14);
}

#[test]
fn errors_are_clear() {
    let mut it = Interpreter::new();
    for (src, want) in [
        ("schur([1 2 3])", "square"),
        ("sqrtm(ones(2, 3))", "square"),
        ("logm(zeros(2))", "singular"),
        ("qr([1 2; 3 4], \"bogus\")", "unknown option"),
        ("triu(1, 2, 3)", "at most 2"),
        ("funm(eye(2), 3)", "function"),
        ("qz(eye(2), eye(3))", "same size"),
    ] {
        let e = it.eval(src).expect_err(src);
        assert!(e.message.contains(want), "{src}: {}", e.message);
    }
}

#[test]
fn solvers() {
    let it = run(&format!(
        "{RES}A = [4 1; 2 3]; B = [1 0; 0 2]; C = [1 2; 3 4];\n\
         X = sylvester(A, B, C); r1 = res(A*X + X*B - C);\n\
         Ac = [1 1i; 0 2]; Xc = sylvester(Ac, 3, [1; 1]); r2 = res(Ac*Xc + Xc*3 - [1; 1]);\n\
         x = linsolve(A, [1; 2]); r3 = res(A*x - [1; 2]); [x2, rc] = linsolve(A, [1; 2]);\n\
         xt = linsolve(A, [1; 2], struct(\"TRANSA\", true)); r4 = res(A'*xt - [1; 2]);\n\
         M = [1 2; 2 4; 3 6]; y = lsqminnorm(M, [1; 2; 3]); r5 = res(y - pinv(M)*[1; 2; 3]);\n\
         Cn = [0.0372 0.2869; 0.6861 0.7071; 0.6233 0.6245; 0.6344 0.6170]; dn = [0.8587; 0.1781; 0.0747; 0.8405];\n\
         [xn, rn, resid, flag] = lsqnonneg(Cn, dn);\n\
         xp = lsqnonneg(eye(2), [1; -1]);"
    ));
    small(&it, &["r1", "r2", "r3", "r4", "r5"], 1e-12);
    close(&num(&it, "rc"), &[1.0 / (6.0 * 0.5)], 1e-12);
    // MATLAB's documented example: x = [0; 0.6929]
    close(&num(&it, "xn"), &[0.0, 0.6929], 1e-3);
    close(&num(&it, "flag"), &[1.0], 0.0);
    close(&num(&it, "xp"), &[1.0, 0.0], 1e-14);
}

#[test]
fn matrix_builders() {
    let it = run(
        "t = toeplitz([1 2 3]); t2 = toeplitz([1 2 3], [1 4 5 6]); th = toeplitz([1 2i]);\n\
         h = hankel([1 2 3]); h2 = hankel([1 2 3], [3 4 5]);\n\
         v = vander([2 3]); c = compan([1 -3 2]); hb = hilb(2);\n\
         m3 = magic(3); m4 = magic(4); m6 = magic(6); m2 = magic(2);\n\
         s4 = [sum(m4), sum(m4, 2)', trace(m4), trace(m4(:, end:-1:1))]; s6 = [sum(m6), sum(m6, 2)', trace(m6), trace(m6(:, end:-1:1))];\n\
         u6 = isequal(sort(m6(:))', 1:36); s10 = sum(magic(10)); s5 = sum(magic(5), 2)';\n\
         cs = circshift([1 2 3 4], 1); cn = circshift([1 2 3 4], -1); cm = circshift([1 2; 3 4; 5 6], 1);\n\
         c2 = circshift([1 2; 3 4], [1 1]); cd = circshift([1 2 3; 4 5 6], 1, 2); cb = circshift([true false false], 2);",
    );
    close(&num(&it, "t"), &[1.0, 2.0, 3.0, 2.0, 1.0, 2.0, 3.0, 2.0, 1.0], 0.0);
    assert_eq!(size(&it, "t2"), (3, 4));
    close(&num(&it, "t2"), &[1.0, 2.0, 3.0, 4.0, 1.0, 2.0, 5.0, 4.0, 1.0, 6.0, 5.0, 4.0], 0.0);
    // Hermitian: [1 2i; -2i 1]
    close(&num(&it, "th"), &[1.0, 0.0, 0.0, 1.0, 0.0, -2.0, 2.0, 0.0], 0.0);
    close(&num(&it, "h"), &[1.0, 2.0, 3.0, 2.0, 3.0, 0.0, 3.0, 0.0, 0.0], 0.0);
    close(&num(&it, "h2"), &[1.0, 2.0, 3.0, 2.0, 3.0, 4.0, 3.0, 4.0, 5.0], 0.0);
    close(&num(&it, "v"), &[2.0, 3.0, 1.0, 1.0], 0.0);
    close(&num(&it, "c"), &[3.0, 1.0, -2.0, 0.0], 0.0);
    close(&num(&it, "hb"), &[1.0, 0.5, 0.5, 1.0 / 3.0], 1e-15);
    close(&num(&it, "m3"), &[8.0, 3.0, 4.0, 1.0, 5.0, 9.0, 6.0, 7.0, 2.0], 0.0);
    close(&num(&it, "m4"), &[16.0, 5.0, 9.0, 4.0, 2.0, 11.0, 7.0, 14.0, 3.0, 10.0, 6.0, 15.0, 13.0, 8.0, 12.0, 1.0], 0.0);
    close(&num(&it, "m2"), &[4.0, 1.0, 3.0, 2.0], 0.0);
    // MATLAB's magic(6) first row: 35 1 6 26 19 24
    let m6 = num(&it, "m6");
    close(&[m6[0], m6[6], m6[12], m6[18], m6[24], m6[30]], &[35.0, 1.0, 6.0, 26.0, 19.0, 24.0], 0.0);
    assert!(num(&it, "s4").iter().all(|&x| x == 34.0));
    assert!(num(&it, "s6").iter().all(|&x| x == 111.0));
    close(&num(&it, "u6"), &[1.0], 0.0);
    assert!(num(&it, "s10").iter().all(|&x| x == 505.0));
    assert!(num(&it, "s5").iter().all(|&x| x == 65.0));
    close(&num(&it, "cs"), &[4.0, 1.0, 2.0, 3.0], 0.0);
    close(&num(&it, "cn"), &[2.0, 3.0, 4.0, 1.0], 0.0);
    close(&num(&it, "cm"), &[5.0, 1.0, 3.0, 6.0, 2.0, 4.0], 0.0);
    close(&num(&it, "c2"), &[4.0, 2.0, 3.0, 1.0], 0.0);
    close(&num(&it, "cd"), &[3.0, 6.0, 1.0, 4.0, 2.0, 5.0], 0.0);
    assert!(matches!(it.get_var("cb"), Some(Value::Bool(_))));
    close(&num(&it, "cb"), &[0.0, 0.0, 1.0], 0.0);
}
