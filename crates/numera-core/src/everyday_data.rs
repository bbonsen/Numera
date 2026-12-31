//! Data-analysis builtins of roadmap phase 1b, round 5: peaks (`findpeaks`), smoothing
//! (`smoothdata`), outliers (`isoutlier`, `filloutliers`), 2-D histograms (`histcounts2`),
//! clustering and components (`kmeans`, `pca`), the multivariate normal density (`mvnpdf`),
//! scattered-data interpolation (`griddata`, with a Delaunay triangulation) and multiple
//! comparisons after `anova1` (`multcompare`, with the studentized range distribution).
//!
//! Each builtin is one [`Spec`], as in `everyday_numeric.rs`; [`max_args`] answers for
//! `arity.rs` from the same table.

use crate::error::{Error, Result};
use crate::everyday_numeric::{arg, boolean, dim_at, map_lines, mat, mean, median, not_nan, num, rows_of, std_dev, uniform};
use crate::interp::Interpreter;
use crate::matrix::Matrix;
use crate::stats::special::{erfc, erfcinv, gammaln};
use crate::value::Value;

type BuiltinFn = fn(&mut Interpreter, Vec<Value>, usize) -> Result<Vec<Value>>;

struct Spec {
    name: &'static str,
    max: Option<usize>,
    help: &'static str,
    f: BuiltinFn,
}

const fn spec(name: &'static str, max: Option<usize>, help: &'static str, f: BuiltinFn) -> Spec {
    Spec { name, max, help, f }
}

const SPECS: &[Spec] = &[
    spec(
        "del2",
        None,
        "L = del2(U) — the discrete Laplacian, as MATLAB: for a matrix (∂²U/∂x² + ∂²U/∂y²)/4, for a vector ∂²U/∂x²/4, for an N-D array\n  the sum of the second derivatives over 2N. Central second differences inside, linearly extrapolated at the edges\n  (directions shorter than 3 points add 0). del2(U, h), del2(U, hx, hy, …) set the spacing as gradient does (scalars or coordinates).\n  Example: del2([1 4 9 16 25]) gives [0.5 0.5 0.5 0.5 0.5].",
        del2,
    ),
    spec(
        "resample",
        Some(5),
        "y = resample(x, p, q) — x resampled at p/q times the sample rate (each column of a matrix), as MATLAB: an ideal lowpass filter\n  cut off at 1/(2·max(p, q)), 2·10·max(p, q) + 1 taps under a Kaiser window (beta 5), applied by upsampling by p and downsampling by q,\n  delay compensated; the output has ceil(n·p/q) samples. resample(x, p, q, n) uses 2·n·max(p, q) + 1 taps, resample(x, p, q, n, beta)\n  another Kaiser beta, resample(x, p, q, b) the filter b. [y, b] = resample(...) also gives the filter. p and q are whole numbers.\n  Octave's signal package designs its filter differently, so its results differ slightly. Example: resample(1:4, 2, 1) has 8 samples.",
        resample,
    ),
    spec(
        "findpeaks",
        None,
        "[pks, locs, w, p] = findpeaks(y) — the local maxima of a vector (higher than both neighbours; a flat top counts once, at its first point;\n  never the ends), their indices, widths and prominences. findpeaks(y, x) gives locations and widths in units of x;\n  findpeaks(y, Fs) with a sample rate, in time units (x = (0:n−1)/Fs).\n  Options: \"MinPeakHeight\", \"MinPeakProminence\", \"Threshold\" (above both neighbours by at least this), \"MinPeakDistance\" (taller peaks win),\n  \"MinPeakWidth\", \"MaxPeakWidth\", \"WidthReference\" (\"halfprom\" default, or \"halfheight\"), \"SortStr\" (\"none\", \"ascend\", \"descend\"), \"NPeaks\".\n  The prominence is the height above the higher of the two lowest points on either side before a higher point (or the end).\n  Example: [pks, locs] = findpeaks([1 3 2 5 4]) gives pks = [3 5], locs = [2 4].",
        findpeaks,
    ),
    spec(
        "smoothdata",
        None,
        "B = smoothdata(A) — A smoothed along the first dimension that is not 1 (each column of a matrix); smoothdata(A, dim) along dim.\n  smoothdata(A, method, window): \"movmean\" (default), \"movmedian\", \"gaussian\" (weights with standard deviation window/5),\n  \"lowess\" (local straight lines, tricube weights), \"loess\" (local quadratics), \"rlowess\"/\"rloess\" (robust: 5 rounds of\n  bisquare weights, zero beyond 6 median absolute residuals, as MATLAB's smooth), \"sgolay\" (local quadratics, equal weights);\n  the window is a length k (centred) or [before after], and shrinks at the ends. NaN is skipped (\"includenan\" keeps it).\n  \"sgolay\" fits quadratics unless \"Degree\", d is given. [B, window] = smoothdata(...) also gives the window.\n  Without a window, the window is the shortest moving mean that removes a quarter of the energy of the data about\n  its mean; \"SmoothingFactor\", f (0 to 1) removes the fraction f instead. \"SamplePoints\", t (increasing) puts the data at t:\n  a window k then holds the points with t in [t(i) − k/2, t(i) + k/2), [b f] those in [t(i) − b, t(i) + f]; the default\n  length is the default number of points times the mean step, so larger f smooths more. MATLAB documents\n  the same aim but not its formula, so its default window can differ: give a window to get the same result. Example: smoothdata([1 5 3], \"movmean\", 3) gives [3 3 4].",
        smoothdata,
    ),
    spec(
        "isoutlier",
        None,
        "TF = isoutlier(A) — true at the outliers: more than 3 scaled median absolute deviations from the median (scaled MAD = 1.4826·MAD),\n  along the first dimension that is not 1 (each column of a matrix); isoutlier(A, dim) along dim.\n  isoutlier(A, method): \"median\" (default), \"mean\" (3 standard deviations), \"quartiles\" (1.5 interquartile ranges outside the quartiles),\n  \"grubbs\" (Grubbs's test, one at a time, \"ThresholdFactor\" is alpha = 0.05), \"gesd\" (Rosner's generalized extreme\n  Studentized deviate test, alpha as grubbs, at most \"MaxNumOutliers\" = ceil(n/10) outliers). isoutlier(A, \"movmedian\", window) or \"movmean\" use a\n  moving centre and spread; with \"SamplePoints\", t the window is in units of t\n  ([t − k/2, t + k/2), or [t − b, t + f] for [b f]). \"ThresholdFactor\", k changes 3 (or 1.5). [TF, L, U, C] = isoutlier(...) also gives the lower and upper\n  thresholds and the centre. NaN is never an outlier. Example: isoutlier([1 2 3 2 50]) gives [0 0 0 0 1].",
        isoutlier,
    ),
    spec(
        "filloutliers",
        None,
        "B = filloutliers(A, fillmethod) — A with its outliers (as isoutlier finds them) replaced: \"center\" (the centre), \"clip\" (the nearer\n  threshold), \"previous\", \"next\", \"nearest\", \"linear\", or a number. filloutliers(A, fillmethod, findmethod, …) takes isoutlier's\n  method, window, dimension, \"ThresholdFactor\" and \"SamplePoints\" (\"nearest\" and \"linear\" then fill at\n  the sample points). [B, TF, L, U, C] = filloutliers(...) also gives isoutlier's outputs.\n  Example: filloutliers([1 2 3 2 50], \"linear\") gives [1 2 3 2 1].",
        filloutliers,
    ),
    spec(
        "histcounts2",
        Some(4),
        "[N, Xedges, Yedges, binX, binY] = histcounts2(x, y) — counts of the points (x(i), y(i)) in a grid of bins (N(i, j): x bin i, y bin j);\n  histcounts2(x, y, nbins) with nbins bins each way (or [nx ny]); histcounts2(x, y, Xedges, Yedges) with given edges.\n  The last bin includes its right edge; points outside, or NaN, are not counted (bin 0). Example: histcounts2([1 2 2], [1 1 2], [0 1.5 3], [0 1.5 3]) gives [1 0; 1 1].",
        histcounts2,
    ),
    spec(
        "kmeans",
        None,
        "[idx, C, sumd, D] = kmeans(X, k) — k clusters of the rows of X: idx the cluster of each row, C the centroids (k rows), sumd the\n  sum of distances within each cluster, D the distance of each row to each centroid. Lloyd's iterations from k-means++ starting points.\n  Options: \"Distance\" (\"sqeuclidean\" default, \"cityblock\": medians as centroids), \"Start\" (\"plus\" default, \"sample\", or a k-row matrix),\n  \"Replicates\" (runs; the one with the least total distance wins), \"MaxIter\" (100). rng(seed) repeats the result.\n  Example: idx = kmeans([0; 0.1; 10; 10.1], 2, \"Start\", [0; 10]) gives [1; 1; 2; 2].",
        kmeans,
    ),
    spec(
        "pca",
        None,
        "[coeff, score, latent, tsquared, explained, mu] = pca(X) — principal components of the rows of X (observations) by their columns (variables):\n  coeff the components (one per column, largest variance first, the largest entry of each made positive), score = (X − mu) * coeff,\n  latent the variances, tsquared Hotelling's T², explained the percentage of variance, mu the column means.\n  Options: \"NumComponents\", k; \"Centered\", false; \"Economy\", false (all columns of coeff). Rows with NaN are left out.\n  Example: latent = pca([1 2; 2 4; 3 6.5]) gives the two variances.",
        pca,
    ),
    spec(
        "mvnpdf",
        Some(3),
        "y = mvnpdf(X, mu, Sigma) — the multivariate normal density at each row of X (a column of n values); mu a row (or a matrix with a row\n  per point, default zeros), Sigma the d×d covariance (default the identity; a row gives a diagonal one).\n  Example: mvnpdf([0 0]) gives 1/(2π) = 0.1592.",
        mvnpdf,
    ),
    spec(
        "griddata",
        Some(8),
        "vq = griddata(x, y, v, xq, yq) — the surface through the scattered points (x(i), y(i), v(i)), evaluated at (xq, yq) (same shape as xq).\n  griddata(..., method): \"linear\" (default: on a Delaunay triangulation), \"natural\" (natural neighbours, Sibson),\n  \"cubic\" (Clough–Tocher, C¹, as SciPy: close to MATLAB's cubic but not the same), \"nearest\" (the value of the nearest point);\n  these give NaN outside the convex hull of the points. \"v4\" (the biharmonic spline of Sandwell) gives values everywhere.\n  Repeated points have their values averaged. scatteredInterpolant keeps the triangulation for repeated use.\n  griddata(x, y, z, v, xq, yq, zq) interpolates in 3-D on a Delaunay tetrahedralization, method \"linear\", \"natural\"\n  (Sibson's volumes) or \"nearest\".\n  Example: griddata([0 1 0 1], [0 0 1 1], [0 1 1 2], 0.5, 0.25) gives 0.75.",
        griddata,
    ),
    spec(
        "multcompare",
        None,
        "c = multcompare(stats) — which pairs of group means differ, after [p, tbl, stats] = anova1(...), which mean ranks after kruskalwallis(...)\n  (rank variance corrected for ties, normal quantiles, as MATLAB), or which population marginal means after anovan(...) (\"Dimension\",\n  the grouping factors to compare, default 1; the other factors weighted equally, continuous ones at their means). Each row of c is one pair:\n  [group i, group j, lower bound, difference of means, upper bound, p-value]. [c, m, h, gnames] = multcompare(...) also gives the means\n  and their standard errors (m), no figure (h = []), and the group names. Options: \"Alpha\" (0.05), \"CriticalValueType\" (\"tukey-kramer\"\n  default, \"bonferroni\", \"dunn-sidak\", \"scheffe\", \"lsd\"), \"Display\" (ignored: Numera draws no figure).\n  Example: c = multcompare(stats) after [~, ~, stats] = anova1([1 2 3; 2 3 4; 3 4 5], [], \"off\").",
        multcompare,
    ),
];

