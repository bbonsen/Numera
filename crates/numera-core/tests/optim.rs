//! Root finding and optimization: fzero, fminbnd, fminsearch, fminunc, fsolve, lsqnonlin,
//! lsqcurvefit, lsqnonneg, linprog, quadprog, fmincon, and their options.
//! Expected values are MATLAB's documented results or known optima.

use numera_core::{Interpreter, Value};

fn run(src: &str) -> Interpreter {
    let mut it = Interpreter::new();
    if let Err(e) = it.eval(src) {
        panic!("{src}\n{e}");
    }
    it
}
fn num(it: &Interpreter, n: &str) -> Vec<f64> {
    it.get_var(n).unwrap_or_else(|| panic!("no variable {n}")).to_matrix().unwrap().data
}
fn size(it: &Interpreter, n: &str) -> (usize, usize) {
    it.get_var(n).unwrap_or_else(|| panic!("no variable {n}")).size()
}
fn text(it: &Interpreter, n: &str) -> String {
    match it.get_var(n) {
        Some(Value::Str(s) | Value::Char(s)) => s.clone(),
        other => panic!("{n} is {other:?}"),
    }
}
fn err(src: &str) -> String {
    let e = Interpreter::new().eval(src).unwrap_err();
    format!("{} | {}", e.message, e.hint.unwrap_or_default())
}
fn close(got: &[f64], want: &[f64], tol: f64) {
    assert_eq!(got.len(), want.len(), "got {got:?}, want {want:?}");
    for (g, w) in got.iter().zip(want) {
        assert!((g - w).abs() <= tol, "got {got:?}, want {want:?} (tol {tol})");
    }
}

const ROSENBROCK: &str = "rb = @(x) 100*(x(2) - x(1)^2)^2 + (1 - x(1))^2;\n";

#[test]
fn fzero_bracket_and_start_point() {
    let it = run("[x, fv, flag, out] = fzero(@(x) x.^3 - 2*x - 5, 2);\n\
                  y = fzero(@sin, [3 4]); z = fzero(@(x) exp(x) - 2, 0); it = out.iterations; fc = out.funcCount;\n\
                  alg = out.algorithm;");
    close(&num(&it, "x"), &[2.0945514815423265], 1e-14);
    assert!(num(&it, "fv")[0].abs() < 1e-14);
    assert_eq!(num(&it, "flag"), [1.0]);
    close(&num(&it, "y"), &[std::f64::consts::PI], 1e-15);
    close(&num(&it, "z"), &[2f64.ln()], 1e-15);
    assert!(num(&it, "fc")[0] >= num(&it, "it")[0]);
    assert_eq!(text(&it, "alg"), "bisection, interpolation");
}

#[test]
fn fzero_failures() {
    // no sign change: 1 + x^2 has no real root
    let it = run("[x, fv, flag] = fzero(@(x) 1 + x.^2, 1, optimset('Display', 'off', 'MaxFunEvals', 200));");
    assert!(num(&it, "x")[0].is_nan());
    assert_eq!(num(&it, "flag"), [-6.0]);
    // a pole: tan changes sign at pi/2 but has no root there (MATLAB's example, exitflag -5)
    let it = run("[x, fv, flag] = fzero(@tan, [1 2], optimset('Display', 'off'));");
    assert_eq!(num(&it, "flag"), [-5.0]);
    close(&num(&it, "x"), &[std::f64::consts::FRAC_PI_2], 1e-12);
    assert!(err("fzero(@(x) x.^2 + 1, [0 1])").contains("differ in sign"));
    assert!(err("fzero(@(x) x, [1 2 3])").contains("bracket"));
    assert!(err("fzero(3, 1)").contains("function handle"));
}

