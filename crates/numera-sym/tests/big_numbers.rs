//! Exact coefficients beyond `i128`: each of these overflowed into floats (or gave up) when
//! exact numbers were `i128` fractions.

use numera_sym::gbasis::{gbasis, Order};
use numera_sym::solve::solve_system;
use numera_sym::{eval_complex, expand, factor, Expr, Num};

fn sym(s: &str) -> Expr {
    Expr::sym(s)
}

#[test]
fn powers_and_quotients_stay_exact() {
    let n = Expr::int(3).powi(100) / Expr::int(2).powi(90);
    assert_eq!(n.to_string(), "515377520732011331036461129765621272702107522001/1237940039285380274899124224");
    // (x + 123456789)^8: the low coefficients have up to 65 digits
    let x = sym("x");
    let p = expand(&(x.clone() + Expr::int(123456789)).powi(8));
    let c0 = Num::int(123456789).powi(8);
    assert!(p.to_string().ends_with(&format!("x + {c0}")), "{p}");
    assert_eq!(c0.to_string(), "53965948844821664748141453212125737955899777414752273389058576481");
    // and back down: dividing out gives small numbers again
    assert_eq!(Num::parse("53965948844821664748141453212125737955899777414752273389058576481").unwrap().div(Num::int(123456789).powi(7)), Num::int(123456789));
}

#[test]
fn hensel_lifting_with_large_coefficients() {
    let (x, y) = (sym("x"), sym("y"));
    let f = Expr::int(123456789) * x.powi(2) * y.clone() + Expr::int(98765432) * y.powi(3) + Expr::one();
    let g = Expr::int(987654321) * x.clone() * y.powi(2) - Expr::int(123456789) * x.powi(3) + Expr::int(7);
    let r = factor(&expand(&(f * g))).to_string();
    assert!(r.contains("123456789*x^2*y + 98765432*y^3 + 1"), "{r}");
    assert!(r.contains("123456789*x^3 - 987654321*x*y^2 - 7"), "{r}");
}

/// `x³ − 2y²z + 3 = 0, y³ + 5xz² − 7 = 0, z³ − 11xy + 13 = 0`: 27 solutions, and a lexicographic
/// basis whose coefficients have about 120 digits.
fn cubic_system() -> (Vec<Expr>, Vec<Expr>) {
    let (x, y, z) = (sym("x"), sym("y"), sym("z"));
    let fs = vec![
        x.powi(3) - Expr::int(2) * y.powi(2) * z.clone() + Expr::int(3),
        y.powi(3) + Expr::int(5) * x.clone() * z.powi(2) - Expr::int(7),
        z.powi(3) - Expr::int(11) * x.clone() * y.clone() + Expr::int(13),
    ];
    (fs, vec![x, y, z])
}

#[test]
fn groebner_basis_with_large_coefficients() {
    let (fs, vars) = cubic_system();
    let g = gbasis(&fs, &vars, Order::Lex).expect("used to give up: the computation grows too large");
    assert_eq!(g.len(), 3);
    let last = g.last().unwrap().to_string();
    assert!(last.starts_with("z^27 + 117*z^24"), "{last}");
    // the other two are linear in x and y with coefficients longer than 100 digits
    assert!(g[0].to_string().len() > 2000);
}

#[test]
fn solve_through_a_large_basis_finds_every_solution() {
    let (fs, vars) = cubic_system();
    let sols = solve_system(&fs, &vars).unwrap();
    assert_eq!(sols.len(), 27);
    for s in &sols {
        let env = |n: &str| ["x", "y", "z"].iter().position(|v| *v == n).map(|i| eval_complex(&s[i], &|_| None).unwrap());
        for f in &fs {
            let r = eval_complex(f, &env).unwrap();
            assert!(r.abs() < 1e-8, "residual {} at {:?}", r.abs(), s);
        }
    }
}

#[test]
fn katsura_keeps_exact_solutions_exact() {
    let (a, b, c, d) = (sym("a"), sym("b"), sym("c"), sym("d"));
    let two = || Expr::int(2);
    let fs = vec![
        a.clone() + two() * b.clone() + two() * c.clone() + two() * d.clone() - Expr::one(),
        a.powi(2) + two() * b.powi(2) + two() * c.powi(2) + two() * d.powi(2) - a.clone(),
        two() * a.clone() * b.clone() + two() * b.clone() * c.clone() + two() * c.clone() * d.clone() - b.clone(),
        b.powi(2) + two() * a.clone() * c.clone() + two() * b.clone() * d.clone() - c.clone(),
    ];
    let sols = solve_system(&fs, &[a, b, c, d]).unwrap();
    assert_eq!(sols.len(), 8);
    let text: Vec<String> = sols.iter().map(|s| s.iter().map(|e| e.to_string()).collect::<Vec<_>>().join(", ")).collect();
    assert!(text.contains(&"1/3, 0, 0, 1/3".to_string()), "{text:?}");
    assert!(text.contains(&"1, 0, 0, 0".to_string()), "{text:?}");
}