pub(crate) fn max_args(name: &str) -> Option<Option<usize>> {
    if name == "gradient" {
        // F and a spacing per dimension
        return Some(None);
    }
    SPECS.iter().find(|s| s.name == name).map(|s| s.max)
}

pub(crate) fn register(it: &mut Interpreter) {
    for s in SPECS {
        it.register(s.name, s.help, s.f);
    }
    // the numeric gradient; symbolic arguments go to the symbolic one
    let sym = it.builtin_fn("gradient");
    let help: &'static str = Box::leak(
        format!(
            "{GRADIENT_HELP}{}",
            it.builtin_help("gradient").map(|h| format!("\n  Symbolic: {h}")).unwrap_or_default()
        )
        .into_boxed_str(),
    );
    it.register("gradient", help, move |it, a, nargout| {
        if a.iter().any(|v| matches!(v, Value::Sym(_))) {
            if let Some(f) = &sym {
                return f(it, a, nargout);
            }
        }
        gradient(&a, nargout)
    });
}

const GRADIENT_HELP: &str = "FX = gradient(F) — the numerical gradient of a vector: central differences (F(i+1) − F(i−1))/2 inside, one-sided\n  differences F(2) − F(1) and F(end) − F(end−1) at the ends (one element gives 0). [FX, FY] = gradient(F) of a matrix: FX along the\n  columns (dimension 2, x), FY along the rows (dimension 1, y), as MATLAB; [FX, FY, FZ, …] for N-D arrays (then dimensions 3, 4, …).\n  gradient(F, h) uses spacing h in every direction; gradient(F, hx, hy, …) one spacing per dimension, each a scalar or the coordinates\n  along it (uneven spacing: (F(i+1) − F(i−1))/(x(i+1) − x(i−1)) inside). Example: gradient([1 4 9 16]) gives [3 4 6 7].";

/// The directions of gradient and del2 in MATLAB's order (x = dimension 2, y = dimension 1,
/// then 3, 4, …; a vector has one) and the coordinates along each from the spacing arguments.
fn directions(f: &Matrix, spacing: &[Value], name: &str) -> Result<Vec<(usize, Vec<f64>)>> {
    let dims = f.dims();
    let vector = f.is_vector() && dims.len() == 2;
    let order: Vec<usize> = if vector {
        vec![if f.rows == 1 { 1 } else { 0 }]
    } else {
        let mut o = vec![1, 0];
        o.extend(2..dims.len());
        o
    };
    if !spacing.is_empty() && spacing.len() != 1 && spacing.len() != order.len() {
        return Err(Error::msg(format!("{name}: give one spacing for all directions or one per direction ({})", order.len())));
    }
    order
        .iter()
        .enumerate()
        .map(|(k, &dim)| {
            let n = dims.get(dim).copied().unwrap_or(1);
            let h = match spacing.len() {
                0 => Matrix::scalar(1.0),
                1 => spacing[0].to_matrix()?,
                _ => spacing[k].to_matrix()?,
            };
            let x: Vec<f64> = if h.numel() == 1 {
                (0..n).map(|i| i as f64 * h.data[0]).collect()
            } else if h.numel() == n && (spacing.len() > 1 || vector) {
                h.data.to_vec()
            } else {
                return Err(Error::msg(format!("{name}: the spacing for direction {} must be a scalar or {n} coordinates", k + 1)));
            };
            Ok((dim, x))
        })
        .collect()
}

/// MATLAB's numeric gradient.
fn gradient(a: &[Value], nargout: usize) -> Result<Vec<Value>> {
    let f = mat(a, 0).map_err(|e| if a.is_empty() { Error::msg("gradient(F) needs an array") } else { e })?;
    let dirs = directions(&f, &a[1..], "gradient")?;
    let nout = nargout.max(1);
    if nout > dirs.len() {
        let d = dirs.len();
        return Err(Error::msg(format!("gradient: an array with {d} direction{} gives at most {d} output{}", if d == 1 { "" } else { "s" }, if d == 1 { "" } else { "s" })));
    }
    Ok(dirs
        .iter()
        .take(nout)
        .map(|(dim, x)| {
            num(map_lines(&f, *dim, x.len(), |v| {
                let n = v.len();
                if n < 2 {
                    return vec![0.0; n];
                }
                (0..n)
                    .map(|i| {
                        let (lo, hi) = (i.saturating_sub(1), (i + 1).min(n - 1));
                        (v[hi] - v[lo]) / (x[hi] - x[lo])
                    })
                    .collect()
            }))
        })
        .collect())
}

/// MATLAB's del2: half the second difference along each direction (linearly extrapolated
/// at the ends), summed and divided by the number of dimensions, so a matrix gives ∇²U/4.
fn del2(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let f = mat(&a, 0).map_err(|e| if a.is_empty() { Error::msg("del2(U) needs an array") } else { e })?;
    let dirs = directions(&f, &a[1..], "del2")?;
    let nd = f.dims().len().max(2) as f64;
    let mut out = f.clone();
    out.data.iter_mut().for_each(|v| *v = 0.0);
    for (dim, x) in &dirs {
        let g = map_lines(&f, *dim, x.len(), |v| {
            let n = v.len();
            let mut g = vec![0.0; n];
            if n < 3 {
                return g;
            }
            let h: Vec<f64> = x.windows(2).map(|w| w[1] - w[0]).collect();
            for i in 1..n - 1 {
                g[i] = ((v[i + 1] - v[i]) / h[i] - (v[i] - v[i - 1]) / h[i - 1]) / (h[i] + h[i - 1]);
            }
            if n == 3 {
                g[0] = g[1];
                g[2] = g[1];
            } else {
                g[0] = g[1] * (h[0] + h[1]) / h[1] - g[2] * h[0] / h[1];
                g[n - 1] = -g[n - 3] * h[n - 2] / h[n - 3] + g[n - 2] * (h[n - 2] + h[n - 3]) / h[n - 3];
            }
            g
        });
        for (o, v) in out.data.iter_mut().zip(&g.data) {
            *o += v;
        }
    }
    out.data.iter_mut().for_each(|v| *v /= nd);
    Ok(vec![num(out)])
}

// ---------------------------------------------------------------- helpers

fn lower_text(v: &Value) -> Option<String> {
    v.text().map(str::to_lowercase)
}

/// Name-value options from `a[from..]`, names lower-cased; `known` lists the names allowed.
fn options(a: &[Value], from: usize, known: &[&str]) -> Result<Vec<(String, Value)>> {
    let mut out = Vec::new();
    let mut i = from;
    while i < a.len() {
        let name = lower_text(&a[i]).ok_or_else(|| Error::msg(format!("argument {} should be an option name", i + 1)))?;
        let Some(k) = known.iter().find(|k| k.to_lowercase() == name) else {
            return Err(Error::msg(format!("unknown option \"{name}\"")).hint(format!("options: {}", known.join(", "))));
        };
        let v = a.get(i + 1).ok_or_else(|| Error::msg(format!("option \"{k}\" needs a value")))?;
        out.push((k.to_lowercase(), v.clone()));
        i += 2;
    }
    Ok(out)
}

fn find_opt<'a>(opts: &'a [(String, Value)], name: &str) -> Option<&'a Value> {
    opts.iter().rev().find(|(k, _)| k == name).map(|(_, v)| v)
}

/// The shape of `v`'s output: a row when `like` is a row, else a column.
fn shaped(like: &Matrix, v: Vec<f64>) -> Matrix {
    if like.rows == 1 && like.cols > 1 { Matrix::row_vec(v) } else { Matrix::col_vec(v) }
}

/// A moving window: (points before, points after) from a length k or [before after].
fn window_of(v: &Value) -> Result<(usize, usize)> {
    let w = v.to_matrix()?;
    match w.data.as_slice() {
        [k] if *k > 0.0 && k.is_finite() => {
            if k.fract() == 0.0 {
                let k = *k as usize;
                Ok(if k % 2 == 1 { (k / 2, k / 2) } else { (k / 2, k / 2 - 1) })
            } else {
                let h = (k / 2.0).floor() as usize;
                Ok((h, h))
            }
        }
        [b, f] if *b >= 0.0 && *f >= 0.0 && b.fract() == 0.0 && f.fract() == 0.0 => Ok((*b as usize, *f as usize)),
        _ => Err(Error::msg("the window must be a positive length k or [before after]")),
    }
}

/// MATLAB's quantile of sorted data: the i-th of n values sits at (i − 0.5)/n, linear in between.
fn quantile_sorted(s: &[f64], p: f64) -> f64 {
    let n = s.len();
    if n == 0 {
        return f64::NAN;
    }
    let pos = p * n as f64 - 0.5;
    if pos <= 0.0 {
        return s[0];
    }
    if pos >= (n - 1) as f64 {
        return s[n - 1];
    }
    let i = pos.floor() as usize;
    s[i] + (s[i + 1] - s[i]) * (pos - i as f64)
}

fn normcdf(x: f64) -> f64 {
    0.5 * erfc(-x / std::f64::consts::SQRT_2)
}

// ---------------------------------------------------------------- findpeaks