#[test]
fn fminbnd_works() {
    let it = run("[x, fv, flag, out] = fminbnd(@cos, 3, 4); [x2, f2] = fminbnd(@(x) (x - 2).^2 + 1, 0, 5, optimset('TolX', 1e-10));\n\
                  [x3, f3, flag3] = fminbnd(@(x) x, 2, 1, optimset('Display', 'off'));");
    close(&num(&it, "x"), &[std::f64::consts::PI], 1e-4);
    close(&num(&it, "fv"), &[-1.0], 1e-8);
    assert_eq!(num(&it, "flag"), [1.0]);
    close(&num(&it, "x2"), &[2.0], 1e-8);
    close(&num(&it, "f2"), &[1.0], 1e-12);
    assert_eq!(num(&it, "flag3"), [-2.0]);
    assert_eq!(size(&it, "x3"), (0, 0));
}

#[test]
fn fminsearch_matches_matlab() {
    let it = run(&format!("{ROSENBROCK}[x, fv, flag, out] = fminsearch(rb, [-1.2 1]); it = out.iterations; fc = out.funcCount;"));
    close(&num(&it, "x"), &[1.0, 1.0], 1e-4);
    assert_eq!(size(&it, "x"), (1, 2));
    // MATLAB: fval = 8.1777e-10, 85 iterations, 159 function evaluations
    close(&num(&it, "fv"), &[8.1777e-10], 1e-13);
    assert_eq!(num(&it, "it"), [85.0]);
    assert_eq!(num(&it, "fc"), [159.0]);
    assert_eq!(num(&it, "flag"), [1.0]);
    // a limit reached gives exitflag 0
    let it = run(&format!("{ROSENBROCK}[x, fv, flag] = fminsearch(rb, [-1.2 1], optimset('MaxIter', 10, 'Display', 'off'));"));
    assert_eq!(num(&it, "flag"), [0.0]);
}

#[test]
fn fminunc_finite_differences_and_user_gradient() {
    let it = run(&format!("{ROSENBROCK}[x, fv, flag, out, g, H] = fminunc(rb, [-1.2; 1]); alg = out.algorithm;"));
    close(&num(&it, "x"), &[1.0, 1.0], 1e-4);
    assert!(num(&it, "fv")[0] < 1e-9);
    assert_eq!(num(&it, "flag"), [1.0]);
    assert_eq!(size(&it, "g"), (2, 1));
    assert_eq!(size(&it, "H"), (2, 2));
    assert_eq!(text(&it, "alg"), "quasi-newton");
    let it = run("function [f, g] = rbg(x)\n  f = 100*(x(2) - x(1)^2)^2 + (1 - x(1))^2;\n  g = [-400*(x(2) - x(1)^2)*x(1) - 2*(1 - x(1)); 200*(x(2) - x(1)^2)];\nend\n\
                  [x, fv, flag] = fminunc(@rbg, [-1.2; 1], optimoptions('fminunc', 'SpecifyObjectiveGradient', true));\n\
                  [x2, fv2] = fminunc(@rbg, [-1.2; 1], optimset('GradObj', 'on'));\n\
                  q = fminunc(@(x) sum((x - [1 2 3]).^2), [0 0 0]);");
    close(&num(&it, "x"), &[1.0, 1.0], 1e-5);
    assert_eq!(num(&it, "flag"), [1.0]);
    close(&num(&it, "x2"), &num(&it, "x"), 1e-12);
    close(&num(&it, "q"), &[1.0, 2.0, 3.0], 1e-6);
}

