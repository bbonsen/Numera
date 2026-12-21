//! Sets, regular expressions, statistics and special functions (roadmap phase 1b).
//!
//! The special functions and distributions are compared with reference values (computed
//! with SciPy, which agrees with the tables of Abramowitz & Stegun and DLMF) to a relative
//! error of 1e-12, or 1e-10 in the far tails and for the inverse functions.

// reference values that happen to equal a constant (gammaln(3) = ln 2) stay as tabulated
#![allow(clippy::approx_constant)]

use numera_core::interp::Interpreter;
use numera_core::Value;

fn run(src: &str) -> String {
    let mut it = Interpreter::new();
    let (out, err) = it.run(src);
    assert!(err.is_none(), "{src}: {err:?}\n{out}");
    out
}

fn err(src: &str) -> String {
    let mut it = Interpreter::new();
    it.run(src).1.expect("an error").to_string()
}

fn value(src: &str) -> f64 {
    let mut it = Interpreter::new();
    it.eval(&format!("x__ = {src};")).unwrap_or_else(|e| panic!("{src}: {e}"));
    match it.get_var("x__") {
        Some(Value::Num(m)) if m.is_scalar() => m.data[0],
        other => panic!("{src}: not a number: {other:?}"),
    }
}

const REFERENCE: &[(&str, f64)] = &[
    ("gamma(0.1)", 9.513507698668732),
    ("gamma(0.5)", 1.7724538509055159),
    ("gamma(1.5)", 0.8862269254527579),
    ("gamma(2.5)", 1.329340388179137),
    ("gamma(7.3)", 1271.423633663909),
    ("gamma(20.5)", 5.4062429823350746e+17),
    ("gamma(100.25)", 2.9484662818387707e+156),
    ("gamma(-0.5)", -3.5449077018110318),
    ("gamma(-2.7)", -0.931082784838964),
    ("gammaln(0.01)", 4.599479878042022),
    ("gammaln(0.5)", 0.5723649429247),
    ("gammaln(3.0)", 0.6931471805599453),
    ("gammaln(12.5)", 18.73434751193645),
    ("gammaln(50.0)", 144.56574394634487),
    ("gammaln(1000.0)", 5905.220423209181),
    ("gammaln(100000.0)", 1051287.7089736569),
    ("gammainc(0.5, 0.5)", 0.6826894921370859),
    ("gammainc(0.5, 0.5, \"upper\")", 0.31731050786291115),
    ("gammainc(2, 3)", 0.3233235838169364),
    ("gammainc(2, 3, \"upper\")", 0.6766764161830636),
    ("gammainc(10, 10)", 0.5420702855281478),
    ("gammainc(10, 10, \"upper\")", 0.4579297144718523),
    ("gammainc(30, 25)", 0.8427579727616085),
    ("gammainc(30, 25, \"upper\")", 0.1572420272383916),
    ("gammainc(0.01, 5)", 8.264185641806515e-13),
    ("gammainc(0.01, 5, \"upper\")", 0.9999999999991735),
    ("gammainc(100, 90)", 0.8536538253012673),
    ("gammainc(100, 90, \"upper\")", 0.14634617469873273),
    ("gammainc(5, 0.1)", 0.9998560610341533),
    ("gammainc(5, 0.1, \"upper\")", 0.0001439389658467342),
    ("betainc(0.1, 0.5, 0.5)", 0.20483276469913345),
    ("betainc(0.1, 0.5, 0.5, \"upper\")", 0.7951672353008665),
    ("betainc(0.5, 2, 5)", 0.890625),
    ("betainc(0.5, 2, 5, \"upper\")", 0.109375),
    ("betainc(0.9, 10, 3)", 0.889130022255),
    ("betainc(0.9, 10, 3, \"upper\")", 0.11086997774499993),
    ("betainc(0.3, 50, 40)", 2.559433081342712e-07),
    ("betainc(0.3, 50, 40, \"upper\")", 0.9999997440566919),
    ("betainc(0.999, 2, 2)", 0.999997002),
    ("betainc(0.999, 2, 2, \"upper\")", 2.9980000000000054e-06),
    ("betainc(0.01, 0.2, 3)", 0.5237545708662277),
    ("betainc(0.01, 0.2, 3, \"upper\")", 0.47624542913377227),
    ("erfinv(1e-10)", 8.862269254527581e-11),
    ("erfinv(0.1)", 0.08885599049425769),
    ("erfinv(0.7)", 0.7328690779592169),
    ("erfinv(0.99)", 1.8213863677184496),
    ("erfinv(0.999999999)", 4.320005388105362),
    ("erfinv(-0.3)", -0.2724627147267544),
    ("erfcinv(1e-300)", 26.209469960516124),
    ("erfcinv(1e-20)", 6.601580622355143),
    ("erfcinv(1e-05)", 3.1234132743408756),
    ("erfcinv(0.3)", 0.7328690779592167),
    ("erfcinv(1.0)", -0.0),
    ("erfcinv(1.7)", -0.7328690779592167),
    ("erfcinv(1.999)", -2.326753765513547),
    ("besselj(0, 0.1)", 0.9975015620660401),
    ("besselj(0, 5)", -0.17759677131433835),
    ("besselj(1, 10)", 0.0434727461688616),
    ("besselj(3, 0.5)", 0.002563729994587244),
    ("besselj(5, 30)", -0.1432402955120771),
    ("besselj(0.5, 0.2)", 0.35445074421140144),
    ("besselj(2.5, 7)", -0.2834366512017008),
    ("besselj(-0.5, 3)", -0.45604882079463327),
    ("besselj(-1.5, 2)", -0.39562328135870356),
    ("besselj(0, 100)", 0.01998585030422312),
    ("besselj(20, 15)", 0.007360234079223488),
    ("besselj(1, 1000)", 0.004728311907089524),
    ("besselj(7, -3)", -0.002547294451804692),
    ("bessely(0, 0.1)", -1.5342386513503667),
    ("bessely(0, 5)", -0.3085176252490338),
    ("bessely(1, 10)", 0.2490154242069538),
    ("bessely(3, 0.5)", -42.05949430472389),
    ("bessely(5, 30)", 0.031627359289264446),
    ("bessely(0.5, 0.2)", -1.7485604169618765),
    ("bessely(2.5, 7)", 0.12852374780895653),
    ("bessely(-0.5, 3)", 0.06500818287737592),
    ("bessely(-1.5, 2)", -0.49129377868716273),
    ("bessely(0, 100)", -0.07724431336508318),
    ("bessely(20, 15)", -3.308733092473761),
    ("bessely(1, 1000)", -0.024784331292351785),
    ("besseli(0, 0.1)", 1.0025015629340956),
    ("besseli(1, 5)", 24.33564214245053),
    ("besseli(2.5, 3)", 1.5153394466819652),
    ("besseli(0, 50)", 2.9325537838493355e+20),
    ("besseli(-0.5, 2)", 2.1225916201776385),
    ("besseli(3, 0.01)", 2.0833463541992187e-08),
    ("besselk(0, 0.1)", 2.427069024702017),
    ("besselk(1, 5)", 0.004044613445452163),
    ("besselk(2.5, 3)", 0.0840606319741174),
    ("besselk(0, 50)", 3.4101677497894956e-23),
    ("besselk(0.5, 2)", 0.11993777196806145),
    ("besselk(3, 0.01)", 7999900.001249882),
    ("psi(0.3)", -3.502524222200133),
    ("psi(2.0)", 0.42278433509846713),
    ("psi(10.5)", 2.3030010342976865),
    ("tinv(0.9, 1)", 3.0776835371752544),
    ("tinv(0.999, 3)", 10.214531852407383),
    ("tinv(1e-08, 7)", -27.802283188119887),
    ("tinv(0.6, 30)", 0.2556053649519128),
    ("tinv(0.995, 2.5)", 7.163728138948783),
    ("tcdf(-30, 2)", 0.0005546313409798295),
    ("tcdf(0.5, 1)", 0.6475836176504333),
    ("tcdf(4, 100)", 0.9999392381778496),
    ("tcdf(-2, 3.5)", 0.06306926128795674),
    ("chi2inv(0.01, 1)", 0.00015708785790970184),
    ("chi2inv(0.5, 10)", 9.341817765591971),
    ("chi2inv(0.999, 4)", 18.46682695290317),
    ("chi2inv(1e-06, 30)", 6.2002937383435945),
    ("chi2cdf(0.1, 1)", 0.24817036595415076),
    ("chi2cdf(15, 10)", 0.8679381437122795),
    ("chi2cdf(100, 50)", 0.9999654506861702),
    ("finv(0.05, 2, 10)", 0.05155729658968044),
    ("finv(0.99, 5, 3)", 28.237080837755045),
    ("finv(0.5, 1, 1)", 1.0),
    ("fcdf(0.5, 3, 7)", 0.3059636124311863),
    ("fpdf(0.5, 3, 7)", 0.612358130277212),
    ("fcdf(10, 4, 40)", 0.9999895095825195),
    ("fpdf(10, 4, 40)", 1.0013580322265584e-05),
    ("norminv(1e-12)", -7.034483825301131),
    ("norminv(0.001)", -3.090232306167813),
    ("norminv(0.3)", -0.5244005127080409),
    ("norminv(0.999999)", 4.753424308817087),
    ("normcdf(-10)", 7.619853024160474e-24),
    ("normcdf(-3)", 0.001349898031630093),
    ("normcdf(0.7)", 0.758036347776927),
    ("poisspdf(10, 3.5)", 0.002295549827015358),
    ("poisscdf(10, 3.5)", 0.998980605562383),
    ("poisspdf(0, 0.1)", 0.9048374180359595),
    ("poisscdf(0, 0.1)", 0.9048374180359595),
    ("poisspdf(50, 40)", 0.01770701755263633),
    ("poisscdf(50, 40)", 0.9473719508932413),
    ("binopdf(3, 10, 0.2)", 0.201326592),
    ("binocdf(3, 10, 0.2)", 0.8791261183999999),
    ("binopdf(50, 100, 0.5)", 0.07958923738717871),
    ("binocdf(50, 100, 0.5)", 0.5397946186935891),
    ("binopdf(0, 20, 0.01)", 0.817906937597231),
    ("binocdf(0, 20, 0.01)", 0.8179069375972309),
];