fn findpeaks(_: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    let ym = mat(&a, 0)?;
    if !ym.is_empty() && ym.rows != 1 && ym.cols != 1 {
        return Err(Error::msg("findpeaks needs a vector"));
    }
    let y = ym.data.clone();
    let n = y.len();
    let mut from = 1;
    let x: Vec<f64> = match a.get(1) {
        Some(v) if v.text().is_none() => {
            from = 2;
            let mut x = v.to_matrix()?.data;
            if x.len() == 1 && n != 1 {
                // findpeaks(y, Fs): a sample rate, so x = (0:n-1)/Fs
                let fs = x[0];
                if !(fs > 0.0 && fs.is_finite()) {
                    return Err(Error::msg("findpeaks(y, Fs): the sample rate must be a positive number"));
                }
                x = (0..n).map(|i| i as f64 / fs).collect();
            }
            if x.len() != n {
                return Err(Error::msg("findpeaks(y, x) needs x as long as y, or a sample rate Fs"));
            }
            x.to_vec()
        }
        _ => (1..=n).map(|i| i as f64).collect(),
    };
    let opts = options(
        &a,
        from,
        &["MinPeakHeight", "MinPeakProminence", "Threshold", "MinPeakDistance", "MinPeakWidth", "MaxPeakWidth", "WidthReference", "SortStr", "NPeaks", "Annotate"],
    )?;
    let num_opt = |name: &str, default: f64| -> Result<f64> { find_opt(&opts, name).map_or(Ok(default), |v| v.as_scalar()) };
    let min_height = num_opt("minpeakheight", f64::NEG_INFINITY)?;
    let min_prom = num_opt("minpeakprominence", 0.0)?;
    let threshold = num_opt("threshold", 0.0)?;
    let min_dist = num_opt("minpeakdistance", 0.0)?;
    let min_width = num_opt("minpeakwidth", 0.0)?;
    let max_width = num_opt("maxpeakwidth", f64::INFINITY)?;
    let npeaks = num_opt("npeaks", f64::INFINITY)?;
    let half_height = match find_opt(&opts, "widthreference").and_then(lower_text) {
        None => false,
        Some(s) if s == "halfprom" => false,
        Some(s) if s == "halfheight" => true,
        Some(s) => return Err(Error::msg(format!("unknown WidthReference \"{s}\"")).hint("use \"halfprom\" or \"halfheight\"")),
    };
    let sort = find_opt(&opts, "sortstr").and_then(lower_text).unwrap_or_else(|| "none".into());

    // local maxima: a run of equal values counts once, at its first point
    let mut peaks = Vec::new();
    let mut i = 1;
    while i + 1 < n {
        if y[i].is_nan() || y[i - 1].is_nan() || y[i] <= y[i - 1] {
            i += 1;
            continue;
        }
        let mut j = i;
        while j + 1 < n && y[j + 1] == y[i] {
            j += 1;
        }
        if j + 1 < n && y[j + 1] < y[i] {
            peaks.push(i);
        }
        i = j + 1;
    }
    peaks.retain(|&p| y[p] > min_height);
    peaks.retain(|&p| y[p] - y[p - 1].max(y[p + 1]) >= threshold);

    // prominence and width of each
    struct Peak {
        at: usize,
        prom: f64,
        width: f64,
    }
    let mut found: Vec<Peak> = peaks
        .iter()
        .map(|&p| {
            let h = y[p];
            let (mut l, mut lmin, mut lat) = (p, h, p);
            while l > 0 && (y[l - 1].is_nan() || y[l - 1] <= h) {
                l -= 1;
                if y[l] < lmin {
                    lmin = y[l];
                    lat = l;
                }
            }
            let (mut r, mut rmin, mut rat) = (p, h, p);
            while r + 1 < n && (y[r + 1].is_nan() || y[r + 1] <= h) {
                r += 1;
                if y[r] < rmin {
                    rmin = y[r];
                    rat = r;
                }
            }
            let prom = h - lmin.max(rmin);
            let reference = if half_height { h / 2.0 } else { h - prom / 2.0 };
            // where the signal crosses the reference height, between the peak and each base
            let cross = |from: usize, to: usize| -> f64 {
                let mut k = from;
                while k != to {
                    let next = if to < from { k - 1 } else { k + 1 };
                    if y[next] < reference {
                        let t = (y[k] - reference) / (y[k] - y[next]);
                        return x[k] + (x[next] - x[k]) * t;
                    }
                    k = next;
                }
                x[to]
            };
            let width = if h.is_infinite() {
                // an infinite peak reaches from halfway to its left neighbour to halfway to its right one, as MATLAB
                let (lo, hi) = (p.saturating_sub(1), (p + 1).min(n - 1));
                (x[hi] - x[lo]) / 2.0
            } else {
                cross(p, rat) - cross(p, lat)
            };
            Peak { at: p, prom, width: width.abs() }
        })
        .collect();
    found.retain(|p| p.prom >= min_prom && p.width >= min_width && p.width <= max_width);
    if min_dist > 0.0 {
        let mut order: Vec<usize> = (0..found.len()).collect();
        order.sort_by(|&i, &j| y[found[j].at].total_cmp(&y[found[i].at]).then(i.cmp(&j)));
        let mut gone = vec![false; found.len()];
        for &i in &order {
            if gone[i] {
                continue;
            }
            for &j in &order {
                if j != i && !gone[j] && (x[found[j].at] - x[found[i].at]).abs() <= min_dist {
                    gone[j] = true;
                }
            }
        }
        let mut k = 0;
        found.retain(|_| {
            k += 1;
            !gone[k - 1]
        });
    }
    match sort.as_str() {
        "none" => {}
        "descend" => found.sort_by(|p, q| y[q.at].total_cmp(&y[p.at])),
        "ascend" => found.sort_by(|p, q| y[p.at].total_cmp(&y[q.at])),
        s => return Err(Error::msg(format!("unknown SortStr \"{s}\"")).hint("use \"none\", \"ascend\" or \"descend\"")),
    }
    if npeaks.is_finite() {
        found.truncate(npeaks.max(0.0) as usize);
    }
    let col = |f: &dyn Fn(&Peak) -> f64| num(shaped(&ym, found.iter().map(f).collect()));
    let mut out = vec![col(&|p| y[p.at]), col(&|p| x[p.at])];
    if nargout > 2 {
        out.push(col(&|p| p.width));
        out.push(col(&|p| p.prom));
    }
    Ok(out)
}

// ---------------------------------------------------------------- smoothdata

/// The window length smoothdata uses when none is given: the shortest moving mean that
/// removes a fraction `tau` (the SmoothingFactor, 0.25 by default) of the energy of the
/// data about its mean, as MATLAB documents its own choice. The energy left by a centred
/// moving mean of length k at frequency f is |sin(πkf) / (k sin(πf))|² times the
/// periodogram there; the periodograms of all lines along dim are added, so a matrix gets
/// one window. NaN counts as the line's mean.
fn default_window(m: &Matrix, dim: usize, len: usize, tau: f64) -> usize {
    use crate::control::poly::C;
    use std::f64::consts::PI;
    if len < 2 {
        return 1;
    }
    let mut power = vec![0.0; len];
    map_lines(m, dim, len, |v| {
        let ok = not_nan(v);
        let mu = if ok.is_empty() { 0.0 } else { mean(&ok) };
        let x: Vec<C> = v.iter().map(|&t| C { re: if t.is_nan() { 0.0 } else { t - mu }, im: 0.0 }).collect();
        for (p, z) in power.iter_mut().zip(crate::signal::fft::transform(&x, false)) {
            *p += z.re * z.re + z.im * z.im;
        }
        v.to_vec()
    });
    let total: f64 = power[1..].iter().sum();
    if !total.is_finite() || total <= 0.0 {
        return 1;
    }
    let removed = |k: usize| -> f64 {
        let kf = k as f64;
        let left: f64 = (1..len)
            .map(|j| {
                let f = j as f64 / len as f64;
                let g = (PI * kf * f).sin() / (kf * (PI * f).sin());
                g * g * power[j]
            })
            .sum();
        1.0 - left / total
    };
    // removed(1) = 0 and removed(len) = 1; the energy removed grows with k, so bisect
    let (mut lo, mut hi) = (1, len);
    while hi - lo > 1 {
        let mid = (lo + hi) / 2;
        if removed(mid) >= tau { hi = mid } else { lo = mid }
    }
    if tau <= 0.0 { 1 } else { hi }
}

/// Weighted least-squares polynomial of `degree` through (t, v) with weights w, at t = 0.
fn local_poly(t: &[f64], v: &[f64], w: &[f64], degree: usize) -> f64 {
    let k = degree.min(t.len().saturating_sub(1)) + 1;
    // normal equations; t is centred on the point, so they stay well conditioned
    let mut ata = vec![0.0; k * k];
    let mut atb = vec![0.0; k];
    for ((&ti, &vi), &wi) in t.iter().zip(v).zip(w) {
        let mut pw = vec![1.0; k];
        for j in 1..k {
            pw[j] = pw[j - 1] * ti;
        }
        for r in 0..k {
            atb[r] += wi * pw[r] * vi;
            for c in 0..k {
                ata[r * k + c] += wi * pw[r] * pw[c];
            }
        }
    }
    let m = Matrix::new(k, k, ata);
    match m.solve(&Matrix::col_vec(atb)) {
        Ok(s) if s.data[0].is_finite() => s.data[0],
        _ => {
            let total: f64 = w.iter().sum();
            v.iter().zip(w).map(|(a, b)| a * b).sum::<f64>() / total
        }
    }
}

