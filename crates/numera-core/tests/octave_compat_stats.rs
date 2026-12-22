//! Octave/MATLAB compatibility of sets, regular expressions, statistics and special
//! functions (roadmap phase 1b): small programs with the results MATLAB documents and
//! Octave gives. Same format as `octave_compat.rs`; a separate table so tracks that add
//! cases at the same time do not collide.

use numera_core::{Interpreter, Value};

enum Want {
    /// Values in column-major order, compared to 1e-9 (NaN matches NaN).
    N(&'static [f64]),
    /// Size, then values.
    S((usize, usize), &'static [f64]),
    T(&'static str),
    /// Logical with these values.
    B(&'static [f64]),
    /// A cell array (or string array) of these texts.
    L(&'static [&'static str]),
}
use Want::*;

const NAN: f64 = f64::NAN;

const CASES: &[(&str, &str, Want)] = &[
    // ---- unique ----
    ("x = unique([3 1 2 3 1]);", "x", S((1, 3), &[1.0, 2.0, 3.0])),
    ("x = unique([3; 1; 3]);", "x", S((2, 1), &[1.0, 3.0])),
    ("x = unique([4 2; 2 1]);", "x", S((3, 1), &[1.0, 2.0, 4.0])), // a matrix gives a column
    ("x = unique([3 1 2 3 1], 'stable');", "x", N(&[3.0, 1.0, 2.0])),
    ("[c, x] = unique([3 1 2 3 1]);", "x", S((3, 1), &[2.0, 3.0, 1.0])), // first occurrences
    ("[c, x] = unique([3 1 2 3 1], 'last');", "x", N(&[5.0, 3.0, 4.0])),
    ("[c, ia, x] = unique([3 1 2 3 1]);", "x", S((5, 1), &[3.0, 1.0, 2.0, 3.0, 1.0])),
    ("[c, ia, x] = unique([3 1 2 3 1], 'stable');", "x", N(&[1.0, 2.0, 3.0, 1.0, 2.0])),
    ("x = unique([1 NaN NaN]);", "x", N(&[1.0, NAN, NAN])), // NaNs are all distinct
    ("x = unique([1 2; 1 2; 0 5], 'rows');", "x", S((2, 2), &[0.0, 1.0, 5.0, 2.0])),
    ("[c, ia, x] = unique([1 2; 1 2; 0 5], 'rows');", "x", N(&[2.0, 2.0, 1.0])),
    ("x = unique([]);", "x", S((0, 0), &[])),
    ("x = unique('hello');", "x", T("ehlo")),
    ("x = unique({'b', 'a', 'b'});", "x", L(&["a", "b"])),
    ("x = unique([\"b\" \"a\" \"b\"]);", "x", L(&["a", "b"])),
    ("x = class(unique([true false true]));", "x", T("logical")),
    // ---- ismember ----
    ("x = ismember([1 5 2], [2 2 1]);", "x", B(&[1.0, 0.0, 1.0])),
    ("[tf, x] = ismember([1 5 2], [2 2 1]);", "x", N(&[3.0, 0.0, 1.0])), // lowest index
    ("x = ismember([1 2; 3 4], [4 1]);", "x", S((2, 2), &[1.0, 0.0, 0.0, 1.0])),
    ("x = ismember(NaN, [NaN 1]);", "x", B(&[0.0])),
    ("x = ismember([1 2; 3 4], [3 4; 5 6], 'rows');", "x", S((2, 1), &[0.0, 1.0])),
    ("[tf, x] = ismember([3 4; 1 2], [1 2; 3 4], 'rows');", "x", N(&[2.0, 1.0])),
    ("x = ismember('b', {'a', 'b'});", "x", B(&[1.0])),
    ("x = ismember({'q', 'a'}, {'a', 'b'});", "x", B(&[0.0, 1.0])),
    ("x = ismember('abc', 'cx');", "x", B(&[0.0, 0.0, 1.0])), // characters one by one
    ("x = ismember(\"x\", [\"x\" \"y\"]);", "x", B(&[1.0])),
    // ---- union, intersect, setdiff, setxor ----
    ("x = union([1 3 5], [5 2]);", "x", S((1, 4), &[1.0, 2.0, 3.0, 5.0])),
    ("x = union([1; 3], [2 3]);", "x", S((3, 1), &[1.0, 2.0, 3.0])),
    ("[c, x, ib] = union([1 3 5], [5 2]);", "x", N(&[1.0, 2.0, 3.0])),
    ("[c, ia, x] = union([1 3 5], [5 2]);", "x", N(&[2.0])),
    ("x = union([3 1], [2 1], 'stable');", "x", N(&[3.0, 1.0, 2.0])),
    ("x = intersect([5 1 3 3], [3 5 7]);", "x", S((1, 2), &[3.0, 5.0])),
    ("[c, x, ib] = intersect([5 1 3 3], [3 5 7]);", "x", N(&[3.0, 1.0])),
    ("[c, ia, x] = intersect([5 1 3 3], [3 5 7]);", "x", N(&[1.0, 2.0])),
    ("x = intersect([5 1 3], [3 5], 'stable');", "x", N(&[5.0, 3.0])),
    ("x = intersect([1 2; 3 4; 5 6], [3 4; 1 2], 'rows');", "x", S((2, 2), &[1.0, 3.0, 2.0, 4.0])),
    ("x = setdiff([5 4 3 2 1], [2 4]);", "x", N(&[1.0, 3.0, 5.0])),
    ("[c, x] = setdiff([5 4 3 2 1], [2 4]);", "x", S((3, 1), &[5.0, 3.0, 1.0])),
    ("x = setdiff([5 4 3], [4], 'stable');", "x", N(&[5.0, 3.0])),
    ("x = setdiff([1 2; 3 4], [3 4], 'rows');", "x", S((1, 2), &[1.0, 2.0])),
    ("x = setxor([1 2 3], [3 4]);", "x", N(&[1.0, 2.0, 4.0])),
    ("[c, x, ib] = setxor([1 2 3], [3 4]);", "x", N(&[1.0, 2.0])),
    ("[c, ia, x] = setxor([1 2 3], [3 4]);", "x", N(&[2.0])),
    ("x = union({'b'}, {'a', 'b'});", "x", L(&["a", "b"])),
    ("x = setdiff({'a', 'b', 'c'}, {'b'});", "x", L(&["a", "c"])),
    ("x = intersect([\"x\" \"y\" \"z\"], [\"z\" \"x\"]);", "x", L(&["x", "z"])),
    ("x = union('abc', 'bcd');", "x", T("abcd")),
    // ---- regular expressions ----
    ("x = regexp('ab12cd345', '\\d+', 'match');", "x", L(&["12", "345"])),
    ("[s, e] = regexp('ab12cd345', '\\d+'); x = [s e];", "x", N(&[3.0, 7.0, 4.0, 9.0])),
    ("x = regexp('ab12cd345', '\\d+', 'match', 'once');", "x", T("12")),
    ("x = regexp('abc', '\\d+', 'match', 'once');", "x", T("")),
    ("x = regexp('abc', '\\d', 'start');", "x", S((1, 0), &[])),
    ("t = regexp('k1=v1;k2=v2', '(\\w+)=(\\w+)', 'tokens'); x = t{2};", "x", L(&["k2", "v2"])),
    ("t = regexp('k1=v1', '(\\w+)=(\\w+)', 'tokens', 'once'); x = t;", "x", L(&["k1", "v1"])),
    ("n = regexp('2024-03-01', '(?<y>\\d+)-(?<m>\\d+)', 'names'); x = n.m;", "x", T("03")),
    ("x = regexp('a,b,,c', ',', 'split');", "x", L(&["a", "b", "", "c"])),
    ("[tok, mat] = regexp('x=1', '(\\w)=(\\d)', 'tokens', 'match'); x = mat;", "x", L(&["x=1"])),
    ("x = regexp('Hello World', '[A-Z]', 'start');", "x", N(&[1.0, 7.0])),
    ("x = regexpi('ABC abc', 'abc', 'match');", "x", L(&["ABC", "abc"])),
    ("x = regexp('abc', 'B', 'match', 'ignorecase');", "x", L(&["b"])),
    ("x = regexp('one two', '\\<t\\w*', 'match');", "x", L(&["two"])),
    ("x = regexp('aXbX', '(?<=a)X', 'start');", "x", N(&[2.0])),
    ("c = regexp({'a1', 'b22'}, '\\d+', 'match'); x = c{2};", "x", L(&["22"])),
    ("x = regexprep('hello world', '(\\w+) (\\w+)', '$2 $1');", "x", T("world hello")),
    ("x = regexprep('aaa', 'a', 'b', 'once');", "x", T("baa")),
    ("x = regexprep('abc', '(?<first>a)', '[$<first>]');", "x", T("[a]bc")),
    ("x = regexprep('abcabc', 'b', 'X', 2);", "x", T("abcaXc")),
    ("x = regexprep('Abc', 'a', 'x', 'ignorecase');", "x", T("xbc")),
    ("x = regexprep({'ab', 'cb'}, 'b', '!');", "x", L(&["a!", "c!"])),
    ("x = regexprep('a.b', {'\\.', 'b'}, {'-', 'B'});", "x", T("a-B")),
    ("x = regexprep('aa', '(a)\\1', 'two');", "x", T("two")),
    // ---- text helpers ----
    ("x = strjoin({'a', 'b', 'c'}, ', ');", "x", T("a, b, c")),
    ("x = strjoin({'a', 'b'});", "x", T("a b")),
    ("x = upper({'ab', 'c'});", "x", L(&["AB", "C"])),
    ("x = strtrim('  ab  ');", "x", T("ab")),
    ("x = pad('ab', 5);", "x", T("ab   ")),
    ("x = pad('ab', 5, 'left', '0');", "x", T("000ab")),
    ("x = pad({'a', 'abc'});", "x", L(&["a  ", "abc"])),
    ("x = pad('ab', 6, 'both', '*');", "x", T("**ab**")),
    ("x = strip('--ab--', 'left', '-');", "x", T("ab--")),
    ("x = strip(\"  ab \");", "x", T("ab")),
    // ---- statistics ----
    ("rng(7); a = randi(10, 1, 20); rng(7); b = randi(10, 1, 20); x = isequal(a, b);", "x", B(&[1.0])),
    ("rng(3); a = randi([5 7], 1, 500); x = [min(a) max(a)];", "x", N(&[5.0, 7.0])),
    ("x = size(randi(4, 2, 3));", "x", N(&[2.0, 3.0])),
    ("rng(1); x = sort(randperm(5));", "x", N(&[1.0, 2.0, 3.0, 4.0, 5.0])),
    ("rng(1); p = randperm(10, 4); x = [numel(p) numel(unique(p))];", "x", N(&[4.0, 4.0])),
    ("x = mode([1 2 2 3 3]);", "x", N(&[2.0])), // ties: the smallest
    ("[m, x] = mode([1 2 2 3 3]);", "x", N(&[2.0])),
    ("x = mode([1 2; 1 3; 2 3]);", "x", N(&[1.0, 3.0])),
    ("x = mode([1 2; 1 3; 2 2], 2);", "x", N(&[1.0, 1.0, 2.0])),
    ("x = prctile([1 2 3 4], 50);", "x", N(&[2.5])),
    ("x = prctile([1 2 3 4], [25 50 75]);", "x", S((1, 3), &[1.5, 2.5, 3.5])),
    ("x = prctile([1; 2; 3; 4], [0 100]);", "x", S((2, 1), &[1.0, 4.0])),
    ("x = prctile([1 2; 3 4; 5 6], 50);", "x", S((1, 2), &[3.0, 4.0])),
    ("x = quantile([1 2 3 4 5], 0.3);", "x", N(&[2.0])),
    ("x = quantile([1 2 NaN 3 4], 0.5);", "x", N(&[2.5])),
    ("x = iqr([1 2 3 4 5 6 7 8]);", "x", N(&[4.0])),
    ("x = skewness([1 2 3 10]);", "x", N(&[1.018_233_764_908_628])),
    ("x = skewness([1 2 3 10], 0);", "x", N(&[1.763_632_614_803_888])),
    ("x = kurtosis([1 2 3 10]);", "x", N(&[2.230_4])),
    ("x = kurtosis([1 2 3 10 4], 0);", "x", N(&[6.152])),
    ("x = zscore([1 2 3]);", "x", N(&[-1.0, 0.0, 1.0])),
    ("[z, mu, x] = zscore([2 4; 4 8]);", "x", N(&[std::f64::consts::SQRT_2, 2.0 * std::f64::consts::SQRT_2])),
    ("x = zscore([5 5 5]);", "x", N(&[0.0, 0.0, 0.0])),
    ("x = movmean([1 2 3 4 5], 3);", "x", N(&[1.5, 2.0, 3.0, 4.0, 4.5])),
    ("x = movmean([1 2 3 4 5], 2);", "x", N(&[1.0, 1.5, 2.5, 3.5, 4.5])), // even: one behind
    ("x = movsum([1 2 3 4 5], [1 0]);", "x", N(&[1.0, 3.0, 5.0, 7.0, 9.0])),
    ("x = movmedian([4 1 3 2 5], 3);", "x", N(&[2.5, 3.0, 2.0, 3.0, 3.5])),
    ("x = movmean([1 2 3 4 5], 3, 'Endpoints', 'discard');", "x", N(&[2.0, 3.0, 4.0])),
    ("x = movmax([1 3 2 5 4], 3, 'Endpoints', 'fill');", "x", N(&[NAN, 3.0, 5.0, 5.0, NAN])),
    ("x = movmin([4 2 6], 3, 'Endpoints', 0);", "x", N(&[0.0, 2.0, 0.0])),
    ("x = movmean([1 2; 3 4; 5 6], 3);", "x", S((3, 2), &[2.0, 3.0, 4.0, 3.0, 4.0, 5.0])),
    ("x = movmean([1 NaN 3], 3, 'omitnan');", "x", N(&[1.0, 2.0, 3.0])),
    ("x = movstd([1 2 3 4], 3);", "x", N(&[std::f64::consts::FRAC_1_SQRT_2, 1.0, 1.0, std::f64::consts::FRAC_1_SQRT_2])),
    ("x = cummax([1 3 2 5 4]);", "x", N(&[1.0, 3.0, 3.0, 5.0, 5.0])),
    ("x = cummin([5 3 4; 1 6 0]);", "x", S((2, 3), &[5.0, 1.0, 3.0, 3.0, 4.0, 0.0])),
    ("x = cummin([5 3 4; 1 6 0], 2);", "x", S((2, 3), &[5.0, 1.0, 3.0, 1.0, 3.0, 0.0])),
    ("x = cummax([NaN 2 NaN 1 3]);", "x", N(&[NAN, 2.0, 2.0, 2.0, 3.0])),
    ("x = cummax([1 3 2], 'reverse');", "x", N(&[3.0, 3.0, 2.0])),
    ("x = cov([1 2 3 4]);", "x", N(&[5.0 / 3.0])),
    ("x = cov([1 2 3 4], 1);", "x", N(&[1.25])),
    ("x = cov([1 2 3 4], [2 4 5 9]);", "x", N(&[5.0 / 3.0, 11.0 / 3.0, 11.0 / 3.0, 26.0 / 3.0])),
    ("x = cov([1 2; 3 5; 4 4]);", "x", N(&[7.0 / 3.0, 11.0 / 6.0, 11.0 / 6.0, 7.0 / 3.0])),
    ("x = corrcoef([1 2 3], [2 4 6]);", "x", N(&[1.0, 1.0, 1.0, 1.0])),
    ("x = corrcoef([1 2 3], [3 2 1]);", "x", N(&[1.0, -1.0, -1.0, 1.0])),
    ("r = corrcoef([1 2 3 4 5], [2 4 5 4 5]); x = r(1, 2);", "x", N(&[0.774_596_669_241_483_4])),
    ("[r, p] = corrcoef([1 2 3 4 5], [2 4 5 4 5]); x = p(1, 2);", "x", N(&[0.124_027_062_657_554_56])),
    ("b = regress([1; 3; 5], [1 0; 1 1; 1 2]); x = b;", "x", N(&[1.0, 2.0])),
    ("[b, bint] = regress([1; 2; 2; 4], [ones(4, 1) (1:4)']); x = bint(2, :);", "x", N(&[-0.238_374_910_079_028_1, 2.038_374_910_079_027])),
    ("[b, bint, r, rint, st] = regress([1; 2; 2; 4], [ones(4, 1) (1:4)']); x = st(1:2);", "x", N(&[0.852_631_578_947_368_4, 11.571_428_571_428_571])),
    ("m = fitlm([1 2 3 4]', [1 2 2 4]'); x = m.Rsquared.Ordinary;", "x", N(&[0.852_631_578_947_368_4])),
    ("m = fitlm([1 2 3 4]', [1 2 2 4]'); c = m.Coefficients; x = c.Estimate;", "x", N(&[0.0, 0.9])),
    // ---- special functions ----
    ("x = gamma([1 2 3 4 5]);", "x", N(&[1.0, 1.0, 2.0, 6.0, 24.0])),
    ("x = gamma(0.5)^2;", "x", N(&[std::f64::consts::PI])),
    ("x = gamma([0 -1]);", "x", N(&[f64::INFINITY, f64::INFINITY])),
    ("x = gammaln(10);", "x", N(&[12.801_827_480_081_469])),
    ("x = gammainc(1, 2);", "x", N(&[0.264_241_117_657_115_3])),
    ("x = gammainc(10, 2, 'upper');", "x", N(&[0.000_499_399_227_387_334])),
    ("x = gammainc([0 Inf], 3);", "x", N(&[0.0, 1.0])),
    ("x = beta(2, 3);", "x", N(&[1.0 / 12.0])),
    ("x = betainc(0.4, 2, 3);", "x", N(&[0.5248])),
    ("x = betainc(0.4, 2, 3, 'upper');", "x", N(&[0.4752])),
    ("x = erfinv([0 0.5 -0.5]);", "x", N(&[0.0, 0.476_936_276_204_469_9, -0.476_936_276_204_469_9])),
    ("x = erfinv([1 -1 2]);", "x", N(&[f64::INFINITY, f64::NEG_INFINITY, NAN])),
    ("x = erfcinv(0.1);", "x", N(&[1.163_087_153_676_674_3])),
    ("x = factorial([0 1 5 10]);", "x", N(&[1.0, 1.0, 120.0, 3_628_800.0])),
    ("x = factorial(171);", "x", N(&[f64::INFINITY])),
    ("x = nchoosek(5, 2);", "x", N(&[10.0])),
    ("x = nchoosek([1 2 3], 2);", "x", S((3, 2), &[1.0, 1.0, 2.0, 2.0, 3.0, 3.0])),
    ("x = besselj(0, 1);", "x", N(&[0.765_197_686_557_966_6])),
    ("x = besselj([0 1 2], 2.5);", "x", N(&[-0.048_383_776_468_197_99, 0.497_094_102_464_274_1, 0.446_059_058_439_617_24])),
    ("x = bessely(1, 2.5);", "x", N(&[0.145_918_137_966_785_8])),
    ("x = besselj(0, 0);", "x", N(&[1.0])),
    ("x = bessely(0, 0);", "x", N(&[f64::NEG_INFINITY])),
    // ---- distributions ----
    ("x = normpdf(0);", "x", N(&[0.398_942_280_401_432_7])),
    ("x = normcdf([-Inf 0 Inf]);", "x", N(&[0.0, 0.5, 1.0])),
    ("x = normcdf(12, 10, 2);", "x", N(&[0.841_344_746_068_542_9])),
    ("x = norminv(0.975);", "x", N(&[1.959_963_984_540_054])),
    ("x = norminv([0 1]);", "x", N(&[f64::NEG_INFINITY, f64::INFINITY])),
    ("x = norminv(0.5, 3, 2);", "x", N(&[3.0])),
    ("x = tpdf(0, 1);", "x", N(&[1.0 / std::f64::consts::PI])),
    ("x = tcdf(2, 5);", "x", N(&[0.949_030_260_585_070_9])),
    ("x = tinv(0.975, 10);", "x", N(&[2.228_138_851_986_274])),
    ("x = tinv(0.5, 4);", "x", N(&[0.0])),
    ("x = chi2pdf(2, 3);", "x", N(&[0.207_553_748_710_297_4])),
    ("x = chi2cdf(3.8414588206941205, 1);", "x", N(&[0.95])),
    ("x = chi2inv(0.95, 2);", "x", N(&[5.991_464_547_107_979])),
    ("x = fcdf(3, 2, 10);", "x", N(&[0.904_632_568_359_375])),
    ("x = fpdf(1, 2, 2);", "x", N(&[0.25])),
    ("x = exppdf(1, 2);", "x", N(&[0.303_265_329_856_316_7])),
    ("x = exppdf(-1);", "x", N(&[0.0])),
    ("x = unifpdf([0.5 2]);", "x", N(&[1.0, 0.0])),
    ("x = unifpdf(3, 2, 6);", "x", N(&[0.25])),
    ("x = poisspdf([0 3 2.5], 2);", "x", N(&[0.135_335_283_236_612_7, 0.180_447_044_315_483_6, 0.0])),
    ("x = binopdf(2, 5, 0.3);", "x", N(&[0.3087])),
    ("x = binopdf(0:2, 2, 0.5);", "x", N(&[0.25, 0.5, 0.25])),
    // ---- accumarray (MATLAB's documented examples) ----
    ("x = accumarray([1; 2; 4; 2; 4], 101:105);", "x", S((4, 1), &[101.0, 206.0, 0.0, 208.0])),
    ("x = accumarray([1 1; 2 2; 3 2; 1 1; 2 2; 4 1], 101:106);", "x", S((4, 2), &[205.0, 0.0, 0.0, 106.0, 0.0, 207.0, 103.0, 0.0])),
    ("x = accumarray([1; 2; 4; 2; 4], 101:105, [], @max, NaN);", "x", N(&[101.0, 104.0, NAN, 105.0])),
    ("x = accumarray([1; 2; 4; 2; 4], 101:105, [5 1], @(v) numel(v));", "x", S((5, 1), &[1.0, 2.0, 0.0, 2.0, 0.0])),
    ("x = accumarray([2; 2; 3], 1);", "x", N(&[0.0, 2.0, 1.0])), // a scalar value counts
    ("x = accumarray({[1; 2; 1], [2; 1; 2]}, [5; 6; 7]);", "x", S((2, 2), &[0.0, 6.0, 12.0, 0.0])),
    ("x = accumarray([1; 3], [2; 4], [], @prod);", "x", N(&[2.0, 0.0, 4.0])),
    // ---- histc ----
    ("x = histc([1 2 2 3 5], 1:5);", "x", S((1, 5), &[1.0, 2.0, 1.0, 0.0, 1.0])),
    ("x = histc([1 2 2 3 5]', [0 2 4]);", "x", S((3, 1), &[1.0, 3.0, 0.0])), // 5 is outside
    ("x = histc([0.5 1 4 NaN 6], [1 4]);", "x", N(&[1.0, 1.0])), // the last bin is x == edges(end)
    ("[n, x] = histc([1 2 2 3 5], [0 2 4]);", "x", N(&[1.0, 2.0, 2.0, 2.0, 0.0])),
    ("x = histc([1 2; 3 4; 5 6], [0 3 6]);", "x", S((3, 2), &[1.0, 2.0, 0.0, 1.0, 1.0, 1.0])),
    ("x = histc([1 2; 3 4; 5 6], [0 3 6], 2);", "x", S((3, 3), &[2.0, 0.0, 0.0, 0.0, 2.0, 1.0, 0.0, 0.0, 1.0])),
    // ---- t-tests: closed forms for 2 degrees of freedom, tcdf(t, 2) = 1/2 + t / (2 sqrt(t² + 2)) ----
    ("[h, x] = ttest([1 2 3]);", "x", N(&[0.074_179_900_227_448_58])),
    ("[x, p] = ttest([1 2 3]);", "x", N(&[0.0])),
    ("[h, p, x] = ttest([1 2 3]);", "x", N(&[-0.484_137_711_750_329_4, 4.484_137_711_750_329])),
    ("[h, p, ci, s] = ttest([1 2 3]); x = [s.tstat s.df s.sd];", "x", N(&[3.464_101_615_137_754_6, 2.0, 1.0])),
    ("[h, x] = ttest([1 2 3], 0, 'Tail', 'right');", "x", N(&[0.037_089_950_113_724_29])),
    ("[h, p, x] = ttest([1 2 3], 0, 'Tail', 'right');", "x", N(&[2.0 - 2.919_985_580_353_725 / 1.732_050_807_568_877_2, f64::INFINITY])),
    ("[h, x] = ttest([2 4 5], [1 2 2]);", "x", N(&[0.074_179_900_227_448_58])), // paired: x − y = [1 2 3]
    ("[x, p] = ttest([1 2 3], 0, 'Alpha', 0.1);", "x", N(&[1.0])),
    ("[h, x] = ttest([1 2; 2 4; 3 6]);", "x", S((1, 2), &[0.074_179_900_227_448_58, 0.074_179_900_227_448_58])), // per column
    ("[h, x] = ttest2([1 2], [3 4]);", "x", N(&[0.105_572_809_000_084_14])),
    ("[h, p, ci, s] = ttest2([1 2], [3 4]); x = [s.tstat s.df s.sd^2];", "x", N(&[-2.828_427_124_746_190_3, 2.0, 0.5])),
    ("[h, p, ci, s] = ttest2([1 2 3], [2 4 6 8 10], 'Vartype', 'unequal'); x = [s.tstat s.df s.sd'];", "x", N(&[-2.618_614_682_831_908_3, 5.157_894_736_842_105, 1.0, 3.162_277_660_168_379_5])),
    ("[x, p] = ttest2([1 2 3 4 5], [3 4 5 6 7]);", "x", N(&[0.0])),
    // ---- anova1: equal groups, F(2, 6) upper tail = (1 + F/3)^-3 ----
    ("x = anova1([1 2 3; 2 3 4; 3 4 5], [], 'off');", "x", N(&[0.125])),
    ("[p, t] = anova1([1 2 3; 2 3 4; 3 4 5], [], 'off'); x = [t{2, 2} t{2, 3} t{2, 4} t{2, 5} t{3, 2} t{3, 3} t{4, 2} t{4, 3}];", "x", N(&[6.0, 2.0, 3.0, 3.0, 6.0, 6.0, 12.0, 8.0])),
    ("[p, t] = anova1([1 2 3; 2 3 4; 3 4 5], [], 'off'); x = t(:, 1);", "x", L(&["Source", "Columns", "Error", "Total"])),
    ("x = anova1([1 2 3 2 3 4 3 4 5], {'a' 'a' 'a' 'b' 'b' 'b' 'c' 'c' 'c'}, 'off');", "x", N(&[0.125])),
    ("[p, t, s] = anova1([3 1 2 4 3 5 9], [2 1 1 2 2 9 9], 'off'); x = [s.n s.means s.df];", "x", N(&[2.0, 3.0, 2.0, 1.5, 3.333_333_333_333_333, 7.0, 4.0])),
    ("[p, t, s] = anova1([3 1 2 4 3 5 9], [2 1 1 2 2 9 9], 'off'); x = s.gnames;", "x", L(&["1", "2", "9"])),
    // ---- grpstats ----
    ("x = grpstats([1 2 3 4]', [1 1 2 2]');", "x", S((2, 1), &[1.5, 3.5])),
    ("x = grpstats([1 2 3 4; 5 6 7 8]', [1 1 2 2]');", "x", S((2, 2), &[1.5, 3.5, 5.5, 7.5])),
    ("[m, s, x] = grpstats([1 2 3 4 10]', [2 2 1 1 1]');", "x", N(&[3.0, 2.0])),
    ("[m, s] = grpstats([1 2 3 4 10]', [2 2 1 1 1]'); x = s;", "x", N(&[2.185812841434, 0.5])),
    ("[m, s, c, x] = grpstats([1 2 3]', {'b' 'a' 'b'});", "x", L(&["b", "a"])), // text groups in order of appearance
    ("[x, s] = grpstats([1 2 3 4]', {'x' 'x' 'y' 'y'}, {'max', 'std'});", "x", N(&[2.0, 4.0])),
    ("f = @(v) sum(v.^2); [m, x] = grpstats([1 2 3 4]', {'x' 'x' 'y' 'y'}, {'max', f});", "x", N(&[5.0, 25.0])),
    ("x = grpstats([1 2 3 4 5 6]', [1 1 1 2 2 2], 'meanci');", "x", S((2, 2), &[2.0 - 2.484_137_711_750_329_4, 5.0 - 2.484_137_711_750_329_4, 2.0 + 2.484_137_711_750_329_4, 5.0 + 2.484_137_711_750_329_4])),
    ("x = grpstats([1 2 NaN 4]', [1 1 2 2]', 'numel');", "x", N(&[2.0, 1.0])),
    ("x = grpstats([1 2 3]');", "x", N(&[2.0])),
];

fn check(code: &str, var: &str, want: &Want) -> Result<(), String> {
    let mut it = Interpreter::new();
    it.eval(code).map_err(|e| e.to_string())?;
    let v = it.get_var(var).ok_or_else(|| format!("`{var}` was not set"))?;
    let close = |a: &[f64], b: &[f64]| {
        a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x.is_nan() && y.is_nan()) || x == y || (x - y).abs() < 1e-9 * y.abs().max(1.0))
    };
    let texts: Option<Vec<String>> = match v {
        Value::Cell(c) => c.data.iter().map(|x| x.text().map(str::to_string)).collect(),
        Value::Strs(a) => Some(a.data.clone()),
        Value::Str(s) => Some(vec![s.clone()]),
        _ => None,
    };
    let ok = match (want, v) {
        (N(w), Value::Num(m) | Value::Bool(m)) => close(&m.data, w),
        (S(shape, w), Value::Num(m) | Value::Bool(m)) => (m.rows, m.cols) == *shape && close(&m.data, w),
        (B(w), Value::Bool(m)) => close(&m.data, w),
        (T(w), Value::Str(s) | Value::Char(s)) => s == w,
        (L(w), _) => texts.is_some_and(|t| t == *w),
        _ => false,
    };
    if ok {
        Ok(())
    } else {
        Err(format!("got {}", v.display(var).trim_end()))
    }
}

#[test]
fn octave_compatibility_of_sets_text_statistics_and_special_functions() {
    let failures: Vec<String> = CASES
        .iter()
        .filter_map(|(code, var, want)| check(code, var, want).err().map(|e| format!("  {code:?}\n    {e}")))
        .collect();
    assert!(failures.is_empty(), "{} of {} cases differ from Octave:\n{}", failures.len(), CASES.len(), failures.join("\n"));
}