#[test]
fn special_functions_match_reference_values() {
    let mut bad = Vec::new();
    for &(src, want) in REFERENCE {
        let got = value(src);
        let inverse = src.contains("inv(");
        let tol = if inverse || want.abs() < 1e-12 { 1e-10 } else { 1e-12 };
        let ok = got == want || ((got - want) / want.abs().max(1e-300)).abs() < tol;
        if !ok {
            bad.push(format!("  {src}: got {got:e}, want {want:e} (relative error {:.1e})", ((got - want) / want).abs()));
        }
    }
    assert!(bad.is_empty(), "{} of {} values are off:\n{}", bad.len(), REFERENCE.len(), bad.join("\n"));
}

#[test]
fn inverses_round_trip() {
    for src in [
        "normcdf(norminv([1e-15 0.2 0.5 0.9]))",
        "tcdf(tinv([0.01 0.3 0.8], 4), 4)",
        "chi2cdf(chi2inv([0.05 0.5 0.95], 3), 3)",
        "fcdf(finv([0.1 0.9], 4, 9), 4, 9)",
        "erf(erfinv([-0.9 0.1 0.6]))",
    ] {
        let mut it = Interpreter::new();
        it.eval(&format!("y = {src};")).unwrap();
        let args = src.split('[').nth(1).unwrap().split(']').next().unwrap();
        let want: Vec<f64> = args.split_whitespace().map(|s| s.parse().unwrap()).collect();
        let Some(Value::Num(m)) = it.get_var("y") else { panic!("{src}") };
        for (g, w) in m.data.iter().zip(&want) {
            assert!(((g - w) / w).abs() < 1e-10, "{src}: {g} vs {w}");
        }
    }
}

