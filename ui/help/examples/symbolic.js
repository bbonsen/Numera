// Function examples for the help's function pages: symbolic math, probability distributions, random samples, grouped data & tests.
//
// Each example, <pre class="ex" data-fn="…">, shows under "Example" on that function's page; write
// data-fig="fn-…" instead when the example draws a figure, and it gets the picture too. An
// optional <pre class="out"> right after the example shows what it prints. Code is HTML in a
// template literal: write &lt; &gt; &amp; and \` \$ for < > & ` $. After a change, run
//   node scripts/help-figures.mjs
// which runs every example (each must work) and draws the pictures into ui/help/.
(window.NUMERA_FN_EXAMPLES ||= []).push(`
<pre class="ex" data-fn="sym">a = sym(1)/3 + sym(1)/6
b = sym(pi)
c = sym('x')^2 - 1</pre>
<pre class="out">a = 1/2
b = pi
c = x^2 - 1</pre>
<pre class="ex" data-fn="syms">syms x y
f = x^2*y + sin(x)</pre>
<pre class="out">f = x^2*y + sin(x)</pre>
<pre class="ex" data-fn="str2sym">f = str2sym('x^2 + 2*x + 1')
factor(f)</pre>
<pre class="out">f = x^2 + 2*x + 1
ans = (x + 1)^2</pre>
<pre class="ex" data-fn="simplify">syms x
simplify(sin(x)^2 + cos(x)^2)
simplify((x^2 - 1)/(x - 1))</pre>
<pre class="out">ans = 1
ans = x + 1</pre>
<pre class="ex" data-fn="expand">syms x y
expand((x + y)^3)</pre>
<pre class="out">ans = x^3 + 3*x^2*y + 3*x*y^2 + y^3</pre>
<pre class="ex" data-fn="factor">syms x
factor(x^4 - 1)</pre>
<pre class="out">ans = (x - 1)*(x + 1)*(x^2 + 1)</pre>
<pre class="ex" data-fn="collect">syms x y
collect(x*y + x^2*y + 3*x, x)</pre>
<pre class="out">ans = x^2*y + x*(y + 3)</pre>
<pre class="ex" data-fn="coeffs">syms x
coeffs(3*x^2 - 5*x + 7, x)</pre>
<pre class="out">ans =

  [7, -5, 3]</pre>
<pre class="ex" data-fn="subs">syms x y
f = x^2 + y;
subs(f, x, 3)
subs(f, [x y], [1 2])</pre>
<pre class="out">ans = y + 9
ans = 3</pre>
<pre class="ex" data-fn="numden">syms x
[n, d] = numden((x + 1)/(x^2 - 4))</pre>
<pre class="out">n = x + 1
d = x^2 - 4</pre>
<pre class="ex" data-fn="rewrite">syms x
rewrite(cos(x), 'exp')
rewrite(tan(x), 'sincos')</pre>
<pre class="out">ans = exp(x*1i)/2 + exp(-x*1i)/2
ans = sin(x)/cos(x)</pre>
<pre class="ex" data-fn="combine">syms x y
combine(exp(x)*exp(y))
assume(x &gt; 0); assume(y &gt; 0)
combine(log(x) + log(y), 'log')</pre>
<pre class="out">ans = exp(x + y)
ans = log(x*y)</pre>
<pre class="ex" data-fn="diff">syms x
diff(x^3*sin(x), x)
diff(exp(2*x), x, 2)</pre>
<pre class="out">ans = x^3*cos(x) + 3*x^2*sin(x)
ans = 4*exp(2*x)</pre>
<pre class="ex" data-fn="int">syms x
int(x*exp(x), x)
int(1/(x^2 + 1), x, 0, 1)</pre>
<pre class="out">ans = exp(x)*(x - 1)
ans = pi/4</pre>
<pre class="ex" data-fn="int">syms x
int(1/(x*sqrt(x^3 + 1)), x)</pre>
<pre class="out">ans = log((sqrt(x^3 + 1) - 1)/(sqrt(x^3 + 1) + 1))/3</pre>
<pre class="ex" data-fn="int">syms x
int(1/(sqrt(x) + sqrt(x + 1)), x)
try
  int(sqrt(x) + 1/sqrt(x^3 + 1), x)
catch err
  disp(err.message)
end</pre>
<pre class="out">ans = 2*(x + 1)^(3/2)/3 - 2*x^(3/2)/3
int: could not find a closed-form integral of sqrt(x) + 1/sqrt(x^3 + 1) with respect to x (it has no elementary antiderivative)</pre>
<pre class="ex" data-fn="symsum">syms k n
symsum(k^2, k, 1, n)
symsum(k*factorial(k), k, 0, n)
symsum(1/k^2, k, 1, Inf)</pre>
<pre class="out">ans = n^3/3 + n^2/2 + n/6
ans = factorial(n + 1) - 1
ans = pi^2/6</pre>
<pre class="ex" data-fn="symsum">syms k n
symsum(nchoosek(n, k), k, 0, n)
symsum(nchoosek(n, k)^2, k, 0, n)
symsum(nchoosek(2*k, k)/((k + 1)*4^k), k, 1, Inf)</pre>
<pre class="out">ans = 2^n
ans = nchoosek(2*n, n)
ans = 1</pre>
<pre class="ex" data-fn="symsum">syms k n
symsum(nchoosek(n, k)/(k + 1), k, 0, n)
symsum(nchoosek(2*n, k), k, 0, n)</pre>
<pre class="out">ans = (2*2^n - 1)/(n + 1)
ans = nchoosek(2*n, n)/2 + 4^n/2</pre>
<pre class="ex" data-fn="symsum">syms k n
symsum((-1)^k*nchoosek(n, k), k, 0, n)
symsum(nchoosek(2*n, 2*k), k, 0, n)</pre>
<pre class="out">ans = kroneckerDelta(n)
ans = 4^n/2 + kroneckerDelta(n)/2</pre>
<pre class="ex" data-fn="symsum">syms k n
F = symsum(nchoosek(n - k, k), k, 0, n)
round(double(subs(F, n, 0:9)))</pre>
<pre class="out">F = (1/2 + sqrt(5)/2)^n*(5 + sqrt(5))/10 + (1/2 - sqrt(5)/2)^n*(1/2 - sqrt(5)/10)
ans =

    1    1    2    3    5    8   13   21   34   55</pre>
<pre class="ex" data-fn="int">syms x
F = int(1/(x*(x^2 + 1)^(1/3)), x)
abs(double(subs(diff(F, x) - 1/(x*(x^2 + 1)^(1/3)), x, 2))) &lt; 1e-12</pre>
<pre class="out">F = -log((x^2 + 1)^(2/3) + (x^2 + 1)^(1/3) + 1)/4 + sqrt(3)*atan(sqrt(3)*(x^2 + 1)^(1/3)/((x^2 + 1)^(1/3) + 2))/2 + log((x^2 + 1)^(1/3) - 1)/2
ans = 1</pre>
<pre class="ex" data-fn="int">syms x
F = int(x*(x^3 + 1)^(1/3), x)
abs(double(subs(diff(F, x) - x*(x^3 + 1)^(1/3), x, 2))) &lt; 1e-12</pre>
<pre class="out">F = x^2*(x^3 + 1)^(1/3)/3 - log((x^3 + 1)^(1/3) - x)/9 + log(x^2 + x*(x^3 + 1)^(1/3) + (x^3 + 1)^(2/3))/18 + sqrt(3)*atan(sqrt(3)*(x^3 + 1)^(1/3)/(2*x + (x^3 + 1)^(1/3)))/9
ans = 1</pre>
<pre class="ex" data-fn="int">syms x
int(1/(x*sqrt(x^3 + 2)), x)
int(sqrt(exp(x) + 1), x)
int(exp(x^(1/3)), x)</pre>
<pre class="out">ans = sqrt(2)*log((sqrt(2)*sqrt(x^3 + 2) - 2)/(sqrt(2)*sqrt(x^3 + 2) + 2))/6
ans = -log(sqrt(exp(x) + 1) + 1) + log(sqrt(exp(x) + 1) - 1) + 2*sqrt(exp(x) + 1)
ans = exp(x^(1/3))*(3*x^(2/3) - 6*x^(1/3) + 6)</pre>
<pre class="ex" data-fn="int">syms x
int(log(x)*x^2/sqrt(x^3 + 1), x)
try
  int(log(x)/(x*sqrt(x^3 + 1)), x)
catch err
  disp(err.message)
end</pre>
<pre class="out">ans = 2*log(x)*sqrt(x^3 + 1)/3 - 4*sqrt(x^3 + 1)/9 + 2*log((sqrt(x^3 + 1) + 1)/(sqrt(x^3 + 1) - 1))/9
int: could not find a closed-form integral of log(x)/(x*sqrt(x^3 + 1)) with respect to x (it has no elementary antiderivative)</pre>
<pre class="ex" data-fn="harmonic">syms k n
harmonic(sym(10))
h = symsum(1/k, k, 1, n)
double(subs(h, n, 10))</pre>
<pre class="out">ans = 7381/2520
h = harmonic(n)
ans = 2.9290</pre>
<pre class="ex" data-fig="fn-taylor">syms x
T = taylor(sin(x), x, 0, 'Order', 8)
f = matlabFunction(T);
t = linspace(-4, 4, 200);
plot(t, sin(t), t, f(t), '--')
ylim([-2 2]); legend('sin(x)', 'Taylor, order 8')
title('Taylor polynomial of sin(x)')</pre>
<pre class="out">T = -x^7/5040 + x^5/120 - x^3/6 + x</pre>
<pre class="ex" data-fn="limit">syms x
limit(sin(x)/x, x, 0)
limit((1 + 1/x)^x, x, Inf)</pre>
<pre class="out">ans = 1
ans = exp(1)</pre>
<pre class="ex" data-fn="solve">syms x
solve(x^2 - 5*x + 6 == 0, x)</pre>
<pre class="out">ans =

  [2]
  [3]</pre>
<pre class="ex" data-fn="solve">syms x y
S = solve([x + y == 3, x - y == 1], [x y]);
[S.x, S.y]</pre>
<pre class="out">ans =

  [2, 1]</pre>
<pre class="ex" data-fn="solve">syms x a
[s, p, c] = solve(x^(1/3) == a, x, 'ReturnConditions', true)</pre>
<pre class="out">s = a^3
p = [](0×0 sym)
c = -pi/3 &lt; angle(a) &amp; angle(a) &lt;= pi/3</pre>
<pre class="ex" data-fn="solve">syms x
solve(x^2 - 3*x + 2 &gt; 0, x)
solve(exp(2*x) - 3*exp(x) + 2 == 0, x)</pre>
<pre class="out">ans = x &lt; 1 | 2 &lt; x
ans =

  [     0]
  [log(2)]</pre>
<pre class="ex" data-fn="dsolve">syms y(t)
dsolve(diff(y, t) == (y + t)^2)</pre>
<pre class="out">ans = tan(C1 + t) - t</pre>
<pre class="ex" data-fn="lhs">syms x
e = x^2 + 1 == 2*x;
lhs(e)
rhs(e)</pre>
<pre class="out">ans = x^2 + 1
ans = 2*x</pre>
<pre class="ex" data-fn="int">syms x
int(1/x^2, x, -1, 1)
int(1/x, x, -1, 1)</pre>
<pre class="out">ans = Inf
ans = NaN</pre>
<pre class="ex" data-fig="fn-dsolve">syms y(t)
sol = dsolve(diff(y, t, 2) + 0.4*diff(y, t) + 4*y == 0, y(0) == 1, subs(diff(y, t), t, 0) == 0)
f = matlabFunction(sol);
t = linspace(0, 15, 300);
plot(t, f(t)); xlabel('t'); ylabel('y')
title('Damped oscillator from dsolve')</pre>
<pre class="out">sol = exp(-t/5)*(33*cos(3*sqrt(11)*t/5) + sqrt(11)*sin(3*sqrt(11)*t/5))/33</pre>
<pre class="ex" data-fn="jacobian">syms x y
jacobian([x^2*y; sin(x) + y], [x y])</pre>
<pre class="out">ans =

  [ 2*x*y, x^2]
  [cos(x),   1]</pre>
<pre class="ex" data-fn="hessian">syms x y
hessian(x^3 + x*y^2, [x y])</pre>
<pre class="out">ans =

  [6*x, 2*y]
  [2*y, 2*x]</pre>
<pre class="ex" data-fn="gbasis">syms x y
gbasis([x^2 + y^2 - 1, x - y], [x y])</pre>
<pre class="out">ans =

  [2*y^2 - 1, x - y]</pre>
<pre class="ex" data-fn="gradient">syms x y z
gradient(x^2*y + z, [x y z])</pre>
<pre class="out">ans =

  [2*x*y]
  [  x^2]
  [    1]</pre>
<pre class="ex" data-fn="divergence">syms x y z
divergence([x^2, x*y, z], [x y z])</pre>
<pre class="out">ans = 3*x + 1</pre>
<pre class="ex" data-fn="curl">syms x y z
curl([-y, x, 0], [x y z])</pre>
<pre class="out">ans =

  [0]
  [0]
  [2]</pre>
<pre class="ex" data-fn="laplacian">syms x y
laplacian(x^2 + y^2, [x y])</pre>
<pre class="out">ans = 4</pre>
<pre class="ex" data-fn="laplace">syms t s
laplace(exp(-2*t)*sin(3*t), t, s)</pre>
<pre class="out">ans = 3/((s + 2)^2 + 9)</pre>
<pre class="ex" data-fn="ilaplace">syms s t
ilaplace(1/(s^2 + 3*s + 2), s, t)</pre>
<pre class="out">ans = exp(-t) - exp(-2*t)</pre>
<pre class="ex" data-fn="ilaplace">syms s t a
ilaplace(1/(s^2 + a^2), s, t)
laplace(log(t), t, s)</pre>
<pre class="out">ans = sin(a*t)/a
ans = (-eulergamma - log(s))/s</pre>
<pre class="ex" data-fn="ztrans">syms n z
ztrans(2^n, n, z)</pre>
<pre class="out">ans = z/(z - 2)</pre>
<pre class="ex" data-fn="iztrans">syms z n
iztrans(z/(z - 0.5), z, n)</pre>
<pre class="out">ans = (1/2)^n</pre>
<pre class="ex" data-fn="iztrans">syms z n
iztrans(z^2/(z - 1), z, n)</pre>
<pre class="out">ans = kroneckerDelta(n + 1) + 1</pre>
<pre class="ex" data-fn="partfrac">syms x
partfrac((x + 3)/(x^2 + 3*x + 2), x)</pre>
<pre class="out">ans = 2/(x + 1) - 1/(x + 2)</pre>
<pre class="ex" data-fn="pdsolve">syms u(x, t)
w = pdsolve(diff(u, t) == diff(u, x, 2), u(0, t) == 0, u(1, t) == 0, u(x, 0) == sin(pi*x))</pre>
<pre class="out">w = exp(-pi^2*t)*sin(pi*x)</pre>
<pre class="ex" data-fn="assume">syms x
assume(x &gt; 0)
simplify(sqrt(x^2))</pre>
<pre class="out">ans = x</pre>
<pre class="ex" data-fn="assumeAlso">syms x
assume(x &gt; 0)
assumeAlso(x &lt; 1)
assumptions(x)</pre>
<pre class="out">ans =

  [0 &lt; x, x &lt; 1]</pre>
<pre class="ex" data-fn="assumptions">syms a b
assume(a &gt; 0); assume(b, 'integer')
assumptions</pre>
<pre class="out">ans =

  [0 &lt; a, in(b, 'integer')]</pre>
<pre class="ex" data-fn="heaviside">syms t s
heaviside(-1), heaviside(2)
laplace(heaviside(t - 1), t, s)</pre>
<pre class="out">ans = 0
ans = 1
ans = exp(-s)/s</pre>
<pre class="ex" data-fn="dirac">syms t
int(dirac(t - 2)*t^2, t, -Inf, Inf)</pre>
<pre class="out">ans = 4</pre>
<pre class="ex" data-fn="kroneckerDelta">syms m
kroneckerDelta(sym(3), sym(3))
kroneckerDelta(m, sym(0))</pre>
<pre class="out">ans = 1
ans = kroneckerDelta(m)</pre>
<pre class="ex" data-fig="fn-erf">syms x
int(exp(-x^2), x)
t = linspace(-3, 3, 200);
plot(t, erf(t)); grid on
title('erf(x)')</pre>
<pre class="out">ans = sqrt(pi)*erf(x)/2</pre>
<pre class="ex" data-fn="erfc">erfc(1)
syms x
diff(erfc(x), x)</pre>
<pre class="out">ans = 0.1573
ans = -2*exp(-x^2)/sqrt(pi)</pre>
<pre class="ex" data-fn="sinint">syms x
int(sin(x)/x, x)
sinint(1)</pre>
<pre class="out">ans = sinint(x)
ans = 0.9461</pre>
<pre class="ex" data-fn="cosint">syms x
int(cos(x)/x, x)
cosint(1)</pre>
<pre class="out">ans = cosint(x)
ans = 0.3374</pre>
<pre class="ex" data-fig="fn-besselj-2">x = linspace(0, 20, 400);
plot(x, besselj(0, x), x, besselj(1, x), x, besselj(2, x))
legend('J_0', 'J_1', 'J_2'); grid on
title('Bessel functions of the first kind')</pre>
<pre class="ex" data-fn="bessely">bessely(0, 1)
syms x
diff(bessely(0, x), x)</pre>
<pre class="out">ans = 0.0883
ans = -bessely(1, x)</pre>
<pre class="ex" data-fn="besseli">besseli(1, 2)
syms x
diff(besseli(0, x), x)</pre>
<pre class="out">ans = 1.5906
ans = besseli(1, x)</pre>
<pre class="ex" data-fn="besselk">besselk(0, 1)
syms s t
ilaplace(1/sqrt(s^2 + 1), s, t)</pre>
<pre class="out">ans = 0.4210
ans = besselj(0, t)</pre>
<pre class="ex" data-fn="isAlways">syms x
isAlways(sin(x)^2 + cos(x)^2 == 1)
assume(x &gt; 2)
isAlways(x &gt; 1)</pre>
<pre class="out">ans = 1
ans = 1</pre>
<pre class="ex" data-fn="vpa">vpa(pi, 40)
vpa(sqrt(sym(2)), 30)</pre>
<pre class="out">ans = 3.141592653589793238462643383279502884197
ans = 1.41421356237309504880168872421</pre>
<pre class="ex" data-fn="digits">digits(50)
vpa(exp(sym(1)))
digits(32);</pre>
<pre class="out">ans = 2.7182818284590452353602874713526624977572470937</pre>
<pre class="ex" data-fn="double">syms x
r = solve(x^3 - 2 == 0, x);
double(r)</pre>
<pre class="out">ans =

         1.2599 + 0i
   -0.6300 + 1.0911i
   -0.6300 - 1.0911i</pre>
<pre class="ex" data-fig="fn-matlabFunction">syms x
f = x*exp(-x/2)*sin(2*x);
g = matlabFunction(f);
g(1)
t = linspace(0, 10, 400);
plot(t, g(t)); grid on
title('x e^{-x/2} sin 2x through matlabFunction')</pre>
<pre class="out">ans = 0.5515</pre>
<pre class="ex" data-fn="sym2poly">syms x
sym2poly(3*x^3 - 2*x + 5)</pre>
<pre class="out">ans =

    3    0   -2    5</pre>
<pre class="ex" data-fn="poly2sym">poly2sym([1 -3 2])
syms s
poly2sym([2 0 1], s)</pre>
<pre class="out">ans = x^2 - 3*x + 2
ans = 2*s^2 + 1</pre>
<pre class="ex" data-fn="symvar">syms a b x
symvar(a*x^2 + b*x)</pre>
<pre class="out">ans =

  [a, b, x]</pre>
<pre class="ex" data-fig="fn-fitdist">rng(0)
x = 3 + 2*randn(500, 1);
pd = fitdist(x, 'Normal')
histogram(x, 'Normalization', 'pdf'); hold on
t = linspace(-4, 10, 200);
plot(t, pdf(pd, t), 'LineWidth', 2)
title('A normal fit to 500 samples')</pre>
<pre class="out">pd =
  NormalDistribution

  Normal distribution
       mu = 3.0909   [2.9178, 3.2639]
    sigma = 1.9693   [1.8544, 2.0996]</pre>
<pre class="ex" data-fn="makedist">pd = makedist('Normal', 'mu', 10, 'sigma', 2)
mean(pd), std(pd)</pre>
<pre class="out">pd =
  NormalDistribution

  Normal distribution
       mu = 10
    sigma = 2
ans = 10
ans = 2</pre>
<pre class="ex" data-fn="pdf">pd = makedist('Exponential', 'mu', 2);
pdf(pd, [0 1 2])
pdf('Normal', 0, 0, 1)</pre>
<pre class="out">ans =

   0.5000   0.3033   0.1839

ans = 0.3989</pre>
<pre class="ex" data-fn="cdf">pd = makedist('Normal', 'mu', 0, 'sigma', 1);
cdf(pd, 1.96)
cdf('Poisson', 2, 3)</pre>
<pre class="out">ans = 0.9750
ans = 0.4232</pre>
<pre class="ex" data-fn="icdf">pd = makedist('Normal', 'mu', 0, 'sigma', 1);
icdf(pd, [0.025 0.975])</pre>
<pre class="out">ans =

   -1.9600    1.9600</pre>
<pre class="ex" data-fn="random">rng(0)
pd = makedist('Weibull', 'a', 2, 'b', 1.5);
random(pd, 1, 5)</pre>
<pre class="out">ans =

   2.3455   1.0836   0.9365   2.2488   4.0478</pre>
<pre class="ex" data-fn="paramci">rng(0)
pd = fitdist(5 + randn(100, 1), 'Normal');
paramci(pd)</pre>
<pre class="out">ans =

   4.8238   0.7594
   5.1670   1.0047</pre>
<pre class="ex" data-fn="negloglik">rng(0)
pd = fitdist(exprnd(3, 200, 1), 'Exponential');
negloglik(pd)</pre>
<pre class="out">ans = 433.2630</pre>
<pre class="ex" data-fn="mle">rng(0)
x = gamrnd(2, 3, 300, 1);
phat = mle(x, 'distribution', 'Gamma')</pre>
<pre class="out">phat =

   2.1145   2.8121</pre>
<pre class="ex" data-fn="normfit">rng(0)
[mu, sigma] = normfit(10 + 3*randn(200, 1))</pre>
<pre class="out">mu = 9.7803
sigma = 2.6937</pre>
<pre class="ex" data-fn="lognfit">rng(0)
parms = lognfit(lognrnd(1, 0.5, 300, 1))</pre>
<pre class="out">parms =

   1.0131   0.4627</pre>
<pre class="ex" data-fn="expfit">rng(0)
mu = expfit(exprnd(4, 300, 1))</pre>
<pre class="out">mu = 4.0935</pre>
<pre class="ex" data-fn="gamfit">rng(0)
phat = gamfit(gamrnd(3, 2, 400, 1))</pre>
<pre class="out">phat =

   3.0574   2.0219</pre>
<pre class="ex" data-fn="wblfit">rng(0)
phat = wblfit(random(makedist('Weibull', 'a', 2, 'b', 1.5), 400, 1))</pre>
<pre class="out">phat =

   1.9841   1.5780</pre>
<pre class="ex" data-fn="betafit">rng(0)
phat = betafit(betarnd(2, 5, 400, 1))</pre>
<pre class="out">phat =

   2.1024   4.9272</pre>
<pre class="ex" data-fn="poissfit">rng(0)
lambda = poissfit(poissrnd(4, 300, 1))</pre>
<pre class="out">lambda = 4.0867</pre>
<pre class="ex" data-fn="raylfit">rng(0)
b = raylfit(sqrt(randn(300, 1).^2 + randn(300, 1).^2))</pre>
<pre class="out">b = 0.9731</pre>
<pre class="ex" data-fn="binofit">[p, ci] = binofit(37, 100)</pre>
<pre class="out">p = 0.3700
ci =

   0.2756   0.4724</pre>
<pre class="ex" data-fig="fn-normpdf">x = linspace(-5, 5, 300);
plot(x, normpdf(x, 0, 1), x, normpdf(x, 0, 2), x, normpdf(x, 1, 0.5))
legend('\mu = 0, \sigma = 1', '\mu = 0, \sigma = 2', '\mu = 1, \sigma = 0.5')
title('Normal densities')</pre>
<pre class="ex" data-fig="fn-normcdf">x = linspace(-4, 4, 300);
plot(x, normcdf(x)); grid on
normcdf(1.96)
title('Standard normal CDF')</pre>
<pre class="out">ans = 0.9750</pre>
<pre class="ex" data-fn="norminv">norminv([0.025 0.5 0.975])
norminv(0.9, 100, 15)</pre>
<pre class="out">ans =

   -1.9600         0    1.9600

ans = 119.2233</pre>
<pre class="ex" data-fig="fn-tpdf">x = linspace(-5, 5, 300);
plot(x, normpdf(x), x, tpdf(x, 1), x, tpdf(x, 5))
legend('normal', 't, 1 dof', 't, 5 dof')
title('Student t densities')</pre>
<pre class="ex" data-fn="tcdf">tcdf(2.0, 10)
1 - tcdf(2.228, 10)</pre>
<pre class="out">ans = 0.9633
ans = 0.0250</pre>
<pre class="ex" data-fn="tinv">tinv(0.975, [5 10 30])</pre>
<pre class="out">ans =

   2.5706   2.2281   2.0423</pre>
<pre class="ex" data-fig="fn-chi2pdf">x = linspace(0, 15, 300);
plot(x, chi2pdf(x, 2), x, chi2pdf(x, 4), x, chi2pdf(x, 8))
legend('k = 2', 'k = 4', 'k = 8')
title('Chi-square densities')</pre>
<pre class="ex" data-fn="chi2cdf">chi2cdf(3.84, 1)
1 - chi2cdf(11.07, 5)</pre>
<pre class="out">ans = 0.9500
ans = 0.0500</pre>
<pre class="ex" data-fn="chi2inv">chi2inv(0.95, [1 2 5])</pre>
<pre class="out">ans =

    3.8415    5.9915   11.0705</pre>
<pre class="ex" data-fig="fn-fpdf">x = linspace(0, 5, 300);
plot(x, fpdf(x, 5, 2), x, fpdf(x, 10, 10), x, fpdf(x, 20, 50))
legend('F(5, 2)', 'F(10, 10)', 'F(20, 50)')
title('F densities')</pre>
<pre class="ex" data-fn="fcdf">fcdf(3.0, 4, 20)</pre>
<pre class="out">ans = 0.9568</pre>
<pre class="ex" data-fn="finv">finv(0.95, 3, 30)</pre>
<pre class="out">ans = 2.9223</pre>
<pre class="ex" data-fig="fn-exppdf">x = linspace(0, 8, 300);
plot(x, exppdf(x, 1), x, exppdf(x, 2), x, exppdf(x, 0.5))
legend('\mu = 1', '\mu = 2', '\mu = 0.5')
title('Exponential densities')</pre>
<pre class="ex" data-fn="expcdf">expcdf(2, 1)
expcdf([1 2 3], 2)</pre>
<pre class="out">ans = 0.8647
ans =

   0.3935   0.6321   0.7769</pre>
<pre class="ex" data-fn="expinv">expinv(0.5, 3)</pre>
<pre class="out">ans = 2.0794</pre>
<pre class="ex" data-fn="unifpdf">unifpdf([0.5 1.5 3], 1, 2)</pre>
<pre class="out">ans =

   0   1   0</pre>
<pre class="ex" data-fn="unifcdf">unifcdf(1.25, 1, 2)</pre>
<pre class="out">ans = 0.2500</pre>
<pre class="ex" data-fig="fn-poisspdf">k = 0:15;
bar(k, poisspdf(k, 4))
xlabel('k'); ylabel('P(X = k)')
title('Poisson distribution, \lambda = 4')</pre>
<pre class="ex" data-fn="poisscdf">poisscdf(3, 4)
1 - poisscdf(9, 4)</pre>
<pre class="out">ans = 0.4335
ans = 0.0081</pre>
<pre class="ex" data-fig="fn-binopdf">k = 0:20;
stem(k, binopdf(k, 20, 0.3))
xlabel('k'); ylabel('P(X = k)')
title('Binomial distribution, n = 20, p = 0.3')</pre>
<pre class="ex" data-fn="binocdf">binocdf(5, 20, 0.3)</pre>
<pre class="out">ans = 0.4164</pre>
<pre class="ex" data-fig="fn-normrnd">rng(0)
x = normrnd(170, 8, 1000, 1);
mean(x), std(x)
histogram(x, 30)
title('1000 heights, N(170, 8^2)')</pre>
<pre class="out">ans = 170.2291
ans = 7.7818</pre>
<pre class="ex" data-fn="unifrnd">rng(0)
unifrnd(-1, 1, 2, 4)</pre>
<pre class="out">ans =

   -0.4383    0.4517   -0.8876    0.6275
    0.3423   -0.3929    0.5657    0.3472</pre>
<pre class="ex" data-fig="fn-exprnd">rng(0)
waits = exprnd(5, 2000, 1);
mean(waits)
histogram(waits, 40)
title('Exponential waiting times, mean 5')</pre>
<pre class="out">ans = 5.0205</pre>
<pre class="ex" data-fn="binornd">rng(0)
binornd(10, 0.5, 1, 8)</pre>
<pre class="out">ans =

   6   7   5   6   7   6   5   4</pre>
<pre class="ex" data-fn="poissrnd">rng(0)
counts = poissrnd(3, 1, 10)</pre>
<pre class="out">counts =

   3   1   5   4   1   4   4   2   3   0</pre>
<pre class="ex" data-fig="fn-gamrnd">rng(0)
x = gamrnd(2, 1.5, 2000, 1);
histogram(x, 'Normalization', 'pdf'); hold on
t = linspace(0, 15, 200);
plot(t, pdf('Gamma', t, 2, 1.5), 'LineWidth', 2)
title('Gamma samples and their density')</pre>
<pre class="ex" data-fn="betarnd">rng(0)
x = betarnd(2, 5, 1, 6)</pre>
<pre class="out">x =

   0.0921   0.2901   0.2082   0.4906   0.4585   0.1787</pre>
<pre class="ex" data-fn="chi2rnd">rng(0)
x = chi2rnd(3, 1, 6)</pre>
<pre class="out">x =

   1.0493   7.0719   1.7497   1.0482   1.9895   3.2689</pre>
<pre class="ex" data-fn="trnd">rng(0)
x = trnd(4, 1, 6)</pre>
<pre class="out">x =

   -0.9229    0.3630    0.6109    0.5047    0.9010   -0.3878</pre>
<pre class="ex" data-fig="fn-lognrnd">rng(0)
x = lognrnd(0, 0.6, 2000, 1);
histogram(x, 50)
title('Lognormal samples')</pre>
<pre class="ex" data-fn="randsample">rng(0)
randsample(10, 4)
randsample([10 20 50], 5, true)</pre>
<pre class="out">ans =

   3
   8
   2
   6

ans =

   10   50   50   50   20</pre>
<pre class="ex" data-fn="accumarray">subs = [1; 2; 1; 3; 2; 1];
vals = [10; 20; 30; 40; 50; 60];
accumarray(subs, vals)</pre>
<pre class="out">ans =

   100
    70
    40</pre>
<pre class="ex" data-fn="histc">x = [0.5 1.2 1.7 2.4 3.1 3.3];
histc(x, 0:4)</pre>
<pre class="out">ans =

   1   2   1   2   0</pre>
<pre class="ex" data-fig="fn-histcounts2">rng(0)
x = randn(2000, 1); y = x + randn(2000, 1);
N = histcounts2(x, y, 15);
imagesc(N); colorbar
title('Counts in a 15 x 15 grid')</pre>
<pre class="ex" data-fn="grpstats">x = [5 7 6 9 11 10]';
g = [1 1 1 2 2 2]';
grpstats(x, g)</pre>
<pre class="out">ans =

    6
   10</pre>
<pre class="ex" data-fn="ttest">rng(0)
x = 0.3 + randn(40, 1);
[h, p] = ttest(x)</pre>
<pre class="out">h = 0
p = 0.0512</pre>
<pre class="ex" data-fn="ttest2">rng(0)
a = randn(30, 1); b = 0.8 + randn(30, 1);
[h, p] = ttest2(a, b)</pre>
<pre class="out">h = 1
p = 0.0012</pre>
<pre class="ex" data-fn="anova1">rng(0)
y = [randn(10, 1); 1 + randn(10, 1); 2 + randn(10, 1)];
g = [ones(10, 1); 2*ones(10, 1); 3*ones(10, 1)];
p = anova1(y, g, 'off')</pre>
<pre class="out">p = 0.0005</pre>
<pre class="ex" data-fn="anovan">rng(0)
A = repmat([1; 2], 12, 1); B = repmat([1; 1; 2; 2], 6, 1);
y = A + 0.5*B + 0.3*randn(24, 1);
p = anovan(y, {A, B}, 'display', 'off')</pre>
<pre class="out">p =

   1.9726e-11
       0.0048</pre>
<pre class="ex" data-fn="ranksum">a = [1.1 2.3 1.9 2.8 1.5];
b = [3.2 2.9 4.1 3.8 3.5];
p = ranksum(a, b)</pre>
<pre class="out">p = 0.0079</pre>
<pre class="ex" data-fn="signrank">before = [72 80 65 90 77 85 70];
after = [70 76 66 84 73 80 69];
p = signrank(before, after)</pre>
<pre class="out">p = 0.0469</pre>
<pre class="ex" data-fn="kruskalwallis">y = [3 4 5 6 7 8 9 10 11];
g = [1 1 1 2 2 2 3 3 3];
p = kruskalwallis(y, g, 'off')</pre>
<pre class="out">p = 0.0273</pre>
<pre class="ex" data-fn="multcompare">rng(0)
y = [randn(10, 1); 1 + randn(10, 1); 3 + randn(10, 1)];
g = [ones(10, 1); 2*ones(10, 1); 3*ones(10, 1)];
[p, tbl, stats] = anova1(y, g, 'off');
c = multcompare(stats)</pre>
<pre class="out">c =

           1           2     -1.7977     -0.8654      0.0668      0.0726
           1           3     -3.6336     -2.7014     -1.7691   2.9443e-7
           2           3     -2.7681     -1.8359     -0.9037      0.0001</pre>
`);
