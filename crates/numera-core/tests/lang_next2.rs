//! Phase 1, part 2: complex elementary math, char vs string, containers.Map,
//! inputParser, and the smaller language additions.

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
#[allow(dead_code)]
fn text(it: &Interpreter, n: &str) -> String {
    it.get_var(n).unwrap_or_else(|| panic!("no variable {n}")).as_str().unwrap().to_string()
}
fn cparts(it: &Interpreter, n: &str) -> (Vec<f64>, Vec<f64>) {
    match it.get_var(n) {
        Some(Value::Complex(z)) => (z.re.data.to_vec(), z.im.data.to_vec()),
        Some(v) => {
            let m = v.to_matrix().unwrap();
            let z = vec![0.0; m.numel()];
            (m.data.into_vec(), z)
        }
        None => panic!("no variable {n}"),
    }
}
fn cclose(it: &Interpreter, n: &str, re: &[f64], im: &[f64]) {
    let (r, i) = cparts(it, n);
    let ok = r.len() == re.len() && r.iter().zip(re).chain(i.iter().zip(im)).all(|(a, b)| (a - b).abs() < 1e-9);
    assert!(ok, "{n} = {r:?} + {i:?}i, expected {re:?} + {im:?}i");
}

#[test]
fn complex_elementary_math() {
    let it = run(
        "a = sin(1 + 2i); b = cos(1i); c = tan(1 + 1i); d = sinh(1i * pi / 2); e = cosh(1i * pi);\n\
         f = asin(2); g = acos(2); h = atan(1 + 1i); k = asinh(1i); l = acosh(0.5); m = atanh(2);\n\
         n = log10(-100); o = log2(-8); p = sign(3 + 4i); q = isnan([1i NaN]); r = det([1 1i; -1i 2]);\n\
         s = inv([1 1i; -1i 2]); t = norm([3i 4]); u = dot([1i 2], [1i 2]); v = polyval([1 0 1], 1i);\n\
         [w, iw] = max([1, -3i, 2 + 2i]); x = sort([3, -1i, 2i, 1]); y = sin(1i)^2 + cos(1i)^2; real_still = sin(pi/2);\n\
         ident = exp(1i * pi / 3)^3; ac = acosh(-2); pw = (1 + 1i)^8; ep = isfinite([1i, Inf]);",
    );
    cclose(&it, "a", &[1f64.sin() * 2f64.cosh()], &[1f64.cos() * 2f64.sinh()]);
    cclose(&it, "b", &[1f64.cosh()], &[0.0]);
    cclose(&it, "c", &[0.271752585319512], &[1.083923327338694]);
    cclose(&it, "d", &[0.0], &[1.0]);
    cclose(&it, "e", &[-1.0], &[0.0]);
    cclose(&it, "f", &[std::f64::consts::FRAC_PI_2], &[-(2f64 + 3f64.sqrt()).ln()]);
    cclose(&it, "g", &[0.0], &[(2f64 + 3f64.sqrt()).ln()]);
    cclose(&it, "h", &[1.017221967897851], &[0.402359478108525]);
    cclose(&it, "k", &[0.0], &[std::f64::consts::FRAC_PI_2]);
    cclose(&it, "l", &[0.0], &[0.5f64.acos()]);
    cclose(&it, "m", &[0.5 * 3f64.ln()], &[std::f64::consts::FRAC_PI_2]);
    cclose(&it, "n", &[2.0], &[std::f64::consts::PI / std::f64::consts::LN_10]);
    cclose(&it, "o", &[3.0], &[std::f64::consts::PI / std::f64::consts::LN_2]);
    cclose(&it, "p", &[0.6], &[0.8]);
    assert_eq!(num(&it, "q"), [0.0, 1.0]);
    cclose(&it, "r", &[1.0], &[0.0]);
    cclose(&it, "s", &[2.0, 0.0, 0.0, 1.0], &[0.0, 1.0, -1.0, 0.0]);
    cclose(&it, "t", &[5.0], &[0.0]);
    cclose(&it, "u", &[5.0], &[0.0]);
    cclose(&it, "v", &[0.0], &[0.0]);
    cclose(&it, "w", &[0.0], &[-3.0]);
    assert_eq!(num(&it, "iw"), [2.0]);
    cclose(&it, "x", &[0.0, 1.0, 0.0, 3.0], &[-1.0, 0.0, 2.0, 0.0]);
    cclose(&it, "y", &[1.0], &[0.0]);
    assert!(matches!(it.get_var("real_still"), Some(Value::Num(_))));
    cclose(&it, "ident", &[-1.0], &[0.0]);
    cclose(&it, "ac", &[(2f64 + 3f64.sqrt()).ln()], &[std::f64::consts::PI]);
    cclose(&it, "pw", &[16.0], &[0.0]);
    assert_eq!(num(&it, "ep"), [1.0, 0.0]);
}
