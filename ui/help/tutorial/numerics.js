// Tutorial part: Numerical computing. Shown in the help's Tutorial page, in `order`.
//
// html is the part's text, as in the guides of ui/help.js: <p>, <h4>, <ul>, and <pre class="ex">
// for code the reader can run (data-fig="tut-…" when it draws, so the picture is shown). Sample
// files it uses belong in examples/tutorial/. A part with empty html is left out of the page.
(window.NUMERA_TUTORIAL ||= []).push({
  order: 5,
  id: "numerics",
  title: "Numerical computing",
  html: `
<p>This part works through one small problem from start to finish. We measure a quantity that
decays towards a constant level. We fit a model to the measurements, check the model with an ODE,
find a minimum and an integral, and plot the results. Run each block in the Command Window or a
script, in order; later blocks use the variables of earlier ones.</p>

<h4>1. Make some data</h4>
<p>Here the measurements are simulated: an exponential decay from 4.5 down to 0.5, plus a little
noise. <code>rng</code> makes the noise the same every time.</p>
<pre class="ex">rng(1);
t = linspace(0, 6, 25)';
y = 4 * exp(-0.7 * t) + 0.5 + 0.08 * randn(size(t));
[t(1:3) y(1:3)]</pre>
<p>With your own data, read it from a file instead, for example <code>M = readmatrix("data.csv")</code>
and <code>t = M(:, 1); y = M(:, 2);</code>.</p>

<h4>2. Solve a linear system</h4>
<p>The backslash operator solves <code>A x = b</code>. It does this without forming the inverse,
so it is faster and more accurate than <code>inv(A) * b</code>. The residual is zero up to rounding.</p>
<pre class="ex">A = [4 -1 0; -1 4 -1; 0 -1 4];
b = [15; 10; 10];
x = A \\ b
norm(A*x - b)</pre>
<p>When there are more equations than unknowns, backslash gives the least-squares solution.
<code>polyfit</code> uses this to fit a polynomial to the data:</p>
<pre class="ex">p = polyfit(t, y, 3)</pre>

<h4>3. Fit a model</h4>
<p>A cubic follows the data, but its coefficients mean nothing physically. The model
<i>y</i> = c₁ e<sup>−c₂ t</sup> + c₃ has a start value, a rate and a final level.
<code>lsqcurvefit</code> finds the c that makes the squared error smallest, starting from a guess:</p>
<pre class="ex">model = @(c, t) c(1) * exp(-c(2) * t) + c(3);
c = lsqcurvefit(model, [1 1 0], t, y)
resid = norm(model(c, t) - y)</pre>
<p>The fitted rate, about 0.69, is close to the 0.7 used to make the data.</p>

<h4>4. Integrate an ODE</h4>
<p>The same model is the solution of the differential equation <i>y</i>′ = −k (<i>y</i> − <i>y</i>∞).
<code>ode45</code> integrates it from the fitted start value. Its end value should be close to the
model at t = 6:</p>
<pre class="ex">k = c(2); yinf = c(3);
[ts, ys] = ode45(@(t, y) -k * (y - yinf), [0 6], c(1) + c(3));
[ys(end) model(c, 6)]</pre>

<h4>5. Find a minimum</h4>
<p><code>fminbnd</code> finds the minimum of a function of one variable on an interval.
<code>fminsearch</code> handles several variables without derivatives. Here it minimises the
sum of squares directly and finds the same c as <code>lsqcurvefit</code>:</p>
<pre class="ex">f = @(s) (s - 2).^2 + sin(3*s);
[smin, fmin] = fminbnd(f, 0, 4)
cost = @(c) sum((model(c, t) - y).^2);
c2 = fminsearch(cost, [1 1 0])</pre>

<h4>6. Integrate</h4>
<p><code>integral</code> integrates a function adaptively. <code>trapz</code> uses the samples
themselves. The two areas under the curve agree to about 0.2%:</p>
<pre class="ex">area = integral(@(s) model(c, s), 0, 6)
trapz(t, y)</pre>

<h4>7. Plot the results</h4>
<p>One figure holds everything: the data, the ODE solution, the cubic, and the residuals of the
exponential fit below. Residuals scattered around zero with no pattern mean the model fits. This
block runs on its own:</p>
<pre class="ex" data-fig="tut-numerics">rng(1);
t = linspace(0, 6, 25)';
y = 4 * exp(-0.7 * t) + 0.5 + 0.08 * randn(size(t));
model = @(c, t) c(1) * exp(-c(2) * t) + c(3);
c = lsqcurvefit(model, [1 1 0], t, y);
[ts, ys] = ode45(@(s, u) -c(2) * (u - c(3)), [0 6], c(1) + c(3));
p = polyfit(t, y, 3);
subplot(2, 1, 1)
plot(t, y, "o", ts, ys, "-", t, polyval(p, t), "--")
legend("data", "ODE with the fitted rate", "cubic polyfit")
title("Decay data and two fits")
subplot(2, 1, 2)
plot(t, y - model(c, t), "o-"); grid on
title("Residuals of the exponential fit")</pre>
<p>Next, the function pages in the help have an example for each function. See for example
<code>help("lsqcurvefit")</code>, <code>help("ode45")</code> or <code>help("fminsearch")</code>.</p>
`,
});
