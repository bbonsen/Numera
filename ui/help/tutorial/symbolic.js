// Tutorial part: Symbolic math. Shown in the help's Tutorial page, in `order`.
//
// html is the part's text, as in the guides of ui/help.js: <p>, <h4>, <ul>, and <pre class="ex">
// for code the reader can run (data-fig="tut-…" when it draws, so the picture is shown). Sample
// files it uses belong in examples/tutorial/. A part with empty html is left out of the page.
(window.NUMERA_TUTORIAL ||= []).push({
  order: 6,
  id: "symbolic",
  title: "Symbolic math",
  html: `<p>This part works one problem through the symbolic engine: build expressions, simplify them,
differentiate and integrate, solve equations, solve an ODE with <code>dsolve</code> and again with the
Laplace transform, and plot the result. Every step runs as it is in the Command Window, a script or a
notebook cell.</p>
<h4>1. Symbols and expressions</h4>
<p><code>syms</code> makes symbolic variables. Arithmetic with them builds expressions, which stay exact:
fractions stay fractions and <code>pi</code> stays <code>pi</code>. <code>simplify</code>, <code>expand</code> and
<code>factor</code> change their form, and <code>subs</code> puts a value in.</p>
<pre class="ex">syms x
f = (x^3 - x)/(x^2 + x)
simplify(f)
g = expand((x + 2)^3)
factor(g - 8)
subs(g, x, 1)</pre>
<pre class="out">f = (x^3 - x)/(x^2 + x)
ans = x - 1
g = x^3 + 6*x^2 + 12*x + 8
ans = x*(x^2 + 6*x + 12)
ans = 27</pre>
<h4>2. Derivatives and integrals</h4>
<p><code>diff</code> differentiates and <code>int</code> integrates, indefinitely or between bounds
(<code>Inf</code> is allowed). Differentiating the answer gives the integrand back. Some integrals need
special functions (<code>erf</code>). For others <code>int</code> proves there is no elementary
antiderivative and says so in its error.</p>
<pre class="ex">syms x
f = x^2*exp(-x);
df = diff(f, x)
F = int(f, x)
int(f, x, 0, Inf)
simplify(diff(F, x) - f)
int(exp(-x^2), x)
try
  int(1/sqrt(x^3 + 1), x)
catch err
  disp(err.message)
end</pre>
<pre class="out">df = 2*x*exp(-x) - x^2*exp(-x)
F = -exp(-x)*(x^2 + 2*x + 2)
ans = 2
ans = 0
ans = sqrt(pi)*erf(x)/2
int: could not find a closed-form integral of 1/sqrt(x^3 + 1) with respect to x (it has no elementary antiderivative)</pre>
<h4>3. Equations</h4>
<p><code>solve</code> gives exact roots, also with a symbolic parameter. A system returns a struct with one
field per unknown. <code>double</code> turns an exact root into a number.</p>
<pre class="ex">syms x y a
solve(x^2 - 3*x + 2 == 0, x)
solve(a*x^2 + x == 0, x)
S = solve([x + 2*y == 4, x - y == 1], [x y]);
[S.x, S.y]
r = solve(x^3 + x - 1 == 0, x);
double(r(1))</pre>
<pre class="out">ans =
  [1]
  [2]
ans =
  [   0]
  [-1/a]
ans =
  [2, 1]
ans = 0.6823</pre>
<h4>4. An ODE with <code>dsolve</code></h4>
<p>Declare the unknown function with <code>syms y(t)</code>, write the equation with <code>diff</code> and
<code>==</code>, and give the initial conditions. This is a damped spring with a unit step force.
<code>latex</code> gives the result for a report. In a notebook, <code>{{ySol}}</code> in the text
shows it typeset.</p>
<pre class="ex">syms y(t)
ode = diff(y, t, 2) + 0.5*diff(y, t) + 4*y == 1;
ySol = dsolve(ode, y(0) == 0, subs(diff(y, t), t, 0) == 0)
latex(ySol)</pre>
<pre class="out">ySol = -exp(-t/4)*cos(3*sqrt(7)*t/4)/4 - sqrt(7)*exp(-t/4)*sin(3*sqrt(7)*t/4)/84 + 1/4
ans = -\\frac{e^{-\\frac{t}{4}} \\cos\\left(\\frac{3 \\sqrt{7} t}{4}\\right)}{4} - \\frac{\\sqrt{7} e^{-\\frac{t}{4}} \\sin\\left(\\frac{3 \\sqrt{7} t}{4}\\right)}{84} + \\frac{1}{4}</pre>
<h4>5. The same ODE through the Laplace transform</h4>
<p><code>laplace</code> and <code>ilaplace</code> go between <code>t</code> and <code>s</code>. With zero
initial conditions the ODE becomes <code>(s² + s/2 + 4)·Y = 1/s</code>, an algebraic equation for
<code>Y</code>. <code>partfrac</code> splits it, and <code>ilaplace</code> gives the same answer as
<code>dsolve</code>.</p>
<pre class="ex">syms t s Y
L = laplace(exp(-t)*sin(2*t), t, s)
ilaplace(L, s, t)
Ys = solve(s^2*Y + s*Y/2 + 4*Y == 1/s, Y)
partfrac(Ys, s)
ilaplace(Ys, s, t)</pre>
<pre class="out">L = 2/((s + 1)^2 + 4)
ans = exp(-t)*sin(2*t)
Ys = 2/(s*(2*s^2 + s + 8))
ans = (-s/4 - 1/8)/(s^2 + s/2 + 4) + 1/(4*s)
ans = -exp(-t/4)*cos(3*sqrt(7)*t/4)/4 - sqrt(7)*exp(-t/4)*sin(3*sqrt(7)*t/4)/84 + 1/4</pre>
<h4>6. From a formula to a plot</h4>
<p><code>matlabFunction</code> turns a symbolic result into an ordinary function that takes arrays, so
it can be evaluated and plotted like any other.</p>
<pre class="ex" data-fig="tut-symbolic-step">syms y(t)
ySol = dsolve(diff(y, t, 2) + 0.5*diff(y, t) + 4*y == 1, y(0) == 0, subs(diff(y, t), t, 0) == 0);
f = matlabFunction(ySol);
tt = linspace(0, 20, 400);
plot(tt, f(tt), "LineWidth", 1.5); hold on
plot(tt, 0.25 + 0*tt, "--")
xlabel("t"); ylabel("y(t)"); grid on
legend("dsolve solution", "steady state 1/4")
title("Step response of y'' + 0.5 y' + 4 y = 1")</pre>
<p>Next: the function pages of <code>taylor</code>, <code>limit</code>, <code>pdsolve</code> and
<code>vpa</code>, and the Symbolic math guide, cover the rest.</p>`,
});