fn smoothdata(_: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    let m = mat(&a, 0)?;
    let mut method = "movmean".to_string();
    let mut window: Option<(usize, usize)> = None;
    let mut dim = None;
    let mut omitnan = true;
    let mut factor = None;
    let mut degree = None;
    let mut given: Option<Value> = None;
    let mut points: Option<Vec<f64>> = None;
    let mut i = 1;
    while i < a.len() {
        match lower_text(&a[i]) {
            Some(s) => match s.as_str() {
                "movmean" | "movmedian" | "gaussian" | "lowess" | "loess" | "rlowess" | "rloess" | "sgolay" => {
                    method = s;
                    if let Some(v) = a.get(i + 1) {
                        if v.text().is_none() {
                            given = Some(v.clone());
                            i += 1;
                        }
                    }
                }
                "omitnan" | "omitmissing" => omitnan = true,
                "includenan" | "includemissing" => omitnan = false,
                "smoothingfactor" => {
                    let f = arg(&a, i + 1).map_err(|_| Error::msg("smoothdata: SmoothingFactor needs a value"))?.as_scalar()?;
                    if !(0.0..=1.0).contains(&f) {
                        return Err(Error::msg("smoothdata: SmoothingFactor must be between 0 and 1"));
                    }
                    factor = Some(f);
                    i += 1;
                }
                "degree" => {
                    let d = arg(&a, i + 1).map_err(|_| Error::msg("smoothdata: Degree needs a value"))?.as_scalar()?;
                    if !(d >= 0.0 && d.fract() == 0.0) {
                        return Err(Error::msg("smoothdata: Degree must be a whole number, 0 or more"));
                    }
                    degree = Some(d as usize);
                    i += 1;
                }
                "samplepoints" => {
                    points = Some(sample_points(arg(&a, i + 1).map_err(|_| Error::msg("smoothdata: SamplePoints needs a vector"))?, "smoothdata")?);
                    i += 1;
                }
                other => return Err(Error::msg(format!("unknown smoothdata method or option \"{other}\""))),
            },
            None => dim = Some(dim_at(&a, i, &m)?),
        }
        i += 1;
    }
    let dim = dim.unwrap_or_else(|| crate::nd::default_dim(&m));
    let len = m.dims().get(dim).copied().unwrap_or(1);
    if let Some(t) = &points {
        if t.len() != len {
            return Err(Error::msg(format!("smoothdata: there are {} sample points for {len} values along the dimension", t.len())));
        }
    }
    // the window in sample-point units: (before, after, whether the upper end is open)
    let mut span: Option<(f64, f64, bool)> = None;
    if let Some(v) = &given {
        if points.is_some() {
            span = Some(span_of(v)?);
        } else {
            window = Some(window_of(v)?);
        }
    }
    if (window.is_some() || span.is_some()) && factor.is_some() {
        return Err(Error::msg("smoothdata: give a window or a SmoothingFactor, not both"));
    }
    if degree.is_some() && method != "sgolay" {
        return Err(Error::msg("smoothdata: Degree is only for the \"sgolay\" method"));
    }
    // the mean step between sample points (1 without them)
    let step = points.as_ref().map_or(1.0, |t| if t.len() > 1 { (t[t.len() - 1] - t[0]) / (t.len() - 1) as f64 } else { 1.0 });
    let (before, after) = match window {
        Some(w) => w,
        None if span.is_some() => (0, 0),
        None => {
            let k = default_window(&m, dim, len, factor.unwrap_or(0.25));
            if points.is_some() {
                // the default length in points, as a length in sample-point units
                let l = k as f64 * step;
                given = Some(Value::scalar(l));
                span = Some((l / 2.0, l / 2.0, true));
            } else {
                given = Some(Value::scalar(k as f64));
            }
            if k % 2 == 1 { (k / 2, k / 2) } else { (k / 2, k / 2 - 1) }
        }
    };
    let degree = degree.unwrap_or(2);
    if method == "sgolay" && span.is_none() && degree > before + after {
        return Err(Error::msg(format!("smoothdata: Degree must be less than the window length {}", before + after + 1)));
    }
    // the window length, for the gaussian's standard deviation (length / 5)
    let size = match span {
        Some((b, f, _)) => b + f,
        None => (before + after + 1) as f64,
    };
    let pos = |k: usize| points.as_ref().map_or(k as f64, |t| t[k]);
    // one pass over a line; rw are robustness weights (1 for the plain methods)
    let pass = |v: &[f64], rw: &[f64]| -> Vec<f64> {
        let n = v.len();
        (0..n)
            .map(|i| {
                let (lo, hi) = match (span, &points) {
                    (Some(sp), Some(t)) => span_range(t, i, sp),
                    _ => (i.saturating_sub(before), (i + after).min(n - 1)),
                };
                let mut t = Vec::new();
                let mut w = Vec::new();
                let mut r = Vec::new();
                for (k, &vk) in v.iter().enumerate().take(hi + 1).skip(lo) {
                    if vk.is_nan() {
                        if !omitnan {
                            return f64::NAN;
                        }
                        continue;
                    }
                    t.push(pos(k) - pos(i));
                    w.push(vk);
                    r.push(rw[k]);
                }
                if w.is_empty() {
                    return f64::NAN;
                }
                match method.as_str() {
                    "movmean" => mean(&w),
                    "movmedian" => median(&w),
                    "gaussian" => {
                        let s = size / 5.0;
                        let g: Vec<f64> = t.iter().map(|d| (-d * d / (2.0 * s * s)).exp()).collect();
                        w.iter().zip(&g).map(|(a, b)| a * b).sum::<f64>() / g.iter().sum::<f64>()
                    }
                    "sgolay" => local_poly(&t, &w, &vec![1.0; t.len()], degree),
                    _ => {
                        // tricube weights over the distance to the farthest point of the window, + 1
                        let d = t.iter().fold(0.0_f64, |m, x| m.max(x.abs())) + step;
                        let wt: Vec<f64> = t.iter().zip(&r).map(|(x, rk)| (1.0 - (x.abs() / d).powi(3)).powi(3) * rk).collect();
                        if wt.iter().all(|&x| x == 0.0) {
                            return w[t.iter().position(|&x| x == 0.0).unwrap_or(0)];
                        }
                        local_poly(&t, &w, &wt, if method.ends_with("lowess") { 1 } else { 2 })
                    }
                }
            })
            .collect()
    };
    let robust = method.starts_with('r');
    let out = map_lines(&m, dim, len, |v| {
        let mut rw = vec![1.0; v.len()];
        let mut ys = pass(v, &rw);
        if robust {
            // bisquare weights on the residuals, zero beyond 6 median absolute residuals; 5 rounds
            for _ in 0..5 {
                let res: Vec<f64> = v.iter().zip(&ys).map(|(a, b)| a - b).collect();
                let mad = median(&not_nan(&res.iter().map(|r| r.abs()).collect::<Vec<_>>()));
                if mad.is_nan() || mad <= 0.0 {
                    break;
                }
                rw = res.iter().map(|r| if r.is_nan() { 0.0 } else { let u = r / (6.0 * mad); if u.abs() < 1.0 { (1.0 - u * u).powi(2) } else { 0.0 } }).collect();
                ys = pass(v, &rw);
            }
        }
        ys
    });
    let mut res = vec![num(out)];
    if nargout > 1 {
        // the window as given, or the default length
        res.push(given.unwrap_or_else(|| Value::scalar(size)));
    }
    Ok(res)
}

// ---------------------------------------------------------------- resample

fn resample(_: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    let x = mat(&a, 0)?;
    let whole = |i: usize, what: &str| -> Result<u64> {
        let v = arg(&a, i).map_err(|_| Error::msg("resample(x, p, q) needs p and q"))?.as_scalar()?;
        if v >= 1.0 && v.fract() == 0.0 && v < 1e9 {
            Ok(v as u64)
        } else {
            Err(Error::msg(format!("resample: {what} must be a positive whole number")))
        }
    };
    let (mut p, mut q) = (whole(1, "p")?, whole(2, "q")?);
    let g = {
        let (mut a, mut b) = (p, q);
        while b != 0 {
            (a, b) = (b, a % b);
        }
        a
    };
    p /= g;
    q /= g;
    let pqmax = p.max(q) as f64;
    // the filter: given, or designed
    let given = a.get(3).map(|v| v.to_matrix()).transpose()?.filter(|m| m.numel() > 1);
    let h: Vec<f64> = match given {
        Some(b) => b.data.to_vec(),
        None => {
            let n = a.get(3).map_or(Ok(10.0), |v| v.as_scalar())?;
            let beta = a.get(4).map_or(Ok(5.0), |v| v.as_scalar())?;
            if !(n >= 0.0 && n.fract() == 0.0) {
                return Err(Error::msg("resample: n must be a whole number ≥ 0"));
            }
            if n == 0.0 {
                // no filter: a single tap
                vec![p as f64]
            } else {
                let len = 2 * (n as usize) * (pqmax as usize) + 1;
                let fc = 1.0 / (2.0 * pqmax);
                let mid = (len - 1) as f64 / 2.0;
                let i0b = crate::stats::special::besseli(0.0, beta);
                let mut h: Vec<f64> = (0..len)
                    .map(|i| {
                        let m = i as f64 - mid;
                        let z = 2.0 * fc * m;
                        let ideal = if m == 0.0 { 2.0 * fc } else { (std::f64::consts::PI * z).sin() / (std::f64::consts::PI * m) };
                        let r = 2.0 * i as f64 / (len - 1) as f64 - 1.0;
                        ideal * crate::stats::special::besseli(0.0, beta * (1.0 - r * r).max(0.0).sqrt()) / i0b
                    })
                    .collect();
                let s: f64 = h.iter().sum();
                for v in &mut h {
                    *v *= p as f64 / s;
                }
                h
            }
        }
    };
    let filter = h.clone();
    let row = x.rows == 1 && x.cols > 1;
    let (lx, ncol) = if row || x.is_empty() { (x.numel(), 1) } else { (x.rows, x.numel() / x.rows.max(1)) };
    let (pu, qu) = (p as usize, q as usize);
    let mut lhalf = (h.len() - 1) / 2;
    // delay the output so that downsampling hits the centre tap
    let nz = qu - lhalf % qu;
    let mut hh = vec![0.0; nz];
    hh.extend_from_slice(&h);
    lhalf += nz;
    let delay = lhalf / qu;
    let ly = (lx * pu).div_ceil(qu);
    let mut nz1 = 0;
    while ((lx.saturating_sub(1)) * pu + hh.len() + nz1).div_ceil(qu) < ly + delay {
        nz1 += 1;
    }
    hh.extend(std::iter::repeat_n(0.0, nz1));
    let mut out = Vec::with_capacity(ly * ncol);
    for c in 0..ncol {
        let col = &x.data[c * lx..(c + 1) * lx];
        for k in delay..delay + ly {
            // y(k) = Σ_m x(m) h(k q − m p)
            let n = k * qu;
            let mut acc = 0.0;
            let mut m = n.saturating_sub(hh.len() - 1).div_ceil(pu);
            while m < lx && m * pu <= n {
                acc += col[m] * hh[n - m * pu];
                m += 1;
            }
            out.push(acc);
        }
    }
    let y = if row { Matrix::row_vec(out) } else { Matrix::new(ly, ncol, out) };
    let mut res = vec![num(y)];
    if nargout > 1 {
        res.push(num(Matrix::col_vec(filter)));
    }
    Ok(res)
}

// ---------------------------------------------------------------- outliers

/// The SamplePoints option's value: finite and increasing, or an error naming the function.
fn sample_points(v: &Value, name: &str) -> Result<Vec<f64>> {
    let t = v.to_matrix()?;
    if !t.is_vector() || t.data.iter().any(|v| !v.is_finite()) || t.data.windows(2).any(|w| w[1] <= w[0]) {
        return Err(Error::msg(format!("{name}: the sample points must be finite and increasing")));
    }
    Ok(t.data.to_vec())
}

/// A moving window in sample-point units: a length k gives [t − k/2, t + k/2) (equal steps
/// then give the windows of k points), [b f] gives [t − b, t + f]. (before, after, open).
fn span_of(v: &Value) -> Result<(f64, f64, bool)> {
    Ok(match v.to_matrix()?.data.as_slice() {
        [k] if *k > 0.0 && k.is_finite() => (k / 2.0, k / 2.0, true),
        [b, f] if *b >= 0.0 && *f >= 0.0 && b.is_finite() && f.is_finite() => (*b, *f, false),
        _ => return Err(Error::msg("the window must be a positive length k or [before after]")),
    })
}

/// The first and last index in the window around point i (which is always in it).
fn span_range(t: &[f64], i: usize, (b, f, open): (f64, f64, bool)) -> (usize, usize) {
    let lo = t.partition_point(|&x| x < t[i] - b);
    let end = if open { t.partition_point(|&x| x < t[i] + f) } else { t.partition_point(|&x| x <= t[i] + f) };
    (lo.min(i), end.max(i + 1) - 1)
}

struct Outliers {
    tf: Matrix,
    lower: Matrix,
    upper: Matrix,
    center: Matrix,
    dim: usize,
    points: Option<Vec<f64>>,
}

