//! The language's ODE solvers (ode45, ode23, ode113, ode23s, ode15s, odeset, deval) against closed
//! forms and MATLAB's output shapes.

use numera_core::{Interpreter, Value};

fn interp() -> Interpreter {
    let mut it = Interpreter::new();
    numera_sim::register(&mut it);
    it
}

fn num(it: &mut Interpreter, code: &str, var: &str) -> Vec<f64> {
    it.eval(code).unwrap_or_else(|e| panic!("{code}: {e}"));
    match it.get_var(var) {
        Some(Value::Num(m)) | Some(Value::Bool(m)) => m.data.to_vec(),
        v => panic!("{var} = {v:?}"),
    }
}

fn scalar(code: &str, var: &str) -> f64 {
    num(&mut interp(), code, var)[0]
}

fn near(a: f64, b: f64, tol: f64, what: &str) {
    assert!((a - b).abs() <= tol, "{what}: got {a}, want {b} (±{tol})");
}

#[test]
fn every_solver_follows_exponential_decay() {
    for solver in ["ode45", "ode23", "ode113", "ode23s", "ode15s"] {
        let y = scalar(&format!("o = odeset('RelTol', 1e-8, 'AbsTol', 1e-10); [t, y] = {solver}(@(t, y) -2*y, [0 1], 3, o); e = y(end);"), "e");
        // ode23s is second order: its global error is the largest
        near(y, 3.0 * (-2.0f64).exp(), if solver == "ode23s" { 1e-5 } else { 1e-6 }, solver);
        let t = scalar(&format!("[t, y] = {solver}(@(t, y) -2*y, [0 1], 3); e = t(end);"), "e");
        assert_eq!(t, 1.0, "{solver} ends at tf");
    }
}

#[test]
fn default_tolerances_are_matlabs() {
    // RelTol 1e-3: about three correct digits
    let y = scalar("[t, y] = ode45(@(t, y) -y, [0 2], 1); e = y(end);", "e");
    near(y, (-2.0f64).exp(), 1e-3, "ode45 defaults");
}

#[test]
fn output_shapes_match_matlab() {
    let mut it = interp();
    // two states: y has one column per state, t is a column
    let s = num(&mut it, "[t, y] = ode45(@(t, y) [y(2); -y(1)], [0 1], [1; 0]); s = [size(t) size(y)];", "s");
    assert_eq!((s[1], s[3]), (1.0, 2.0));
    assert_eq!(s[0], s[2]);
    // ode45 refines each step with 3 interpolated points
    let n = num(&mut it, "n = mod(numel(t) - 1, 4);", "n");
    assert_eq!(n[0], 0.0);
    // a list of times gives exactly those times
    let y = num(&mut it, "[t, y] = ode45(@(t, y) [y(2); -y(1)], 0:0.5:2, [1; 0], odeset('RelTol', 1e-9, 'AbsTol', 1e-12)); s = [size(y) t'];", "s");
    assert_eq!(&y[..2], &[5.0, 2.0]);
    assert_eq!(&y[2..], &[0.0, 0.5, 1.0, 1.5, 2.0]);
    let c = num(&mut it, "c = y(:, 1)';", "c");
    for (k, v) in c.iter().enumerate() {
        near(*v, (0.5 * k as f64).cos(), 1e-7, "cos at listed times");
    }
    // integrating backwards
    let b = num(&mut it, "[t, y] = ode23(@(t, y) y, [1 0], exp(1), odeset('RelTol', 1e-8)); b = [t(end) y(end)];", "b");
    assert_eq!(b[0], 0.0);
    near(b[1], 1.0, 1e-6, "backwards");
}

