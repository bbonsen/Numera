//! Complex sparse matrices: every operation is checked against the same one on the full
//! complex matrices.

use numera_core::Interpreter;

fn run(src: &str) -> Interpreter {
    let mut it = Interpreter::new();
    if let Err(e) = it.eval(src) {
        panic!("{src}\n{e}");
    }
    it
}
fn scalar(it: &Interpreter, n: &str) -> f64 {
    let v = it.get_var(n).unwrap_or_else(|| panic!("no variable {n}")).to_matrix().unwrap().data;
    assert_eq!(v.len(), 1, "{n} = {v:?}");
    v[0]
}

const SETUP: &str = r#"
    rng(3);
    n = 30;
    R = sprandn(n, n, 0.1) + 4*speye(n); I = sprandn(n, n, 0.1);
    Z = R + 1i*I; F = full(R) + 1i*full(I);
    b = randn(n, 2) + 1i*randn(n, 2);
    d = @(a, b) max(abs(full(a(:)) - full(b(:))));
    nv = @(v) sqrt(sum(abs(v(:)).^2));
"#;

#[test]
fn construction_queries_and_parts() {
    let it = run(&format!(
        r#"{SETUP}
        s1 = issparse(Z) && ~isreal(Z) && strcmp(class(Z), "double");
        e1 = d(Z, F) + d(sparse(F), F) + d(real(Z), real(F)) + d(imag(Z), imag(F)) + d(conj(Z), conj(F)) + d(abs(Z), abs(F));
        s2 = issparse(real(Z)) && issparse(abs(Z)) && nnz(Z) == nnz(F) && all(size(Z) == [n n]);
        [i, j, v] = find(Z); [i2, j2, v2] = find(F); e2 = d(v, v2) + d(i, i2) + d(j, j2);
        S = sparse([1 2 3], [1 2 2], [1+2i, 3, -1i], 3, 3);
        e3 = d(S, [1+2i 0 0; 0 3 0; 0 -1i 0]) + d(nonzeros(S), [1+2i; 3; -1i]);
        s3 = issparse(S) && ~issparse(full(S)) && issparse(Z - 1i*I) && isreal(Z - 1i*I);
    "#
    ));
    let shown = it.get_var("S").unwrap().display("S");
    assert!(shown.contains("(1,1)") && shown.contains("1 + 2i") && shown.contains("(3,2)"), "{shown}");
    for k in ["s1", "s2", "s3"] {
        assert_eq!(scalar(&it, k), 1.0, "{k}");
    }
    for k in ["e1", "e2", "e3"] {
        assert!(scalar(&it, k) < 1e-14, "{k} {}", scalar(&it, k));
    }
}

#[test]
fn arithmetic_matches_full() {
    let it = run(&format!(
        r#"{SETUP}
        W = sprandn(n, n, 0.1) - 1i*sprandn(n, n, 0.1);
        G = full(W);
        e = [d(Z + W, F + G), d(Z - W, F - G), d(Z * W, F * G), d(Z .* W, F .* G), ...
             d((2-3i) * Z, (2-3i) * F), d(Z / (1+1i), F / (1+1i)), d(-Z, -F), d(Z', F'), d(Z.', F.'), ...
             d(Z * b, F * b), d(b.' * Z, b.' * F), d(R * (1i*speye(n)), full(R) * 1i), ...
             d(Z + 1, F + 1), d(Z == 0, F == 0), d(Z .* G, F .* G)];
        sp = issparse(Z * W) && issparse(Z .* W) && issparse(Z') && issparse(-Z) && issparse(2i*Z);
    "#
    ));
    assert_eq!(scalar(&it, "sp"), 1.0);
    let e = it.get_var("e").unwrap().to_matrix().unwrap().data;
    for (k, v) in e.iter().enumerate() {
        assert!(*v < 1e-12, "op {k}: {v}");
    }
}

#[test]
fn solve_index_and_assign() {
    let it = run(&format!(
        r#"{SETUP}
        x = Z \ b; e1 = nv(F*x - b) / nv(b);
        H = Z + Z' + 20*speye(n); x2 = H \ b; e2 = nv(full(H)*x2 - b) / nv(b);
        y = b.' / Z; e3 = nv(y*F - b.') / nv(b);
        T = [Z; 1i*I + speye(n)]; st = issparse(T); bb = [b(:,1); b(:,2)]; x3 = T \ bb; x4 = full(T) \ bb; e4 = nv(x3 - x4);
        e5 = d(Z(2:5, [1 3]), F(2:5, [1 3])) + d(Z(7), F(7)) + d(Z(:, 4), F(:, 4));
        Y = Z; Y(2, 3) = 5 - 2i; Y(4, :) = 0; G = F; G(2, 3) = 5 - 2i; G(4, :) = 0; e6 = d(Y, G);
        P = R; P(1, 1) = 1i; Q2 = full(R); Q2(1, 1) = 1i; e7 = d(P, Q2); sp = issparse(Y) && issparse(P);
        e8 = d(diag(Z), diag(F)) + d(triu(Z), triu(F)) + d(sum(Z), sum(F)) + d(tril(Z, -1), tril(F, -1));
        e9 = abs(trace(Z) - trace(F)) + d(sum(abs(Z)), sum(abs(F)));
        s = 0; for c = Z(1:3, 1:3), s = s + sum(c); end; e10 = abs(s - sum(sum(F(1:3, 1:3))));
    "#
    ));
    assert_eq!(scalar(&it, "sp"), 1.0);
    assert_eq!(scalar(&it, "st"), 1.0);
    for k in ["e1", "e2", "e3", "e4", "e5", "e6", "e7", "e8", "e9", "e10"] {
        assert!(scalar(&it, k) < 1e-10, "{k} {}", scalar(&it, k));
    }
}