/// Consumes isoutlier's method, window, dimension and options from `a[from..]`.
fn find_outliers(a: &[Value], m: &Matrix, from: usize) -> Result<Outliers> {
    let mut method = "median".to_string();
    let mut window = None;
    let mut dim = None;
    let mut factor = None;
    let mut max_out: Option<usize> = None;
    let mut points: Option<Vec<f64>> = None;
    let mut i = from;
    while i < a.len() {
        match lower_text(&a[i]) {
            Some(s) => match s.as_str() {
                "median" | "mean" | "quartiles" | "grubbs" | "gesd" => method = s,
                "movmedian" | "movmean" => {
                    method = s;
                    let v = a.get(i + 1).ok_or_else(|| Error::msg(format!("\"{}\" needs a window", method)))?;
                    window = Some(v.clone());
                    i += 1;
                }
                "thresholdfactor" => {
                    factor = Some(arg(a, i + 1)?.as_scalar()?);
                    i += 1;
                }
                "maxnumoutliers" => {
                    let v = arg(a, i + 1)?.as_scalar()?;
                    if !(v >= 1.0 && v.fract() == 0.0) {
                        return Err(Error::msg("isoutlier: \"MaxNumOutliers\" must be a positive whole number"));
                    }
                    max_out = Some(v as usize);
                    i += 1;
                }
                "samplepoints" => {
                    points = Some(sample_points(arg(a, i + 1).map_err(|_| Error::msg("SamplePoints needs a vector"))?, "isoutlier")?);
                    i += 1;
                }
                other => return Err(Error::msg(format!("unknown outlier method or option \"{other}\""))),
            },
            None => dim = Some(dim_at(a, i, m)?),
        }
        i += 1;
    }
    let dim = dim.unwrap_or_else(|| crate::nd::default_dim(m));
    let len = m.dims().get(dim).copied().unwrap_or(1);
    if let Some(t) = &points {
        if t.len() != len {
            return Err(Error::msg(format!("isoutlier: there are {} sample points for {len} values along the dimension", t.len())));
        }
    }
    // the window: in points, or in sample-point units
    let (window, span) = match (&window, &points) {
        (Some(v), Some(_)) => (None, Some(span_of(v)?)),
        (Some(v), None) => (Some(window_of(v)?), None),
        _ => (None, None),
    };
    // c: the scale that makes the median absolute deviation estimate a normal standard deviation
    let c = -1.0 / (std::f64::consts::SQRT_2 * erfcinv(1.5));
    let k = factor.unwrap_or(match method.as_str() {
        "quartiles" => 1.5,
        "grubbs" | "gesd" => 0.05,
        _ => 3.0,
    });
    let bounds = |v: &[f64]| -> (f64, f64, f64) {
        let w = not_nan(v);
        match method.as_str() {
            "mean" | "movmean" => {
                let (mu, s) = (mean(&w), std_dev(&w));
                (mu - k * s, mu + k * s, mu)
            }
            "quartiles" => {
                let mut s = w.clone();
                s.sort_by(f64::total_cmp);
                let (q1, q3) = (quantile_sorted(&s, 0.25), quantile_sorted(&s, 0.75));
                (q1 - k * (q3 - q1), q3 + k * (q3 - q1), (q1 + q3) / 2.0)
            }
            _ => {
                let med = median(&w);
                let mad = median(&w.iter().map(|x| (x - med).abs()).collect::<Vec<_>>());
                (med - k * c * mad, med + k * c * mad, med)
            }
        }
    };
    let mut lower = Vec::new();
    let mut upper = Vec::new();
    let mut center = Vec::new();
    let tf = map_lines(m, dim, len, |v| {
        let n = v.len();
        let mut flags = vec![0.0; n];
        if method == "gesd" {
            // Rosner's generalized extreme Studentized deviate test
            let mut left: Vec<usize> = (0..n).filter(|&i| !v[i].is_nan()).collect();
            let r = max_out.unwrap_or(((left.len() as f64) * 0.1).ceil() as usize).min(left.len().saturating_sub(2));
            let lambda = |m: f64| {
                let t = crate::stats::dist_tinv(1.0 - k / (2.0 * m), m - 2.0);
                (m - 1.0) * t / ((m - 2.0 + t * t) * m).sqrt()
            };
            let mut removed = Vec::new();
            let mut steps = Vec::new();
            for _ in 0..=r {
                if left.len() < 3 {
                    break;
                }
                let w: Vec<f64> = left.iter().map(|&i| v[i]).collect();
                let (mu, sd) = (mean(&w), std_dev(&w));
                let (far, g) = left.iter().enumerate().map(|(j, &i)| (j, (v[i] - mu).abs())).fold((0, -1.0), |b, c| if c.1 > b.1 { c } else { b });
                let lam = lambda(w.len() as f64);
                steps.push((if sd > 0.0 { g / sd } else { 0.0 }, lam, mu, sd));
                removed.push(left[far]);
                left.remove(far);
            }
            // the number of outliers: the last step whose statistic passes its critical value
            let nout = (0..steps.len().min(r)).rev().find(|&i| steps[i].0 > steps[i].1).map_or(0, |i| i + 1);
            for &i in &removed[..nout] {
                flags[i] = 1.0;
            }
            let limits = steps.get(nout).map_or((f64::NAN, f64::NAN, f64::NAN), |&(_, lam, mu, sd)| (mu - lam * sd, mu + lam * sd, mu));
            lower.push(limits.0);
            upper.push(limits.1);
            center.push(limits.2);
            return flags;
        }
        if method == "grubbs" {
            let mut left: Vec<usize> = (0..n).filter(|&i| !v[i].is_nan()).collect();
            let mut limits = (f64::NAN, f64::NAN, f64::NAN);
            while left.len() >= 3 {
                let w: Vec<f64> = left.iter().map(|&i| v[i]).collect();
                let nn = w.len() as f64;
                let (mu, s) = (mean(&w), std_dev(&w));
                let (far, g) = left.iter().enumerate().map(|(j, &i)| (j, (v[i] - mu).abs())).fold((0, -1.0), |b, c| if c.1 > b.1 { c } else { b });
                let t = crate::stats::dist_tinv(1.0 - k / (2.0 * nn), nn - 2.0);
                let crit = (nn - 1.0) / nn.sqrt() * (t * t / (nn - 2.0 + t * t)).sqrt();
                limits = (mu - crit * s, mu + crit * s, mu);
                if s == 0.0 || g / s <= crit {
                    break;
                }
                flags[left[far]] = 1.0;
                left.remove(far);
            }
            lower.push(limits.0);
            upper.push(limits.1);
            center.push(limits.2);
            return flags;
        }
        if let (Some(sp), Some(t)) = (span, &points) {
            for i in 0..n {
                let (a, b) = span_range(t, i, sp);
                let (lo, hi, ce) = bounds(&v[a..=b]);
                lower.push(lo);
                upper.push(hi);
                center.push(ce);
                flags[i] = f64::from(v[i] < lo || v[i] > hi);
            }
            return flags;
        }
        match window {
            Some((before, after)) => {
                for i in 0..n {
                    let (lo, hi, ce) = bounds(&v[i.saturating_sub(before)..=(i + after).min(n - 1)]);
                    lower.push(lo);
                    upper.push(hi);
                    center.push(ce);
                    flags[i] = f64::from(v[i] < lo || v[i] > hi);
                }
            }
            None => {
                let (lo, hi, ce) = bounds(v);
                lower.push(lo);
                upper.push(hi);
                center.push(ce);
                for i in 0..n {
                    flags[i] = f64::from(v[i] < lo || v[i] > hi);
                }
            }
        }
        flags
    });
    // the thresholds have one value per line, or one per element for a moving method
    let shape_of = |vals: Vec<f64>| -> Matrix {
        if window.is_some() || span.is_some() {
            let mut out = tf.clone();
            out.data = reorder_lines(&tf.dims(), dim, vals).into();
            out
        } else {
            let mut d = tf.dims();
            if d.len() <= dim {
                d.resize(dim + 1, 1);
            }
            d[dim] = 1;
            Matrix::nd(&d, vals)
        }
    };
    Ok(Outliers {
        lower: shape_of(lower),
        upper: shape_of(upper),
        center: shape_of(center),
        tf,
        dim,
        points,
    })
}

/// Values produced line by line (as map_lines visits them) put back in column-major order.
fn reorder_lines(dims: &[usize], dim: usize, vals: Vec<f64>) -> Vec<f64> {
    let mut dims = dims.to_vec();
    while dims.len() <= dim {
        dims.push(1);
    }
    let n = dims[dim];
    let stride: usize = dims[..dim].iter().product();
    let outer: usize = dims[dim + 1..].iter().product();
    let mut out = vec![0.0; vals.len()];
    let mut it = vals.into_iter();
    for o in 0..outer {
        for i in 0..stride {
            for k in 0..n {
                out[i + stride * (k + n * o)] = it.next().unwrap_or(f64::NAN);
            }
        }
    }
    out
}

fn isoutlier(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let m = mat(&a, 0)?;
    let o = find_outliers(&a, &m, 1)?;
    Ok(vec![boolean(o.tf), num(o.lower), num(o.upper), num(o.center)])
}

fn filloutliers(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let m = mat(&a, 0)?;
    let fill = arg(&a, 1).map_err(|_| Error::msg("filloutliers(A, fillmethod) needs a fill method").hint("e.g. \"linear\", \"center\", \"clip\" or a number"))?;
    let o = find_outliers(&a, &m, 2)?;
    // a threshold value for element e: per line, or per element for a moving method
    let per_element = o.lower.numel() == m.numel();
    let dims = {
        let mut d = m.dims();
        d.resize(d.len().max(o.dim + 1), 1);
        d
    };
    let stride: usize = dims[..o.dim].iter().product();
    let n = dims[o.dim];
    let line_of = |e: usize| -> usize {
        let i = e % stride;
        let outer = e / (stride * n);
        i + stride * outer
    };
    let at = |t: &Matrix, e: usize| if per_element { t.data[e] } else { t.data[line_of(e)] };
    let mut b = m.clone();
    match lower_text(fill).as_deref() {
        Some("center") => {
            for e in 0..m.numel() {
                if o.tf.data[e] != 0.0 {
                    b.data[e] = at(&o.center, e);
                }
            }
        }
        Some("clip") => {
            for e in 0..m.numel() {
                if o.tf.data[e] != 0.0 {
                    b.data[e] = m.data[e].clamp(at(&o.lower, e), at(&o.upper, e));
                }
            }
        }
        Some(meth @ ("previous" | "next" | "nearest" | "linear")) => {
            let mut holes = m.clone();
            for e in 0..m.numel() {
                if o.tf.data[e] != 0.0 {
                    holes.data[e] = f64::NAN;
                }
            }
            let filled = map_lines(&holes, o.dim, n, |v| crate::everyday_numeric::fill_line_at(v, meth, o.points.as_deref()));
            for e in 0..m.numel() {
                if o.tf.data[e] != 0.0 {
                    b.data[e] = filled.data[e];
                }
            }
        }
        Some(other) => return Err(Error::msg(format!("unknown fill method \"{other}\"")).hint("use \"center\", \"clip\", \"previous\", \"next\", \"nearest\", \"linear\" or a number")),
        None => {
            let v = fill.as_scalar()?;
            for e in 0..m.numel() {
                if o.tf.data[e] != 0.0 {
                    b.data[e] = v;
                }
            }
        }
    }
    Ok(vec![num(b), boolean(o.tf), num(o.lower), num(o.upper), num(o.center)])
}

// ---------------------------------------------------------------- histcounts2

