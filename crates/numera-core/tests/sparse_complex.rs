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