#[test]
fn fsolve_systems() {
    // MATLAB's fsolve example: x = [0.5671; 0.5671]
    let it = run("F = @(x) [2*x(1) - x(2) - exp(-x(1)); -x(1) + 2*x(2) - exp(-x(2))];\n\
                  [x, fv, flag, out, J] = fsolve(F, [-5; -5]); alg = out.algorithm;\n\
                  [x2, fv2, flag2] = fsolve(F, [-5; -5], optimoptions('fsolve', 'Algorithm', 'levenberg-marquardt'));\n\
                  [x3, fv3, flag3] = fsolve(@(x) x.^2 + 1, 1, optimset('Display', 'off'));");
    close(&num(&it, "x"), &[0.567143290409784, 0.567143290409784], 1e-7);
    assert!(num(&it, "fv").iter().all(|v| v.abs() < 1e-6));
    assert!(num(&it, "flag")[0] >= 1.0);
    assert_eq!(size(&it, "J"), (2, 2));
    assert_eq!(text(&it, "alg"), "trust-region-dogleg");
    close(&num(&it, "x2"), &[0.567143290409784, 0.567143290409784], 1e-7);
    assert!(num(&it, "flag2")[0] >= 1.0);
    // x^2 + 1 = 0 has no real root
    assert!(num(&it, "flag3")[0] <= 0.0);
    // fval keeps the shape the function returns
    let it = run("[x, fv] = fsolve(@(x) [x(1) - 1, x(2) - 2], [0 0]);");
    assert_eq!(size(&it, "fv"), (1, 2));
    close(&num(&it, "x"), &[1.0, 2.0], 1e-8);
}

#[test]
fn fsolve_with_jacobian_and_matrix_unknown() {
    let it = run("function [F, J] = sys(x)\n  F = [x(1)^2 + x(2)^2 - 4; x(1) - x(2)];\n  J = [2*x(1), 2*x(2); 1, -1];\nend\n\
                  [x, fv, flag, out] = fsolve(@sys, [1; 0.5], optimset('Jacobian', 'on'));\n\
                  X = fsolve(@(X) X*X - [2 1; 1 2], ones(2));");
    close(&num(&it, "x"), &[2f64.sqrt(), 2f64.sqrt()], 1e-9);
    assert_eq!(num(&it, "flag"), [1.0]);
    // a matrix square root of [2 1; 1 2]
    let x = num(&it, "X");
    assert_eq!(size(&it, "X"), (2, 2));
    let (a, b) = (x[0], x[2]);
    close(&[a * a + b * b, 2.0 * a * b], &[2.0, 1.0], 1e-6);
}

#[test]
fn lsqnonlin_powell_and_bounds() {
    // Powell's singular function: minimum 0 at the origin
    let it = run("pw = @(x) [x(1) + 10*x(2); sqrt(5)*(x(3) - x(4)); (x(2) - 2*x(3))^2; sqrt(10)*(x(1) - x(4))^2];\n\
                  [x, resnorm, res, flag, out, lam, J] = lsqnonlin(pw, [3 -1 0 1]);");
    assert!(num(&it, "resnorm")[0] < 1e-10);
    assert!(num(&it, "x").iter().all(|v| v.abs() < 1e-2));
    assert_eq!(size(&it, "res"), (4, 1));
    assert_eq!(size(&it, "J"), (4, 4));
    assert!(num(&it, "flag")[0] > 0.0);
    // MATLAB's example: fit exp decay; with bounds
    let it = run("d = linspace(0, 3); y = exp(-1.3*d) + 0.05*sin(13*d);\n\
                  r = @(k) exp(-k*d) - y; [k, rn] = lsqnonlin(r, 4);\n\
                  [kb, rnb, res, flag, out, lam] = lsqnonlin(r, 4, 1.5, 3); lo = lam.lower;");
    close(&num(&it, "k"), &[1.3], 0.05);
    close(&num(&it, "kb"), &[1.5], 1e-12);
    assert!(num(&it, "lo")[0] > 0.0);
    assert!(err("lsqnonlin(@(x) x, [1 2], [0 0 0])").contains("3 values"));
}

#[test]
fn lsqcurvefit_recovers_parameters() {
    let it = run("xd = 0:0.5:5; yd = 3*exp(-0.7*xd) + 0.5;\n\
                  model = @(p, x) p(1)*exp(-p(2)*x) + p(3);\n\
                  [p, rn, res, flag, out] = lsqcurvefit(model, [1 1 0], xd, yd);\n\
                  [pb, rnb, resb, flagb, outb, lam] = lsqcurvefit(model, [1 1 0], xd, yd, [0 0 0.6], [10 10 10]); lo = lam.lower;");
    close(&num(&it, "p"), &[3.0, 0.7, 0.5], 1e-6);
    assert!(num(&it, "rn")[0] < 1e-12);
    assert_eq!(size(&it, "p"), (1, 3));
    assert_eq!(size(&it, "res"), (1, 11));
    close(&num(&it, "pb")[2..], &[0.6], 1e-12);
    assert!(num(&it, "lo")[2] > 0.0);
    assert!(err("lsqcurvefit(@(p, x) p*x, 1, [1 2 3], [1 2])").contains("ydata has 2"));
}