/// pcg on a Hermitian positive definite system, gmres/bicgstab on a general one,
/// minres on a Hermitian indefinite one and lsqr on a tall one, each checked by its
/// residual and against `\`.
#[test]
fn iterative_solvers_on_complex_systems() {
    let it = run(&format!(
        r#"{SETUP}
        % Hermitian positive definite: a 1-D Laplacian with a complex coupling
        m = 200; e = ones(m, 1);
        H = spdiags([-(1+0.5i)*e 4*e -(1-0.5i)*e], -1:1, m, m);
        c = (1:m)' + 1i*cos(1:m)';
        [x1, f1, r1] = pcg(H, c, 1e-10, 500); e1 = nv(H*x1 - c)/nv(c) + nv(x1 - H\c)/nv(H\c);
        [x2, f2] = gmres(Z, b(:,1), [], 1e-10, 100); e2 = nv(x2 - Z\b(:,1))/nv(Z\b(:,1));
        [x3, f3] = bicgstab(Z, b(:,1), 1e-10, 200); e3 = nv(x3 - Z\b(:,1))/nv(Z\b(:,1));
        K = H - 3*speye(m);   % Hermitian, indefinite
        [x4, f4] = minres(K, c, 1e-10, 1000); e4 = nv(x4 - K\c)/nv(K\c);
        T = [Z; 1i*I + speye(n)]; bb = [b(:,1); b(:,2)];
        [x5, f5] = lsqr(T, bb, 1e-12, 500); e5 = nv(x5 - T\bb)/nv(T\bb);
        D = spdiags(diag(Z), 0, n, n);   % a Jacobi preconditioner, complex too
        [x6, f6, ~, it6] = gmres(Z, b(:,1), [], 1e-10, 100, D); e6 = nv(x6 - Z\b(:,1))/nv(Z\b(:,1));
        flags = [f1 f2 f3 f4 f5 f6];
        try, pcg(@(x) Z*x, b(:,1)); msg = ""; catch err, msg = err.message; end
        handles = contains(msg, "function handles");
    "#
    ));
    assert_eq!(it.get_var("flags").unwrap().to_matrix().unwrap().data, vec![0.0; 6]);
    for k in ["e1", "e2", "e3", "e4", "e5", "e6"] {
        assert!(scalar(&it, k) < 1e-7, "{k} {}", scalar(&it, k));
    }
    assert_eq!(scalar(&it, "handles"), 1.0);
}

/// eigs of complex matrices: a Hermitian one (real eigenvalues, known exactly), a
/// non-normal triangular one (eigenvalues on its diagonal), and a complex shift.
#[test]
fn eigs_of_complex_matrices() {
    let it = run(&format!(
        r#"{SETUP}
        % Hermitian tridiagonal with constant diagonals 2 and −e^(iφ): eigenvalues 2 − 2cos(kπ/(m+1))
        m = 300; e = ones(m, 1); w = exp(0.7i);
        H = spdiags([-conj(w)*e 2*e -w*e], -1:1, m, m);
        exact = 2 - 2*cos((1:m)'*pi/(m+1));
        d1 = eigs(H, 4, "smallestabs"); e1 = max(abs(sort(d1) - exact(1:4)));
        [V, D, fl] = eigs(H, 3, "largestabs"); e2 = max(abs(sort(diag(D)) - exact(end-2:end))) + max(max(abs(H*V - V*D)));
        hr = isreal(d1);
        % a general complex matrix (dense eig for reference)
        % upper triangular, so the eigenvalues are its diagonal (and it is far from normal)
        ev = (1:150)'/10 + 1i*sin(1:150)';
        G = triu(sprandn(150, 150, 0.05) + 1i*sprandn(150, 150, 0.05), 1) + spdiags(ev, 0, 150, 150);
        [~, o] = sort(abs(ev), "descend");
        d3 = eigs(G, 5); e3 = max(abs(sort(abs(d3), "descend") - abs(ev(o(1:5)))));
        [V4, D4] = eigs(G, 4, 3 + 0.2i); [~, o4] = sort(abs(ev - (3 + 0.2i)));
        e4 = max(abs(sort(abs(diag(D4) - (3+0.2i))) - abs(ev(o4(1:4)) - (3+0.2i)))) + max(max(abs(G*V4 - V4*D4)));
        fl4 = fl;
    "#
    ));
    for k in ["e1", "e2", "e3", "e4"] {
        assert!(scalar(&it, k) < 1e-8, "{k} {}", scalar(&it, k));
    }
    assert_eq!(scalar(&it, "hr"), 1.0);
    assert_eq!(scalar(&it, "fl4"), 0.0);
}
