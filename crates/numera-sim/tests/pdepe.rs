//! pdepe and pdeval (roadmap phase 8) against closed-form solutions: the heat equation
//! with a sine initial condition (Dirichlet and Neumann ends, slab and sphere), a 1-D
//! Poisson problem as an elliptic equation (c = 0), and MATLAB's output shapes.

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

const HEAT: &str = r#"
    heat = @(x, t, u, dudx) deal(1, dudx, 0);
    dirichlet = @(xl, ul, xr, ur, t) deal(ul, 0, ur, 0);
    o = odeset("RelTol", 1e-8, "AbsTol", 1e-10);
    t = linspace(0, 0.5, 6);
"#;

/// uₜ = uₓₓ, u(0) = u(1) = 0, u(x, 0) = sin(πx): u = exp(−π²t) sin(πx). The error is
/// O(h²) in space: halving h divides it by about 4.
#[test]
fn heat_equation_matches_the_closed_form_at_second_order() {
    let mut it = interp();
    run(&mut it, HEAT);
    let mut errs = Vec::new();
    for n in [11, 21, 41] {
        run(
            &mut it,
            &format!(
                "x = linspace(0, 1, {n}); sol = pdepe(0, heat, @(x) sin(pi*x), dirichlet, x, t, o);
                 ex = exp(-pi^2*t') * sin(pi*x); err = max(abs(sol(:) - ex(:)));"
            ),
        );
        errs.push(scalar(&it, "err"));
    }
    assert!(errs[2] < 3e-4, "{errs:?}");
    for w in errs.windows(2) {
        let ratio = w[0] / w[1];
        assert!((3.5..4.5).contains(&ratio), "convergence ratio {ratio} from {errs:?}");
    }
}

/// Default tolerances (RelTol 1e-3) still give a few digits, and the shapes are MATLAB's.
#[test]
fn default_tolerances_and_output_shapes() {
    let mut it = interp();
    run(&mut it, HEAT);
    run(
        &mut it,
        "x = linspace(0, 1, 21); [sol, tsol] = pdepe(0, heat, @(x) sin(pi*x), dirichlet, x, t);
         [r, c] = size(sol); nt = numel(tsol);
         ex = exp(-pi^2*t') * sin(pi*x); err = max(abs(sol(:) - ex(:)));
         [u, du] = pdeval(0, x, sol(end, :), [0.25 0.5]);
         ue = exp(-pi^2*0.5) * sin(pi*[0.25 0.5]);",
    );
    assert_eq!((scalar(&it, "r"), scalar(&it, "c"), scalar(&it, "nt")), (6.0, 21.0, 6.0));
    assert!(scalar(&it, "err") < 3e-3, "err {}", scalar(&it, "err"));
    let (u, ue, du) = (num(&it, "u"), num(&it, "ue"), num(&it, "du"));
    for i in 0..2 {
        assert!((u[i] - ue[i]).abs() < 3e-3, "{u:?} vs {ue:?}");
    }
    // the slope at the peak is ~0 (linear interpolation: within one interval's change)
    assert!(du[1].abs() < 0.05, "{du:?}");
}

/// Insulated ends (p = 0, q = 1): u(x, 0) = cos(πx) decays as exp(−π²t) cos(πx).
#[test]
fn neumann_ends() {
    let mut it = interp();
    run(&mut it, HEAT);
    run(
        &mut it,
        "x = linspace(0, 1, 41);
         sol = pdepe(0, heat, @(x) cos(pi*x), @(xl, ul, xr, ur, t) deal(0, 1, 0, 1), x, t, o);
         ex = exp(-pi^2*t') * cos(pi*x); err = max(abs(sol(:) - ex(:)));",
    );
    assert!(scalar(&it, "err") < 1e-3, "err {}", scalar(&it, "err"));
}

/// The sphere (m = 2): u = exp(−π²t) sin(πr)/r with u(1) = 0 and symmetry at r = 0.
#[test]
fn sphere_with_symmetry_at_the_origin() {
    let mut it = interp();
    run(&mut it, HEAT);
    let mut errs = Vec::new();
    for n in [21, 41] {
        run(
            &mut it,
            &format!(
                "r = linspace(0, 1, {n});
                 sol = pdepe(2, heat, @(r) pi*(r == 0) + sin(pi*r)./(r + (r == 0)), @(rl, ul, rr, ur, t) deal(0, 1, ur, 0), r, t, o);
                 ex = exp(-pi^2*t') * [pi, sin(pi*r(2:end))./r(2:end)]; err = max(abs(sol(:) - ex(:)));"
            ),
        );
        errs.push(scalar(&it, "err"));
    }
    assert!(errs[1] < 2e-3 && errs[0] / errs[1] > 3.5, "{errs:?}");
}

/// An elliptic equation (c = 0) gives algebraic equations only: 0 = uₓₓ + π² sin(πx) with
/// u = 0 at both ends is the 1-D Poisson problem u = sin(πx), at every time.
#[test]
fn elliptic_poisson_problem() {
    let mut it = interp();
    run(
        &mut it,
        "x = linspace(0, 1, 41);
         sol = pdepe(0, @(x, t, u, dudx) deal(0, dudx, pi^2*sin(pi*x)), @(x) 0, @(xl, ul, xr, ur, t) deal(ul, 0, ur, 0), x, [0 0.5 1]);
         err = max(max(abs(sol(2:end, :) - sin(pi*x))));",
    );
    let h: f64 = 1.0 / 40.0;
    assert!(scalar(&it, "err") < 2.0 * h * h, "err {}", scalar(&it, "err"));
}

/// MATLAB's two-equation example: one Dirichlet and one Neumann condition per end,
/// a stiff coupling term; sol is nt×nx×2 and the Dirichlet values hold.
#[test]
fn system_of_two_equations() {
    let mut it = interp();
    run(
        &mut it,
        r#"
        function [c, f, s] = pde2(x, t, u, dudx)
          c = [1; 1]; f = [0.024; 0.17] .* dudx; y = u(1) - u(2);
          F = exp(5.73*y) - exp(-11.47*y); s = [-F; F];
        end
        function [pl, ql, pr, qr] = bc2(xl, ul, xr, ur, t)
          pl = [0; ul(2)]; ql = [1; 0]; pr = [ur(1) - 1; 0]; qr = [0; 1];
        end
        x = linspace(0, 1, 20); t = [0 0.005 0.01 0.05 0.1 0.5 1 1.5 2];
        sol = pdepe(0, @pde2, @(x) [1; 0], @bc2, x, t);
        d = size(sol);
        u2left = max(abs(sol(2:end, 1, 2)));
        u1right = max(abs(sol(2:end, end, 1) - 1));
        mid = sol(end, 10, 1);
    "#,
    );
    assert_eq!(num(&it, "d"), vec![9.0, 20.0, 2.0]);
    assert!(scalar(&it, "u2left") < 1e-8 && scalar(&it, "u1right") < 1e-8);
    let mid = scalar(&it, "mid");
    assert!(mid > 0.2 && mid < 0.6, "u1(0.5, 2) = {mid}");
}

#[test]
fn argument_errors() {
    let mut it = interp();
    run(&mut it, HEAT);
    for (code, want) in [
        ("pdepe(3, heat, @(x) 0, dirichlet, linspace(0,1,5), t)", "m must be"),
        ("pdepe(0, heat, @(x) 0, dirichlet, [0 1], t)", "at least 3"),
        ("pdepe(0, heat, @(x) 0, dirichlet, linspace(0,1,5), [0 1])", "at least 3"),
        ("pdepe(0, heat, @(x) 0, dirichlet, [0 0.5 0.4 1], t)", "increasing"),
    ] {
        let e = it.eval(code).unwrap_err().to_string();
        assert!(e.contains(want), "{code}: {e}");
    }
}

/// With the ξ-points the steady radial solutions ln r (m = 1) and 1 − 1/r (m = 2) are
/// reproduced at the nodes of a coarse mesh; midpoint fluxes would leave an O(h²) error.
#[test]
fn xi_points_reproduce_steady_radial_solutions() {
    let mut it = interp();
    run(
        &mut it,
        r#"
        heat = @(x, t, u, dudx) deal(1, dudx, 0);
        r = [1 1.1 1.3 1.6 2]; t = linspace(0, 20, 5); o = odeset("RelTol", 1e-8, "AbsTol", 1e-10);
        s1 = pdepe(1, heat, @(x) 0, @(rl, ul, rr, ur, t) deal(ul, 0, ur - log(2), 0), r, t, o);
        e1 = max(abs(s1(end, :) - log(r)));
        s2 = pdepe(2, heat, @(x) 0, @(rl, ul, rr, ur, t) deal(ul, 0, ur - 0.5, 0), r, t, o);
        e2 = max(abs(s2(end, :) - (1 - 1./r)));
        % a flux condition: u_r = 1/r at r = 2 (q·f = -p gives f = 1/2), u(1) = 0
        s3 = pdepe(1, heat, @(x) 0, @(rl, ul, rr, ur, t) deal(ul, 0, -0.5, 1), r, t, o);
        e3 = max(abs(s3(end, :) - log(r)));
    "#,
    );
    for e in ["e1", "e2", "e3"] {
        assert!(scalar(&it, e) < 1e-6, "{e} = {}", scalar(&it, e));
    }
}

/// Events: the temperature at the centre of a cooling slab falls through 0.5 at
/// t = ln(2)/π² (u = sin(πx)·exp(−π²t)); a terminal event stops the solution there.
#[test]
fn events_locate_and_stop() {
    let mut it = interp();
    run(&mut it, HEAT);
    run(
        &mut it,
        r#"
        x = linspace(0, 1, 41); tt = linspace(0, 0.2, 21);
        ev = @(m, t, xmesh, umesh) deal([umesh(21) - 0.5; umesh(21) - 0.2], [0; 1], [-1; -1]);
        oe = odeset("RelTol", 1e-6, "AbsTol", 1e-8, "Events", ev);
        [sol, tsol, sole, te, ie] = pdepe(0, heat, @(x) sin(pi*x), dirichlet, x, tt, oe);
        exact = log([2; 5])/pi^2;
        nt = numel(tsol); lastt = tsol(end); sz = size(sole);
        [s2, t2] = pdepe(0, heat, @(x) sin(pi*x), dirichlet, x, tt, odeset("Events", @(m, t, xm, u) deal(u(21) - 2, 1, 0)));
        n2 = numel(t2);
    "#,
    );
    let te = num(&it, "te");
    let ex = num(&it, "exact");
    assert_eq!(num(&it, "ie"), vec![1.0, 2.0]);
    // the space discretization shifts the decay rate slightly (h = 1/40)
    for (a, b) in te.iter().zip(&ex) {
        assert!((a - b).abs() < 2e-3 * b, "{te:?} vs {ex:?}");
    }
    assert!(scalar(&it, "lastt") <= te[1] && scalar(&it, "nt") < 21.0);
    assert_eq!(num(&it, "sz"), vec![2.0, 41.0]);
    assert_eq!(scalar(&it, "n2"), 21.0);
}

/// A cylinder (m = 1) with symmetry at the origin: u = J₀(j₀₁r)·exp(−j₀₁²t) converges at
/// second order with the ξ-points and split volumes.
#[test]
fn cylinder_bessel_mode_converges_at_second_order() {
    let mut it = interp();
    run(&mut it, HEAT);
    let mut errs = Vec::new();
    for n in [21, 41] {
        run(
            &mut it,
            &format!(
                "j = fzero(@(z) besselj(0, z), 2.4); r = linspace(0, 1, {n}); tt = linspace(0, 0.1, 6);
                 sol = pdepe(1, heat, @(r) besselj(0, j*r), @(rl, ul, rr, ur, t) deal(0, 1, ur, 0), r, tt, o);
                 ex = exp(-j^2*tt') * besselj(0, j*r); err = max(abs(sol(:) - ex(:)));"
            ),
        );
        errs.push(scalar(&it, "err"));
    }
    assert!(errs[1] < 2e-4 && errs[0] / errs[1] > 3.6, "{errs:?}");
}

/// c depending on u: (1 + u²)·u_t = u_xx + s with s chosen so that u = e^(−t)·sin(πx). The
/// differential rows are integrated as u' = G/M, so c is not frozen over a step: at
/// RelTol 1e-3 and 1e-6 the error against the exact solution falls to the spatial error of
/// the mesh (what a very tight tolerance gives), and c = 1 + t·u works the same way.
#[test]
fn c_depending_on_u_and_t_within_a_step() {
    let mut it = interp();
    run(
        &mut it,
        r#"
        x = linspace(0, 1, 41); t = [0 0.1 0.5 1];
        ex = @(x, t) exp(-t) .* sin(pi*x);
        f1 = @(x, t, u, dudx) deal(1 + u^2, dudx, -(1 + ex(x, t)^2)*ex(x, t) + pi^2*ex(x, t));
        f2 = @(x, t, u, dudx) deal(1 + t*u, dudx, -(1 + t*ex(x, t))*ex(x, t) + pi^2*ex(x, t));
        bc = @(xl, ul, xr, ur, t) deal(ul, 0, ur, 0);
        ic = @(x) sin(pi*x);
        [X, T] = meshgrid(x, t); U = ex(X, T);
        tols = [1e-3 1e-6 1e-9]; e1 = zeros(1, 3); e2 = zeros(1, 3);
        for k = 1:3
            o = odeset("RelTol", tols(k), "AbsTol", tols(k)*1e-2);
            e1(k) = max(max(abs(pdepe(0, f1, ic, bc, x, t, o) - U)));
            e2(k) = max(max(abs(pdepe(0, f2, ic, bc, x, t, o) - U)));
        end
        "#,
    );
    let (e1, e2) = (num(&it, "e1"), num(&it, "e2"));
    eprintln!("c = 1 + u²: {e1:?}\nc = 1 + t·u: {e2:?}");
    for e in [&e1, &e2] {
        // the spatial error of 40 intervals is about 2e-4 here; the time error is well below it
        assert!(e[2] < 1e-3, "{e:?}");
        assert!((e[1] - e[2]).abs() < 0.02 * e[2], "{e:?}");
        assert!((e[0] - e[2]).abs() < 0.2 * e[2], "{e:?}");
    }
}