#[test]
fn lsqnonneg_matlab_example() {
    let it = run("C = [0.0372 0.2869; 0.6861 0.7071; 0.6233 0.6245; 0.6344 0.6170]; d = [0.8587; 0.1781; 0.0747; 0.8405];\n\
                  [x, rn, res, flag, out, lam] = lsqnonneg(C, d); plain = C \\ d;");
    close(&num(&it, "x"), &[0.0, 0.6929], 1e-4);
    close(&num(&it, "rn"), &[0.8315], 1e-4);
    assert_eq!(num(&it, "flag"), [1.0]);
    let lam = num(&it, "lam");
    assert!(lam[0] < 0.0 && lam[1].abs() < 1e-10);
    // the unconstrained solution has a negative entry
    assert!(num(&it, "plain")[0] < 0.0);
}

#[test]
fn linprog_known_optima() {
    let it = run("A = [1 1; 1 1/4; 1 -1; -1/4 -1; -1 -1; -1 1]; b = [2 1 2 1 -1 2]; f = [-1 -1/3];\n\
                  [x, fv, flag, out, lam] = linprog(f, A, b); li = lam.ineqlin;\n\
                  [x2, fv2, flag2, out2, lam2] = linprog(f, A, b, [1 1/4], 1/2, [-1 -0.5], [1.5 1.25]); up = lam2.upper; eq = lam2.eqlin;");
    close(&num(&it, "x"), &[2.0 / 3.0, 4.0 / 3.0], 1e-12);
    close(&num(&it, "fv"), &[-10.0 / 9.0], 1e-12);
    assert_eq!(num(&it, "flag"), [1.0]);
    close(&num(&it, "li"), &[1.0 / 9.0, 8.0 / 9.0, 0.0, 0.0, 0.0, 0.0], 1e-12);
    close(&num(&it, "x2"), &[0.1875, 1.25], 1e-12);
    close(&num(&it, "fv2"), &[-0.6041666666666666], 1e-12);
    close(&num(&it, "eq"), &[1.0], 1e-12);
    close(&num(&it, "up"), &[0.0, 1.0 / 12.0], 1e-12);
    // a production-planning LP: max 3a + 5b, a <= 4, 2b <= 12, 3a + 2b <= 18 → (2, 6), 36
    let it = run("[x, fv] = linprog([-3 -5], [1 0; 0 2; 3 2], [4 12 18], [], [], [0 0], []);");
    close(&num(&it, "x"), &[2.0, 6.0], 1e-12);
    close(&num(&it, "fv"), &[-36.0], 1e-12);
    // degenerate LP that cycles under Dantzig's rule without anti-cycling (Beale)
    let it = run("f = [-0.75 150 -0.02 6]; A = [0.25 -60 -0.04 9; 0.5 -90 -0.02 3; 0 0 1 0]; b = [0 0 1];\n\
                  [x, fv, flag] = linprog(f, A, b, [], [], zeros(4, 1), []);");
    close(&num(&it, "fv"), &[-0.05], 1e-12);
    assert_eq!(num(&it, "flag"), [1.0]);
}

#[test]
fn linprog_infeasible_unbounded_and_errors() {
    let it = run("o = optimset('Display', 'off'); [x, fv, flag] = linprog([1 1], [-1 -1], -3, [], [], [0 0], [1 1], o);\n\
                  [x2, fv2, flag2] = linprog([-1 0], [0 1], 1, [], [], [0 0], [], o);");
    assert_eq!(num(&it, "flag"), [-2.0]);
    assert_eq!(size(&it, "x"), (0, 0));
    assert_eq!(num(&it, "flag2"), [-3.0]);
    assert!(err("linprog([1 2], [1 2 3], 1)").contains("3 columns"));
    assert!(err("linprog([1 2], [1 2], [1 2])").contains("right-hand side"));
}