#[test]
fn stiff_solvers_handle_a_stiff_problem() {
    // y' = -1000 (y - cos t), y(0) = 0
    let l: f64 = 1000.0;
    let exact = (l * l * 1f64.cos() + l * 1f64.sin()) / (l * l + 1.0);
    for solver in ["ode15s", "ode23s"] {
        let mut it = interp();
        let v = num(&mut it, &format!("[t, y] = {solver}(@(t, y) -1000*(y - cos(t)), [0 1], 0, odeset('RelTol', 1e-6, 'AbsTol', 1e-9)); v = y(end);"), "v");
        near(v[0], exact, 1e-5, solver);
        // an explicit solver needs over 3500 steps on [0, 10] to stay stable
        let n = num(&mut it, &format!("[t, y] = {solver}(@(t, y) -1000*(y - cos(t)), [0 10], 0); n = numel(t);"), "n");
        assert!(n[0] < 400.0, "{solver} took {} points on a stiff problem", n[0]);
    }
    // the same with an analytic Jacobian
    let v = scalar("o = odeset('Jacobian', @(t, y) -1000, 'RelTol', 1e-6, 'AbsTol', 1e-9); [t, y] = ode15s(@(t, y) -1000*(y - cos(t)), [0 1], 0, o); v = y(end);", "v");
    near(v, exact, 1e-5, "ode15s with Jacobian");
    let v = scalar("o = odeset('Jacobian', -1000); [t, y] = ode23s(@(t, y) -1000*(y - cos(t)), [0 1], 0, o); v = y(end);", "v");
    near(v, exact, 1e-3, "ode23s with a constant Jacobian");
}

#[test]
fn van_der_pol_is_solved_by_ode15s() {
    // mu = 1000: classic stiff test; y1 stays in [-2.1, 2.1]
    let v = num(&mut interp(), "f = @(t, y) [y(2); 1000*(1 - y(1)^2)*y(2) - y(1)]; [t, y] = ode15s(f, [0 3000], [2; 0]); v = [max(abs(y(:, 1))) numel(t)];", "v");
    assert!(v[0] < 2.1, "amplitude {}", v[0]);
    assert!(v[1] < 5000.0, "{} points", v[1]);
}

#[test]
fn terminal_events_stop_the_run() {
    // a ball dropped from 10 m hits the ground at sqrt(2*10/9.81)
    let code = "function [v, term, dir] = ground(t, y)\n  v = y(1); term = 1; dir = -1;\nend\n\
                o = odeset('Events', @ground, 'RelTol', 1e-8, 'AbsTol', 1e-10);\n\
                [t, y, te, ye, ie] = ode45(@(t, y) [y(2); -9.81], [0 5], [10; 0], o);\n\
                r = [te ye ie t(end) y(end, 1) size(te)];";
    let r = num(&mut interp(), code, "r");
    let want = (20.0f64 / 9.81).sqrt();
    near(r[0], want, 1e-7, "te");
    near(r[1], 0.0, 1e-7, "ye(1)");
    near(r[2], -9.81 * want, 1e-6, "ye(2)");
    assert_eq!(r[3], 1.0, "ie");
    assert_eq!(r[4], r[0], "the run ends at the event");
    near(r[5], 0.0, 1e-7, "last y");
    assert_eq!(&r[6..], &[1.0, 1.0]);
}

#[test]
fn non_terminal_events_are_all_recorded() {
    // zero crossings of sin(t) on (0, 10]: pi, 2pi, 3pi; only rising ones with direction 1: 2pi
    let code = "function [v, term, dir] = cross(t, y)\n  v = y(1); term = 0; dir = 0;\nend\n\
                function [v, term, dir] = rising(t, y)\n  v = y(1); term = 0; dir = 1;\nend\n\
                o = odeset('Events', @cross, 'RelTol', 1e-9, 'AbsTol', 1e-12);\n\
                [t, y, te] = ode45(@(t, y) [y(2); -y(1)], [0 10], [0; 1], o);\n\
                [t, y, te2] = ode45(@(t, y) [y(2); -y(1)], [0 10], [0; 1], odeset(o, 'Events', @rising));\n\
                r = [te' te2' t(end)];";
    let r = num(&mut interp(), code, "r");
    let pi = std::f64::consts::PI;
    assert_eq!(r.len(), 5, "{r:?}");
    for (k, v) in r[..3].iter().enumerate() {
        near(*v, pi * (k + 1) as f64, 1e-7, "crossing");
    }
    near(r[3], 2.0 * pi, 1e-7, "rising crossing");
    assert_eq!(r[4], 10.0);
}