#[test]
fn rng_repeats_randi_and_randperm_with_rand() {
    // randi and randperm draw from rand's stream, so one seed repeats all of them
    let a = run("rng(42); disp(randi(100, 1, 4)); disp(randperm(5)); disp(rand() < 1)");
    let b = run("rng(42); disp(randi(100, 1, 4)); disp(randperm(5)); disp(rand() < 1)");
    assert_eq!(a, b);
    assert_ne!(a, run("rng(43); disp(randi(100, 1, 4)); disp(randperm(5)); disp(rand() < 1)"));
    // every value appears, each about equally often
    let out = run("rng(1); r = randi(4, 1, 4000); disp(all(histcounts(r, 0.5:1:4.5) > 900))");
    assert_eq!(out, "1\n");
}

#[test]
fn set_results_keep_their_kind() {
    assert_eq!(run("disp(class(unique({'b', 'a'})))"), "cell\n");
    assert_eq!(run("disp(class(union(\"a\", {'b'})))"), "string\n");
    assert_eq!(run("disp(class(unique('aba')))"), "char\n");
    assert_eq!(run("disp(class(intersect([true false], [true])))"), "logical\n");
    // table rows
    let out = run("T = table(\"n\", [1; 2; 1], \"s\", \"a,b,a\"); U = unique(T); disp(height(U)); [tf, loc] = ismember(T, U); disp(loc')");
    assert_eq!(out, "2\n   1   2   1\n");
    let out = run("A = table(\"k\", [1; 2; 3]); B = table(\"k\", [2; 4]); disp(height(union(A, B))); disp(height(setdiff(A, B))); disp(height(intersect(A, B)))");
    assert_eq!(out, "4\n2\n1\n");
}

