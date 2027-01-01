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

/// Burr, Birnbaum–Saunders, inverse Gaussian, generalized extreme value and generalized
/// Pareto: the closed forms, and their pdf, cdf, mean and variance agree with integrals.
#[test]
fn round15_distribution_families() {
    let close = |src: &str, want: f64, tol: f64| {
        let v = value(src);
        assert!((v - want).abs() <= tol * want.abs().max(1.0), "{src}: {v} vs {want}");
    };
    // special cases with known closed forms
    close("cdf(makedist('GeneralizedExtremeValue', 'k', 0, 'sigma', 2, 'mu', 1), 2.5)", (-(-0.75f64).exp()).exp(), 1e-14);
    close("cdf(makedist('GeneralizedPareto', 'k', 0, 'sigma', 2, 'theta', 0), 3)", 1.0 - (-1.5f64).exp(), 1e-14);
    close("cdf(makedist('Burr', 'alpha', 2, 'c', 1, 'k', 1), 3)", 0.6, 1e-14); // log-logistic
    close("icdf(makedist('BirnbaumSaunders', 'beta', 2, 'gamma', 0.5), 0.5)", 2.0, 1e-14); // the median is beta
    close("cdf(makedist('InverseGaussian', 'mu', 2, 'lambda', 3), 1.5)", 0.495_690_124_841_629_55, 1e-10);
    let fams = [
        "makedist('Burr', 'alpha', 2, 'c', 3, 'k', 1.5)",
        "makedist('BirnbaumSaunders', 'beta', 2, 'gamma', 0.5)",
        "makedist('InverseGaussian', 'mu', 2, 'lambda', 3)",
        "makedist('gev', 'k', -0.3, 'sigma', 1, 'mu', 0)",
        "makedist('gev', 'k', 0.2, 'sigma', 1.5, 'mu', 1)",
        "makedist('gp', 'k', -0.25, 'sigma', 2, 'theta', 1)",
    ];
    for f in fams {
        let p = format!("pd = {f}; lo = icdf(pd, 1e-12); hi = icdf(pd, 1 - 1e-12); ");
        close(&format!("integral(@(x) pdf({f}, x), icdf({f}, 1e-12), icdf({f}, 1 - 1e-12))"), 1.0, 1e-7);
        let mut it = Interpreter::new();
        it.eval(&format!(
            "{p} m = integral(@(x) x.*pdf(pd, x), lo, hi); v = integral(@(x) (x - m).^2.*pdf(pd, x), lo, hi); \
             q = icdf(pd, 0.3); c = integral(@(x) pdf(pd, x), lo, q); r = [m - mean(pd), v / var(pd) - 1, cdf(pd, q) - 0.3, c - 0.3];"
        ))
        .unwrap_or_else(|e| panic!("{f}: {e}"));
        let Some(Value::Num(r)) = it.get_var("r") else { panic!("{f}") };
        // the variance misses the tail beyond the 1 − 1e-12 quantile (about 1e-6 of it for the Burr law)
        assert!(r.data.iter().all(|v| v.abs() < 1e-5), "{f}: {:?}", r.data);
    }
}