fn histcounts2(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let x = mat(&a, 0)?.data;
    let y = mat(&a, 1)?.data;
    if x.len() != y.len() {
        return Err(Error::msg("histcounts2(x, y) needs x and y with the same number of elements"));
    }
    let both: Vec<bool> = x.iter().zip(&y).map(|(p, q)| p.is_finite() && q.is_finite()).collect();
    let xs: Vec<f64> = x.iter().zip(&both).filter(|(_, b)| **b).map(|(v, _)| *v).collect();
    let ys: Vec<f64> = y.iter().zip(&both).filter(|(_, b)| **b).map(|(v, _)| *v).collect();
    let count = |v: &Value| -> Result<usize> {
        let n = v.as_scalar()?;
        if n < 1.0 || n.fract() != 0.0 {
            return Err(Error::msg("the number of bins must be a positive whole number"));
        }
        Ok(n as usize)
    };
    let edges_of = |v: &Value| -> Result<Vec<f64>> {
        let e = v.to_matrix()?.data;
        if e.len() < 2 || !e.windows(2).all(|w| w[1] > w[0]) {
            return Err(Error::msg("bin edges must be increasing").hint("give a bin count, or edges such as 0:0.5:10"));
        }
        Ok(e.to_vec())
    };
    let (ex, ey) = match (a.get(2), a.get(3)) {
        (None, _) => (crate::plot_cmds::bin_edges(&xs, None), crate::plot_cmds::bin_edges(&ys, None)),
        (Some(n), None) => {
            let m = n.to_matrix()?;
            let (nx, ny) = match m.data.as_slice() {
                [k] => (count(&Value::scalar(*k))?, count(&Value::scalar(*k))?),
                [p, q] => (count(&Value::scalar(*p))?, count(&Value::scalar(*q))?),
                _ => return Err(Error::msg("histcounts2(x, y, nbins): nbins is one count or [nx ny]").hint("for edges, give both: histcounts2(x, y, Xedges, Yedges)")),
            };
            (crate::plot_cmds::bin_edges(&xs, Some(nx)), crate::plot_cmds::bin_edges(&ys, Some(ny)))
        }
        (Some(e1), Some(e2)) => (edges_of(e1)?, edges_of(e2)?),
    };
    let bin = |v: f64, e: &[f64]| -> usize {
        let nb = e.len() - 1;
        if !v.is_finite() || v < e[0] || v > e[nb] {
            return 0;
        }
        e.partition_point(|b| *b <= v).min(nb)
    };
    let (nx, ny) = (ex.len() - 1, ey.len() - 1);
    let mut counts = Matrix::zeros(nx, ny);
    let mut bx = Vec::with_capacity(x.len());
    let mut by = Vec::with_capacity(x.len());
    for (&p, &q) in x.iter().zip(&y) {
        let (i, j) = (bin(p, &ex), bin(q, &ey));
        let (i, j) = if i == 0 || j == 0 { (0, 0) } else { (i, j) };
        if i > 0 {
            counts.data[(j - 1) * nx + (i - 1)] += 1.0;
        }
        bx.push(i as f64);
        by.push(j as f64);
    }
    let xm = mat(&a, 0)?;
    let reshape = |v: Vec<f64>| {
        let mut r = xm.clone();
        r.data = v.into();
        r
    };
    Ok(vec![num(counts), num(Matrix::row_vec(ex)), num(Matrix::row_vec(ey)), num(reshape(bx)), num(reshape(by))])
}

// ---------------------------------------------------------------- kmeans