#[test]
fn regexp_outputs_in_matlab_order() {
    // default order: start, end, tokenExtents, match, tokens, names, split
    let out = run("[s, e, te, m, t, nm, sp] = regexp('a1b22', '\\d+'); disp(s); disp(e); disp(te{2}); disp(m{2}); disp(t{1}{1}); disp(sp{2})");
    assert_eq!(out, "   2   4\n   2   5\n   4   5\nb\n".replace("b\n", "22\n1\nb\n").as_str());
    // positions count characters, not bytes
    assert_eq!(run("disp(regexp('héllo wörld', 'w'))"), "7\n");
    // names over several matches: a struct array
    assert_eq!(run("n = regexp('a=1,b=2', '(?<k>\\w)=(?<v>\\d)', 'names'); disp(size(n)); disp(n(2).v)"), "   1   2\n2\n");
    // a string in, strings out
    assert_eq!(run("m = regexp(\"a1b2\", '\\d', 'match'); disp(class(m))"), "string\n");
    // lineanchors and dotexceptnewline
    assert_eq!(run("disp(numel(regexp(sprintf('a\\nb'), '^\\w$', 'match', 'lineanchors')))"), "2\n");
    assert_eq!(run("disp(numel(regexp(sprintf('a\\nb'), 'a.b', 'match', 'dotexceptnewline')))"), "0\n");
    // empty matches only when asked for
    assert_eq!(run("disp(numel(regexp('abc', 'x*', 'match')))"), "0\n");
    assert_eq!(run("disp(numel(regexp('abc', 'x*', 'match', 'emptymatch')))"), "4\n");
}

#[test]
fn fitlm_and_regress_summaries() {
    let out = run("x = (1:10)'; y = 3 + 2*x + [0.1 -0.2 0.1 0 0.2 -0.1 0 0.1 -0.1 -0.1]'; m = fitlm(x, y); disp(m.NumObservations); disp(m.DFE); disp(round(m.Coefficients.Estimate', 2))");
    assert_eq!(out, "10\n8\n   3.0500   1.9900\n");
    // a table: the last variable is the response
    let out = run("T = table(\"a\", [1; 2; 3; 4; 5], \"y\", [2.1; 3.9; 6.2; 7.8; 10.1]); m = fitlm(T); disp(m.Formula)");
    assert_eq!(out, "y ~ 1 + a\n");
    let out = run("m = fitlm([1 2 3 4]', [2 4 6 8.5]', \"Intercept\", false); disp(height(m.Coefficients))");
    assert_eq!(out, "1\n");
}

#[test]
fn helpful_errors() {
    assert!(err("unique([1 2], 'sideways')").contains("unknown option"));
    assert!(err("union([1 2], {'a'})").contains("cannot mix numbers and text"));
    assert!(err("ismember([1 2; 3 4], [1 2 3], 'rows')").contains("same number of columns"));
    assert!(err("regexp('abc', '(')").contains("invalid regular expression"));
    assert!(err("regexp('abc', 'b', 'bogus')").contains("unknown option"));
    assert!(err("factorial(-1)").contains("whole numbers"));
    assert!(err("nchoosek(3, 5)").contains("must not exceed"));
    assert!(err("prctile([1 2 3], 120)").contains("between 0 and 100"));
    assert!(err("randi(0.5)").contains("whole numbers"));
    assert!(err("randperm(3, 4)").contains("from 0 to n"));
    assert!(err("regress([1; 2], [1 1; 1 2; 1 3])").contains("3 rows"));
    assert!(err("movmean([1 2 3], 0)").contains("window"));
    assert!(err("normpdf()").contains("needs"));
    assert!(err("gamma(1, 2)").contains("takes one argument"));
}