/// Maximum-likelihood fits of the new families: the inverse Gaussian in closed form, the
/// others by Newton's method (checked against fminsearch and simulated data).
#[test]
fn round15_fits() {
    // inverse Gaussian: mu = mean, 1/lambda = mean(1/x − 1/mu)
    let x = "[1.2 0.7 3.1 2.2 0.9 1.8 4.0 1.1]";
    let mut it = Interpreter::new();
    it.eval(&format!(
        "x = {x}; f = fitdist(x', 'InverseGaussian'); r = [f.mu - mean(x), f.lambda - 1/mean(1./x - 1/mean(x))]; \
         rng(7); b = random(makedist('Burr', 'alpha', 2, 'c', 3, 'k', 1.5), 3000, 1); fb = fitdist(b, 'Burr'); \
         nll = @(p) -sum(log(pdf(makedist('Burr', 'alpha', p(1), 'c', p(2), 'k', p(3)), b))); \
         p1 = fminsearch(nll, [2 3 1.5], optimset('TolX', 1e-10, 'TolFun', 1e-10, 'MaxFunEvals', 4000, 'MaxIter', 4000)); \
         db = max(abs(fb.ParameterValues - p1) ./ p1); \
         g = random(makedist('gev', 'k', 0.2, 'sigma', 1.5, 'mu', 1), 3000, 1); fg = fitdist(g, 'GeneralizedExtremeValue'); \
         s = random(makedist('BirnbaumSaunders', 'beta', 2, 'gamma', 0.5), 3000, 1); fs = fitdist(s, 'BirnbaumSaunders'); \
         e = 1 + random(makedist('gp', 'k', 0.25, 'sigma', 2, 'theta', 0), 3000, 1); fe = fitdist(e, 'GeneralizedPareto', 'Theta', 1); \
         ce = fe.ParameterCovariance; pc = paramci(fe); vg = fg.ParameterValues; vs = fs.ParameterValues; ve = fe.ParameterValues;"
    ))
    .unwrap();
    let get = |n: &str| match it.get_var(n) {
        Some(Value::Num(m)) => m.data.to_vec(),
        other => panic!("{n}: {other:?}"),
    };
    assert!(get("r").iter().all(|v| v.abs() < 1e-12), "{:?}", get("r"));
    assert!(get("db")[0] < 1e-4, "Burr fit is the likelihood maximum: {:?}", get("db"));
    let near = |got: Vec<f64>, want: &[f64], tol: f64| {
        assert!(got.iter().zip(want).all(|(g, w)| (g - w).abs() < tol * w.abs().max(1.0)), "{got:?} vs {want:?}");
    };
    near(get("vg"), &[0.2, 1.5, 1.0], 0.1);
    near(get("vs"), &[2.0, 0.5], 0.05);
    near(get("ve"), &[0.25, 2.0, 1.0], 0.1);
    // the threshold is fixed: no variance, and its interval is the value itself
    let ce = get("ce");
    assert!(ce[2] == 0.0 && ce[5] == 0.0 && ce[8] == 0.0, "{ce:?}");
    let pc = get("pc");
    assert_eq!((pc[4], pc[5]), (1.0, 1.0));
    assert!(err("fitdist([1 2 3], 'Pareto')").contains("GeneralizedPareto"));
    assert!(err("fitdist([1 2 3], 'gp', 'Theta', 2)").contains("threshold"));
}

/// ksdensity of two columns: a product-kernel estimate with MATLAB's bivariate bandwidth.
#[test]
fn round15_bivariate_ksdensity() {
    let mut it = Interpreter::new();
    it.eval(
        "rng(5); n = 200; x = [randn(n, 1), 0.5*randn(n, 1) + 1]; [f, xi, bw] = ksdensity(x); sz = [size(f) size(xi)]; \
         sig = median(abs(x - median(x))) / 0.6745; dbw = max(abs(bw - sig * n^(-1/6))); \
         p = [0.3 1.2; -1 0.5]; f2 = ksdensity(x, p); fref = zeros(2, 1); \
         for r = 1:2, fref(r) = mean(normpdf(p(r, 1), x(:, 1), bw(1)) .* normpdf(p(r, 2), x(:, 2), bw(2))); end; df = max(abs(f2 - fref)); \
         g1 = unique(xi(:, 1)); g2 = unique(xi(:, 2)); tot = trapz(g2, trapz(g1, reshape(f, 30, 30)', 1)); \
         c = ksdensity(x, [10 10; 0 1], 'Function', 'cdf'); cref = mean(normcdf(0, x(:, 1), bw(1)) .* normcdf(1, x(:, 2), bw(2))); \
         dc = [c(1) - 1, c(2) - cref]; ok = xi(2, 1) == xi(1, 1) && xi(31, 1) > xi(1, 1);",
    )
    .unwrap();
    let get = |n: &str| match it.get_var(n) {
        Some(Value::Num(m)) | Some(Value::Bool(m)) => m.data.to_vec(),
        other => panic!("{n}: {other:?}"),
    };
    assert_eq!(get("sz"), vec![900.0, 1.0, 900.0, 2.0]);
    assert!(get("dbw")[0] < 1e-12 && get("df")[0] < 1e-12);
    assert!((get("tot")[0] - 1.0).abs() < 2e-3, "{:?}", get("tot"));
    assert!(get("dc").iter().all(|v| v.abs() < 1e-12), "{:?}", get("dc"));
    assert_eq!(get("ok"), vec![1.0], "the second column varies fastest, as [x1(:) x2(:)] of meshgrid");
    it.eval("ksdensity(x);").unwrap();
    assert_eq!(it.take_figures().len(), 1);
    assert!(err("ksdensity([1 2; 3 4; 5 6], 'Function', 'icdf')").contains("bivariate"));
}