#[test]
fn mass_matrices() {
    // M y' = -y with M = diag(2, 4): y = exp(-t/2), exp(-t/4)
    for solver in ["ode15s", "ode23s", "ode45"] {
        let v = num(&mut interp(), &format!("o = odeset('Mass', [2 0; 0 4], 'RelTol', 1e-8, 'AbsTol', 1e-10); [t, y] = {solver}(@(t, y) -y, [0 1], [1; 1], o); v = y(end, :);"), "v");
        near(v[0], (-0.5f64).exp(), 1e-6, solver);
        near(v[1], (-0.25f64).exp(), 1e-6, solver);
    }
    // time-dependent mass M(t) = 1 + t: y' = -y / (1 + t), y = 1 / (1 + t)
    let v = scalar("o = odeset('Mass', @(t) 1 + t, 'RelTol', 1e-8, 'AbsTol', 1e-10); [t, y] = ode15s(@(t, y) -y, [0 1], 1, o); v = y(end);", "v");
    near(v, 0.5, 1e-6, "M(t)");
    // state-dependent mass M(t, y) = y: y y' = 1, y = sqrt(1 + 2t)
    let v = scalar("o = odeset('Mass', @(t, y) y, 'MStateDependence', 'strong', 'RelTol', 1e-8, 'AbsTol', 1e-10); [t, y] = ode15s(@(t, y) 1, [0 1], 1, o); v = y(end);", "v");
    near(v, 3f64.sqrt(), 1e-6, "M(t, y)");
    // a singular mass matrix is for ode15s only
    let e = interp().eval("[t, y] = ode45(@(t, y) -y, [0 1], [1; 1], odeset('Mass', [1 0; 0 0]));").unwrap_err().to_string();
    assert!(e.contains("singular") && e.contains("ode15s"), "{e}");
}

/// ode15s with a singular mass matrix: y1' = -y1 with the algebraic y2 = 2 y1, from an
/// inconsistent y2(0) (corrected) — and the slider-crank-like index-1 problem of MATLAB's
/// documentation, the Robertson kinetics with the conservation law.
#[test]
fn ode15s_solves_index_one_daes() {
    let v = num(&mut interp(), "o = odeset('Mass', [1 0; 0 0], 'RelTol', 1e-8, 'AbsTol', 1e-10); [t, y] = ode15s(@(t, y) [-y(1); y(2) - 2*y(1)], [0 2], [1; 0], o); v = [y(1, 2), y(end, :)];", "v");
    near(v[0], 2.0, 1e-9, "consistent y2(0)");
    near(v[1], (-2.0f64).exp(), 1e-6, "y1(2)");
    near(v[2], 2.0 * (-2.0f64).exp(), 1e-6, "y2(2)");
    let v = num(
        &mut interp(),
        "f = @(t, y) [-0.04*y(1) + 1e4*y(2)*y(3); 0.04*y(1) - 1e4*y(2)*y(3) - 3e7*y(2)^2; y(1) + y(2) + y(3) - 1];
         o = odeset('Mass', [1 0 0; 0 1 0; 0 0 0], 'RelTol', 1e-6, 'AbsTol', [1e-8 1e-12 1e-8]);
         [t, y] = ode15s(f, [0 40], [1; 0; 0], o); v = y(end, :);",
        "v",
    );
    near(v[0], 0.7158270687, 2e-5, "Robertson y1(40)");
    near(v[1], 9.185535e-6, 1e-9, "Robertson y2(40)");
    near(v[0] + v[1] + v[2], 1.0, 1e-12, "conservation");
}