#[test]
fn quadprog_known_optima() {
    let it = run("H = [1 -1; -1 2]; f = [-2; -6]; A = [1 1; -1 2; 2 1]; b = [2; 2; 3];\n\
                  [x, fv, flag, out, lam] = quadprog(H, f, A, b); li = lam.ineqlin; fo = out.firstorderopt;\n\
                  H3 = [1 -1 1; -1 2 -2; 1 -2 4]; f3 = [2; -3; 1];\n\
                  [x3, fv3, flag3, out3, lam3] = quadprog(H3, f3, [], [], ones(1, 3), 1/2, zeros(3, 1), ones(3, 1)); lo = lam3.lower;\n\
                  xu = quadprog([2 0; 0 2], [-2; -4]);");
    close(&num(&it, "x"), &[2.0 / 3.0, 4.0 / 3.0], 1e-10);
    close(&num(&it, "fv"), &[-74.0 / 9.0], 1e-10);
    close(&num(&it, "li"), &[28.0 / 9.0, 4.0 / 9.0, 0.0], 1e-10);
    assert!(num(&it, "fo")[0] < 1e-9);
    close(&num(&it, "x3"), &[0.0, 0.5, 0.0], 1e-10);
    close(&num(&it, "fv3"), &[-1.25], 1e-10);
    close(&num(&it, "lo"), &[3.5, 0.0, 2.0], 1e-10);
    close(&num(&it, "xu"), &[1.0, 2.0], 1e-10);
    let it = run("[x, fv, flag] = quadprog(eye(2), [0; 0], [1 0; -1 0], [-1; -1], [], [], [], [], [], optimset('Display', 'off'));");
    assert_eq!(num(&it, "flag"), [-2.0]);
}

#[test]
fn fmincon_matlab_examples() {
    let it = run(&format!(
        "{ROSENBROCK}x1 = fmincon(rb, [-1 2], [1 2], 1);\n\
         x2 = fmincon(rb, [0.5 0], [], [], [2 1], 1);\n\
         [x3, f3, flag3] = fmincon(rb, [1/4 1/4], [], [], [], [], [0 0.2], [0.5 0.8]);\n\
         function [c, ceq] = circ(x)\n  c = x(1)^2 + x(2)^2 - 1; ceq = [];\nend\n\
         [x4, f4, flag4, out4, lam4] = fmincon(rb, [0 0], [], [], [], [], [], [], @circ); ln = lam4.ineqnonlin; alg = out4.algorithm;"
    ));
    close(&num(&it, "x1"), &[0.5022, 0.2489], 1e-4);
    close(&num(&it, "x2"), &[0.4149, 0.1701], 1e-4);
    close(&num(&it, "x3"), &[0.5, 0.25], 1e-6);
    assert_eq!(num(&it, "flag3"), [1.0]);
    close(&num(&it, "x4"), &[0.7864, 0.6177], 1e-4);
    close(&num(&it, "f4"), &[0.045674], 1e-6);
    assert!(num(&it, "flag4")[0] > 0.0);
    assert!(num(&it, "ln")[0] > 0.0);
    assert_eq!(text(&it, "alg"), "sqp");
}