fn kmeans(it: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let xm = mat(&a, 0)?;
    let k = arg(&a, 1)?.as_scalar()?;
    if k < 1.0 || k.fract() != 0.0 {
        return Err(Error::msg("kmeans(X, k): k must be a positive whole number"));
    }
    let k = k as usize;
    let opts = options(&a, 2, &["Distance", "Start", "Replicates", "MaxIter", "EmptyAction", "Display", "Options", "OnlinePhase"])?;
    // rows with NaN take no part (their idx is NaN)
    let all = rows_of(&xm);
    let keep: Vec<usize> = (0..all.len()).filter(|&i| all[i].iter().all(|v| !v.is_nan())).collect();
    let x: Vec<Vec<f64>> = keep.iter().map(|&i| all[i].clone()).collect();
    let n = x.len();
    let p = xm.cols;
    if k > n {
        return Err(Error::msg(format!("kmeans: {k} clusters need at least {k} rows without NaN")));
    }
    let cityblock = match find_opt(&opts, "distance").and_then(lower_text).as_deref() {
        None | Some("sqeuclidean") => false,
        Some("cityblock") => true,
        Some(d) => return Err(Error::msg(format!("kmeans: the distance \"{d}\" is not supported")).hint("use \"sqeuclidean\" or \"cityblock\"")),
    };
    let dist = |u: &[f64], v: &[f64]| -> f64 {
        if cityblock {
            u.iter().zip(v).map(|(a, b)| (a - b).abs()).sum()
        } else {
            u.iter().zip(v).map(|(a, b)| (a - b) * (a - b)).sum()
        }
    };
    let replicates = find_opt(&opts, "replicates").map_or(Ok(1.0), |v| v.as_scalar())?.max(1.0) as usize;
    let max_iter = find_opt(&opts, "maxiter").map_or(Ok(100.0), |v| v.as_scalar())?.max(1.0) as usize;
    let start = find_opt(&opts, "start");
    let given: Option<Vec<Vec<f64>>> = match start {
        Some(v) if v.text().is_none() => {
            let c = v.to_matrix()?;
            if c.rows != k || c.cols != p {
                return Err(Error::msg(format!("kmeans: \"Start\" needs a {k}×{p} matrix of starting centroids")));
            }
            Some(rows_of(&c))
        }
        _ => None,
    };
    let sample = matches!(start.and_then(lower_text).as_deref(), Some("sample"));
    if let Some(s) = start.and_then(lower_text) {
        if s != "plus" && s != "sample" {
            return Err(Error::msg(format!("kmeans: the start \"{s}\" is not supported")).hint("use \"plus\", \"sample\" or a matrix"));
        }
    }
    let pick = |it: &mut Interpreter, w: &[f64]| -> usize {
        let total: f64 = w.iter().sum();
        let mut r = uniform(it) * total;
        for (i, &wi) in w.iter().enumerate() {
            r -= wi;
            if r < 0.0 {
                return i;
            }
        }
        w.iter().rposition(|&v| v > 0.0).unwrap_or(0)
    };
    let mut best: Option<(f64, Vec<usize>, Vec<Vec<f64>>)> = None;
    for _ in 0..replicates {
        let mut c: Vec<Vec<f64>> = match &given {
            Some(g) => g.clone(),
            None if sample => {
                let mut idx: Vec<usize> = (0..n).collect();
                for i in 0..k {
                    let j = i + (uniform(it) * (n - i) as f64) as usize;
                    idx.swap(i, j.min(n - 1));
                }
                idx[..k].iter().map(|&i| x[i].clone()).collect()
            }
            None => {
                // k-means++: each next centre drawn with probability ∝ distance² to the nearest one
                let first = ((uniform(it) * n as f64) as usize).min(n - 1);
                let mut c = vec![x[first].clone()];
                let mut d: Vec<f64> = x.iter().map(|r| dist(r, &c[0])).collect();
                while c.len() < k {
                    let i = pick(it, &d);
                    c.push(x[i].clone());
                    for (j, r) in x.iter().enumerate() {
                        d[j] = d[j].min(dist(r, &c[c.len() - 1]));
                    }
                }
                c
            }
        };
        let mut idx = vec![usize::MAX; n];
        for _ in 0..max_iter {
            let mut changed = false;
            for (i, r) in x.iter().enumerate() {
                let j = (0..k).min_by(|&a, &b| dist(r, &c[a]).total_cmp(&dist(r, &c[b]))).unwrap_or(0);
                if idx[i] != j {
                    idx[i] = j;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
            for (j, cj) in c.iter_mut().enumerate() {
                let members: Vec<&Vec<f64>> = x.iter().zip(&idx).filter(|(_, &g)| g == j).map(|(r, _)| r).collect();
                if members.is_empty() {
                    continue;
                }
                for col in 0..p {
                    let v: Vec<f64> = members.iter().map(|r| r[col]).collect();
                    cj[col] = if cityblock { median(&v) } else { mean(&v) };
                }
            }
            // an empty cluster takes the row farthest from its centroid
            for j in 0..k {
                if !idx.contains(&j) {
                    let far = (0..n).max_by(|&a, &b| dist(&x[a], &c[idx[a]]).total_cmp(&dist(&x[b], &c[idx[b]]))).unwrap_or(0);
                    c[j] = x[far].clone();
                    idx[far] = j;
                }
            }
        }
        let total: f64 = x.iter().zip(&idx).map(|(r, &j)| dist(r, &c[j])).sum();
        if best.as_ref().is_none_or(|b| total < b.0) {
            best = Some((total, idx, c));
        }
    }
    let (_, idx, c) = best.unwrap_or_default();
    let mut idx_all = vec![f64::NAN; all.len()];
    for (j, &i) in keep.iter().enumerate() {
        idx_all[i] = (idx[j] + 1) as f64;
    }
    let mut sumd = vec![0.0; k];
    for (r, &j) in x.iter().zip(&idx) {
        sumd[j] += dist(r, &c[j]);
    }
    let mut d = Matrix::zeros(all.len(), k);
    for (i, r) in all.iter().enumerate() {
        for (j, cj) in c.iter().enumerate() {
            d.set(i, j, dist(r, cj));
        }
    }
    Ok(vec![num(Matrix::col_vec(idx_all)), num(Matrix::from_rows(&c)), num(Matrix::col_vec(sumd)), num(d)])
}

// ---------------------------------------------------------------- pca

fn pca(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let xm = mat(&a, 0)?;
    let opts = options(&a, 1, &["NumComponents", "Centered", "Economy", "Algorithm", "Rows"])?;
    let centered = find_opt(&opts, "centered").is_none_or(Value::is_true);
    let economy = find_opt(&opts, "economy").is_none_or(Value::is_true);
    let rows: Vec<Vec<f64>> = rows_of(&xm).into_iter().filter(|r| r.iter().all(|v| !v.is_nan())).collect();
    let (n, p) = (rows.len(), xm.cols);
    if n == 0 || p == 0 {
        return Err(Error::msg("pca needs a matrix with at least one row without NaN"));
    }
    let mu: Vec<f64> = (0..p).map(|j| if centered { rows.iter().map(|r| r[j]).sum::<f64>() / n as f64 } else { 0.0 }).collect();
    let xc = Matrix::from_rows(&rows.iter().map(|r| r.iter().zip(&mu).map(|(v, m)| v - m).collect()).collect::<Vec<Vec<f64>>>());
    let (_, s, v) = xc.svd()?;
    let dof = if centered { n.saturating_sub(1) } else { n }.max(1);
    // components with a variance (the rank of the centred data)
    let tol = s.first().copied().unwrap_or(0.0) * (n.max(p) as f64) * f64::EPSILON;
    let rank = s.iter().filter(|&&x| x > tol).count();
    let mut ncomp = if economy { rank.min(dof).max(1).min(p) } else { p };
    if let Some(k) = find_opt(&opts, "numcomponents") {
        let k = k.as_scalar()?;
        if k < 1.0 || k.fract() != 0.0 || k as usize > p {
            return Err(Error::msg(format!("\"NumComponents\" must be a whole number from 1 to {p}")));
        }
        ncomp = k as usize;
    }
    let mut coeff = Matrix::zeros(p, ncomp);
    for j in 0..ncomp {
        let col: Vec<f64> = (0..p).map(|i| if j < v.cols { v.get(i, j) } else { 0.0 }).collect();
        // the largest entry (in absolute value) of each component is positive
        let big = col.iter().copied().fold(0.0_f64, |b, x| if x.abs() > b.abs() { x } else { b });
        let sign = if big < 0.0 { -1.0 } else { 1.0 };
        for (i, c) in col.iter().enumerate() {
            coeff.set(i, j, sign * c);
        }
    }
    let score = xc.matmul(&coeff)?;
    let all_latent: Vec<f64> = (0..p.min(n)).map(|j| s.get(j).copied().unwrap_or(0.0).powi(2) / dof as f64).collect();
    let latent_len = if economy { ncomp.max(rank.min(dof)) } else { p };
    let latent: Vec<f64> = (0..latent_len).map(|j| all_latent.get(j).copied().unwrap_or(0.0)).collect();
    // Hotelling's T² over all the components with a variance
    let full = xc.matmul(&{
        let mut c = Matrix::zeros(p, rank);
        for j in 0..rank {
            for i in 0..p {
                c.set(i, j, v.get(i, j));
            }
        }
        c
    })?;
    let t2: Vec<f64> = (0..n).map(|i| (0..rank).map(|j| full.get(i, j).powi(2) / all_latent[j]).sum()).collect();
    let total: f64 = all_latent.iter().sum();
    let explained: Vec<f64> = latent.iter().map(|l| 100.0 * l / total).collect();
    Ok(vec![
        num(coeff),
        num(score),
        num(Matrix::col_vec(latent)),
        num(Matrix::col_vec(t2)),
        num(Matrix::col_vec(explained)),
        num(Matrix::row_vec(mu)),
    ])
}

// ---------------------------------------------------------------- mvnpdf

fn mvnpdf(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let xm = mat(&a, 0)?;
    let x = xm;
    let d = x.cols;
    let mu = match a.get(1) {
        Some(v) if !v.to_matrix()?.is_empty() => v.to_matrix()?,
        _ => Matrix::zeros(1, d),
    };
    if mu.cols != d || (mu.rows != 1 && mu.rows != x.rows) {
        return Err(Error::msg(format!("mvnpdf: mu must be a 1×{d} row (or one row per point)")));
    }
    let sigma = match a.get(2) {
        None => Matrix::eye(d, d),
        Some(v) => {
            let s = v.to_matrix()?;
            if s.rows == 1 && s.cols == d && d > 1 {
                let mut m = Matrix::zeros(d, d);
                for (i, &x) in s.data.iter().enumerate().take(d) {
                    m.set(i, i, x);
                }
                m
            } else {
                s
            }
        }
    };
    if sigma.rows != d || sigma.cols != d {
        return Err(Error::msg(format!("mvnpdf: Sigma must be {d}×{d}")));
    }
    let r = sigma.chol().map_err(|_| Error::msg("mvnpdf: Sigma must be symmetric and positive definite"))?;
    let logdet: f64 = (0..d).map(|i| r.get(i, i).ln()).sum::<f64>() * 2.0;
    let rt = r.transpose();
    let mut out = Vec::with_capacity(x.rows);
    for i in 0..x.rows {
        let m = if mu.rows == 1 { 0 } else { i };
        let diff: Vec<f64> = (0..d).map(|j| x.get(i, j) - mu.get(m, j)).collect();
        // solve R' z = diff (forward substitution); the quadratic form is |z|²
        let mut z = vec![0.0; d];
        for row in 0..d {
            let s: f64 = (0..row).map(|c| rt.get(row, c) * z[c]).sum();
            z[row] = (diff[row] - s) / rt.get(row, row);
        }
        let q: f64 = z.iter().map(|v| v * v).sum();
        out.push((-0.5 * (q + logdet + d as f64 * (2.0 * std::f64::consts::PI).ln())).exp());
    }
    Ok(vec![num(Matrix::col_vec(out))])
}

// ---------------------------------------------------------------- griddata

/// griddata(x, y, z, v, xq, yq, zq[, method]) on a 3-D Delaunay triangulation.
fn griddata3(a: &[Value]) -> Result<Vec<Value>> {
    let c: Vec<Matrix> = (0..7).map(|i| mat(a, i)).collect::<Result<_>>()?;
    let n = c[0].numel();
    if (1..4).any(|i| c[i].numel() != n) {
        return Err(Error::msg("griddata(x, y, z, v, xq, yq, zq) needs x, y, z and v with the same number of elements"));
    }
    let (xq, yq, zq) = (&c[4], &c[5], &c[6]);
    if xq.numel() != yq.numel() || xq.numel() != zq.numel() {
        return Err(Error::msg("griddata: xq, yq and zq must have the same size").hint("make them with ndgrid or meshgrid"));
    }
    let method = match a.get(7) {
        None => "linear".to_string(),
        Some(m) => lower_text(m).ok_or_else(|| Error::msg("griddata: the method is text"))?,
    };
    if !matches!(method.as_str(), "linear" | "natural" | "nearest") {
        return Err(Error::msg(format!("griddata: the method \"{method}\" works in two dimensions only so far")).hint("use \"linear\", \"natural\" or \"nearest\" for 3-D points"));
    }
    let (p, pv) = crate::scattered3::unique_points3(&c[0].data, &c[1].data, &c[2].data, &c[3].data);
    let it = crate::scattered3::Interp3::new(p);
    if !it.has_tets() && method != "nearest" {
        return Err(Error::msg("griddata: the points must not all lie in one plane (or there are fewer than four)"));
    }
    let q: Vec<[f64; 3]> = (0..xq.numel()).map(|i| [xq.data[i], yq.data[i], zq.data[i]]).collect();
    let mut out = xq.clone();
    out.data = it.eval(&pv, &method, "none", &q).into();
    Ok(vec![num(out)])
}

fn griddata(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    if a.len() >= 7 && a[6].text().is_none() {
        return griddata3(&a);
    }
    let x = mat(&a, 0)?.data;
    let y = mat(&a, 1)?.data;
    let v = mat(&a, 2)?.data;
    if x.len() != y.len() || x.len() != v.len() {
        return Err(Error::msg("griddata(x, y, v, xq, yq) needs x, y and v with the same number of elements"));
    }
    let xq = mat(&a, 3)?;
    let yq = mat(&a, 4)?;
    let (xq, yq) = if xq.numel() == yq.numel() {
        (xq, yq)
    } else if xq.rows == 1 && yq.cols == 1 {
        // a row of x and a column of y make a grid, as meshgrid does
        let (nx, ny) = (xq.numel(), yq.numel());
        let gx = Matrix::new(ny, nx, (0..nx * ny).map(|e| xq.data[e / ny]).collect());
        let gy = Matrix::new(ny, nx, (0..nx * ny).map(|e| yq.data[e % ny]).collect());
        (gx, gy)
    } else {
        return Err(Error::msg("griddata: xq and yq must have the same size (or be a row and a column)"));
    };
    let method = match a.get(5) {
        None => "linear".to_string(),
        Some(m) => lower_text(m).ok_or_else(|| Error::msg("griddata: the method is text"))?,
    };
    // repeated points are merged, their values averaged
    let (px, py, pv) = crate::scattered::unique_points(&x, &y, &v);
    let mut out = xq.clone();
    match method.as_str() {
        "linear" | "natural" | "cubic" | "nearest" => {
            // NaN outside the convex hull, as MATLAB's griddata
            let tri = crate::scattered::Tri2::new(px, py);
            out.data = crate::scattered::interpolate(&tri, &pv, None, &method, "none", &xq.data, &yq.data).into();
        }
        "v4" => {
            // Sandwell's biharmonic spline: Green's function r² (ln r − 1)
            let g = |r: f64| if r == 0.0 { 0.0 } else { r * r * (r.ln() - 1.0) };
            let n = px.len();
            let mut gm = Matrix::zeros(n, n);
            for i in 0..n {
                for j in 0..n {
                    gm.set(i, j, g(((px[i] - px[j]).powi(2) + (py[i] - py[j]).powi(2)).sqrt()));
                }
            }
            let w = gm.solve(&Matrix::col_vec(pv.clone()))?;
            for e in 0..xq.numel() {
                let (qx, qy) = (xq.data[e], yq.data[e]);
                out.data[e] = (0..n).map(|i| w.data[i] * g(((qx - px[i]).powi(2) + (qy - py[i]).powi(2)).sqrt())).sum();
            }
        }
        m => return Err(Error::msg(format!("unknown griddata method \"{m}\"")).hint("use \"linear\", \"natural\", \"cubic\", \"nearest\" or \"v4\"")),
    }
    Ok(vec![num(out)])
}

// ---------------------------------------------------------------- multcompare

/// Gauss–Legendre nodes and weights on [-1, 1], 16 points.
const GL16: [(f64, f64); 8] = [
    (0.095_012_509_837_637_44, 0.189_450_610_455_068_5),
    (0.281_603_550_779_258_9, 0.182_603_415_044_923_6),
    (0.458_016_777_657_227_4, 0.169_156_519_395_002_5),
    (0.617_876_244_402_643_7, 0.149_595_988_816_576_7),
    (0.755_404_408_355_003, 0.124_628_971_255_533_9),
    (0.865_631_202_387_831_7, 0.095_158_511_682_492_78),
    (0.944_575_023_073_232_6, 0.062_253_523_938_647_89),
    (0.989_400_934_991_649_9, 0.027_152_459_411_754_09),
];

/// ∫ f over [a, b] in `panels` pieces of 16-point Gauss–Legendre.
fn integrate(f: &dyn Fn(f64) -> f64, a: f64, b: f64, panels: usize) -> f64 {
    let h = (b - a) / panels as f64;
    let mut sum = 0.0;
    for k in 0..panels {
        let mid = a + h * (k as f64 + 0.5);
        for &(x, w) in &GL16 {
            sum += w * (f(mid + 0.5 * h * x) + f(mid - 0.5 * h * x));
        }
    }
    sum * h / 2.0
}

/// P(range of k standard normals < w).
fn range_cdf_normal(w: f64, k: f64) -> f64 {
    if w <= 0.0 {
        return 0.0;
    }
    let phi = |z: f64| (-z * z / 2.0).exp() / (2.0 * std::f64::consts::PI).sqrt();
    let f = |z: f64| phi(z) * (normcdf(z) - normcdf(z - w)).max(0.0).powf(k - 1.0);
    (k * integrate(&f, -9.0, 9.0 + w, 24)).min(1.0)
}

/// The studentized range distribution: P(Q < q) for k groups and df degrees of freedom.
fn stdr_cdf(q: f64, k: f64, df: f64) -> f64 {
    if q <= 0.0 {
        return 0.0;
    }
    if !df.is_finite() || df > 1e5 {
        return range_cdf_normal(q, k);
    }
    // s = sqrt(chi²/df) has density c s^(df−1) exp(−df s²/2)
    let logc = (df / 2.0) * df.ln() - gammaln(df / 2.0) - (df / 2.0 - 1.0) * 2f64.ln();
    let dens = |s: f64| if s <= 0.0 { 0.0 } else { (logc + (df - 1.0) * s.ln() - df * s * s / 2.0).exp() };
    let spread = 12.0 / df.sqrt();
    let (lo, hi) = ((1.0 - spread).max(0.0), 1.0 + spread.max(0.5) * 1.5);
    integrate(&|s| dens(s) * range_cdf_normal(q * s, k), lo, hi, 32).min(1.0)
}

/// The q with stdr_cdf(q) = p.
fn stdr_inv(p: f64, k: f64, df: f64) -> f64 {
    let (mut lo, mut hi) = (0.0, 1.0);
    while stdr_cdf(hi, k, df) < p {
        hi *= 2.0;
        if hi > 1e6 {
            return f64::INFINITY;
        }
    }
    for _ in 0..80 {
        let mid = 0.5 * (lo + hi);
        if stdr_cdf(mid, k, df) < p {
            lo = mid;
        } else {
            hi = mid;
        }
        if hi - lo < 1e-13 * hi {
            break;
        }
    }
    0.5 * (lo + hi)
}

fn multcompare(_: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    let Value::Struct(st) = arg(&a, 0)? else {
        return Err(Error::msg("multcompare(stats) needs the stats struct of anova1 or kruskalwallis").hint("[p, tbl, stats] = anova1(y, group, \"off\"); c = multcompare(stats)"));
    };
    let field = |name: &str| st.get(0, name).cloned().ok_or_else(|| Error::msg(format!("multcompare: stats has no field \"{name}\"")));
    let source = field("source")?.text().unwrap_or("").to_string();
    let opts = options(&a, 1, &["Alpha", "CriticalValueType", "Display", "Ctype", "Dimension", "Estimate"])?;
    // group estimates, their covariance, the degrees of freedom and the group names
    let diag = |v: Vec<f64>| {
        let k = v.len();
        let mut m = Matrix::zeros(k, k);
        for (i, x) in v.into_iter().enumerate() {
            m.set(i, i, x);
        }
        m
    };
    let (means, cov, df, gnames) = match source.as_str() {
        "anova1" => {
            let ns = field("n")?.to_matrix()?.data;
            let s = field("s")?.as_scalar()?;
            (field("means")?.to_matrix()?.data.into_vec(), diag(ns.iter().map(|n| s * s / n).collect()), field("df")?.as_scalar()?, field("gnames")?)
        }
        "kruskalwallis" => {
            // mean ranks, with the variance of the ranks (corrected for ties) and normal quantiles
            let ns = field("n")?.to_matrix()?.data;
            let sumt = st.get(0, "sumt").map_or(Ok(0.0), |v| v.as_scalar())?;
            let nn: f64 = ns.iter().sum();
            let mse = nn * (nn + 1.0) / 12.0 - sumt / (12.0 * (nn - 1.0));
            (field("meanranks")?.to_matrix()?.data.into_vec(), diag(ns.iter().map(|n| mse / n).collect()), f64::INFINITY, field("gnames")?)
        }
        "anovan" => {
            let dims: Vec<usize> = match find_opt(&opts, "dimension") {
                Some(v) => v.to_matrix()?.data.iter().map(|&d| d as usize).collect(),
                None => vec![1],
            };
            let (m, c, g) = marginal_means(&field, &dims)?;
            (m, c, field("dfe")?.as_scalar()?, g)
        }
        _ => return Err(Error::msg(format!("multcompare: stats from \"{source}\" is not supported yet")).hint("use the stats of anova1, kruskalwallis or anovan")),
    };
    let alpha = find_opt(&opts, "alpha").map_or(Ok(0.05), |v| v.as_scalar())?;
    if !(alpha > 0.0 && alpha < 1.0) {
        return Err(Error::msg("multcompare: \"Alpha\" must be between 0 and 1"));
    }
    let ctype = find_opt(&opts, "criticalvaluetype").or_else(|| find_opt(&opts, "ctype")).and_then(lower_text).unwrap_or_else(|| "tukey-kramer".into());
    let k = means.len();
    let npairs = (k * (k - 1) / 2) as f64;
    let tcdf = |t: f64, df: f64| if df.is_finite() { crate::stats::dist_tcdf(t, df) } else { 0.5 * erfc(-t / std::f64::consts::SQRT_2) };
    let tinv = |p: f64, df: f64| if df.is_finite() { crate::stats::dist_tinv(p, df) } else { -std::f64::consts::SQRT_2 * erfcinv(2.0 * p) };
    let crit = match ctype.as_str() {
        "tukey-kramer" | "hsd" => stdr_inv(1.0 - alpha, k as f64, df) / std::f64::consts::SQRT_2,
        "bonferroni" => tinv(1.0 - alpha / (2.0 * npairs), df),
        "dunn-sidak" => tinv(1.0 - (1.0 - (1.0 - alpha).powf(1.0 / npairs)) / 2.0, df),
        "lsd" => tinv(1.0 - alpha / 2.0, df),
        "scheffe" => ((k as f64 - 1.0) * crate::stats::dist_finv(1.0 - alpha, k as f64 - 1.0, df)).sqrt(),
        other => return Err(Error::msg(format!("unknown CriticalValueType \"{other}\"")).hint("use \"tukey-kramer\", \"bonferroni\", \"dunn-sidak\", \"scheffe\" or \"lsd\"")),
    };
    let mut rows = Vec::new();
    for i in 0..k {
        for j in i + 1..k {
            let d = means[i] - means[j];
            let se = (cov.get(i, i) + cov.get(j, j) - 2.0 * cov.get(i, j)).sqrt();
            let t = (d / se).abs();
            let p_two = 2.0 * (1.0 - tcdf(t, df));
            let p = match ctype.as_str() {
                "tukey-kramer" | "hsd" => 1.0 - stdr_cdf(std::f64::consts::SQRT_2 * t, k as f64, df),
                "bonferroni" => (p_two * npairs).min(1.0),
                "dunn-sidak" => 1.0 - (1.0 - p_two).powf(npairs),
                "lsd" => p_two,
                _ => crate::stats::dist_f_upper(t * t / (k as f64 - 1.0), k as f64 - 1.0, df),
            };
            rows.push(vec![(i + 1) as f64, (j + 1) as f64, d - crit * se, d, d + crit * se, p.clamp(0.0, 1.0)]);
        }
    }
    let c = if rows.is_empty() { Matrix::zeros(0, 6) } else { Matrix::from_rows(&rows) };
    let mut out = vec![num(c)];
    if nargout > 1 {
        let m: Vec<Vec<f64>> = means.iter().enumerate().map(|(i, mu)| vec![*mu, cov.get(i, i).sqrt()]).collect();
        out.push(num(Matrix::from_rows(&m)));
        out.push(num(Matrix::empty()));
        out.push(gnames);
    }
    Ok(out)
}

/// Population marginal means of anovan's grouping factors `dims` (1-based): the fitted model
/// with equal weight on the levels of the other factors (their effect-coded columns average
/// to zero) and continuous factors at their means; with their covariance and the group names.
fn marginal_means(field: &dyn Fn(&str) -> Result<Value>, dims: &[usize]) -> Result<(Vec<f64>, Matrix, Value)> {
    let coeffs = field("coeffs").map_err(|_| Error::msg("multcompare: these anovan stats have no coefficients").hint("get them from [p, tbl, stats] = anovan(...)"))?.to_matrix()?.data;
    let cov = field("coeffcov")?.to_matrix()?;
    let terms = field("terms")?.to_matrix()?;
    let nlevels: Vec<usize> = field("nlevels")?.to_matrix()?.data.iter().map(|&v| v as usize).collect();
    let continuous: Vec<bool> = field("continuous")?.to_matrix()?.data.iter().map(|&v| v != 0.0).collect();
    let vmeans = field("vmeans")?.to_matrix()?.data;
    let varnames: Vec<String> = match field("varnames")? {
        Value::Cell(c) => c.data.iter().map(|v| v.text().unwrap_or("").to_string()).collect(),
        _ => vec![],
    };
    let Value::Cell(grp) = field("grpnames")? else { return Err(Error::msg("multcompare: anovan stats without grpnames")) };
    let nf = nlevels.len();
    if dims.is_empty() || dims.iter().any(|&d| d < 1 || d > nf) {
        return Err(Error::msg(format!("multcompare: \"Dimension\" must list grouping factors from 1 to {nf}")));
    }
    if dims.iter().any(|&d| continuous[d - 1]) {
        return Err(Error::msg("multcompare: \"Dimension\" cannot name a continuous factor"));
    }
    let level_names = |f: usize| -> Vec<String> {
        match &grp.data[f] {
            Value::Cell(c) => c.data.iter().map(|v| v.text().unwrap_or("").to_string()).collect(),
            _ => vec![],
        }
    };
    // the groups: every combination of levels, the first factor varying fastest
    let count: usize = dims.iter().map(|&d| nlevels[d - 1]).product();
    let p = coeffs.len();
    let mut ls: Vec<Vec<f64>> = Vec::with_capacity(count);
    let mut names = Vec::with_capacity(count);
    for g in 0..count {
        let mut level = vec![usize::MAX; nf];
        let mut rest = g;
        for &d in dims {
            level[d - 1] = rest % nlevels[d - 1];
            rest /= nlevels[d - 1];
        }
        names.push(dims.iter().map(|&d| format!("{}={}", varnames.get(d - 1).cloned().unwrap_or_default(), level_names(d - 1).get(level[d - 1]).cloned().unwrap_or_default())).collect::<Vec<_>>().join(","));
        // the row of the design for this group, term by term as anovan built it
        let mut l = vec![1.0];
        for t in 0..terms.rows {
            let mut cols = vec![1.0];
            for j in 0..nf {
                if terms.get(t, j) == 0.0 {
                    continue;
                }
                let vals: Vec<f64> = if continuous[j] {
                    vec![vmeans[j]]
                } else if level[j] == usize::MAX {
                    // averaged over this factor's levels: effect columns sum to zero
                    vec![0.0; nlevels[j].saturating_sub(1)]
                } else {
                    let nl = nlevels[j];
                    (0..nl.saturating_sub(1)).map(|k| if level[j] == k { 1.0 } else if level[j] == nl - 1 { -1.0 } else { 0.0 }).collect()
                };
                cols = cols.iter().flat_map(|c| vals.iter().map(move |v| c * v)).collect();
            }
            l.extend(cols);
        }
        if l.len() != p {
            return Err(Error::msg("multcompare: the anovan stats do not fit together (coefficients and terms)"));
        }
        ls.push(l);
    }
    let means: Vec<f64> = ls.iter().map(|l| l.iter().zip(&coeffs).map(|(a, b)| a * b).sum()).collect();
    let mut c = Matrix::zeros(count, count);
    for (i, li) in ls.iter().enumerate() {
        for (j, lj) in ls.iter().enumerate() {
            let mut v = 0.0;
            for (a, la) in li.iter().enumerate() {
                for (b, lb) in lj.iter().enumerate() {
                    v += la * cov.get(a, b) * lb;
                }
            }
            c.set(i, j, v);
        }
    }
    let gn = crate::containers::cell_val(crate::containers::CellArray::new(count, 1, names.into_iter().map(Value::Char).collect()));
    Ok((means, c, gn))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn studentized_range_matches_tables() {
        // q(0.95; k = 3, df = 10) = 3.877, q(0.95; 4, 20) = 3.958, q(0.95; 2, ∞) = 2.772
        assert!((stdr_inv(0.95, 3.0, 10.0) - 3.877).abs() < 1e-3);
        assert!((stdr_inv(0.95, 4.0, 20.0) - 3.958).abs() < 1e-3);
        assert!((stdr_inv(0.95, 2.0, f64::INFINITY) - 2.772).abs() < 1e-3);
        // with two groups Q/√2 is |t|: the same p-value as a two-sided t test
        let t: f64 = 2.5;
        let p = 1.0 - stdr_cdf(std::f64::consts::SQRT_2 * t, 2.0, 7.0);
        assert!((p - 2.0 * (1.0 - crate::stats::dist_tcdf(t, 7.0))).abs() < 1e-9, "{p}");
    }
}