/// ode15i on y' = -y written implicitly, a DAE with an algebraic component, events and deval;
/// decic completes inconsistent starts.
#[test]
fn ode15i_and_decic() {
    let v = scalar("o = odeset('RelTol', 1e-8, 'AbsTol', 1e-10); [t, y] = ode15i(@(t, y, yp) yp + 2*y, [0 1], 3, -6, o); v = y(end);", "v");
    near(v, 3.0 * (-2.0f64).exp(), 1e-6, "decay");
    // the pendulum in its angle, with the rod force as an algebraic unknown: θ'' = -sin θ,
    // as y = [θ; ω; F]: θ' = ω, ω' = -sin θ, F = cos θ + ω² (the tension, per unit mass)
    let v = num(
        &mut interp(),
        "f = @(t, y, yp) [yp(1) - y(2); yp(2) + sin(y(1)); y(3) - cos(y(1)) - y(2)^2];
         [y0, yp0, r] = decic(f, 0, [1; 0; 0], [1; 1; 0], [0; 0; 0], [0; 0; 0]);
         o = odeset('RelTol', 1e-8, 'AbsTol', 1e-10);
         sol = ode15i(f, [0 5], y0, yp0, o); w = deval(sol, 5); v = [y0(3), r, w(1), sol.y(3, end) - cos(sol.y(1, end)) - sol.y(2, end)^2];",
        "v",
    );
    near(v[0], 1f64.cos(), 1e-10, "decic F(0)");
    assert!(v[1] < 1e-9, "residual {}", v[1]);
    let reference = scalar("o = odeset('RelTol', 1e-11, 'AbsTol', 1e-12); [t, y] = ode45(@(t, y) [y(2); -sin(y(1))], [0 5], [1; 0], o); v = y(end, 1);", "v");
    near(v[2], reference, 1e-5, "θ(5)");
    near(v[3], 0.0, 1e-9, "the algebraic equation holds");
    // an event: θ crosses 0 going down, at a quarter period
    let v = num(
        &mut interp(),
        "f = @(t, y, yp) [yp(1) - y(2); yp(2) + y(1)];
         o = odeset('RelTol', 1e-8, 'AbsTol', 1e-10, 'Events', @(t, y, yp) deal(y(1), 1, -1));
         [t, y, te, ye, ie] = ode15i(f, [0 10], [1; 0], [0; -1], o); v = [te, t(end), ie];",
        "v",
    );
    near(v[0], std::f64::consts::FRAC_PI_2, 1e-6, "event time");
    near(v[1], std::f64::consts::FRAC_PI_2, 1e-6, "stops there");
    assert_eq!(v[2], 1.0);
    // an inconsistent start is refused with a pointer to decic
    let e = interp().eval("ode15i(@(t, y, yp) yp + y, [0 1], 1, 0)").unwrap_err().to_string();
    assert!(e.contains("consistent") && e.contains("decic"), "{e}");
    // too many fixed values
    let e = interp().eval("decic(@(t, y, yp) yp + y, 0, 1, 1, 0, 1)").unwrap_err().to_string();
    assert!(e.contains("at most 1"), "{e}");
}

#[test]
fn per_component_absolute_tolerance() {
    // a tiny component needs its own AbsTol to be accurate
    let v = num(&mut interp(), "o = odeset('RelTol', 1e-6, 'AbsTol', [1e-6 1e-14]); [t, y] = ode45(@(t, y) [-y(1); -y(2)], [0 1], [1; 1e-9], o); v = y(end, :);", "v");
    let e = (-1.0f64).exp();
    near(v[0], e, 1e-5, "large component");
    near(v[1], 1e-9 * e, 1e-14, "small component");
}