#[test]
fn fmincon_gradients_equalities_and_infeasible() {
    // minimize x1*x2*x3 on the sphere |x|^2 = 3 with x >= 0 → nothing to gain; maximize instead
    let it = run("function [f, g] = obj(x)\n  f = -x(1)*x(2)*x(3); g = -[x(2)*x(3); x(1)*x(3); x(1)*x(2)];\nend\n\
                  function [c, ceq, gc, gceq] = sph(x)\n  c = []; ceq = sum(x.^2) - 3; gc = []; gceq = 2*x(:);\nend\n\
                  o = optimoptions('fmincon', 'SpecifyObjectiveGradient', true, 'SpecifyConstraintGradient', true);\n\
                  [x, fv, flag, out, lam] = fmincon(@obj, [1; 0.5; 1.5], [], [], [], [], zeros(3, 1), [], @sph, o); le = lam.eqnonlin;\n\
                  [y, fy] = fmincon(@(x) -x(1)*x(2)*x(3), [1; 0.5; 1.5], [], [], [], [], zeros(3, 1), [], @(x) deal([], sum(x.^2) - 3));");
    close(&num(&it, "x"), &[1.0, 1.0, 1.0], 1e-6);
    close(&num(&it, "fv"), &[-1.0], 1e-8);
    assert_eq!(num(&it, "flag"), [1.0]);
    close(&num(&it, "le"), &[0.5], 1e-5);
    close(&num(&it, "y"), &[1.0, 1.0, 1.0], 1e-5);
    // x <= -1 and x >= 1 cannot both hold
    let it = run("[x, fv, flag] = fmincon(@(x) x^2, 0, [1; -1], [-1; -1], [], [], [], [], [], optimset('Display', 'off'));");
    assert_eq!(num(&it, "flag"), [-2.0]);
}

#[test]
fn options_optimset_optimget_optimoptions() {
    let it = run("o = optimset('tolx', 1e-8, 'Display', 'iter'); t = optimget(o, 'TolX'); s = optimget(o, 'StepTolerance');\n\
                  m = optimget(o, 'MaxIter', 99); e = optimget(o, 'MaxIter');\n\
                  o2 = optimset(o, 'TolX', 1e-3); t2 = optimget(o2, 'TolX'); d2 = optimget(o2, 'Display');\n\
                  o3 = optimset(o, optimset('MaxIter', 5)); m3 = optimget(o3, 'MaxIter'); t3 = optimget(o3, 'TolX');\n\
                  ds = optimset('fminsearch'); mi = optimget(ds, 'MaxIter');\n\
                  oo = optimoptions('fminunc', 'MaxIterations', 7, 'TolX', 1e-9); oi = oo.MaxIterations; ox = oo.StepTolerance; sv = oo.Solver;\n\
                  oo2 = optimoptions(oo, 'Display', 'off'); od = oo2.Display; om = optimget(oo2, 'MaxIter');\n\
                  n = numel(fieldnames(optimset()));");
    assert_eq!(num(&it, "t"), [1e-8]);
    assert_eq!(num(&it, "s"), [1e-8]);
    assert_eq!(num(&it, "m"), [99.0]);
    assert_eq!(size(&it, "e"), (0, 0));
    assert_eq!(num(&it, "t2"), [1e-3]);
    assert_eq!(text(&it, "d2"), "iter");
    assert_eq!(num(&it, "m3"), [5.0]);
    assert_eq!(num(&it, "t3"), [1e-8]);
    assert_eq!(text(&it, "mi"), "200*numberOfVariables");
    assert_eq!(num(&it, "oi"), [7.0]);
    assert_eq!(num(&it, "ox"), [1e-9]);
    assert_eq!(text(&it, "sv"), "fminunc");
    assert_eq!(text(&it, "od"), "off");
    assert_eq!(num(&it, "om"), [7.0]);
    assert!(num(&it, "n")[0] >= 12.0);
    assert!(err("optimset('TolQ', 1)").contains("unknown option"));
    assert!(err("optimset('StepTolerance', 1)").contains("TolX"));
    assert!(err("optimoptions('fminfoo')").contains("unknown solver"));
    assert!(err("optimset('TolX')").contains("unknown solver") || err("optimset('TolX')").contains("missing"));
    assert!(err("fminsearch(@(x) x, 1, 5)").contains("options must be a struct"));
}

