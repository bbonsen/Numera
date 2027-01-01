// Function examples for the help's function pages: creating & shaping arrays, complex numbers, elementary math, statistics & reductions, statistics & regression, peaks & smoothing, clusters, scattered data, spread & missing data, special functions, linear algebra, special matrices.
//
// Each example, <pre class="ex" data-fn="…">, shows under "Example" on that function's page; write
// data-fig="fn-…" instead when the example draws a figure, and it gets the picture too. An
// optional <pre class="out"> right after the example shows what it prints. Code is HTML in a
// template literal: write &lt; &gt; &amp; and \` \$ for < > & ` $. After a change, run
//   node scripts/help-figures.mjs
// which runs every example (each must work) and draws the pictures into ui/help/.
(window.NUMERA_FN_EXAMPLES ||= []).push(`
<pre class="ex" data-fn="zeros">A = zeros(2, 3)</pre>
<pre class="out">A =

   0   0   0
   0   0   0</pre>
<pre class="ex" data-fn="ones">w = ones(1, 4) / 4</pre>
<pre class="out">w =

   0.2500   0.2500   0.2500   0.2500</pre>
<pre class="ex" data-fn="eye">I = eye(3)</pre>
<pre class="out">I =

   1   0   0
   0   1   0
   0   0   1</pre>
<pre class="ex" data-fn="rand">rng(1);
u = rand(1, 3);
all(u &gt; 0 &amp; u &lt; 1)</pre>
<pre class="out">ans = 1</pre>
<pre class="ex" data-fn="randn">rng(2);
x = randn(10000, 1);
[mean(x) std(x)]</pre>
<pre class="out">ans =

   0.0004   0.9971</pre>
<pre class="ex" data-fn="rng">rng(42); a = rand(1, 2);
rng(42); b = rand(1, 2);
isequal(a, b)</pre>
<pre class="out">ans = 1</pre>
<pre class="ex" data-fn="linspace">t = linspace(0, 1, 5)</pre>
<pre class="out">t =

        0   0.2500   0.5000   0.7500        1</pre>
<pre class="ex" data-fn="meshgrid">[X, Y] = meshgrid(1:3, 10:10:20)</pre>
<pre class="out">X =

   1   2   3
   1   2   3

Y =

   10   10   10
   20   20   20</pre>
<pre class="ex" data-fn="ndgrid">[A, B] = ndgrid(1:2, 1:3)</pre>
<pre class="out">A =

   1   1   1
   2   2   2

B =

   1   2   3
   1   2   3</pre>
<pre class="ex" data-fn="repmat">repmat([1 2], 2, 2)</pre>
<pre class="out">ans =

   1   2   1   2
   1   2   1   2</pre>
<pre class="ex" data-fn="diag">D = diag([1 2 3])
d = diag(magic(3))'</pre>
<pre class="out">D =

   1   0   0
   0   2   0
   0   0   3

d =

   8   5   2</pre>
<pre class="ex" data-fn="reshape">reshape(1:6, 2, 3)</pre>
<pre class="out">ans =

   1   3   5
   2   4   6</pre>
<pre class="ex" data-fn="horzcat">horzcat([1; 2], [3; 4], [5; 6])</pre>
<pre class="out">ans =

   1   3   5
   2   4   6</pre>
<pre class="ex" data-fn="transpose">transpose([1 2 3])</pre>
<pre class="out">ans =

   1
   2
   3</pre>
<pre class="ex" data-fn="size">A = zeros(3, 5);
[r, c] = size(A)</pre>
<pre class="out">r = 3
c = 5</pre>
<pre class="ex" data-fn="length">length(zeros(3, 7))</pre>
<pre class="out">ans = 7</pre>
<pre class="ex" data-fn="numel">numel(ones(4, 5))</pre>
<pre class="out">ans = 20</pre>
<pre class="ex" data-fn="isempty">isempty([])
isempty(find([1 2 3] &gt; 5))</pre>
<pre class="out">ans = 1
ans = 1</pre>
<pre class="ex" data-fn="find">x = [3 0 7 0 1];
k = find(x)
first = find(x &gt; 2, 1)</pre>
<pre class="out">k =

   1   3   5

first = 1</pre>
<pre class="ex" data-fn="sort">[s, k] = sort([3 1 2], "descend")</pre>
<pre class="out">s =

   3   2   1

k =

   1   3   2</pre>
<pre class="ex" data-fn="i">z = 3 + 4i;
abs(z)</pre>
<pre class="out">ans = 5</pre>
<pre class="ex" data-fn="j">z = 1 - 2j</pre>
<pre class="out">z = 1 - 2i</pre>
<pre class="ex" data-fn="complex">z = complex(1, 0)
isreal(z)</pre>
<pre class="out">z = 1
ans = 1</pre>
<pre class="ex" data-fn="real">real([1+2i, 3-4i])</pre>
<pre class="out">ans =

   1   3</pre>
<pre class="ex" data-fn="imag">imag([1+2i, 3-4i])</pre>
<pre class="out">ans =

    2   -4</pre>
<pre class="ex" data-fn="conj">conj(2 + 3i)</pre>
<pre class="out">ans = 2 - 3i</pre>
<pre class="ex" data-fn="angle">angle([1i, -1, 1+1i])</pre>
<pre class="out">ans =

   1.5708   3.1416   0.7854</pre>
<pre class="ex" data-fn="isreal">isreal(5)
isreal(sqrt(-1))</pre>
<pre class="out">ans = 1
ans = 0</pre>
<pre class="ex" data-fn="iscomplex">iscomplex(sqrt(-4))</pre>
<pre class="out">ans = 1</pre>
<pre class="ex" data-fn="abs">abs([-2 3 -0.5])</pre>
<pre class="out">ans =

        2        3   0.5000</pre>
<pre class="ex" data-fn="sign">sign([-3 0 2])</pre>
<pre class="out">ans =

   -1    0    1</pre>
<pre class="ex" data-fn="sqrt">sqrt([4 2 -1])</pre>
<pre class="out">ans =

        2 + 0i   1.4142 + 0i        0 + 1i</pre>
<pre class="ex" data-fn="exp">exp([0 1])</pre>
<pre class="out">ans =

        1   2.7183</pre>
<pre class="ex" data-fn="log">log([1 exp(2)])</pre>
<pre class="out">ans =

   0   2</pre>
<pre class="ex" data-fn="log10">log10([1 10 1000])</pre>
<pre class="out">ans =

   0   1   3</pre>
<pre class="ex" data-fn="log2">log2([1 8 0.5])</pre>
<pre class="out">ans =

    0    3   -1</pre>
<pre class="ex" data-fig="fn-sin">x = linspace(0, 2*pi, 200);
plot(x, sin(x), x, sin(2*x))
legend("sin x", "sin 2x")</pre>
<pre class="ex" data-fn="cos">cos([0 pi/3 pi])</pre>
<pre class="out">ans =

        1   0.5000       -1</pre>
<pre class="ex" data-fn="tan">tan(pi/4)</pre>
<pre class="out">ans = 1.0000</pre>
<pre class="ex" data-fn="asin">asin(0.5) * 180 / pi</pre>
<pre class="out">ans = 30.0000</pre>
<pre class="ex" data-fn="acos">acos([1 0 -1])</pre>
<pre class="out">ans =

        0   1.5708   3.1416</pre>
<pre class="ex" data-fn="atan">atan(1)</pre>
<pre class="out">ans = 0.7854</pre>
<pre class="ex" data-fn="atan2">% the angle of the point (-1, 1), in the right quadrant
atan2(1, -1)</pre>
<pre class="out">ans = 2.3562</pre>
<pre class="ex" data-fn="sinh">sinh([0 1])</pre>
<pre class="out">ans =

        0   1.1752</pre>
<pre class="ex" data-fn="cosh">cosh([0 1])</pre>
<pre class="out">ans =

        1   1.5431</pre>
<pre class="ex" data-fig="fn-tanh">x = linspace(-4, 4, 200);
plot(x, tanh(x))
grid on; title("tanh(x)")</pre>
<pre class="ex" data-fn="hypot">hypot(3, 4)</pre>
<pre class="out">ans = 5</pre>
<pre class="ex" data-fn="floor">floor([-2.5 2.5])</pre>
<pre class="out">ans =

   -3    2</pre>
<pre class="ex" data-fn="ceil">ceil([-2.5 2.5])</pre>
<pre class="out">ans =

   -2    3</pre>
<pre class="ex" data-fn="round">round([2.5 -2.5 2.45])
round(pi, 2)</pre>
<pre class="out">ans =

    3   -3    2

ans = 3.1400</pre>
<pre class="ex" data-fn="fix">fix([-2.7 2.7])</pre>
<pre class="out">ans =

   -2    2</pre>
<pre class="ex" data-fn="mod">mod([7 -7], 3)</pre>
<pre class="out">ans =

   1   2</pre>
<pre class="ex" data-fn="rem">rem([7 -7], 3)</pre>
<pre class="out">ans =

    1   -1</pre>
<pre class="ex" data-fn="deg2rad">deg2rad([90 180])</pre>
<pre class="out">ans =

   1.5708   3.1416</pre>
<pre class="ex" data-fn="rad2deg">rad2deg(pi/6)</pre>
<pre class="out">ans = 30.0000</pre>
<pre class="ex" data-fn="cart2pol">[theta, r] = cart2pol(1, 1)</pre>
<pre class="out">theta = 0.7854
r = 1.4142</pre>
<pre class="ex" data-fn="pol2cart">[x, y] = pol2cart(pi/2, 2)</pre>
<pre class="out">x = 1.2246e-16
y = 2</pre>
<pre class="ex" data-fn="cart2sph">[az, el, r] = cart2sph(1, 1, 1)</pre>
<pre class="out">az = 0.7854
el = 0.6155
r = 1.7321</pre>
<pre class="ex" data-fn="sph2cart">[x, y, z] = sph2cart(0, pi/2, 1)</pre>
<pre class="out">x = 6.1232e-17
y = 0
z = 1</pre>
<pre class="ex" data-fn="isnan">x = [1 NaN 3];
isnan(x)
mean(x(~isnan(x)))</pre>
<pre class="out">ans =

   0   1   0

ans = 2</pre>
<pre class="ex" data-fn="xor">xor([true true false], [true false false])</pre>
<pre class="out">ans =

   0   1   0</pre>
<pre class="ex" data-fn="isequal">isequal([1 2 3], 1:3)
isequal("abc", "abd")</pre>
<pre class="out">ans = 1
ans = 0</pre>
<pre class="ex" data-fn="bsxfun">bsxfun(@minus, [1 2; 3 4], [1 2])</pre>
<pre class="out">ans =

   0   0
   2   2</pre>
<pre class="ex" data-fn="sum">A = [1 2; 3 4];
sum(A)
sum(A, 2)
sum(A, "all")</pre>
<pre class="out">ans =

   4   6

ans =

   3
   7

ans = 10</pre>
<pre class="ex" data-fn="prod">prod([1 2 3 4])</pre>
<pre class="out">ans = 24</pre>
<pre class="ex" data-fn="cumsum">cumsum([1 2 3 4])</pre>
<pre class="out">ans =

    1    3    6   10</pre>
<pre class="ex" data-fn="mean">mean([1 2; 3 4])
mean([1 NaN 3], "omitnan")</pre>
<pre class="out">ans =

   2   3

ans = 2</pre>
<pre class="ex" data-fn="median">median([5 3 1 4])</pre>
<pre class="out">ans = 3.5000</pre>
<pre class="ex" data-fn="std">std([2 4 4 4 5 5 7 9])</pre>
<pre class="out">ans = 2.1381</pre>
<pre class="ex" data-fn="var">var([2 4 4 4 5 5 7 9], 1)</pre>
<pre class="out">ans = 4</pre>
<pre class="ex" data-fn="min">[m, k] = min([4 2 8 2])</pre>
<pre class="out">m = 2
k = 2</pre>
<pre class="ex" data-fn="max">[m, k] = max([1 5; 7 2])</pre>
<pre class="out">m =

   7   5

k =

   2   1</pre>
<pre class="ex" data-fn="all">all([1 1 0])
all([1 2; 3 4] &gt; 0)</pre>
<pre class="out">ans = 0
ans =

   1   1</pre>
<pre class="ex" data-fn="any">any([0 0 1])</pre>
<pre class="out">ans = 1</pre>
<pre class="ex" data-fn="histcounts">rng(0);
[n, edges] = histcounts(randn(1000, 1), -3:1:3)</pre>
<pre class="out">n =

    15   139   328   350   150    16

edges =

   -3   -2   -1    0    1    2    3</pre>
<pre class="ex" data-fn="mode">mode([1 2 2 3 3 3])</pre>
<pre class="out">ans = 3</pre>
<pre class="ex" data-fn="prctile">prctile(1:10, [25 50 75])</pre>
<pre class="out">ans =

        3   5.5000        8</pre>
<pre class="ex" data-fn="quantile">quantile([2 4 6 8 10], 0.5)</pre>
<pre class="out">ans = 6</pre>
<pre class="ex" data-fn="iqr">iqr([1 2 3 4 5 6 7 8])</pre>
<pre class="out">ans = 4</pre>
<pre class="ex" data-fn="skewness">skewness([1 2 3 10])</pre>
<pre class="out">ans = 1.0182</pre>
<pre class="ex" data-fn="kurtosis">kurtosis([1 2 3 4 5])</pre>
<pre class="out">ans = 1.7000</pre>
<pre class="ex" data-fn="zscore">zscore([2 4 6])</pre>
<pre class="out">ans =

   -1    0    1</pre>
<pre class="ex" data-fn="cov">x = [1 2 3 4]; y = [2 4 5 9];
cov(x, y)</pre>
<pre class="out">ans =

   1.6667   3.6667
   3.6667   8.6667</pre>
<pre class="ex" data-fn="corrcoef">x = [1 2 3 4 5]; y = [2.1 3.9 6.2 7.8 10.1];
[R, P] = corrcoef(x, y)</pre>
<pre class="out">R =

        1   0.9987
   0.9987        1

P =

           1   5.9415e-5
   5.9415e-5           1</pre>
<pre class="ex" data-fn="cummax">cummax([1 3 2 5 4])</pre>
<pre class="out">ans =

   1   3   3   5   5</pre>
<pre class="ex" data-fn="cummin">cummin([5 3 4 1 2])</pre>
<pre class="out">ans =

   5   3   3   1   1</pre>
<pre class="ex" data-fig="fn-movmean">rng(3);
t = 1:100;
y = sin(t/10) + 0.3*randn(1, 100);
plot(t, y, ".", t, movmean(y, 9))
legend("data", "movmean, 9 points")</pre>
<pre class="ex" data-fn="movmedian">movmedian([1 2 9 3 4], 3)</pre>
<pre class="out">ans =

   1.5000        2        3        4   3.5000</pre>
<pre class="ex" data-fn="movsum">movsum([1 2 3 4 5], 2)</pre>
<pre class="out">ans =

   1   3   5   7   9</pre>
<pre class="ex" data-fn="movmax">movmax([1 3 2 5 4], 3)</pre>
<pre class="out">ans =

   3   3   5   5   5</pre>
<pre class="ex" data-fn="movmin">movmin([1 3 2 5 4], 3)</pre>
<pre class="out">ans =

   1   1   2   2   4</pre>
<pre class="ex" data-fn="movstd">movstd([1 2 4 7 11], 3)</pre>
<pre class="out">ans =

   0.7071   1.5275   2.5166   3.5119   2.8284</pre>
<pre class="ex" data-fn="movvar">movvar([1 2 4 7 11], 3)</pre>
<pre class="out">ans =

    0.5000    2.3333    6.3333   12.3333         8</pre>
<pre class="ex" data-fn="randi">rng(5);
roll = randi(6, 1, 8);
all(roll &gt;= 1 &amp; roll &lt;= 6)</pre>
<pre class="out">ans = 1</pre>
<pre class="ex" data-fn="randperm">rng(7);
p = randperm(5);
sort(p)</pre>
<pre class="out">ans =

   1   2   3   4   5</pre>
<pre class="ex" data-fn="regress">x = (1:6)';
y = [2.9 5.1 7.2 8.8 11.1 13.0]';
b = regress(y, [ones(6, 1) x])</pre>
<pre class="out">b =

   1.0067
   2.0029</pre>
<pre class="ex" data-fn="fitlm">x = (1:8)';
y = [3.1 4.9 7.2 9.1 10.8 13.2 15.1 16.8]';
mdl = fitlm(x, y);
mdl.Coefficients</pre>
<pre class="out">ans = 2×5 table

       Name        Estimate       SE         tStat       pValue
    ───────────    ────────    ─────────    ───────    ───────────
    (Intercept)         1.1     0.136204    8.07611    0.000193043
    x1              1.98333    0.0269725    73.5318    4.25782e-10</pre>
<pre class="ex" data-fig="fn-findpeaks">x = linspace(0, 10, 400);
y = sin(2*x) + 0.5*sin(5*x);
[pk, loc] = findpeaks(y, x, "MinPeakProminence", 0.5);
plot(x, y, loc, pk, "v")
title("peaks with prominence above 0.5")</pre>
<pre class="ex" data-fig="fn-smoothdata">rng(4);
x = linspace(0, 4*pi, 200);
y = cos(x) + 0.4*randn(size(x));
plot(x, y, ".", x, smoothdata(y, "gaussian", 20))
legend("noisy", "gaussian, window 20")</pre>
<pre class="ex" data-fig="fn-truncate">pd = makedist("Normal");
t = truncate(pd, -1, 2);
rng(5);
k = fitdist(randn(300, 1), "Kernel");
x = linspace(-3, 3, 301);
plot(x, pdf(pd, x), x, pdf(t, x), x, pdf(k, x))
legend("normal", "truncated to [-1, 2]", "kernel fit of 300 samples")
title(sprintf("mean of the truncated normal: %.4f", mean(t)))</pre>
<pre class="ex" data-fn="ksdensity">t = [2.1 3.4 1.7 5.6 4.2 6.8 3.9 2.8 7.5 4.6];
stillOn = [0 0 0 1 0 1 0 0 1 0];
S = ksdensity(t, [2 4 6], "Censoring", stillOn, "Function", "survivor")</pre>
<pre class="out">S =

   0.8667   0.5142   0.3075</pre>
<pre class="ex" data-fn="fitdist">x = [0.3 -1.2 0.8 4.9 -0.4 0.1 -6.2 1.1 0.6 -0.9 0.2 2.4];
pd = fitdist(x, "tLocationScale")</pre>
<pre class="out">pd =
  tLocationScaleDistribution

  tLocationScale distribution
       mu = 0.2778   [-0.3359, 0.8915]
    sigma = 0.8156   [0.2922, 2.2765]
       nu = 1.2418   [0.3608, 4.2737]</pre>
<pre class="ex" data-fig="fn-ksdensity">rng(6);
x = [randn(150, 1); 3 + 0.5*randn(80, 1)];
[f, xi, bw] = ksdensity(x);
histogram(x, 30, "Normalization", "pdf")
hold on
plot(xi, f, "LineWidth", 2)
hold off
title(sprintf("ksdensity, bandwidth %.3f", bw))</pre>
<pre class="ex" data-fig="fn-ksdensity2">rng(4);
X = [randn(300, 1), 0.6*randn(300, 1)];
X(1:100, :) = X(1:100, :) + [3 2];
[f, xi] = ksdensity(X);
x1 = reshape(xi(:, 1), 30, 30);
x2 = reshape(xi(:, 2), 30, 30);
surf(x1, x2, reshape(f, 30, 30))
title("A bivariate kernel density")</pre>
<pre class="ex" data-fn="fitdist">rng(3);
x = random(makedist("GeneralizedExtremeValue", "k", 0.1, "sigma", 2, "mu", 10), 300, 1);
pd = fitdist(x, "gev")</pre>
<pre class="out">pd =
  GeneralizedExtremeValueDistribution

  GeneralizedExtremeValue distribution
        k = 0.1299   [0.0468, 0.2130]
    sigma = 1.8863   [1.7117, 2.0787]
       mu = 9.9596   [9.7195, 10.1996]</pre>
<pre class="ex" data-fn="fitdist">rng(2);
g = makedist("GeneralizedPareto", "k", 0.2, "sigma", 1, "theta", 0);
x = random(g, 2000, 1);
c = x &gt; 3;                          % values above 3 were only seen as "more than 3"
pd = fitdist(min(x, 3), "GeneralizedPareto", "Censoring", c)</pre>
<pre class="out">pd =
  GeneralizedParetoDistribution

  GeneralizedPareto distribution
        k = 0.1824   [0.1029, 0.2620]
    sigma = 1.0059   [0.9317, 1.0860]
    theta = 0   [0, 0]</pre>
<pre class="ex" data-fig="fn-ksdensity-reflect">rng(4);
X = exprnd(1, 2000, 2);
[x1, x2] = meshgrid(linspace(0, 3, 30));
f = ksdensity(X, [x1(:) x2(:)], "Support", "positive", "BoundaryCorrection", "reflection");
surf(x1, x2, reshape(f, 30, 30))   % the true density is exp(-x1 - x2)
title("Reflection keeps the density up at the edges")</pre>
<pre class="ex" data-fn="isoutlier">x = [10 11 9 10 52 11 10];
isoutlier(x)</pre>
<pre class="out">ans =

   0   0   0   0   1   0   0</pre>
<pre class="ex" data-fn="filloutliers">filloutliers([10 11 9 10 52 11 10], "linear")</pre>
<pre class="out">ans =

        10        11         9        10   10.5000        11        10</pre>
<pre class="ex" data-fig="fn-ecdf">rng(6);
[f, x] = ecdf(randn(200, 1));
stairs(x, f)
title("empirical CDF of 200 normal values")</pre>
<pre class="ex" data-fig="fn-kmeans">rng(1);
X = [randn(50, 2); randn(50, 2) + 4];
[idx, C] = kmeans(X, 2);
scatter(X(:, 1), X(:, 2), 20, idx)
hold on; plot(C(:, 1), C(:, 2), "kx", "MarkerSize", 14)
title("two clusters and their centres")</pre>
<pre class="ex" data-fn="pca">X = [2.5 2.4; 0.5 0.7; 2.2 2.9; 1.9 2.2; 3.1 3.0; 2.3 2.7];
[coeff, score, latent] = pca(X);
latent'</pre>
<pre class="out">ans =

   1.4323   0.0470</pre>
<pre class="ex" data-fn="mvnpdf">mvnpdf([0 0], [0 0], eye(2))</pre>
<pre class="out">ans = 0.1592</pre>
<pre class="ex" data-fig="fn-delaunay">rng(2);
x = rand(30, 1); y = rand(30, 1);
T = delaunay(x, y);
triplot(T, x, y)
title("Delaunay triangulation of 30 points")</pre>
<pre class="ex" data-fn="delaunayn">P = [0 0 0; 1 0 0; 0 1 0; 0 0 1; 1 1 1];
T = delaunayn(P);
size(T)</pre>
<pre class="out">ans =

   3   4</pre>
<pre class="ex" data-fig="fn-delaunayTriangulation">P = [0 0; 2 0; 2 2; 0 2; 0.5 0.5; 1.5 0.5; 1.5 1.5; 0.5 1.5];
C = [1 2; 2 3; 3 4; 4 1; 5 6; 6 7; 7 8; 8 5];
DT = delaunayTriangulation(P, C);
T = DT.ConnectivityList(isInterior(DT), :);
triplot(T, P(:, 1), P(:, 2))
title("a square with a square hole")</pre>
<pre class="ex" data-fn="pointLocation">DT = delaunayTriangulation([0 0; 1 0; 0 1; 1 1]);
[ti, bc] = pointLocation(DT, 0.25, 0.25)</pre>
<pre class="out">ti = 1
bc =

   0.5000   0.2500   0.2500</pre>
<pre class="ex" data-fn="nearestNeighbor">DT = delaunayTriangulation([0 0; 1 0; 0 1; 1 1]);
[vi, d] = nearestNeighbor(DT, [0.9 0.8])</pre>
<pre class="out">vi = 4
d = 0.2236</pre>
<pre class="ex" data-fn="convexHull">DT = delaunayTriangulation([0 0; 2 0; 1 1; 2 2; 0 2]);
[K, a] = convexHull(DT)</pre>
<pre class="out">K =

   1
   2
   4
   5
   1

a = 4</pre>
<pre class="ex" data-fn="edges">DT = delaunayTriangulation([0 0; 1 0; 0 1]);
edges(DT)</pre>
<pre class="out">ans =

   1   2
   1   3
   2   3</pre>
<pre class="ex" data-fn="neighbors">DT = delaunayTriangulation([0 0; 1 0; 0 1; 1 1]);
neighbors(DT)</pre>
<pre class="out">ans =

     2   NaN   NaN
   NaN   NaN     1</pre>
<pre class="ex" data-fn="vertexAttachments">DT = delaunayTriangulation([0 0; 1 0; 0 1; 1 1]);
V = vertexAttachments(DT, 1);
V{1}</pre>
<pre class="out">ans = 1</pre>
<pre class="ex" data-fn="circumcenter">DT = delaunayTriangulation([0 0; 2 0; 0 2]);
[C, r] = circumcenter(DT)</pre>
<pre class="out">C =

   1   1

r = 1.4142</pre>
<pre class="ex" data-fn="isInterior">P = [0 0; 1 0; 1 1; 0 1; 2 0.5];
DT = delaunayTriangulation(P, [1 2; 2 3; 3 4; 4 1]);
isInterior(DT)'</pre>
<pre class="out">ans =

   1   1   0</pre>
<pre class="ex" data-fig="fn-griddata">rng(3);
x = 4*rand(200, 1) - 2; y = 4*rand(200, 1) - 2;
v = x .* exp(-x.^2 - y.^2);
[xq, yq] = meshgrid(-2:0.1:2);
vq = griddata(x, y, v, xq, yq);
surf(xq, yq, vq)
title("griddata from 200 scattered points")</pre>
<pre class="ex" data-fn="scatteredInterpolant">x = [0 1 0 1 0.5]'; y = [0 0 1 1 0.5]';
F = scatteredInterpolant(x, y, x + 2*y);
F(0.25, 0.75)
F.Method = "nearest";
F(0.9, 0.1)</pre>
<pre class="out">ans = 1.7500
ans = 1</pre>
<pre class="ex" data-fn="dsearchn">P = [0 0; 1 0; 0 1];
dsearchn(P, [0.9 0.2; 0.1 0.8])</pre>
<pre class="out">ans =

   2
   3</pre>
<pre class="ex" data-fig="fn-convhull">rng(8);
x = randn(40, 1); y = randn(40, 1);
k = convhull(x, y);
plot(x, y, ".", x(k), y(k), "-")
title("convex hull")</pre>
<pre class="ex" data-fn="polyarea">polyarea([0 4 4 0], [0 0 3 3])</pre>
<pre class="out">ans = 12</pre>
<pre class="ex" data-fn="inpolygon">xv = [0 2 2 0]; yv = [0 0 2 2];
inpolygon([1 3], [1 1], xv, yv)</pre>
<pre class="out">ans =

   1   0</pre>
<pre class="ex" data-fn="range">range([4 9 1 7])</pre>
<pre class="out">ans = 8</pre>
<pre class="ex" data-fn="bounds">[lo, hi] = bounds([4 9 1 7])</pre>
<pre class="out">lo = 1
hi = 9</pre>
<pre class="ex" data-fn="mad">mad([1 2 3 4 100])</pre>
<pre class="out">ans = 31.2000</pre>
<pre class="ex" data-fn="rescale">rescale([10 15 20])</pre>
<pre class="out">ans =

        0   0.5000        1</pre>
<pre class="ex" data-fn="normalize">normalize([1 2 3 4 5])</pre>
<pre class="out">ans =

   -1.2649   -0.6325         0    0.6325    1.2649</pre>
<pre class="ex" data-fn="vecnorm">vecnorm([3 4; 6 8], 2, 2)</pre>
<pre class="out">ans =

    5
   10</pre>
<pre class="ex" data-fn="maxk">maxk([5 1 9 3 7], 2)</pre>
<pre class="out">ans =

   9   7</pre>
<pre class="ex" data-fn="mink">mink([5 1 9 3 7], 2)</pre>
<pre class="out">ans =

   1   3</pre>
<pre class="ex" data-fn="issorted">issorted([1 2 2 5])</pre>
<pre class="out">ans = 1</pre>
<pre class="ex" data-fn="perms">perms([1 2 3])</pre>
<pre class="out">ans =

   3   2   1
   3   1   2
   2   3   1
   2   1   3
   1   3   2
   1   2   3</pre>
<pre class="ex" data-fn="ismissing">ismissing([1 NaN 3 NaN])</pre>
<pre class="out">ans =

   0   1   0   1</pre>
<pre class="ex" data-fn="rmmissing">rmmissing([1 NaN 3 NaN 5])</pre>
<pre class="out">ans =

   1   3   5</pre>
<pre class="ex" data-fn="fillmissing">fillmissing([1 NaN 3 NaN 5], "linear")</pre>
<pre class="out">ans =

   1   2   3   4   5</pre>
<pre class="ex" data-fn="islocalmax">x = [1 3 2 5 4 6 1];
find(islocalmax(x))</pre>
<pre class="out">ans =

   2   4   6</pre>
<pre class="ex" data-fn="islocalmin">x = [3 1 2 0 4];
find(islocalmin(x))</pre>
<pre class="out">ans =

   2   4</pre>
<pre class="ex" data-fn="detrend">t = 0:9;
y = 2*t + [0 1 0 -1 0 1 0 -1 0 1];
round(detrend(y), 4)</pre>
<pre class="out">ans =

   -0.0727    0.9212   -0.0848   -1.0909   -0.0970    0.8970   -0.1091   -1.1152   -0.1212    0.8727</pre>
<pre class="ex" data-fn="discretize">discretize([0.5 1.5 2.7 3.1], 0:1:4)</pre>
<pre class="out">ans =

   1   2   3   4</pre>
<pre class="ex" data-fn="pdist">pdist([0 0; 3 4; 6 8])</pre>
<pre class="out">ans =

    5   10    5</pre>
<pre class="ex" data-fn="pdist2">pdist2([0 0; 1 1], [1 0; 2 2])</pre>
<pre class="out">ans =

        1   2.8284
        1   1.4142</pre>
<pre class="ex" data-fn="squareform">squareform(pdist([0 0; 3 4; 6 8]))</pre>
<pre class="out">ans =

    0    5   10
    5    0    5
   10    5    0</pre>
<pre class="ex" data-fn="pagemtimes">A = cat(3, eye(2), 2*eye(2));
B = pagemtimes(A, [1; 2]);
squeeze(B)</pre>
<pre class="out">ans =

   1   2
   2   4</pre>
<pre class="ex" data-fn="pagetranspose">A = reshape(1:8, 2, 2, 2);
B = pagetranspose(A);
B(:, :, 2)</pre>
<pre class="out">ans =

   5   6
   7   8</pre>
<pre class="ex" data-fn="cbrt">cbrt([-27 8])</pre>
<pre class="out">ans =

   -3    2</pre>
<pre class="ex" data-fn="sinc">sinc([0 0.5 1])</pre>
<pre class="out">ans =

            1       0.6366   3.8982e-17</pre>
<pre class="ex" data-fn="polyvalm">polyvalm([1 0 -1], [2 0; 0 3])</pre>
<pre class="out">ans =

   3   0
   0   8</pre>
<pre class="ex" data-fig="fn-gamma">x = linspace(0.1, 4.5, 300);
plot(x, gamma(x), 1:4, factorial(0:3), "o")
legend("gamma(x)", "(n-1)!")</pre>
<pre class="ex" data-fn="gammaln">gammaln(100)</pre>
<pre class="out">ans = 359.1342</pre>
<pre class="ex" data-fn="gammainc">gammainc(2, 3)</pre>
<pre class="out">ans = 0.3233</pre>
<pre class="ex" data-fn="beta">beta(2, 3)</pre>
<pre class="out">ans = 0.0833</pre>
<pre class="ex" data-fn="betaln">betaln(50, 60)</pre>
<pre class="out">ans = -76.5227</pre>
<pre class="ex" data-fn="betainc">betainc(0.5, 2, 3)</pre>
<pre class="out">ans = 0.6875</pre>
<pre class="ex" data-fn="psi">psi(1)</pre>
<pre class="out">ans = -0.5772</pre>
<pre class="ex" data-fn="erfinv">erfinv(0.5)</pre>
<pre class="out">ans = 0.4769</pre>
<pre class="ex" data-fn="erfcinv">erfcinv(0.5)</pre>
<pre class="out">ans = 0.4769</pre>
<pre class="ex" data-fn="factorial">factorial([0 5 10])</pre>
<pre class="out">ans =

         1       120   3628800</pre>
<pre class="ex" data-fn="nchoosek">nchoosek(5, 2)
nchoosek([1 2 3], 2)</pre>
<pre class="out">ans = 10
ans =

   1   2
   1   3
   2   3</pre>
<pre class="ex" data-fig="fn-besselj">x = linspace(0, 20, 400);
plot(x, besselj(0, x), x, besselj(1, x), x, besselj(2, x))
legend("J_0", "J_1", "J_2"); grid on</pre>
<pre class="ex" data-fn="bessely">bessely(0, [1 5 10])</pre>
<pre class="out">ans =

    0.0883   -0.3085    0.0557</pre>
<pre class="ex" data-fn="besseli">besseli(0, [0 1 2])</pre>
<pre class="out">ans =

        1   1.2661   2.2796</pre>
<pre class="ex" data-fn="besselk">besselk(0, [0.5 1 2])</pre>
<pre class="out">ans =

   0.9244   0.4210   0.1139</pre>
<pre class="ex" data-fn="inv">A = [4 7; 2 6];
inv(A)</pre>
<pre class="out">ans =

    0.6000   -0.7000
   -0.2000    0.4000</pre>
<pre class="ex" data-fn="det">det([1 2; 3 4])</pre>
<pre class="out">ans = -2</pre>
<pre class="ex" data-fn="rank">rank([1 2; 2 4])</pre>
<pre class="out">ans = 1</pre>
<pre class="ex" data-fn="trace">trace(magic(3))</pre>
<pre class="out">ans = 15</pre>
<pre class="ex" data-fn="norm">norm([3 4])
norm([1 2; 3 4], "fro")</pre>
<pre class="out">ans = 5
ans = 5.4772</pre>
<pre class="ex" data-fn="cond">cond([1 2; 3 4])</pre>
<pre class="out">ans = 14.9330</pre>
<pre class="ex" data-fn="eig">A = [2 0; 0 3];
[V, D] = eig(A)</pre>
<pre class="out">V =

   1   0
   0   1

D =

   2   0
   0   3</pre>
<pre class="ex" data-fn="svd">s = svd([3 0; 4 5])</pre>
<pre class="out">s =

   6.7082
   2.2361</pre>
<pre class="ex" data-fn="lu">[L, U, P] = lu([1 2; 3 4])</pre>
<pre class="out">L =

        1        0
   0.3333        1

U =

        3        4
        0   0.6667

P =

   0   1
   1   0</pre>
<pre class="ex" data-fn="qr">[Q, R] = qr([3 1; 4 2])</pre>
<pre class="out">Q =

   -0.6000   -0.8000
   -0.8000    0.6000

R =

        -5   -2.2000
         0    0.4000</pre>
<pre class="ex" data-fn="chol">R = chol([4 2; 2 3])</pre>
<pre class="out">R =

        2        1
        0   1.4142</pre>
<pre class="ex" data-fn="ldl">[L, D] = ldl([4 2; 2 3])</pre>
<pre class="out">L =

        1        0
   0.5000        1

D =

   4   0
   0   2</pre>
<pre class="ex" data-fn="pinv">pinv([1 2; 2 4])</pre>
<pre class="out">ans =

   0.0400   0.0800
   0.0800   0.1600</pre>
<pre class="ex" data-fn="expm">expm([0 1; -1 0])</pre>
<pre class="out">ans =

    0.5403    0.8415
   -0.8415    0.5403</pre>
<pre class="ex" data-fn="logm">logm(expm([1 2; 0 3]))</pre>
<pre class="out">ans =

   1.0000   2.0000
        0   3.0000</pre>
<pre class="ex" data-fn="sqrtm">sqrtm([4 0; 0 9])</pre>
<pre class="out">ans =

   2   0
   0   3</pre>
<pre class="ex" data-fn="funm">funm([1 0; 0 2], @exp)</pre>
<pre class="out">ans =

   2.7183        0
        0   7.3891</pre>
<pre class="ex" data-fn="schur">[U, S] = schur([1 2; 3 4]);
round(diag(S)', 4)</pre>
<pre class="out">ans =

   -0.3723    5.3723</pre>
<pre class="ex" data-fn="hess">H = hess(magic(4));
round(H, 3)</pre>
<pre class="out">ans =

         16    -8.0580     8.8960     6.1590
   -11.0450    24.2130    -8.1980     2.1240
          0   -13.5060    -4.3890    -7.8920
          0          0    -3.2740    -1.8240</pre>
<pre class="ex" data-fn="qz">[AA, BB] = qz([1 2; 3 4], eye(2));
sort(diag(AA) ./ diag(BB))'</pre>
<pre class="out">ans =

   -0.3723    5.3723</pre>
<pre class="ex" data-fn="ordqz">A = [1 2; 0 3]; B = eye(2);
[AA, BB, Q, Z] = qz(A, B);
[AAs, BBs] = ordqz(AA, BB, Q, Z, "lhp");
diag(AAs)'</pre>
<pre class="out">ans =

   1   3</pre>
<pre class="ex" data-fn="balance">[T, B] = balance([1 100; 0.01 1])</pre>
<pre class="out">T =

       16        0
        0   0.2500

B =

        1   1.5625
   0.6400        1</pre>
<pre class="ex" data-fn="ordschur">[U, S] = schur([3 1; 0 1]);
[US, SS] = ordschur(U, S, [false true]);
diag(SS)'</pre>
<pre class="out">ans =

   1.0000        3</pre>
<pre class="ex" data-fn="rcond">rcond([1 1; 1 1.0001])</pre>
<pre class="out">ans = 2.4998e-5</pre>
<pre class="ex" data-fn="null">null([1 1])</pre>
<pre class="out">ans =

   -0.7071
    0.7071</pre>
<pre class="ex" data-fn="orth">orth([1 1; 1 1])</pre>
<pre class="out">ans =

   0.7071
   0.7071</pre>
<pre class="ex" data-fn="rref">rref([1 2 3; 4 5 6])</pre>
<pre class="out">ans =

    1    0   -1
    0    1    2</pre>
<pre class="ex" data-fn="subspace">subspace([1; 0], [1; 1]) * 180 / pi</pre>
<pre class="out">ans = 45.0000</pre>
<pre class="ex" data-fn="givens">G = givens(3, 4)
G * [3; 4]</pre>
<pre class="out">G =

    0.6000    0.8000
   -0.8000    0.6000

ans =

             5
   -4.4409e-16</pre>
<pre class="ex" data-fn="triu">triu(magic(3))</pre>
<pre class="out">ans =

   8   1   6
   0   5   7
   0   0   2</pre>
<pre class="ex" data-fn="tril">tril(magic(3), -1)</pre>
<pre class="out">ans =

   0   0   0
   3   0   0
   4   9   0</pre>
<pre class="ex" data-fn="kron">kron([1 2], [1; 1])</pre>
<pre class="out">ans =

   1   2
   1   2</pre>
<pre class="ex" data-fn="blkdiag">blkdiag([1 2], 3)</pre>
<pre class="out">ans =

   1   2   0
   0   0   3</pre>
<pre class="ex" data-fn="sylvester">X = sylvester([1 0; 0 2], [3 0; 0 4], [4 5; 6 7])</pre>
<pre class="out">X =

        1        1
   1.2000   1.1667</pre>
<pre class="ex" data-fn="linsolve">A = [3 1; 1 2]; b = [9; 8];
x = linsolve(A, b)</pre>
<pre class="out">x =

   2
   3</pre>
<pre class="ex" data-fn="lsqminnorm">lsqminnorm([1 1], 2)</pre>
<pre class="out">ans =

   1.0000
        1</pre>
<pre class="ex" data-fn="lsqnonneg">C = [1 0; 0 1; 1 1]; d = [1; -1; 1];
x = lsqnonneg(C, d)</pre>
<pre class="out">x =

   1.0000
        0</pre>
<pre class="ex" data-fn="dot">dot([1 2 3], [4 5 6])</pre>
<pre class="out">ans = 32</pre>
<pre class="ex" data-fn="cross">cross([1 0 0], [0 1 0])</pre>
<pre class="out">ans =

   0   0   1</pre>
<pre class="ex" data-fn="toeplitz">toeplitz([1 2 3])</pre>
<pre class="out">ans =

   1   2   3
   2   1   2
   3   2   1</pre>
<pre class="ex" data-fn="hankel">hankel([1 2 3])</pre>
<pre class="out">ans =

   1   2   3
   2   3   0
   3   0   0</pre>
<pre class="ex" data-fn="vander">vander([1 2 3])</pre>
<pre class="out">ans =

   1   1   1
   4   2   1
   9   3   1</pre>
<pre class="ex" data-fn="compan">C = compan([1 -6 11 -6]);
sort(eig(C))'</pre>
<pre class="out">ans =

   1.0000        2        3</pre>
<pre class="ex" data-fn="hilb">hilb(3)</pre>
<pre class="out">ans =

        1   0.5000   0.3333
   0.5000   0.3333   0.2500
   0.3333   0.2500   0.2000</pre>
<pre class="ex" data-fn="magic">M = magic(4)
sum(M)</pre>
<pre class="out">M =

   16    2    3   13
    5   11   10    8
    9    7    6   12
    4   14   15    1

ans =

   34   34   34   34</pre>
<pre class="ex" data-fn="pascal">pascal(4)</pre>
<pre class="out">ans =

    1    1    1    1
    1    2    3    4
    1    3    6   10
    1    4   10   20</pre>
<pre class="ex" data-fn="circshift">circshift(1:5, 2)</pre>
<pre class="out">ans =

   4   5   1   2   3</pre>
`);