#[test]
fn odeset_and_odeget() {
    let mut it = interp();
    let v = num(&mut it, "o = odeset('reltol', 1e-4, 'AbsTol', 1e-8); v = [odeget(o, 'RelTol') odeget(o, 'abstol') odeget(o, 'MaxStep', 7)];", "v");
    assert_eq!(v, vec![1e-4, 1e-8, 7.0]);
    let v = num(&mut it, "p = odeset(o, 'RelTol', 1e-2); v = [odeget(p, 'RelTol') odeget(p, 'AbsTol') isempty(odeget(p, 'Events'))];", "v");
    assert_eq!(v, vec![1e-2, 1e-8, 1.0]);
    let v = num(&mut it, "q = odeset(o, odeset('MaxStep', 0.5)); v = [odeget(q, 'MaxStep') odeget(q, 'RelTol')];", "v");
    assert_eq!(v, vec![0.5, 1e-4]);
    let e = it.eval("odeset('Bogus', 1)").unwrap_err().to_string();
    assert!(e.contains("unknown ODE option"), "{e}");
    // the old [reltol abstol] form still works
    let y = scalar("[t, y] = ode45(@(t, x) -x, [0 1], 1, [1e-8 1e-10]); e = y(end);", "e");
    near(y, (-1.0f64).exp(), 1e-7, "old tolerance form");
}

#[test]
fn max_step_limits_the_steps() {
    let v = scalar("[t, y] = ode23(@(t, y) 0*y, [0 1], 1, odeset('MaxStep', 0.01)); v = max(diff(t));", "v");
    assert!(v <= 0.01 + 1e-12, "{v}");
}

#[test]
fn deval_evaluates_a_solution_struct() {
    let mut it = interp();
    let v = num(&mut it, "sol = ode45(@(t, y) [y(2); -y(1)], [0 2], [1; 0], odeset('RelTol', 1e-10, 'AbsTol', 1e-12)); v = deval(sol, [0.3 1.7]);", "v");
    // column per time, rows per component
    near(v[0], 0.3f64.cos(), 1e-6, "y1(0.3)");
    near(v[1], -(0.3f64.sin()), 1e-6, "y2(0.3)");
    near(v[2], 1.7f64.cos(), 1e-6, "y1(1.7)");
    let v = num(&mut it, "[y, yp] = deval(sol, 1, 2); v = [y yp];", "v");
    near(v[0], -(1f64.sin()), 1e-6, "component 2");
    near(v[1], -(1f64.cos()), 1e-6, "its derivative");
    let s = num(&mut it, "s = [strcmp(sol.solver, 'ode45') size(sol.y, 1) sol.x(end)];", "s");
    assert_eq!(s, vec![1.0, 2.0, 2.0]);
    let e = it.eval("deval(sol, 3)").unwrap_err().to_string();
    assert!(e.contains("outside"), "{e}");
}

#[test]
fn errors_name_the_problem() {
    for (code, needle) in [
        ("ode45(@(t, y) [1; 2], [0 1], 1)", "returned 2 values"),
        ("ode45(@(t, y) -y, [0 0], 1)", "must differ"),
        ("ode45(@(t, y) -y, 1, 1)", "at least two"),
        ("ode23(@(t, y) -y, [0 1], 1, odeset('AbsTol', [1 2]))", "AbsTol"),
        ("ode15s(@(t, y) -y, [0 1], [1; 1], odeset('Mass', eye(3)))", "2×2"),
    ] {
        let e = interp().eval(code).expect_err(code).to_string();
        assert!(e.contains(needle), "{code}: {e}");
    }
}