#[test]
fn round16_censored_generalized_pareto() {
    let mut it = Interpreter::new();
    it.eval(
        "rng(4); g = makedist(\"GeneralizedPareto\", \"k\", 0.2, \"sigma\", 1, \"theta\", 0); x = random(g, 4000, 1); c = x > 2.5; xc = min(x, 2.5); \
         pd = fitdist(xc, \"GeneralizedPareto\", \"Censoring\", c); p = [pd.k pd.sigma pd.theta]; \
         nll = @(q) -sum(log(pdf(makedist(\"GeneralizedPareto\", \"k\", q(1), \"sigma\", q(2), \"theta\", 0), xc(~c)))) - sum(c)*log(1 - cdf(makedist(\"GeneralizedPareto\", \"k\", q(1), \"sigma\", q(2), \"theta\", 0), 2.5)); \
         l0 = nll(p(1:2)); l1 = min([nll(p(1:2) + [1e-3 0]), nll(p(1:2) - [1e-3 0]), nll(p(1:2) + [0 1e-3]), nll(p(1:2) - [0 1e-3])]); \
         ci = paramci(pd); p2 = fitdist(xc + 1, \"GeneralizedPareto\", \"Censoring\", c, \"Theta\", 1); d2 = [p2.k p2.sigma p2.theta] - [p(1:2) 1]; \
         ks = zeros(1, 8); for s = 1:8, rng(10 + s); x = random(g, 4000, 1); q = fitdist(min(x, 2.5), \"GeneralizedPareto\", \"Censoring\", x > 2.5); ks(s) = q.k; end",
    )
    .unwrap();
    let get = |n: &str| match it.get_var(n) {
        Some(Value::Num(m)) => m.data.to_vec(),
        other => panic!("{n}: {other:?}"),
    };
    assert!(get("l1")[0] >= get("l0")[0], "the estimate is a minimum of the censored likelihood");
    assert_eq!(get("p")[2], 0.0);
    let ci = get("ci");
    assert!(ci[0] < get("p")[0] && get("p")[0] < ci[1] && ci[4] == 0.0 && ci[5] == 0.0, "{ci:?}");
    assert!(get("d2").iter().all(|v| v.abs() < 1e-6), "a shifted threshold shifts the fit: {:?}", get("d2"));
    let ks = get("ks");
    assert!(ks.iter().all(|k| (k - 0.2).abs() < 0.12), "{ks:?}");
}

#[test]
fn round16_bivariate_ksdensity_reflection() {
    let mut it = Interpreter::new();
    it.eval(
        "rng(4); X = exprnd(1, 3000, 2); [f, xi] = ksdensity(X, \"Support\", \"positive\", \"BoundaryCorrection\", \"reflection\"); lo = min(xi(:)); \
         g1 = reshape(xi(:, 1), 30, 30); g2 = reshape(xi(:, 2), 30, 30); tot = trapz(g2(:, 1), trapz(g1(1, :), reshape(f, 30, 30), 2)); \
         pr = ksdensity(X, [0.01 0.01], \"Support\", \"positive\", \"BoundaryCorrection\", \"reflection\"); pl = ksdensity(X, [0.01 0.01], \"Support\", \"positive\"); \
         [~, ~, bw] = ksdensity(X, [1 1], \"Support\", \"positive\", \"BoundaryCorrection\", \"reflection\"); p = [0.3 0.7]; \
         fr = ksdensity(X, p, \"Support\", \"positive\", \"BoundaryCorrection\", \"reflection\"); \
         k1 = normpdf(p(1), X(:, 1), bw(1)) + normpdf(p(1), -X(:, 1), bw(1)); k2 = normpdf(p(2), X(:, 2), bw(2)) + normpdf(p(2), -X(:, 2), bw(2)); df = fr - mean(k1 .* k2); \
         cr = ksdensity(X, [100 100; -1 1], \"Support\", \"positive\", \"BoundaryCorrection\", \"reflection\", \"Function\", \"cdf\");",
    )
    .unwrap();
    let get = |n: &str| match it.get_var(n) {
        Some(Value::Num(m)) => m.data.to_vec(),
        other => panic!("{n}: {other:?}"),
    };
    assert!(get("lo")[0] >= 0.0, "the grid stays inside the support");
    assert!((get("tot")[0] - 1.0).abs() < 5e-3, "{:?}", get("tot"));
    assert!(get("pr")[0] > 0.5 && get("pl")[0] < 0.3, "reflection keeps the density up at the corner: {:?} {:?}", get("pr"), get("pl"));
    assert!(get("df")[0].abs() < 1e-12, "{:?}", get("df"));
    let cr = get("cr");
    assert!((cr[0] - 1.0).abs() < 1e-12 && cr[1] == 0.0, "{cr:?}");
}
