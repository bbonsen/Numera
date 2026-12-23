//! Round 4 of the symbolic engine: Fourier series in `pdsolve`, `symsum`, more elementary
//! integrals (exponential and logarithmic cases), tidy definite integrals, and assumptions
//! kept per interpreter at every entry point. Each case failed before its change.

use numera_core::value::Value;
use numera_core::Interpreter;

fn shown(it: &mut Interpreter, src: &str) -> String {
    it.eval(src).unwrap_or_else(|e| panic!("{src}\n{e}"))
}
/// The value printed as `ans = …` (or `w = …` for a variable).
fn ans(it: &mut Interpreter, src: &str) -> String {
    let out = shown(it, src);
    let (_, v) = out.split_once(" =").unwrap_or_else(|| panic!("{src} printed {out}"));
    v.split_whitespace().collect::<Vec<_>>().join(" ")
}
fn number(it: &mut Interpreter, src: &str) -> f64 {
    ans(it, &format!("sprintf('%.15g', double({src}))")).trim_matches('"').trim_matches('\'').parse().unwrap_or_else(|e| panic!("{src}: {e}"))
}
fn error(it: &mut Interpreter, src: &str) -> String {
    match it.eval(src) {
        Ok(out) => panic!("{src} printed {out} instead of an error"),
        Err(e) => e.to_string(),
    }
}

fn heat() -> Interpreter {
    let mut it = Interpreter::new();
    shown(&mut it, "syms u(x, t); heat = diff(u, t) == diff(u, x, 2); wave = diff(u, t, 2) == diff(u, x, 2);");
    it
}

#[test]
fn pdsolve_initial_data_made_of_modes_gives_a_finite_sum() {
    let mut it = heat();
    assert_eq!(
        ans(&mut it, "pdsolve(heat, u(0,t)==0, u(1,t)==0, u(x,0)==3*sin(pi*x) - sin(4*pi*x))"),
        "3*exp(-pi^2*t)*sin(pi*x) - exp(-16*pi^2*t)*sin(4*pi*x)"
    );
    // the wave equation with a velocity: two conditions in t
    assert_eq!(
        ans(&mut it, "pdsolve(4*diff(u,x,2) == diff(u,t,2), u(0,t)==0, u(pi,t)==0, u(x,0)==sin(x), subs(diff(u,t),t,0)==sin(2*x))"),
        "sin(2*x)*sin(4*t)/4 + sin(x)*cos(2*t)"
    );
}

#[test]
fn pdsolve_fourier_series() {
    let mut it = heat();
    shown(&mut it, "w = pdsolve(heat, u(0,t)==0, u(1,t)==0, u(x,0)==x*(1-x));");
    assert_eq!(ans(&mut it, "w"), "symsum(-4*exp(-pi^2*n^2*t)*sin(pi*n*x)*((-1)^n - 1)/(pi^3*n^3), n, 1, Inf)");
    // the series gives the initial data back, and solves the equation
    assert!((number(&mut it, "subs(w, [x t], [0.3 0])") - 0.21).abs() < 1e-12);
    assert!(number(&mut it, "subs(diff(w, t) - diff(w, x, 2), [x t], [0.3 0.05])").abs() < 1e-10);
    // a mode hidden in a product (x·sin(πx)): its coefficient is taken apart from the formula
    shown(&mut it, "w = pdsolve(heat, u(0,t)==0, u(1,t)==0, u(x,0)==x*sin(pi*x));");
    assert!(ans(&mut it, "w").starts_with("exp(-pi^2*t)*sin(pi*x)/2 + symsum("), "{}", ans(&mut it, "w"));
    assert!((number(&mut it, "subs(w, [x t], [0.25 0])") - 0.25 * (std::f64::consts::PI / 4.0).sin()).abs() < 1e-12);
    // a plucked string (abs in the data): d'Alembert gives (f(x−t) + f(x+t))/2
    shown(&mut it, "w = pdsolve(wave, u(0,t)==0, u(1,t)==0, u(x,0)==1/2-abs(x-1/2), subs(diff(u,t),t,0)==0);");
    assert!((number(&mut it, "subs(w, [x t], [0.3 0.1])") - 0.3).abs() < 1e-9);
    // Neumann ends: the constant mode
    shown(&mut it, "w = pdsolve(heat, subs(diff(u,x),x,0)==0, subs(diff(u,x),x,1)==0, u(x,0)==x);");
    assert!(ans(&mut it, "w").ends_with("+ 1/2"), "{}", ans(&mut it, "w"));
    assert!((number(&mut it, "subs(w, [x t], [0.25 0])") - 0.25).abs() < 1e-9);
    // Laplace's equation on the unit square
    shown(&mut it, "syms v(x, y); s = pdsolve(diff(v,x,2) + diff(v,y,2) == 0, v(0,y)==0, v(1,y)==0, v(x,0)==0, v(x,1)==sin(pi*x));");
    assert!((number(&mut it, "subs(s, [x y], [0.5 0.5])") - (std::f64::consts::PI / 2.0).sinh() / std::f64::consts::PI.sinh()).abs() < 1e-12);
    assert!(error(&mut it, "pdsolve(wave, u(0,t)==0, u(1,t)==0, u(x,0)==x)").contains("needs 2 conditions"));
}