#[test]
fn ode45_and_ode15s_stop_on_interrupt() {
    use std::sync::atomic::Ordering;
    let mut it = numera_core::Interpreter::new();
    numera_sim::register(&mut it);
    for solver in ["ode45", "ode15s"] {
        it.eval("keep = 7;").unwrap();
        let flag = it.interrupt_flag();
        let stopper = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(150));
            flag.store(true, Ordering::Relaxed);
        });
        let code = format!("[t, y] = {solver}(@(t, y) [y(2); -y(1)], [0 1e9], [1; 0]);");
        let (_, err) = it.run(&code);
        stopper.join().unwrap();
        let err = err.unwrap_or_else(|| panic!("{solver} must stop"));
        assert!(numera_core::interrupt::is_interrupt(&err), "{solver}: {err}");
        assert_eq!(it.get_var("keep").unwrap().as_scalar().unwrap(), 7.0);
    }
}

#[test]
fn ode113_is_high_order_and_takes_few_steps() {
    let mut it = interp();
    // harmonic oscillator on [0, 20] at tight tolerances
    let v = num(
        &mut it,
        "o = odeset('RelTol', 1e-10, 'AbsTol', 1e-12); [t, y] = ode113(@(t, y) [y(2); -y(1)], [0 20], [1; 0], o); \
         [t2, y2] = ode45(@(t, y) [y(2); -y(1)], [0 20], [1; 0], odeset(o, 'Refine', 1)); \
         v = [max(abs(y(:, 1) - cos(t))) numel(t) numel(t2) t(end)];",
        "v",
    );
    assert!(v[0] < 1e-8, "error {}", v[0]);
    // a high-order multistep method needs far fewer steps than ode45 here
    assert!(v[1] * 3.0 < v[2], "ode113 {} steps, ode45 {}", v[1], v[2]);
    assert_eq!(v[3], 20.0);
    // a list of output times, and integrating backwards
    let v = num(&mut it, "[t, y] = ode113(@(t, y) [y(2); -y(1)], linspace(0, 5, 11), [1; 0], o); v = [numel(t) max(abs(y(:, 1) - cos(t)))];", "v");
    assert_eq!(v[0], 11.0);
    assert!(v[1] < 1e-8, "{}", v[1]);
    let v = scalar("[t, y] = ode113(@(t, y) y, [1 0], exp(1), odeset('RelTol', 1e-9, 'AbsTol', 1e-12)); v = y(end);", "v");
    near(v, 1.0, 1e-7, "backwards");
    // the default tolerances give about three digits
    let v = scalar("[t, y] = ode113(@(t, y) -y, [0 2], 1); v = y(end);", "v");
    near(v, (-2.0f64).exp(), 1e-3, "defaults");
}

#[test]
fn ode113_events_and_deval() {
    let code = "function [v, term, dir] = ground(t, y)\n  v = y(1); term = 1; dir = -1;\nend\n\
                o = odeset('Events', @ground, 'RelTol', 1e-8, 'AbsTol', 1e-10);\n\
                [t, y, te, ye, ie] = ode113(@(t, y) [y(2); -9.81], [0 5], [10; 0], o);\n\
                r = [te ye ie t(end)];";
    let r = num(&mut interp(), code, "r");
    let want = (20.0f64 / 9.81).sqrt();
    near(r[0], want, 1e-7, "te");
    near(r[1], 0.0, 1e-7, "ye(1)");
    assert_eq!(r[3], 1.0);
    assert_eq!(r[4], r[0]);
    let mut it = interp();
    let v = num(
        &mut it,
        "sol = ode113(@(t, y) [y(2); -y(1)], [0 5], [1; 0], odeset('RelTol', 1e-10, 'AbsTol', 1e-12)); x = 0:0.05:5; \
         [y, yp] = deval(sol, x); v = [max(abs(y(1, :) - cos(x))) max(abs(yp(1, :) + sin(x)))];",
        "v",
    );
    // deval follows the steps' own interpolants, not a cubic between long steps
    assert!(v[0] < 1e-8 && v[1] < 1e-7, "{v:?}");
    let s = num(&mut it, "s = strcmp(sol.solver, 'ode113');", "s");
    assert_eq!(s[0], 1.0);
}
