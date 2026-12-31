//! ode15s with a sparse iteration matrix (roadmap phase 8): JPattern, sparse Jacobians and
//! sparse mass matrices on method-of-lines systems with known solutions.

use numera_core::{Interpreter, Value};

fn interp() -> Interpreter {
    let mut it = Interpreter::new();
    numera_sim::register(&mut it);
    it
}

fn run(it: &mut Interpreter, code: &str) {
    it.eval(code).unwrap_or_else(|e| panic!("{code}: {e}"));
}

fn num(it: &Interpreter, var: &str) -> Vec<f64> {
    match it.get_var(var) {
        Some(Value::Num(m)) | Some(Value::Bool(m)) => m.data.to_vec(),
        v => panic!("{var} = {v:?}"),
    }
}

fn scalar(it: &Interpreter, var: &str) -> f64 {
    num(it, var)[0]
}

/// y' = A y with A the second-difference matrix on 500 points and y0 its lowest
/// eigenvector: y(t) = exp(λt) y0 exactly.
const HEAT: &str = r#"
    N = 500; h = 1/(N+1); x = (1:N)'*h;
    A = spdiags(ones(N, 1)*[1 -2 1], -1:1, N, N) / h^2;
    lam = -4/h^2 * sin(pi*h/2)^2;
    y0 = sin(pi*x);
    exact = exp(lam*0.1) * y0;
"#;

#[test]
fn jpattern_gives_a_sparse_finite_difference_jacobian() {
    let mut it = interp();
    run(&mut it, HEAT);
    run(&mut it, r#"
        o = odeset("JPattern", spones(A), "RelTol", 1e-6, "AbsTol", 1e-9);
        [t, y] = ode15s(@(t, y) A*y, [0 0.05 0.1], y0, o);
        err = max(abs(y(end, :)' - exact));
        nt = numel(t);
    "#);
    assert_eq!(scalar(&it, "nt"), 3.0);
    assert!(scalar(&it, "err") < 1e-5, "err {}", scalar(&it, "err"));
}

#[test]
fn sparse_jacobian_matrix_and_function() {
    let mut it = interp();
    run(&mut it, HEAT);
    run(&mut it, r#"
        o = odeset("Jacobian", A, "RelTol", 1e-6, "AbsTol", 1e-9);
        [t, y] = ode15s(@(t, y) A*y, [0 0.1], y0, o);
        err1 = max(abs(y(end, :)' - exact));
        o = odeset("Jacobian", @(t, y) A, "RelTol", 1e-6, "AbsTol", 1e-9);
        sol = ode15s(@(t, y) A*y, [0 0.1], y0, o);
        [ym, ypm] = deval(sol, 0.05);
        err2 = max(abs(ym - exp(lam*0.05)*y0));
        err3 = max(abs(ypm - lam*exp(lam*0.05)*y0)) / abs(lam);
    "#);
    assert!(scalar(&it, "err1") < 1e-5, "err1 {}", scalar(&it, "err1"));
    assert!(scalar(&it, "err2") < 1e-5, "err2 {}", scalar(&it, "err2"));
    assert!(scalar(&it, "err3") < 1e-3, "err3 {}", scalar(&it, "err3"));
}

#[test]
fn sparse_mass_matrix_of_linear_finite_elements() {
    // M y' = -K y with the 1-D linear-element matrices: the lowest generalized eigenvector
    // decays at its eigenvalue μ = (6/h²)(1 - cos πh)/(2 + cos πh)
    let mut it = interp();
    run(&mut it, r#"
        N = 300; h = 1/(N+1); x = (1:N)'*h;
        e = ones(N, 1);
        K = spdiags([-e 2*e -e], -1:1, N, N) / h;
        M = spdiags([e 4*e e], -1:1, N, N) * h/6;
        mu = 6/h^2 * (1 - cos(pi*h)) / (2 + cos(pi*h));
        y0 = sin(pi*x);
        o = odeset("Mass", M, "JPattern", K, "RelTol", 1e-6, "AbsTol", 1e-9);
        [t, y] = ode15s(@(t, y) -K*y, [0 0.1], y0, o);
        err = max(abs(y(end, :)' - exp(-mu*0.1)*y0));
        % the same small problem with full matrices agrees
        Ns = 30; hs = 1/(Ns+1); xs = (1:Ns)'*hs; es = ones(Ns, 1);
        Ks = spdiags([-es 2*es -es], -1:1, Ns, Ns) / hs; Ms = spdiags([es 4*es es], -1:1, Ns, Ns) * hs/6;
        [~, ya] = ode15s(@(t, y) -Ks*y, [0 0.1], sin(pi*xs), odeset("Mass", Ms, "RelTol", 1e-7, "AbsTol", 1e-10));
        [~, yb] = ode15s(@(t, y) -Ks*y, [0 0.1], sin(pi*xs), odeset("Mass", full(Ms), "RelTol", 1e-7, "AbsTol", 1e-10));
        agree = max(abs(ya(end, :) - yb(end, :)));
    "#);
    assert!(scalar(&it, "err") < 1e-5, "err {}", scalar(&it, "err"));
    assert!(scalar(&it, "agree") < 1e-6, "agree {}", scalar(&it, "agree"));
}

#[test]
fn two_dimensional_heat_with_a_nonlinear_reaction() {
    // u_t = Δu − u³ on a 20×20 grid: JPattern from delsq or a sparse Jacobian function;
    // events still work
    let mut it = interp();
    run(&mut it, r#"
        G = numgrid("S", 22); D = -delsq(G) * 21^2; n = size(D, 1);
        f = @(t, u) D*u - u.^3;
        u0 = ones(n, 1);
        ev = @(t, u) deal(max(u) - 0.5, 1, -1);
        o = odeset("JPattern", D, "RelTol", 1e-5, "AbsTol", 1e-8, "Events", ev);
        [t, u, te, ue] = ode15s(f, [0 1], u0, o);
        J = @(t, u) D - spdiags(3*u.^2, 0, n, n);
        o2 = odeset("Jacobian", J, "RelTol", 1e-5, "AbsTol", 1e-8, "Events", ev);
        [t2, u2, te2] = ode15s(f, [0 1], u0, o2);
        dte = abs(te - te2);
        n_states = n;
    "#);
    assert_eq!(scalar(&it, "n_states"), 400.0);
    let te = scalar(&it, "te");
    assert!(te > 0.01 && te < 0.2, "te {te}");
    assert!(scalar(&it, "dte") < 1e-5 * te.max(1.0), "dte {}", scalar(&it, "dte"));
}