#[test]
fn options_change_the_solvers() {
    // a looser TolX stops earlier
    let it = run("[x1, f1, e1, o1] = fminsearch(@(x) (x - 1).^4 + x.^2, 3);\n\
                  [x2, f2, e2, o2] = fminsearch(@(x) (x - 1).^4 + x.^2, 3, optimset('TolX', 0.1, 'TolFun', 0.1)); n1 = o1.funcCount; n2 = o2.funcCount;\n\
                  [x3, f3, e3, o3] = fminsearch(@(x) sum(x.^2), [1 1], optimset('MaxFunEvals', 20, 'Display', 'off')); n3 = o3.funcCount;");
    assert!(num(&it, "n2")[0] < num(&it, "n1")[0]);
    assert!(num(&it, "n3")[0] <= 21.0);
    assert_eq!(num(&it, "e3"), [0.0]);
}

#[test]
fn output_function_stops_and_sees_states() {
    let it = run("global_log = {};\n\
                  function stop = early(x, ov, state)\n  stop = strcmp(state, 'iter') && ov.iteration >= 3;\nend\n\
                  [x, fv, flag, out] = fminsearch(@(x) sum((x - [1 2]).^2), [0 0], optimset('OutputFcn', @early, 'Display', 'off')); it = out.iterations;\n\
                  [x2, fv2, flag2] = fminunc(@(x) sum((x - [1 2]).^2), [0 0], optimoptions('fminunc', 'OutputFcn', @early, 'Display', 'off'));\n\
                  [x3, fv3, flag3] = fzero(@(x) x^3 - 2, [0 2], optimset('OutputFcn', @early, 'Display', 'off'));");
    assert_eq!(num(&it, "flag"), [-1.0]);
    assert_eq!(num(&it, "it"), [3.0]);
    assert!(num(&it, "flag2")[0] == -1.0 || num(&it, "flag2")[0] == 1.0);
    assert_eq!(num(&it, "flag3"), [-1.0]);
}

#[test]
fn display_prints_iterations_and_messages() {
    let mut it = Interpreter::new();
    let out = it.eval("x = fzero(@(x) x^2 - 2, [0 2], optimset('Display', 'iter'));").unwrap();
    assert!(out.contains("Func-count") && out.contains("Zero found"), "{out}");
    let out = it.eval("x = fminsearch(@(x) x^2, 1, optimset('Display', 'final'));").unwrap();
    assert!(out.contains("Optimization terminated"), "{out}");
    let out = it.eval("x = fminsearch(@(x) x^2, 1);").unwrap();
    assert!(!out.contains("Optimization terminated"), "notify prints only on failure: {out}");
    let out = it.eval("x = fminsearch(@(x) x^2, 1, optimset('MaxIter', 2));").unwrap();
    assert!(out.contains("Exiting"), "{out}");
    let out = it.eval("x = linprog(-1, [], [], [], [], 0, []);").unwrap();
    assert!(out.contains("unbounded"), "{out}");
}

#[test]
fn argument_checks() {
    assert!(err("fzero(@sin, 3, [], 4)").contains("at most 3"));
    assert!(err("fminsearch(@(x) [x x], 1)").contains("scalar"));
    assert!(err("fminunc(@(x) x, [])").contains("empty"));
    assert!(err("quadprog([1 2], 1)").contains("square"));
    let it = run("[x, fv, flag] = fmincon(@(x) x, 1, [], [], [], [], 2, 1, [], optimset('Display', 'off'));");
    assert_eq!(num(&it, "flag"), [-2.0]);
}

#[test]
fn example_notebook_runs() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/optimization.nmd");
    let src = std::fs::read_to_string(path).unwrap();
    let figs = std::env::temp_dir().join(format!("numera-optim-nb-{}", std::process::id()));
    std::fs::create_dir_all(&figs).unwrap();
    let mut it = Interpreter::new();
    let report = numera_core::notebook::run(&src, &mut it, &figs, "figs").unwrap();
    assert_eq!(report.failed, None, "{}", report.markdown);
    assert!(report.markdown.contains("profit = 36"), "{}", report.markdown);
    let _ = std::fs::remove_dir_all(&figs);
}