#[test]
fn symsum_exact_and_numeric() {
    let mut it = Interpreter::new();
    shown(&mut it, "syms k");
    assert_eq!(ans(&mut it, "symsum(k^2, k, 1, 10)"), "385");
    // a closed form since round 9 (ζ(2)); ζ(3) stays a sum
    assert_eq!(ans(&mut it, "symsum(1/k^2, k, 1, Inf)"), "pi^2/6");
    assert_eq!(ans(&mut it, "symsum(1/k^3, k, 1, Inf)"), "symsum(1/k^3, k, 1, Inf)");
    // slowly converging series get their tail added in closed form
    assert!((number(&mut it, "symsum(1/k^2, k, 1, Inf)") - std::f64::consts::PI.powi(2) / 6.0).abs() < 1e-12);
    assert!((number(&mut it, "symsum((-1)^k/k^3, k, 1, Inf)") + 0.75 * 1.2020569031595942).abs() < 1e-12);
    assert!(error(&mut it, "double(symsum(1/k, k, 1, Inf))").contains("converges too slowly"));
}

#[test]
fn integrals_with_exponential_and_logarithmic_parts() {
    let mut it = Interpreter::new();
    shown(&mut it, "syms x");
    // the rational Risch equation y' + q'y = R
    assert_eq!(ans(&mut it, "int((x-1)*exp(x)/x^2, x)"), "exp(x)/x");
    assert_eq!(ans(&mut it, "int(x*exp(x)/(x+1)^2, x)"), "exp(x)/(x + 1)");
    assert_eq!(ans(&mut it, "int(exp(x)/x - exp(x)/x^2, x)"), "exp(x)/x");
    // terms that only integrate together
    assert_eq!(ans(&mut it, "int(exp(x)*log(x) + exp(x)/x, x)"), "exp(x)*log(x)");
    // x = e^u for functions of log(x)
    assert_eq!(ans(&mut it, "int(sin(log(x)), x)"), "x*(sin(log(x)) - cos(log(x)))/2");
    assert_eq!(ans(&mut it, "int(exp(exp(x))*exp(x), x)"), "exp(exp(x))");
    assert_eq!(ans(&mut it, "int(x/cosh(x)^2, x)"), "x*tanh(x) - log(cosh(x))");
    assert_eq!(ans(&mut it, "int(tanh(x)^2, x)"), "x - tanh(x)");
    assert_eq!(ans(&mut it, "int(x^2/sqrt(1-x^2), x)"), "asin(x)/2 - x*sqrt(1 - x^2)/2");
    assert_eq!(ans(&mut it, "int(1/(2+cos(x)), x)"), "2*sqrt(3)*atan(sqrt(3)*tan(x/2)/3)/3");
    // Risch proves these have no elementary antiderivative
    for f in ["exp(x)*(x+1)/x^2", "exp(x)/(x^2+1)", "exp(x^2)/x^2"] {
        assert!(error(&mut it, &format!("int({f}, x)")).contains("no elementary antiderivative"), "{f}");
    }
}

#[test]
fn definite_integrals_are_tidy() {
    let mut it = Interpreter::new();
    shown(&mut it, "syms x");
    assert_eq!(ans(&mut it, "int(1/(1+tan(x)^2), x, 2, 5)"), "-sin(2)*cos(2)/2 + sin(5)*cos(5)/2 + 3/2");
    assert_eq!(ans(&mut it, "atan(tan(sym(5)))"), "5 - 2*pi");
    assert_eq!(ans(&mut it, "asin(sin(sym(2)))"), "pi - 2");
    // across the jumps of tan(x/2) from the Weierstrass substitution
    assert_eq!(ans(&mut it, "int(1/(2+sin(x)), x, 0, 2*pi)"), "2*sqrt(3)*pi/3");
    // split where abs changes sign
    assert!((number(&mut it, "int(abs(x-1/2)*sin(x), x, 0, 1)") - 0.112468754665421).abs() < 1e-12);
}

#[test]
fn assumptions_reach_callbacks_and_scripts() {
    let mut it = Interpreter::new();
    shown(&mut it, "syms x; assume(x > 3); f = @() solve(x^2 == 4, x);");
    let f = match it.get_var("f") {
        Some(Value::Func(f)) => f.clone(),
        _ => panic!("f is not a function"),
    };
    // a callback runs outside `run`: it must still see this interpreter's assumptions
    let r = it.call_function(&f, vec![], 1).unwrap();
    it.set_var("r", r[0].clone());
    assert!(shown(&mut it, "isempty(r)").contains("1"), "{}", shown(&mut it, "r"));
    // and another interpreter's callback sees none of them
    let mut other = Interpreter::new();
    shown(&mut other, "syms x; g = @() solve(x^2 == 4, x);");
    let g = match other.get_var("g") {
        Some(Value::Func(g)) => g.clone(),
        _ => panic!("g is not a function"),
    };
    let r = other.call_function(&g, vec![], 1).unwrap();
    other.set_var("r", r[0].clone());
    assert_eq!(ans(&mut other, "numel(r)"), "2");
    // the table is back in its interpreter after the call
    assert_eq!(ans(&mut it, "assumptions(x)"), "3 < x");
}
